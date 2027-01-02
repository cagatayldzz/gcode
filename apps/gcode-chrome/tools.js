// What each tool of the assistant does. All of them work on the tabs the assistant controls and no other.

import { act, attach, detach, evaluate, inWorld, send, takeNotices } from "./debug.js";
import { keyEvents } from "./keys.js";
import { amend, record } from "./log.js";
import { pageShow } from "./overlay.js";
import { controlledTabs, createTab, edit, reveal, siteOf, takeOver } from "./tabs.js";

// The longest a page is waited for after something was done to it, the pause before looking whether something started to load, and
// the pause between two looks.
const LOAD_LIMIT = 15000;
const SETTLE = 150;
const POLL = 100;

// The time the shown cursor is given to arrive before the page is acted on, so that the user sees what is about to happen.
const MOVE = 160;

// The most text a script's value may take of the assistant's context, and the widest a screenshot is: a larger one costs more
// without telling more.
const OUTPUT_LIMIT = 10000;
const PICTURE_WIDTH = 1024;

// Where the shown cursor was last in each tab, so that it moves on from there, also on a new page.
const positions = new Map();

const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

// Shows one step of the assistant's cursor on the page. It only informs the user, so a page that cannot be drawn on is no failure.
async function draw(tabId, request) {
  const from = positions.get(tabId);
  const to = request.to || from;
  if (to) positions.set(tabId, to);
  const name = chrome.runtime.getManifest().short_name;
  await inWorld(tabId, pageShow, { ...request, name, from, to }).catch(() => {});
}

// A short, one-line form of a value for a label or the log.
function brief(value, length = 40) {
  const text = String(value ?? "").replace(/\s+/g, " ").trim();
  return text.length > length ? `${text.slice(0, length)}…` : text;
}

// The log's first words for a call, replaced where more is learnt from the page. Typed text is left out until the field is known
// not to hold a password.
function describe(tool, input) {
  if (tool === "open") return `Open ${brief(input.url, 120)}`;
  if (tool === "tabs") return `${{ select: "Select", close: "Close" }[input.action] || "List"} tabs`;
  if (tool === "click") return `Click element ${input.ref}`;
  if (tool === "type") return `Type into element ${input.ref}`;
  if (tool === "fill") return "Fill in fields";
  if (tool === "press") return `Press ${input.key}`;
  if (tool === "scroll") return `Scroll ${input.ref ? "to an element" : input.direction || "down"}`;
  if (tool === "history") return `Go ${input.action}`;
  if (tool === "wait") return input.text ? `Wait for “${brief(input.text)}”` : "Wait";
  if (tool === "evaluate") return "Run a script";
  return { snapshot: "Look at the page", read: "Read the text", links: "Read the links", screenshot: "Take a screenshot" }[tool] || tool;
}

// Puts the page a call works on into its log entry.
async function notePage(note, tabId) {
  const tab = await chrome.tabs.get(tabId).catch(() => null);
  if (tab) await note({ tabId, windowId: tab.windowId, title: tab.title, url: tab.url || tab.pendingUrl });
}

// Whether a tab is still open, whoever it belongs to.
async function isOpen(tabId) {
  return (await chrome.tabs.get(tabId).catch(() => null)) !== null;
}

// The tab the assistant used last. Kept in the session, as the worker may be restarted.
async function currentTab(wanted) {
  const tabs = await controlledTabs();
  if (wanted !== undefined) {
    const tab = tabs.find((one) => one.id === wanted);
    if (tab) return tab;
    // A closed tab and one outside the group are told apart, as only the latter is something the user can give back.
    if (!(await isOpen(wanted))) {
      throw new Error(`Tab ${wanted} was closed. Use \`tabs\` to list yours, or \`open\` without \`tab\`.`);
    }
    // A tab that is not the assistant's is refused even though the debugger could reach it.
    throw new Error(`Tab ${wanted} is not in your tab group. Ask the user to drag it into the group, or open the address without ` +
      "naming a tab.");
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
  for (let waited = 0; waited < LOAD_LIMIT; waited += POLL) {
    if ((await chrome.tabs.get(tabId)).status !== "loading") return;
    await pause(POLL);
  }
}

// Waits for what was done to a page to take effect: a load it started, then the content that arrives afterwards.
async function settled(tabId) {
  await pause(SETTLE);
  await loaded(tabId);
  // A page that cannot be asked is reported as it is.
  await act(tabId, { action: "settle" }).catch(() => {});
  await loaded(tabId);
}

// For what needs a visible tab: shows it where the user's view is not switched by that, and otherwise says why nothing was done.
async function show(tabId) {
  if (await reveal(tabId)) return;
  throw new Error("That tab is behind another one, and switching to it would change what the user sees. Ask the user to show it.");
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
  return lines.join("\n") || "No tab is open for you. Use `open`, or ask the user to drag one into your tab group.";
}

// Sends the events of one key.
async function press(tabId, key) {
  for (const event of keyEvents(key)) await send(tabId, "Input.dispatchKeyEvent", event);
}

// Marks on the page what a snapshot told the assistant about, and logs how much that was.
async function showSeen(tabId, label, note) {
  const { boxes, count } = await act(tabId, { action: "marks" }).catch(() => ({ boxes: [], count: 0 }));
  await draw(tabId, { label, marks: boxes, sweep: true });
  // A snapshot stops at 500 lines, so the assistant did not get the rest of such a page.
  const cut = count > 500;
  await note({ detail: `Saw ${count} elements${cut ? "; the page has more, which were left out" : ""}`, ...(cut && { warn: true }) });
}

// Moves the shown cursor to an element and gives it time to get there.
async function approach(tabId, { x, y, box }, label) {
  await draw(tabId, { label, box, to: { x, y } });
  await pause(MOVE);
}

// Puts a new value into one field and returns what the cursor and the log call it; a password is never named.
async function enter(tabId, ref, value, log) {
  const text = String(value ?? "");
  const aim = await act(tabId, { action: "where", ref });
  const shown = aim.secret ? "a password" : `“${brief(text)}”`;
  await log(`${aim.secret ? shown : `“${brief(text, 200)}”`} into “${aim.name}”`);
  await approach(tabId, aim, `Typing ${shown}`);
  const field = await act(tabId, { action: "focus", ref, text });
  // The field's content is selected, so inserting replaces it; nothing to insert means deleting it.
  if (!field.done && text) await send(tabId, "Input.insertText", { text });
  if (!field.done && !text) await press(tabId, "Backspace");
  return shown;
}

// Clicks, types or presses a key, then says what that changed, so that the assistant need not look at the whole page again.
async function interact(tool, tabId, input, note) {
  const before = new Set((await controlledTabs()).map((tab) => tab.id));
  await show(tabId);
  await attach(tabId);
  const { url: address } = await chrome.tabs.get(tabId);
  let done;
  // What the cursor and the log say once it is done.
  let told;
  if (tool === "click") {
    // Named first, so that a refused click says what it was meant for.
    const target = await act(tabId, { action: "where", ref: input.ref });
    await note({ text: `Click “${target.name}”` });
    const aim = await act(tabId, { action: "point", ref: input.ref });
    await approach(tabId, aim, `Clicking “${brief(aim.name)}”`);
    // Asked again, as the page may have moved while the cursor did.
    const { x, y, name, covered } = await act(tabId, { action: "point", ref: input.ref });
    await draw(tabId, { to: { x, y }, click: true });
    const mouse = { x, y, button: "left", clickCount: 1 };
    await send(tabId, "Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    await send(tabId, "Input.dispatchMouseEvent", { ...mouse, type: "mousePressed", buttons: 1 });
    await send(tabId, "Input.dispatchMouseEvent", { ...mouse, type: "mouseReleased", buttons: 0 });
    done = covered ? `Clicked where "${name}" is, but "${covered}" lies on top of it.` : `Clicked "${name}".`;
    told = `Clicked “${brief(name)}”`;
    if (covered) await note({ detail: done, warn: true });
  } else if (tool === "type" || tool === "fill") {
    const fields = tool === "fill" ? input.fields || [] : [input];
    if (!fields.length) throw new Error("`fields` is missing.");
    const typed = [];
    for (const [index, field] of fields.entries()) {
      // The assistant is told how far it got, as the fields before a failing one are filled.
      // One field names its value in the entry's title; several are listed below it.
      const log = (line) => note(tool === "fill" ? { detail: line } : { text: `Type ${line}` });
      typed.push(await enter(tabId, field.ref, field.text, log).catch((error) => {
        throw new Error(index ? `Filled ${index} fields, then element ${field.ref} failed: ${error.message}` : error.message);
      }));
    }
    if (input.submit) await press(tabId, "Enter");
    done = tool === "fill" ? `Filled ${typed.length} fields.` : "Typed.";
    const what = tool === "fill" ? `${typed.length} fields` : typed[0];
    told = `Typed ${what}${input.submit ? " and pressed Enter" : ""}`;
  } else {
    if (input.ref) {
      await approach(tabId, await act(tabId, { action: "where", ref: input.ref }), `Pressing ${input.key}`);
      await act(tabId, { action: "aim", ref: input.ref });
    }
    await press(tabId, input.key);
    done = `Pressed ${input.key}.`;
    told = `Pressed ${input.key}`;
  }
  // What was done may have led to another page or opened a tab.
  await settled(tabId);
  const { url } = await chrome.tabs.get(tabId);
  if (url !== address) await note({ detail: `The page went to ${url}` });
  // Asked before the cursor is drawn again, and a page that cannot be asked yet does not undo what was done.
  const changed = await act(tabId, { action: "changes" }).catch(() => "The page could not be looked at yet; use `snapshot`.");
  await draw(tabId, { label: told });
  const opened = (await controlledTabs()).filter((tab) => !before.has(tab.id));
  const news = opened.map((tab) => `It opened tab ${tab.id}: ${tab.url || tab.pendingUrl}`);
  if (news.length) await note({ detail: news.join("\n") });
  return [done, ...news, changed].join("\n");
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

// A picture of what the tab shows, as base64 JPEG, at most one pixel per CSS pixel to keep it small.
async function screenshot(tabId) {
  await show(tabId);
  await attach(tabId);
  const { cssVisualViewport: view } = await send(tabId, "Page.getLayoutMetrics");
  const ratio = await evaluate(tabId, "devicePixelRatio");
  const scale = Math.min(1, PICTURE_WIDTH / view.clientWidth) / Number(ratio);
  const clip = { x: view.pageX, y: view.pageY, width: view.clientWidth, height: view.clientHeight, scale };
  // The assistant is to see the page, not its own cursor.
  await draw(tabId, { hidden: true });
  try {
    const { data } = await send(tabId, "Page.captureScreenshot", { format: "jpeg", quality: 60, clip });
    return data;
  } finally {
    await draw(tabId, { hidden: false, label: "Took a screenshot", flash: true });
  }
}

// Opens an address in the named or current tab. When no tab is named and none of the assistant's is on that site, the user's tab
// there is taken in instead. A tab is made only when there is neither, so that they do not pile up.
async function open(input, note) {
  const url = addressOf(input.url);
  // A closed tab has nothing left to protect, so the address is opened anyway; an open tab outside the group stays refused.
  const closed = input.tab !== undefined && !(await isOpen(input.tab));
  const wanted = closed ? undefined : input.tab;
  const own = await controlledTabs();
  const onSite = own.some((one) => siteOf(one.url) === siteOf(url));
  const taken = wanted === undefined && !onSite ? await takeOver(url) : null;
  const existing = taken || (wanted !== undefined || own.length ? await currentTab(wanted) : null);
  // A tab of the user's that is already at the address is not loaded again, which keeps what they have done on the page.
  const there = taken && taken.url === new URL(url).href;
  const tab = there ? taken : existing ? await edit(() => chrome.tabs.update(existing.id, { url })) : await createTab(url);
  await makeCurrent(tab.id);
  await settled(tab.id);
  await notePage(note, tab.id);
  const page = await act(tab.id, { action: "snapshot" });
  await showSeen(tab.id, "Opened the page", note);
  // The assistant is told, as it would otherwise go on naming the tab that is gone.
  // So is it that a tab is one the user had open, and where they were in it.
  const news = [
    closed && `Tab ${input.tab} was closed, so tab ${tab.id} was used.`,
    taken && `Tab ${tab.id} was the user's, at ${taken.url}; it is now in your tab group.`,
  ].filter(Boolean).join("\n");
  if (news) await note({ detail: news });
  return [`tab ${tab.id}`, news, page].filter(Boolean).join("\n");
}

// Lists, selects or closes the assistant's tabs.
async function tabs(input, note) {
  const action = input.action || "list";
  if (action !== "list") {
    if (input.tab === undefined) throw new Error("`tab` is missing.");
    const { id } = await currentTab(input.tab);
    await notePage(note, id);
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
async function onTab(tool, tabId, input, note) {
  if (["click", "type", "fill", "press"].includes(tool)) return interact(tool, tabId, input, note);
  if (tool === "history") {
    const travel = { back: () => chrome.tabs.goBack(tabId), forward: () => chrome.tabs.goForward(tabId), reload: () => chrome.tabs.reload(tabId) };
    if (!travel[input.action]) throw new Error(`Unknown action: ${input.action}`);
    await travel[input.action]();
    await settled(tabId);
    const page = await act(tabId, { action: "snapshot" });
    await showSeen(tabId, `Went ${input.action}`, note);
    return page;
  }
  await loaded(tabId);
  if (tool === "snapshot") {
    const result = await act(tabId, { ...input, action: tool });
    await showSeen(tabId, describe(tool, input), note);
    return result;
  }
  if (tool === "read" || tool === "links") {
    const result = await act(tabId, { ...input, action: tool });
    await draw(tabId, { label: describe(tool, input), sweep: true });
    // The answer ends by saying so when only a part fitted.
    const rest = /\n… (\d+) more characters;[^\n]*$/.exec(result);
    if (rest) await note({ detail: `${rest[1]} characters were not read yet`, warn: true });
    return result;
  }
  if (tool === "scroll") {
    // Said before, so that the user knows why the page moves.
    await draw(tabId, { label: describe(tool, input) });
    return act(tabId, { ...input, action: tool });
  }
  // Shown before the work, which may take long.
  if (tool === "wait") {
    await draw(tabId, { label: describe(tool, input) });
    return wait(tabId, input);
  }
  if (tool === "evaluate") {
    await note({ detail: brief(input.script, 300) });
    await draw(tabId, { label: "Running a script" });
    const value = await evaluate(tabId, input.script);
    const rest = value.length - OUTPUT_LIMIT;
    return rest > 0 ? `${value.slice(0, OUTPUT_LIMIT)}\n… ${rest} more characters; return less from the script.` : value;
  }
  if (tool === "screenshot") return screenshot(tabId);
  throw new Error("Unknown tool.");
}

// Does what one call asks, telling its log entry what is learnt on the way.
async function perform(tool, input, note) {
  if (tool === "open") return open(input, note);
  if (tool === "tabs") return tabs(input, note);
  const tab = await currentTab(input.tab);
  await makeCurrent(tab.id);
  await notePage(note, tab.id);
  const result = await onTab(tool, tab.id, input, note);
  const notices = takeNotices(tab.id);
  if (notices) await note({ detail: notices, warn: true });
  // A picture is data, so nothing is added to it.
  return notices && tool !== "screenshot" ? `${result}\n\n${notices}` : result;
}

// Runs one tool, logs it and returns its text. A failure is also shown on the page it happened on.
export async function run(tool, input) {
  const known = { text: describe(tool, input) };
  const id = await record(known);
  // Details add up, as one call can have several things to say.
  const note = ({ detail, ...fields }) => {
    Object.assign(known, fields, detail && { detail: known.detail ? `${known.detail}\n${detail}` : detail });
    return amend(id, known);
  };
  const started = Date.now();
  try {
    const result = await perform(tool, input, note);
    await note({ status: known.warn ? "warn" : "ok", ms: Date.now() - started });
    return result;
  } catch (error) {
    const reason = String(error.message || error);
    await note({ status: "error", detail: reason, ms: Date.now() - started });
    if (known.tabId !== undefined) await draw(known.tabId, { label: `Failed: ${brief(known.text)} (${brief(reason, 60)})`, failed: true });
    throw error;
  }
}
