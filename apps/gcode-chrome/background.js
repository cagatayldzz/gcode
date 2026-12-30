// Holds the connection to the desktop app, answers its requests and the popup's. The assistant works through Chrome's debugger on
// the tabs of its own tab group; see tabs.js.

import { detach } from "./debug.js";
import { controlledTabs, isControlled, release } from "./tabs.js";
import { handOver, run } from "./tools.js";

// The native messaging host that scripts/dev/chrome-host.sh registers.
const HOST = "dev.browser_bridge";

// The open connection to the host, and why the last one ended.
let port = null;
let failure = "";

// The name this Chrome profile is known under to the assistant.
async function profileName() {
  const { name } = await chrome.storage.local.get("name");
  return name || "Chrome";
}

// Connects to the host unless a connection is open. An open connection also keeps this worker alive.
async function connect() {
  const name = await profileName();
  if (port) return;
  failure = "";
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener(handle);
  port.onDisconnect.addListener(() => {
    failure = chrome.runtime.lastError?.message || "The app closed the connection.";
    port = null;
  });
  port.postMessage({ type: "hello", name });
}

// Runs one request of the host and sends back its text or why there is none.
async function handle({ id, tool, input }) {
  const connection = port;
  try {
    const ok = await run(tool, input || {});
    connection?.postMessage({ type: "result", id, ok });
  } catch (error) {
    connection?.postMessage({ type: "result", id, error: String(error.message || error) });
  }
}

// The popup's requests: the state to show, handing a tab over, taking tabs back and renaming.
async function answer({ action, tabId, name }) {
  if (action === "share") {
    await handOver(tabId);
  } else if (action === "unshare") {
    await detach(tabId);
    await release(tabId);
  } else if (action === "stop") {
    for (const tab of await controlledTabs()) {
      await detach(tab.id);
      await release(tab.id);
    }
  } else if (action === "rename") {
    await chrome.storage.local.set({ name: name.trim() });
    port?.postMessage({ type: "hello", name: await profileName() });
  }
  await connect();
  // A missing host ends the connection at once; give it a moment before reporting.
  await new Promise((resolve) => setTimeout(resolve, 200));
  return {
    name: await profileName(),
    shared: await isControlled(tabId),
    count: (await controlledTabs()).length,
    connected: port !== null,
    failure,
  };
}

chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  answer(message).then(respond, (error) => respond({ error: String(error.message || error) }));
  return true;
});

// A connection that ended, as when the app was updated, is made again without the user; the alarm also wakes a stopped worker.
const RECONNECT = "reconnect";
chrome.alarms.get(RECONNECT).then((alarm) => alarm || chrome.alarms.create(RECONNECT, { periodInMinutes: 0.5 }));
chrome.alarms.onAlarm.addListener(connect);

// Registering a startup listener makes Chrome start this worker with the browser.
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();
