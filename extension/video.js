// RustCatch Video Floating Bar (UI-09): shows a floating "下载视频" button on
// pages that contain a playable <video>. Clicking it asks the background worker
// to enqueue the current page URL as a task in the RustCatch desktop app
// (bridge op `media.enqueue`), which then runs yt-dlp on the page.
(() => {
  if (window.top !== window) return; // top frame only, avoid one button per iframe
  const HOST_ID = "rustcatch-floating-bar-host";
  if (document.getElementById(HOST_ID)) return;

  const BUTTON_DEFAULT_TEXT = "下载视频";
  const BUTTON_SENDING_TEXT = "正在发送…";
  let host = null;
  let shadow = null;
  let button = null;
  let label = null;
  let feedbackTimer = null;
  let rescanTimer = null;
  let busy = false;
  let visible = false;

  function hasPlayableVideo() {
    const videos = document.querySelectorAll("video");
    for (const video of videos) {
      if (video.readyState > 0 || video.currentSrc || video.src) return true;
      const rect = video.getBoundingClientRect();
      if (rect.width >= 120 && rect.height >= 80) return true;
    }
    return false;
  }

  function setButtonText(text, color) {
    if (!label) return;
    label.textContent = text;
    label.style.color = color || "#ffffff";
  }

  function restoreDefaultTextSoon(delayMs) {
    if (feedbackTimer) clearTimeout(feedbackTimer);
    feedbackTimer = setTimeout(() => {
      feedbackTimer = null;
      busy = false;
      setButtonText(BUTTON_DEFAULT_TEXT);
      if (button) button.style.opacity = "1";
    }, delayMs);
  }

  function createBar() {
    if (host && document.documentElement.contains(host)) return;
    host = document.createElement("div");
    host.id = HOST_ID;
    host.style.cssText = "all: initial; position: fixed; right: 24px; bottom: 96px; z-index: 2147483647;";
    shadow = host.attachShadow({ mode: "open" });

    const style = document.createElement("style");
    style.textContent = `
      .rc-bar {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        padding: 10px 16px 10px 12px;
        border: 1px solid rgba(96, 165, 250, 0.65);
        border-radius: 999px;
        background: linear-gradient(135deg, #0f172a 0%, #1e3a8a 55%, #2563eb 100%);
        color: #ffffff;
        font: 600 13px/1.2 "Microsoft YaHei", "PingFang SC", system-ui, -apple-system, sans-serif;
        letter-spacing: 0.02em;
        cursor: pointer;
        box-shadow: 0 8px 24px rgba(15, 23, 42, 0.45), 0 0 0 1px rgba(255, 255, 255, 0.08) inset;
        user-select: none;
        transition: transform 0.15s ease, box-shadow 0.15s ease, opacity 0.15s ease;
      }
      .rc-bar:hover { transform: translateY(-1px); box-shadow: 0 12px 28px rgba(15, 23, 42, 0.55), 0 0 14px rgba(59, 130, 246, 0.55); }
      .rc-bar:active { transform: translateY(0); }
      .rc-bar[disabled] { cursor: default; opacity: 0.85; }
      .rc-bar svg { flex: 0 0 auto; display: block; }
    `;

    button = document.createElement("button");
    button.className = "rc-bar";
    button.type = "button";
    button.title = "用 RustCatch 下载当前页面的视频";
    button.innerHTML = `
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <rect x="2" y="2" width="20" height="20" rx="5" fill="rgba(59,130,246,0.35)" stroke="#93c5fd" stroke-width="1.2"/>
        <path d="M12 6.5v7.2m0 0l-3-3m3 3l3-3" stroke="#e0f2fe" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>
        <path d="M7 17h10" stroke="#93c5fd" stroke-width="1.6" stroke-linecap="round"/>
      </svg>
      <span class="rc-label"></span>
    `;
    label = button.querySelector(".rc-label");
    label.textContent = BUTTON_DEFAULT_TEXT;
    button.addEventListener("click", onClick);
    shadow.appendChild(style);
    shadow.appendChild(button);
    document.documentElement.appendChild(host);
  }

  function showBar() {
    createBar();
    if (!visible && host) {
      host.style.display = "";
      visible = true;
    }
  }

  function hideBar() {
    if (host) host.style.display = "none";
    visible = false;
  }

  async function onClick(event) {
    event.preventDefault();
    event.stopPropagation();
    if (busy) return;
    busy = true;
    if (button) button.disabled = true;
    setButtonText(BUTTON_SENDING_TEXT);
    try {
      const response = await chrome.runtime.sendMessage({
        type: "rustcatch.floating_download",
        pageUrl: location.href,
        title: document.title,
      });
      if (response && response.ok) {
        setButtonText("已发送到 RustCatch ✓", "#bbf7d0");
        restoreDefaultTextSoon(2500);
      } else {
        const reason = (response && response.error) || "桌面端未响应";
        setButtonText(`发送失败：${String(reason).slice(0, 40)}`, "#fecaca");
        restoreDefaultTextSoon(4000);
      }
    } catch (err) {
      setButtonText(`发送失败：${String(err && err.message ? err.message : err).slice(0, 40)}`, "#fecaca");
      restoreDefaultTextSoon(4000);
    } finally {
      if (button) button.disabled = false;
    }
  }

  function scheduleRescan() {
    if (rescanTimer) return;
    rescanTimer = setTimeout(() => {
      rescanTimer = null;
      scan();
    }, 400);
  }

  function scan() {
    try {
      if (hasPlayableVideo()) showBar();
      else hideBar();
    } catch (_) {
      // Never let page quirks break the host page.
    }
  }

  // Catch late-loaded / SPA-swapped videos.
  const observer = new MutationObserver(scheduleRescan);
  if (document.documentElement) {
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }
  document.addEventListener("play", scheduleRescan, true);
  document.addEventListener("loadedmetadata", scheduleRescan, true);
  window.addEventListener("popstate", scheduleRescan);
  window.addEventListener("hashchange", scheduleRescan);
  setInterval(scan, 2000);
  scan();
})();
