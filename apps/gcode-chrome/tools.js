// What each tool of the assistant does. All of them work on the tabs the assistant controls and no other.

import { act, attach, detach, evaluate, send, takeNotices } from "./debug.js";
import { keyEvents } from "./keys.js";
import { controlledTabs, createTab, edit, reveal } from "./tabs.js";

// The longest a page is waited for after something was done to it, the pause before looking whether something started to load, and
// the pause between two looks.
const LOAD_LIMIT = 15000;
const SETTLE = 400;
const POLL = 100;

const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

// The tab the assistant used last. Kept in the session, as the worker may be restarted.
async function currentTab(wanted) {
  const tabs = await controlledTabs();
  if (wanted !== undefined) {
    const tab = tabs.find((one) => one.id === wanted);
    // A tab that is not the assistant's is refused even though the debugger could reach it.
    if (!tab) throw new Error("That tab is not yours. Ask the user to hand it over from the extension's button.");
    return tab;
  }
  const { current } = await chrome.storage.session.get("current");
  const tab = tabs.find((one) => one.id === current) || tabs.at(-1);
  if (!tab) throw new Error("No tab is open; use `open` first.");
  return tab;
}

// Makes a tab the one later calls work with when they name none.
async function makeCurrent(tabId) {
  await chrome.storage.session.set({ current: tabId });
}

// Waits until the tab is not loading, or long enough.
async function loaded(tabId) {
  await pause(SETTLE);
  for (let waited = 0; waited < LOAD_LIMIT; waited += POLL) {
    if ((await chrome.tabs.get(tabId)).status !== "loading") return;
    await pause(POLL);
  }
}

// For what needs a visible tab: shows it where the user's view is not switched by that, and otherwise says why nothing was done.
async function show(tabId) {
  if (await reveal(tabId)) return;
  throw new Error("That tab is behind another one, and switching to it would change what the user sees. Ask the user to show it, " +
    "or open its address in a tab of your own (`open` with `new_tab`).");
}

// Only addresses of the web are opened; a `javascript:` or `file:` address would reach past the page.
function addressOf(url) {
  const text = String(url || "").trim();
  if (!text) throw new Error("`url` is missing.");
  // A bare port means a server on this machine.
  if (/^\d+$/.test(text)) return `http://localhost:${text}`;
  if (/^(localhost|127\.0\.0\.1)(:|\/|$)/.test(text)) return `http://${text}`;
  const full = /^[a-z][a-z0-9+.-]*:/i.test(text) ? text : `https://${text}`;
  if (!/^(https?:|about:blank$)/i.test(full)) throw new Error("Only web addresses can be opened.");
  return full;
}

// The lines `tabs` answers with.
async function listTabs() {
  const tabs = await controlledTabs();
  const { current } = await chrome.storage.session.get("current");
  const lines = tabs.map((tab) => `tab ${tab.id}: ${tab.title} ${tab.url}${tab.id === current ? " (current)" : ""}`);
  return lines.join("\n") || "No tab is open for you. Use `open`, or ask the user to hand one over from the extension's button.";
}

// Sends the events of one key.
async function press(tabId, key) {
  for (const event of keyEvents(key)) await send(tabId, "Input.dispatchKeyEvent", event);
}

// Clicks, types or presses a key, then says whether that opened another tab.
async function interact(tool, tabId, input) {
  const before = new Set((await controlledTabs()).map((tab) => tab.id));
  await show(tabId);
  await attach(tabId);
  let done;
  if (tool === "click") {
    const { x, y, name, covered } = await act(tabId, { action: "point", ref: input.ref });
    const mouse = { x, y, button: "left", clickCount: 1 };
    await send(tabId, "Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    await send(tabId, "Input.dispatchMouseEvent", { ...mouse, type: "mousePressed", buttons: 1 });
    await send(tabId, "Input.dispatchMouseEvent", { ...mouse, type: "mouseReleased", buttons: 0 });
    done = covered ? `Clicked where "${name}" is, but "${covered}" lies on top of it.` : `Clicked "${name}".`;
  } else if (tool === "type") {
    const text = String(input.text ?? "");
    const field = await act(tabId, { action: "focus", ref: input.ref, text });
    // The field's content is selected, so inserting replaces it; nothing to insert means deleting it.
    if (!field.done && text) await send(tabId, "Input.insertText", { text });
    if (!field.done && !text) await press(tabId, "Backspace");
    if (input.submit) await press(tabId, "Enter");
    done = "Typed.";
  } else {
    if (input.ref) await act(tabId, { action: "aim", ref: input.ref });
    await press(tabId, input.key);
    done = `Pressed ${input.key}.`;
  }
  // What was done may have led to another page or opened a tab.
  await loaded(tabId);
  const opened = (await controlledTabs()).filter((tab) => !before.has(tab.id));
  return [done, ...opened.map((tab) => `It opened tab ${tab.id}: ${tab.url || tab.pendingUrl}`)].join("\n");
}

// Waits for a text to appear, or for some seconds.
async function wait(tabId, input) {
  const limit = 1000 * Math.min(30, Math.max(0, input.seconds ?? (input.text ? 30 : 1)));
  if (!input.text) {
    await pause(limit);
    return "Waited.";
  }
  for (let waited = 0; ; waited += POLL * 2) {
    // A page that is just being replaced cannot be asked; the next look can.
    if (await act(tabId, { action: "contains", text: input.text }).catch(() => false)) return "The text is on the page.";
    if (waited >= limit) throw new Error("The text did not appear in time.");
    await pause(POLL * 2);
  }
}

// A picture of what the tab shows, as base64 JPEG, one pixel per CSS pixel to keep it small.
async function screenshot(tabId) {
  await show(tabId);
  await attach(tabId);
  const { cssVisualViewport: view } = await send(tabId, "Page.getLayoutMetrics");
  const ratio = await evaluate(tabId, "devicePixelRatio");
  const clip = { x: view.pageX, y: view.pageY, width: view.clientWidth, height: view.clientHeight, scale: 1 / Number(ratio) };
  const { data } = await send(tabId, "Page.captureScreenshot", { format: "jpeg", quality: 75, clip });
  return data;
}

// Opens an address in the current tab, or in a new one when asked or when there is none.
async function open(input) {
  const url = addressOf(input.url);
  const existing = input.new_tab ? null : await currentTab(input.tab).catch((error) => {
    if (input.tab !== undefined) throw error;
    return null;
  });
  const tab = existing ? await edit(() => chrome.tabs.update(existing.id, { url })) : await createTab(url);
  await makeCurrent(tab.id);
  await loaded(tab.id);
  return `tab ${tab.id}\n${await act(tab.id, { action: "snapshot" })}`;
}

// Lists, selects or closes the assistant's tabs.
async function tabs(input) {
  const action = input.action || "list";
  if (action !== "list") {
    if (input.tab === undefined) throw new Error("`tab` is missing.");
    const { id } = await currentTab(input.tab);
    if (action === "select") {
      await makeCurrent(id);
      // A tab that has to stay hidden can still be read, so selecting it is no failure.
      await reveal(id);
    } else if (action === "close") {
      await detach(id);
      await edit(() => chrome.tabs.remove(id));
    } else {
      throw new Error(`Unknown action: ${action}`);
    }
  }
  return listTabs();
}

// The tools that work on the current tab.
async function onTab(tool, tabId, input) {
  if (tool === "click" || tool === "type" || tool === "press") return interact(tool, tabId, input);
  if (tool === "history") {
    const travel = { back: () => chrome.tabs.goBack(tabId), forward: () => chrome.tabs.goForward(tabId), reload: () => chrome.tabs.reload(tabId) };
    if (!travel[input.action]) throw new Error(`Unknown action: ${input.action}`);
    await travel[input.action]();
    await loaded(tabId);
    return act(tabId, { action: "snapshot" });
  }
  await loaded(tabId);
  if (tool === "snapshot" || tool === "read" || tool === "links" || tool === "scroll") return act(tabId, { ...input, action: tool });
  if (tool === "wait") return wait(tabId, input);
  if (tool === "evaluate") return evaluate(tabId, input.script);
  if (tool === "screenshot") return screenshot(tabId);
  throw new Error("Unknown tool.");
}

// Runs one tool and returns its text.
export async function run(tool, input) {
  if (tool === "open") return open(input);
  if (tool === "tabs") return tabs(input);
  const tab = await currentTab(input.tab);
  await makeCurrent(tab.id);
  const result = await onTab(tool, tab.id, input);
  const notices = takeNotices(tab.id);
  // A picture is data, so nothing is added to it.
  return notices && tool !== "screenshot" ? `${result}\n\n${notices}` : result;
}
