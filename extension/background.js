// RustCatch MV3 Background Service Worker
// Implements:
// 1. 4-stage Native Messaging hello handshake (negotiate -> enroll -> challenge -> prove)
// 2. Two-phase download handoff (pause browser -> handoff.prepare -> confirm cancel -> handoff.commit; safe abort fallback)
// 3. Automatic interception of replayable direct downloads via chrome.downloads.onCreated

const NATIVE_HOST_NAME = "com.rustcatch.bridge";
const MAX_FRAME_BYTES = 262144;
const PROFILE_ID = "default";
const REQUEST_TIMEOUT_MS = 15000;
const KNOWN_REPLAYABLE_EXTENSIONS = [
  ".zip", ".7z", ".rar", ".tar.gz", ".iso", ".exe", ".msi", ".dmg", ".pdf",
  ".mp4", ".mkv", ".webm", ".mp3", ".m4a", ".flac", ".apk", ".gz", ".tgz",
  ".bz2", ".xz", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".epub",
  ".psd", ".bin", ".img", ".deb", ".rpm",
];

const tabNavEpoch = new Map(); // tabId -> nav_epoch integer

chrome.webNavigation.onCommitted.addListener((details) => {
  if (details.frameId === 0) {
    const prev = tabNavEpoch.get(details.tabId) || 0;
    tabNavEpoch.set(details.tabId, prev + 1);
  }
});

export function isReplayableDirectGet(downloadItem, siteRuleRef) {
  if (downloadItem.method && downloadItem.method !== "GET") {
    return { replayable: "non_replayable", evidence_ref: null };
  }
  if (!downloadItem.url || downloadItem.url.startsWith("blob:") || downloadItem.url.startsWith("data:")) {
    return { replayable: "non_replayable", evidence_ref: null };
  }
  if (siteRuleRef) {
    return { replayable: "known_replayable", evidence_ref: siteRuleRef };
  }
  return { replayable: "unknown", evidence_ref: null };
}

/** Returns a site-rule evidence ref for URLs ending in a known static file extension. */
export function evidenceRefForDownload(downloadItem) {
  if (!downloadItem || !downloadItem.url) return null;
  let pathname;
  try {
    pathname = new URL(downloadItem.url).pathname.toLowerCase();
  } catch (_) {
    return null;
  }
  const ext = KNOWN_REPLAYABLE_EXTENSIONS.find((candidate) => pathname.endsWith(candidate));
  return ext ? `ext:${ext}` : null;
}

/** Best-effort file name hint; chrome.downloads.onCreated often has an empty filename. */
export function fileNameHintForDownload(downloadItem) {
  if (downloadItem.filename) {
    const parts = downloadItem.filename.split(/[\\/]/);
    const last = parts[parts.length - 1];
    if (last) return last.slice(0, 200);
  }
  try {
    const parsed = new URL(downloadItem.url);
    const segment = decodeURIComponent(parsed.pathname.split("/").filter(Boolean).pop() || "");
    if (segment) return segment.slice(0, 200);
  } catch (_) {
    // fall through
  }
  return "download.bin";
}

/** Builds a Windows-safe media file name hint from the page title (falls back to the URL). */
export function fileNameHintForPage(pageUrl, title) {
  const clean = (value) =>
    String(value || "")
      .replace(/[\u0000-\u001f<>:"/\\|?*]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  let stem = clean(title).slice(0, 80).trim();
  if (!stem) {
    try {
      const segment = decodeURIComponent(new URL(pageUrl).pathname.split("/").filter(Boolean).pop() || "");
      stem = clean(segment).slice(0, 60).trim();
    } catch (_) {
      // fall through
    }
  }
  if (!stem) stem = "rustcatch-video";
  // Only keep real media extensions; titles like "3.15晚会" must not be treated as having one.
  if (!/\.(mp4|mkv|webm|mov|m4v|flv|ts|mp3|m4a|aac|flac|opus|wav)$/i.test(stem)) stem += ".mp4";
  return stem;
}

export async function queryCatCatchBridgeIfConfigured(catCatchExtensionId, tabId) {
  if (!catCatchExtensionId) return [];
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendMessage(catCatchExtensionId, { action: "getData", tabId }, (response) => {
        if (chrome.runtime.lastError || !Array.isArray(response)) {
          resolve([]);
          return;
        }
        resolve(response);
      });
    } catch (_) {
      resolve([]);
    }
  });
}

function hexToBytes(hex) {
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i += 1) {
    bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

function bytesToHex(bytes) {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** HMAC-SHA256 proof matching Rust `compute_hello_hmac` / `verify_hello_hmac`. */
export async function computeHelloProof(secretHex, version, challengeId, nonce, origin, instanceId) {
  const key = await crypto.subtle.importKey(
    "raw",
    hexToBytes(secretHex),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const canonical = `rustcatch-hello-v${version}:${challengeId}:${nonce}:${origin}:${instanceId}`;
  const signature = await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(canonical));
  return bytesToHex(new Uint8Array(signature));
}

/** Native Messaging client with 4-stage hello handshake and request/response multiplexing. */
export class NativeBridgeClient {
  constructor() {
    this.port = null;
    this.connecting = null;
    this.authenticated = false;
    this.instanceId = null;
    this.origin = `chrome-extension://${chrome.runtime.id}/`;
    this.pending = new Map();
    this.seq = 0;
    this.lastError = null;
  }

  nextRequestId(prefix) {
    this.seq += 1;
    return `${prefix}-${Date.now()}-${this.seq}`;
  }

  async connect() {
    if (this.port && this.authenticated) return;
    if (this.connecting) return this.connecting;
    this.connecting = this.doConnect().finally(() => {
      this.connecting = null;
    });
    return this.connecting;
  }

  async doConnect() {
    this.disconnect();
    const port = chrome.runtime.connectNative(NATIVE_HOST_NAME);
    this.port = port;
    this.authenticated = false;
    port.onMessage.addListener((message) => {
      const waiter = message && message.request_id && this.pending.get(message.request_id);
      if (waiter) {
        this.pending.delete(message.request_id);
        clearTimeout(waiter.timer);
        waiter.resolve(message);
      }
    });
    port.onDisconnect.addListener(() => {
      const reason = (chrome.runtime.lastError && chrome.runtime.lastError.message) || "native host disconnected";
      this.lastError = reason;
      this.authenticated = false;
      if (this.port === port) this.port = null;
      for (const [, waiter] of this.pending) {
        clearTimeout(waiter.timer);
        waiter.reject(new Error(reason));
      }
      this.pending.clear();
    });
    await this.handshake();
  }

  request(op, payload, { idempotencyKey = "", prefix = op } = {}) {
    return new Promise((resolve, reject) => {
      if (!this.port) {
        reject(new Error("native host not connected"));
        return;
      }
      const requestId = this.nextRequestId(prefix);
      const timer = setTimeout(() => {
        this.pending.delete(requestId);
        reject(new Error(`timeout waiting for ${op}`));
      }, REQUEST_TIMEOUT_MS);
      this.pending.set(requestId, { resolve, reject, timer });
      try {
        this.port.postMessage({
          version: 1,
          request_id: requestId,
          idempotency_key: idempotencyKey,
          op,
          payload,
        });
      } catch (err) {
        this.pending.delete(requestId);
        clearTimeout(timer);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  async handshake() {
    const negotiate = await this.request("hello", { stage: "negotiate", supported_versions: [1] });
    if (!negotiate || negotiate.status !== "ok" || negotiate.data?.stage !== "negotiated") {
      throw new Error(`negotiate failed: ${negotiate?.error?.message || "unknown"}`);
    }
    const enroll = await this.request("hello", { stage: "enroll", supported_versions: [1] });
    if (!enroll || enroll.status !== "ok" || enroll.data?.stage !== "enrolled") {
      throw new Error(`enroll failed: ${enroll?.error?.message || "unknown"}`);
    }
    const instanceId = enroll.data.registered_instance_id;
    const secretHex = enroll.data.enrollment_secret;
    const challenge = await this.request("hello", {
      stage: "challenge",
      supported_versions: [1],
      registered_instance_id: instanceId,
    });
    if (!challenge || challenge.status !== "ok" || challenge.data?.stage !== "challenge") {
      throw new Error(`challenge failed: ${challenge?.error?.message || "unknown"}`);
    }
    const proof = await computeHelloProof(
      secretHex,
      1,
      challenge.data.challenge_id,
      challenge.data.challenge,
      this.origin,
      instanceId,
    );
    const prove = await this.request("hello", {
      stage: "prove",
      supported_versions: [1],
      registered_instance_id: instanceId,
      challenge_id: challenge.data.challenge_id,
      auth_proof: proof,
    });
    if (!prove || prove.status !== "ok" || prove.data?.stage !== "authenticated") {
      throw new Error(`prove failed: ${prove?.error?.message || "unknown"}`);
    }
    this.instanceId = instanceId;
    this.authenticated = true;
  }

  async send(request) {
    await this.connect();
    return this.request(request.op, request.payload, {
      idempotencyKey: request.idempotency_key || "",
      prefix: request.op,
    });
  }

  async cancelBrowserDownload(downloadId) {
    try {
      await chrome.downloads.cancel(downloadId);
    } catch (_) {
      return false;
    }
    for (let attempt = 0; attempt < 12; attempt += 1) {
      const [item] = await chrome.downloads.search({ id: downloadId });
      if (!item) return true;
      if (item.state === "interrupted") return true;
      if (item.state === "complete") return false;
      await new Promise((resolve) => setTimeout(resolve, 40));
    }
    return false;
  }

  async resumeBrowserDownload(downloadId) {
    try {
      await chrome.downloads.resume(downloadId);
    } catch (_) {
      // Already finished or cancelled permanently; nothing else to restore.
    }
  }

  disconnect() {
    if (this.port) {
      try {
        this.port.disconnect();
      } catch (_) {
        // ignore
      }
    }
    this.port = null;
    this.authenticated = false;
  }
}

/**
 * Two-phase handoff:
 * 1. pause browser download, `handoff.prepare` (durable HandoffPending ACK)
 * 2. cancel browser download and confirm cancellation
 * 3. `handoff.commit` -> desktop app resumes the task and starts downloading
 * Any failure before commit aborts the handoff and resumes the browser download.
 */
export async function executeTwoPhaseHandoff(bridgeClient, installationId, profileId, downloadItem, siteRuleRef) {
  const check = isReplayableDirectGet(downloadItem, siteRuleRef);
  if (check.replayable !== "known_replayable" || !check.evidence_ref) {
    // Unknown replayability or POST/blob stays in browser without probes or cancellation
    return { outcome: "kept_in_browser" };
  }

  const idemKey = `${installationId}:${profileId}:download-${downloadItem.id}`;
  try {
    await chrome.downloads.pause(downloadItem.id);
  } catch (_) {
    // Item may have completed already; prepare will still decide.
  }

  const prepareReq = {
    version: 1,
    request_id: `prep-${downloadItem.id}-1`,
    idempotency_key: idemKey,
    op: "handoff.prepare",
    payload: {
      mode: "browser_intercept",
      browser: {
        installation_id: installationId,
        profile_id: profileId,
        download_id: downloadItem.id,
        tab_id: downloadItem.tabId || 0,
        frame_id: 0,
        document_id: `doc-${downloadItem.id}`,
        nav_epoch: tabNavEpoch.get(downloadItem.tabId || 0) || 1,
      },
      source: {
        kind: "direct_http",
        url: downloadItem.url,
        page_url: downloadItem.referrer || "https://example.invalid/",
        method: "GET",
        replayability: "known_replayable",
        replayability_evidence_ref: check.evidence_ref,
      },
      output: {
        directory_policy: "category_default",
        file_name_hint: fileNameHintForDownload(downloadItem),
      },
      context_ref: null,
      network_profile_id: "system-default",
      media_intent: null,
    },
  };

  let prepResp;
  try {
    prepResp = await bridgeClient.send(prepareReq);
  } catch (err) {
    await bridgeClient.resumeBrowserDownload(downloadItem.id);
    return { outcome: "bridge_unavailable_keep_browser", error: String(err?.message || err) };
  }
  if (!prepResp || prepResp.status !== "prepared" || !prepResp.durable) {
    await bridgeClient.resumeBrowserDownload(downloadItem.id);
    return { outcome: "prepare_rejected_keep_browser", response: prepResp };
  }

  // Only cancel browser download after durable HandoffPending ACK
  const cancelConfirmed = await bridgeClient.cancelBrowserDownload(downloadItem.id);
  if (!cancelConfirmed) {
    const abortResp = await bridgeClient
      .send({
        version: 1,
        request_id: `abort-${downloadItem.id}-1`,
        idempotency_key: idemKey,
        op: "handoff.abort",
        payload: {
          task_id: prepResp.task_id,
          expected_revision: prepResp.revision,
          handoff_token: prepResp.handoff_token,
        },
      })
      .catch(() => null);
    if (abortResp && abortResp.status === "aborted" && abortResp.durable) {
      await bridgeClient.resumeBrowserDownload(downloadItem.id);
    }
    return { outcome: "aborted_and_resumed_browser", response: abortResp };
  }

  let commitResp;
  try {
    commitResp = await bridgeClient.send({
      version: 1,
      request_id: `commit-${downloadItem.id}-1`,
      idempotency_key: idemKey,
      op: "handoff.commit",
      payload: {
        task_id: prepResp.task_id,
        expected_revision: prepResp.revision,
        handoff_token: prepResp.handoff_token,
        browser_download_id: downloadItem.id,
        browser_cancel_confirmed: true,
      },
    });
  } catch (err) {
    return { outcome: "commit_unconfirmed", error: String(err?.message || err) };
  }

  if (!commitResp || commitResp.status !== "queued") {
    await bridgeClient.resumeBrowserDownload(downloadItem.id);
    return { outcome: "commit_rejected", response: commitResp };
  }
  return { outcome: "committed_to_desktop", taskId: commitResp.task_id, response: commitResp };
}

let client = null;
const processing = new Set();
let lastStatus = { state: "idle", detail: "" };

function getClient() {
  if (!client) client = new NativeBridgeClient();
  return client;
}

async function setBadge(text, color) {
  try {
    await chrome.action.setBadgeText({ text });
    if (color) await chrome.action.setBadgeBackgroundColor({ color });
  } catch (_) {
    // badge is best-effort UI only
  }
}

async function recordOutcome(result) {
  lastStatus = { state: result.outcome, detail: result.taskId || result.error || "", at: Date.now() };
  try {
    await chrome.storage.local.set({ rustcatchLastOutcome: lastStatus });
  } catch (_) {
    // ignore storage failures
  }
  if (result.outcome === "committed_to_desktop" || result.outcome === "floating_enqueued") {
    await setBadge("→", "#16a34a");
  } else if (result.outcome === "bridge_unavailable_keep_browser" || result.outcome === "floating_failed") {
    await setBadge("!", "#dc2626");
  } else {
    await setBadge("", "#00000000");
  }
}

/** Floating-button flow: enqueue the current page URL directly in the desktop app. */
export async function enqueueFloatingDownload(pageUrl, title) {
  if (!/^https?:\/\//i.test(String(pageUrl || ""))) {
    return { ok: false, error: "仅支持 http/https 页面" };
  }
  const bridgeClient = getClient();
  try {
    await bridgeClient.connect();
    const response = await bridgeClient.send({
      version: 1,
      request_id: bridgeClient.nextRequestId("float"),
      idempotency_key: `floating:${Date.now()}:${Math.random().toString(36).slice(2, 8)}`,
      op: "media.enqueue",
      payload: {
        page_url: pageUrl,
        file_name_hint: fileNameHintForPage(pageUrl, title),
        media_intent: null,
      },
    });
    if (response && response.status === "accepted" && response.task_id) {
      await recordOutcome({ outcome: "floating_enqueued", taskId: response.task_id });
      return { ok: true, taskId: response.task_id };
    }
    const error = response?.error
      ? `${response.error.code}: ${response.error.message}`
      : "桌面端未接受任务";
    await recordOutcome({ outcome: "floating_failed", error });
    return { ok: false, error };
  } catch (err) {
    const error = String(err?.message || err);
    await recordOutcome({ outcome: "floating_failed", error });
    return { ok: false, error };
  }
}

async function handleDownloadCreated(downloadItem) {
  if (!downloadItem || downloadItem.id === undefined) return;
  if (downloadItem.byExtensionId && downloadItem.byExtensionId === chrome.runtime.id) return;
  const evidence = evidenceRefForDownload(downloadItem);
  const check = isReplayableDirectGet(downloadItem, evidence);
  if (check.replayable !== "known_replayable") {
    await recordOutcome({ outcome: "kept_in_browser" });
    return;
  }
  if (processing.has(downloadItem.id)) return;
  processing.add(downloadItem.id);
  try {
    const bridgeClient = getClient();
    let result;
    try {
      await bridgeClient.connect();
      result = await executeTwoPhaseHandoff(
        bridgeClient,
        bridgeClient.instanceId,
        PROFILE_ID,
        downloadItem,
        check.evidence_ref,
      );
    } catch (err) {
      result = { outcome: "bridge_unavailable_keep_browser", error: String(err?.message || err) };
    }
    await recordOutcome(result);
  } finally {
    processing.delete(downloadItem.id);
  }
}

chrome.downloads.onCreated.addListener((downloadItem) => {
  handleDownloadCreated(downloadItem).catch(() => {});
});

async function buildStatus() {
  const stored = await chrome.storage.local.get("rustcatchLastOutcome");
  const status = {
    extensionId: chrome.runtime.id,
    nativeHost: NATIVE_HOST_NAME,
    connected: false,
    desktopReachable: false,
    instanceId: null,
    lastOutcome: stored.rustcatchLastOutcome || lastStatus,
    error: null,
  };
  try {
    const bridgeClient = getClient();
    await bridgeClient.connect();
    status.connected = bridgeClient.authenticated;
    status.instanceId = bridgeClient.instanceId;
    const probe = await bridgeClient.send({
      version: 1,
      request_id: bridgeClient.nextRequestId("probe"),
      idempotency_key: "__probe__",
      op: "handoff.status",
      payload: {},
    });
    status.desktopReachable = !(probe && probe.error && probe.error.code === "ToolUnavailable");
    if (probe && probe.error && probe.error.code !== "NotFound") {
      status.error = `${probe.error.code}: ${probe.error.message}`;
    }
  } catch (err) {
    status.error = String(err?.message || err);
  }
  return status;
}

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message?.type === "rustcatch.status") {
    buildStatus()
      .then(sendResponse)
      .catch((err) => sendResponse({ error: String(err?.message || err) }));
    return true;
  }
  if (message?.type === "rustcatch.reconnect") {
    getClient().disconnect();
    buildStatus()
      .then(sendResponse)
      .catch((err) => sendResponse({ error: String(err?.message || err) }));
    return true;
  }
  if (message?.type === "rustcatch.floating_download") {
    enqueueFloatingDownload(message.pageUrl, message.title)
      .then(sendResponse)
      .catch((err) => sendResponse({ ok: false, error: String(err?.message || err) }));
    return true;
  }
  return false;
});
