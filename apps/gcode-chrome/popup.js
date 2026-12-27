// The popup: names this profile and shares or unshares the current tab. Opening it is what grants access to the tab.

const nameField = document.getElementById("name");
const shareButton = document.getElementById("share");
const statusLine = document.getElementById("status");

// Sends one request to the background worker and shows the state it answers with.
async function send(action, extra = {}) {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const state = await chrome.runtime.sendMessage({ action, tabId: tab.id, ...extra });
  const shared = state.shared.includes(tab.id);
  nameField.value = state.name;
  shareButton.textContent = shared ? "Stop sharing this tab" : "Share this tab";
  shareButton.onclick = () => send(shared ? "unshare" : "share");
  statusLine.textContent = state.connected ? `Connected. Shared tabs: ${state.shared.length}` : `Not connected: ${state.failure}`;
}

nameField.addEventListener("change", () => send("rename", { name: nameField.value }));
send("state");
