// The activity panel: lists what the assistant did, newest first and as it happens, and shows the tab an entry is about, by itself
// when the user asks it to follow.

import { LOG, clear } from "./log.js";

const list = document.getElementById("entries");
const empty = document.getElementById("empty");
const show = document.getElementById("show");
const follow = document.getElementById("follow");
const problems = document.getElementById("problems");

// The whole log, the newest entry with a tab, which is where the assistant is, and the tab last followed to.
let log = [];
let latest = null;
let followed = null;

// Brings the tab of an entry to the front. Only ever called for a click, as it changes what the user sees.
async function reveal({ tabId, windowId }) {
  // The panel is opened in that window too; Chrome allows it only before the first wait of a click.
  chrome.sidePanel.open({ windowId }).catch(() => {});
  try {
    await chrome.tabs.update(tabId, { active: true });
    await chrome.windows.update(windowId, { focused: true });
  } catch {
    // The tab was closed since.
  }
}

// One line of an entry. Text only: titles and names come from pages.
function line(parent, className, text) {
  const element = document.createElement("span");
  element.className = className;
  element.textContent = text;
  parent.append(element);
}

// Brings the assistant's tab to the front when it moved to another one, so that the user is not pulled back at every step.
function keepUp() {
  if (!follow.checked || !latest || latest.tabId === followed) return;
  followed = latest.tabId;
  reveal(latest);
}

// Draws the whole log, which is short.
function render() {
  latest = log.findLast((entry) => entry.tabId !== undefined) || null;
  show.disabled = !latest;
  const entries = problems.checked ? log.filter((entry) => entry.status === "error" || entry.status === "warn") : log;
  empty.hidden = entries.length > 0;
  list.replaceChildren(
    ...entries.toReversed().map((entry) => {
      const item = document.createElement("li");
      item.className = entry.status;
      line(item, "dot", "");
      line(item, "text", entry.text);
      const seconds = entry.ms >= 1000 ? ` · ${(entry.ms / 1000).toFixed(1)}s` : "";
      line(item, "time", `${new Date(entry.time).toLocaleTimeString()}${seconds}`);
      if (entry.detail) line(item, "detail", entry.detail);
      if (entry.url) line(item, "page", `${entry.title || ""}\n${entry.url}`);
      if (entry.tabId !== undefined) item.addEventListener("click", () => reveal(entry));
      return item;
    }),
  );
}

// Takes a new log.
function update(entries) {
  log = entries;
  render();
  keepUp();
}

show.addEventListener("click", () => latest && reveal(latest));
follow.addEventListener("change", () => {
  followed = null;
  keepUp();
});
problems.addEventListener("change", render);
document.getElementById("clear").addEventListener("click", clear);
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "session" && changes[LOG]) update(changes[LOG].newValue || []);
});
chrome.storage.session.get(LOG).then(({ [LOG]: entries = [] }) => update(entries));
