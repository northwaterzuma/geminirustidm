const OUTCOME_TEXT = {
  committed_to_desktop: "已交给 RustCatch 桌面端下载",
  kept_in_browser: "保留在浏览器下载",
  bridge_unavailable_keep_browser: "桌面程序未运行，保留在浏览器下载",
  prepare_rejected_keep_browser: "桌面端拒绝接管，保留在浏览器下载",
  aborted_and_resumed_browser: "取消失败，已恢复浏览器下载",
  commit_rejected: "提交被拒绝，已恢复浏览器下载",
  commit_unconfirmed: "提交结果未确认",
  floating_enqueued: "已从网页悬浮按钮/资源列表发送到 RustCatch 下载",
  floating_failed: "网页悬浮按钮发送失败",
  idle: "暂无接管记录",
};

function render(status) {
  const statusEl = document.getElementById("bridge-status");
  const outcomeEl = document.getElementById("last-outcome");
  if (!status || status.error && !status.connected) {
    statusEl.className = "status bad";
    statusEl.textContent = `Native Host 未连接\n${status?.error || "请先运行 rustcatch-cli register-host"}`;
    return;
  }
  statusEl.className = status.desktopReachable ? "status good" : "status bad";
  const lines = [
    `扩展 ID: ${status.extensionId}`,
    `Native Host: ${status.nativeHost}（已认证）`,
    `桌面程序: ${status.desktopReachable ? "已连接，可接管下载" : "未运行（先启动 rustcatch.exe）"}`,
  ];
  if (status.error) lines.push(`错误: ${status.error}`);
  statusEl.textContent = lines.join("\n");

  const outcome = status.lastOutcome || {};
  const text = OUTCOME_TEXT[outcome.state] || outcome.state || OUTCOME_TEXT.idle;
  const detail = outcome.detail ? `（${outcome.detail}）` : "";
  outcomeEl.textContent = `最近一次：${text}${detail}`;
}

function query(type) {
  chrome.runtime.sendMessage({ type }, (response) => {
    if (chrome.runtime.lastError) {
      render({ connected: false, error: chrome.runtime.lastError.message });
      return;
    }
    render(response);
  });
}

function renderMedia(data) {
  const listEl = document.getElementById("media-list");
  const summaryEl = document.getElementById("media-summary");
  if (!listEl || !summaryEl) return;
  listEl.innerHTML = "";
  const items = Array.isArray(data?.items) ? data.items : [];
  if (items.length === 0) {
    summaryEl.textContent = "未嗅探到媒体资源（先播放视频，再点刷新）";
    return;
  }
  summaryEl.textContent = `嗅探到 ${items.length} 个媒体资源`;
  const pageUrl = data.pageUrl || "";
  const title = data.title || "";
  const tabId = data.tabId;
  for (const item of items) {
    const row = document.createElement("div");
    row.className = "media-item";

    const badge = document.createElement("span");
    badge.className = "badge " + (item.kind || "");
    badge.textContent = (item.kind || "media").toUpperCase();

    const urlEl = document.createElement("div");
    urlEl.className = "media-url";
    let display = item.url;
    try {
      const parsed = new URL(item.url);
      const search = parsed.search.length > 48 ? parsed.search.slice(0, 48) + "…" : parsed.search;
      display = parsed.host + parsed.pathname + search;
    } catch (_) {
      // keep raw URL
    }
    urlEl.textContent = display;
    urlEl.title = item.url;

    const button = document.createElement("button");
    button.textContent = "下载";
    button.addEventListener("click", () => {
      button.disabled = true;
      button.textContent = "发送中…";
      chrome.runtime.sendMessage(
        {
          type: "rustcatch.download_sniffed_media",
          mediaUrl: item.url,
          pageUrl,
          title,
          tabId,
        },
        (response) => {
          if (chrome.runtime.lastError) {
            button.disabled = false;
            button.textContent = "下载";
            summaryEl.textContent = "发送失败：" + chrome.runtime.lastError.message;
            return;
          }
          if (response && response.ok) {
            button.textContent = "已发送 ✓";
            summaryEl.textContent = `已发送到 RustCatch，任务 ${response.taskId}`;
          } else {
            button.disabled = false;
            button.textContent = "下载";
            summaryEl.textContent = "发送失败：" + ((response && response.error) || "桌面端未响应");
          }
        },
      );
    });

    row.appendChild(badge);
    row.appendChild(urlEl);
    row.appendChild(button);
    listEl.appendChild(row);
  }
}

function loadMedia() {
  chrome.runtime.sendMessage({ type: "rustcatch.sniffed_media" }, (response) => {
    if (chrome.runtime.lastError) {
      renderMedia({ items: [] });
      return;
    }
    renderMedia(response);
  });
}

document.addEventListener("DOMContentLoaded", () => {
  query("rustcatch.status");
  loadMedia();
  document.getElementById("refresh").addEventListener("click", () => {
    query("rustcatch.reconnect");
    loadMedia();
  });
  setInterval(loadMedia, 1500);
});
