// Which tabs the assistant may work with: those in its tab groups, one group per window. It opens its tabs in a window of its own,
// so that showing one takes nothing from the user; the user adds or removes a tab by dragging it. A tab outside the groups is
// neither listed nor touched, except that opening an address takes in the user's tab that is on the same site.

// The groups' title, taken from the manifest so that the product's name is written there only.
const TITLE = chrome.runtime.getManifest().short_name;

// What Chrome answers a change of tabs or groups with while the user drags one, how often the change is tried and the pause
// between two tries.
const DRAGGING = /Tabs cannot be edited right now/;
const TRIES = 10;
const RETRY_PAUSE = 300;

// Makes a change of tabs or groups, again while a drag is in the way; a refused change did nothing, so repeating it is safe.
export async function edit(change) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await change();
    } catch (error) {
      if (attempt >= TRIES || !DRAGGING.test(String(error.message))) throw error;
      await new Promise((resolve) => setTimeout(resolve, RETRY_PAUSE));
    }
  }
}

// Changes to the groups run one after the other; two at once would each create a group, or a window.
let queue = Promise.resolve();
function inTurn(work) {
  const result = queue.then(work);
  queue = result.catch(() => {});
  return result;
}

// The assistant's groups that still exist. Their ids outlive a reload of the extension, after which it would otherwise not know
// its own tabs and open new ones. They are forgotten when Chrome starts, so a restored group gives no access by itself.
async function groups() {
  const { groups: ids = [] } = await chrome.storage.local.get("groups");
  const found = await Promise.all(ids.map((id) => chrome.tabGroups.get(id).catch(() => null)));
  return found.filter(Boolean);
}

// The tabs the assistant may work with.
export async function controlledTabs() {
  const tabs = await Promise.all((await groups()).map((group) => chrome.tabs.query({ groupId: group.id })));
  return tabs.flat();
}

// Whether the assistant may work with this tab.
export async function isControlled(tabId) {
  return (await controlledTabs()).some((tab) => tab.id === tabId);
}

// The tabs that have been in the assistant's groups. One that no longer is was taken back by the user and is not taken in again.
async function held() {
  const { held: ids = [] } = await chrome.storage.session.get("held");
  return new Set(ids);
}

// Adds a tab to those. Only called in turn, as two changes of the list at once would lose one.
async function remember(tabId) {
  await chrome.storage.session.set({ held: [...(await held()).add(tabId)] });
}

// A tab the user dragged into a group is remembered too.
chrome.tabs.onUpdated.addListener((tabId, change) => {
  if (change.groupId === undefined) return;
  inTurn(async () => {
    if ((await groups()).some((group) => group.id === change.groupId)) await remember(tabId);
  });
});

// Puts a tab into the assistant's group of its window, creating the group first when the window has none. Only called in turn.
async function control(tab) {
  await remember(tab.id);
  const found = await groups();
  const group = found.find((one) => one.windowId === tab.windowId);
  if (group) {
    await edit(() => chrome.tabs.group({ tabIds: tab.id, groupId: group.id }));
    return;
  }
  const groupId = await edit(() => chrome.tabs.group({ tabIds: tab.id, createProperties: { windowId: tab.windowId } }));
  // Remembered before it is named, so that a failure there leaves no group the assistant does not know of.
  await chrome.storage.local.set({ groups: [...found.map((one) => one.id), groupId] });
  await edit(() => chrome.tabGroups.update(groupId, { title: TITLE, color: "orange" }));
}

// A new run of Chrome starts with no group of the assistant's.
chrome.runtime.onStartup.addListener(() => chrome.storage.local.remove("groups"));

// Takes a tab back from the assistant.
export function release(tabId) {
  return inTurn(async () => {
    if (await isControlled(tabId)) await edit(() => chrome.tabs.ungroup(tabId));
  });
}

// Whether a window holds nothing but the assistant's tabs. One that also holds a tab of the user's, such as after its group was
// dragged into theirs, is the user's: switching or adding tabs there would get in their way.
async function isOwn(windowId) {
  const controlled = new Set((await controlledTabs()).map((tab) => tab.id));
  const tabs = (await chrome.tabs.query({})).filter((tab) => tab.windowId === windowId);
  return tabs.length > 0 && tabs.every((tab) => controlled.has(tab.id));
}

// The window new tabs are opened in, if it is still the assistant's.
async function ownWindow() {
  const { home } = await chrome.storage.session.get("home");
  return (await isOwn(home)) ? home : null;
}

// Opens a new tab for the assistant in its own window, making that window first when there is none. The window is not focused.
export function createTab(url) {
  return inTurn(async () => {
    const home = await ownWindow();
    const tab = home === null
      ? (await edit(() => chrome.windows.create({ url, focused: false }))).tabs[0]
      : await edit(() => chrome.tabs.create({ windowId: home, url, active: false }));
    await control(tab);
    if (home === null) await chrome.storage.session.set({ home: tab.windowId });
    return tab;
  });
}

// The site an address belongs to, or nothing for one that is not of the web.
export function siteOf(url) {
  return /^https?:/i.test(url || "") ? new URL(url).origin : null;
}

// Takes the user's tab on the site of an address into the group, so that the page is not open twice, and returns it as it was.
// The tab already at the address comes first, then the one used last. A pinned tab and one in a group of the user's stay as they
// are, as grouping would move them; a group with the assistant's title that it no longer knows, as after a restart, is its own.
export function takeOver(url) {
  return inTurn(async () => {
    const site = siteOf(url);
    if (!site) return null;
    const taken = await held();
    const own = new Set((await chrome.tabGroups.query({ title: TITLE })).map((group) => group.id));
    const exact = (tab) => Number(tab.url === new URL(url).href);
    const [tab] = (await chrome.tabs.query({ windowType: "normal" }))
      .filter((one) => !one.pinned && !one.incognito && !taken.has(one.id))
      .filter((one) => (one.groupId === chrome.tabGroups.TAB_GROUP_ID_NONE || own.has(one.groupId)) && siteOf(one.url) === site)
      .sort((a, b) => exact(b) - exact(a) || (b.lastAccessed || 0) - (a.lastAccessed || 0));
    if (!tab) return null;
    await control(tab);
    return tab;
  });
}

// Makes a tab the visible one of its window, as Chrome does not deliver input to or draw a hidden tab, and returns whether it is.
// Only a window that is wholly the assistant's is switched, and no window is ever focused; anywhere else the user's view stays.
export async function reveal(tabId) {
  const tab = await chrome.tabs.get(tabId);
  if (tab.active) return true;
  // Any such window counts, not only the one new tabs go to: an earlier window of the assistant's takes nothing from the user.
  if (!(await isOwn(tab.windowId))) return false;
  await edit(() => chrome.tabs.update(tabId, { active: true }));
  return true;
}
