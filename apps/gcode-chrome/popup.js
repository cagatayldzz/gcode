// The popup: names this profile and shows whether it is connected to the app. There is nothing else to set up.

const nameField = document.getElementById("name");
const statusLine = document.getElementById("status");

// Sends one request to the background worker and shows the state it answers with.
async function send(action, extra = {}) {
  const state = await chrome.runtime.sendMessage({ action, ...extra });
  if (state.error) {
    statusLine.textContent = state.error;
    return;
  }
  nameField.value = state.name;
  statusLine.textContent = state.connected ? `Connected. ${chrome.runtime.getManifest().short_name} tabs: ${state.count}` : `Not connected: ${state.failure}`;
}

nameField.addEventListener("change", () => send("rename", { name: nameField.value }));
send("state");
