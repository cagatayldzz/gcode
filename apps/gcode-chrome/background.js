// Holds the connection to the desktop app and answers its requests. Only tabs the user shared from the popup can be read; Chrome
// grants that access through `activeTab`, so it ends when the tab closes or moves to another site.

// The native messaging host that scripts/dev/chrome-host.sh registers.
const HOST = "dev.browser_bridge";

// The most text one `read` returns; the assistant asks for the rest with an offset.
const READ_LIMIT = 20000;

// The open connection to the host, and why the last one ended.
let port = null;
let failure = "";

// The name this Chrome profile is known under to the assistant.
async function profileName() {
  const { name } = await chrome.storage.local.get("name");
  return name || "Chrome";
}

// The ids of the shared tabs, oldest first. Kept for the browser session only.
async function sharedTabs() {
  const { shared } = await chrome.storage.session.get("shared");
  return shared || [];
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

// The tools. All of them only read.
async function run(tool, input) {
  const shared = await sharedTabs();
  if (tool === "tabs") {
    const lines = [];
    for (const id of shared) {
      const tab = await chrome.tabs.get(id).catch(() => null);
      if (tab) lines.push(`tab ${id}: ${tab.title || "(no access, share it again)"} ${tab.url || ""}`);
    }
    return lines.join("\n") || "No tab is shared. Ask the user to share one from the extension's button.";
  }
  if (tool !== "read" && tool !== "links") throw new Error("Unknown tool.");
  const tabId = input.tab ?? shared.at(-1);
  // A tab that was not shared is refused even if Chrome would allow reading it.
  if (!shared.includes(tabId)) throw new Error("That tab is not shared. Ask the user to share it from the extension's button.");
  const [injection] = await chrome.scripting.executeScript({ target: { tabId }, func: tool === "read" ? pageText : pageLinks });
  const { url, title, body } = injection.result;
  const offset = Math.max(0, input.offset || 0);
  const rest = body.length - offset - READ_LIMIT;
  const more = rest > 0 ? `\n(${rest} more characters; read again with offset ${offset + READ_LIMIT})` : "";
  return `${title}\n${url}\n\n${body.slice(offset, offset + READ_LIMIT)}${more}`;
}

// Runs inside the page: its visible text. The values of form fields are not part of it.
function pageText() {
  return { url: location.href, title: document.title, body: document.body?.innerText || "" };
}

// Runs inside the page: its links, one per line.
function pageLinks() {
  const lines = [...document.links].map((link) => `${link.innerText.trim().replace(/\s+/g, " ")} -> ${link.href}`);
  return { url: location.href, title: document.title, body: [...new Set(lines)].join("\n") };
}

// The popup's requests: the state to show, sharing, unsharing and renaming.
async function control({ action, tabId, name }) {
  if (action === "share") {
    await chrome.storage.session.set({ shared: [...(await sharedTabs()).filter((id) => id !== tabId), tabId] });
  } else if (action === "unshare") {
    await chrome.storage.session.set({ shared: (await sharedTabs()).filter((id) => id !== tabId) });
  } else if (action === "rename") {
    await chrome.storage.local.set({ name: name.trim() });
    port?.postMessage({ type: "hello", name: await profileName() });
  }
  await connect();
  // A missing host ends the connection at once; give it a moment before reporting.
  await new Promise((resolve) => setTimeout(resolve, 200));
  return { name: await profileName(), shared: await sharedTabs(), connected: port !== null, failure };
}

chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  control(message).then(respond);
  return true;
});

// Forget a closed tab.
chrome.tabs.onRemoved.addListener(async (tabId) => {
  await chrome.storage.session.set({ shared: (await sharedTabs()).filter((id) => id !== tabId) });
});

// Registering a startup listener makes Chrome start this worker with the browser.
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();
