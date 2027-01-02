// The debugger connection to the assistant's tabs. Attaching is what Chrome calls debug mode: it shows a bar saying so, and its
// Cancel button takes the tabs back.

import { pageAct } from "./page.js";
import { isControlled, release } from "./tabs.js";

// The longest one debugger command may take; a hidden or frozen page can leave one unanswered for good.
const COMMAND_LIMIT = 20000;

// The tabs this worker attached to, each with the id of the world `pageAct` runs in there, once one was made.
const attached = new Map();

// What happened in a tab that the assistant has not been told yet, such as a dialog that was dismissed.
const notices = new Map();

// Sends one command of the DevTools protocol to a tab.
export function send(tabId, method, params) {
  let timer;
  const late = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`The page did not answer ${method}. Its window may be minimized or completely covered.`)), COMMAND_LIMIT);
  });
  return Promise.race([chrome.debugger.sendCommand({ tabId }, method, params), late]).finally(() => clearTimeout(timer));
}

// Attaches to a tab unless that was done already.
export async function attach(tabId) {
  if (attached.has(tabId)) return;
  try {
    await chrome.debugger.attach({ tabId }, "1.3");
  } catch (error) {
    // A worker that was restarted is still attached; a command tells that apart from a page that refuses the debugger.
    await chrome.debugger.sendCommand({ tabId }, "Runtime.evaluate", { expression: "0" }).catch(() => {
      throw error;
    });
  }
  attached.set(tabId, null);
  // The Page domain reports navigations and dialogs.
  await send(tabId, "Page.enable");
}

// Ends the connection to a tab, if there is one.
export async function detach(tabId) {
  attached.delete(tabId);
  notices.delete(tabId);
  await chrome.debugger.detach({ tabId }).catch(() => {});
}

// What the assistant should know about a tab, once.
export function takeNotices(tabId) {
  const text = (notices.get(tabId) || []).join("\n");
  notices.delete(tabId);
  return text;
}

// The result of an evaluation, or its exception as an error.
function valueOf({ result, exceptionDetails }) {
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
  return result.value;
}

// Runs a self-contained function in the extension's own world of the tab. The world goes away with its document, so it is made
// again.
export async function inWorld(tabId, work, request) {
  await attach(tabId);
  const expression = `(${work})(${JSON.stringify(request)})`;
  for (let attempt = 0; ; attempt += 1) {
    let contextId = attached.get(tabId);
    if (!contextId) {
      const { frameTree } = await send(tabId, "Page.getFrameTree");
      const world = await send(tabId, "Page.createIsolatedWorld", { frameId: frameTree.frame.id, worldName: "assistant" });
      contextId = world.executionContextId;
      attached.set(tabId, contextId);
    }
    try {
      const outcome = valueOf(await send(tabId, "Runtime.evaluate", { expression, contextId, returnByValue: true, awaitPromise: true }));
      return outcome;
    } catch (error) {
      if (attempt > 0 || !/context/i.test(String(error.message))) throw error;
      attached.set(tabId, null);
    }
  }
}

// Runs `pageAct` in the tab and returns what it did.
export async function act(tabId, request) {
  const outcome = await inWorld(tabId, pageAct, request);
  if (outcome.error) throw new Error(outcome.error);
  return outcome.ok;
}

// Runs the assistant's script in the page's own world and returns the value of its last expression as text.
export async function evaluate(tabId, script) {
  await attach(tabId);
  const expression = String(script);
  const value = valueOf(await send(tabId, "Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true, replMode: true }));
  return typeof value === "string" ? value : String(JSON.stringify(value));
}

chrome.debugger.onEvent.addListener(({ tabId }, method, params) => {
  if (method === "Page.frameNavigated" && !params.frame.parentId && attached.has(tabId)) attached.set(tabId, null);
  // An open dialog stops the page and every command after it, so it is dismissed and reported.
  if (method === "Page.javascriptDialogOpening" && attached.has(tabId)) {
    const accept = params.type === "beforeunload";
    notices.set(tabId, [...(notices.get(tabId) || []), `A dialog of the page (${params.type}) was ${accept ? "accepted" : "dismissed"}: ${params.message}`]);
    chrome.debugger.sendCommand({ tabId }, "Page.handleJavaScriptDialog", { accept }).catch(() => {});
  }
});

// Cancelling Chrome's debugging bar is the user taking the tab back, so it is not attached to again.
chrome.debugger.onDetach.addListener(({ tabId }, reason) => {
  attached.delete(tabId);
  if (reason === "canceled_by_user") release(tabId);
});

// A tab the user dragged out of the group is no longer the assistant's.
chrome.tabs.onUpdated.addListener(async (tabId, change) => {
  if (change.groupId !== undefined && attached.has(tabId) && !(await isControlled(tabId))) await detach(tabId);
});

chrome.tabs.onRemoved.addListener((tabId) => {
  attached.delete(tabId);
  notices.delete(tabId);
});
