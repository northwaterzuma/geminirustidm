const OUTCOME_TEXT = {
  committed_to_desktop: "已交给 RustCatch 桌面端下载",
  kept_in_browser: "保留在浏览器下载",
  bridge_unavailable_keep_browser: "桌面程序未运行，保留在浏览器下载",
  prepare_rejected_keep_browser: "桌面端拒绝接管，保留在浏览器下载",
  aborted_and_resumed_browser: "取消失败，已恢复浏览器下载",
  commit_rejected: "提交被拒绝，已恢复浏览器下载",
  commit_unconfirmed: "提交结果未确认",
  floating_enqueued: "已从网页悬浮按钮发送到 RustCatch 下载",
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

document.addEventListener("DOMContentLoaded", () => {
  query("rustcatch.status");
  document.getElementById("refresh").addEventListener("click", () => query("rustcatch.reconnect"));
});
