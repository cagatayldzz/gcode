// The popup: names this profile, hands the current tab to the assistant or takes it back, and takes all tabs back.

const nameField = document.getElementById("name");
const shareButton = document.getElementById("share");
const stopButton = document.getElementById("stop");
const statusLine = document.getElementById("status");

// Sends one request to the background worker and shows the state it answers with.
async function send(action, extra = {}) {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const state = await chrome.runtime.sendMessage({ action, tabId: tab.id, ...extra });
  // A tab that cannot join a group, such as one of an app window, says why.
  if (state.error) {
    statusLine.textContent = state.error;
    return;
  }
  nameField.value = state.name;
  shareButton.textContent = state.shared ? "Take this tab back" : "Give the assistant this tab";
  shareButton.onclick = () => send(state.shared ? "unshare" : "share");
  stopButton.hidden = state.count === 0;
  stopButton.onclick = () => send("stop");
  statusLine.textContent = state.connected ? `Connected. Assistant tabs: ${state.count}` : `Not connected: ${state.failure}`;
}

nameField.addEventListener("change", () => send("rename", { name: nameField.value }));
send("state");
