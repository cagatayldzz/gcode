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

// The activity panel stays open beside the page, unlike this popup. The window is asked for ahead, as Chrome opens the panel only
// before the first wait of a click.
let windowId;
chrome.windows.getCurrent().then((current) => (windowId = current.id));
document.getElementById("activity").addEventListener("click", async () => {
  try {
    await chrome.sidePanel.open({ windowId });
    window.close();
  } catch (error) {
    statusLine.textContent = String(error.message || error);
  }
});

nameField.addEventListener("change", () => send("rename", { name: nameField.value }));
send("state");
