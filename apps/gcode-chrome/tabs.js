// Which tabs the assistant may work with: those in its tab groups, one group per window. It puts the tabs it opens there; the user
// adds or removes one from the popup or by dragging it. A tab outside the groups is neither listed nor touched.

// The groups' title, taken from the manifest so that the product's name is written there only.
const TITLE = chrome.runtime.getManifest().short_name;

// Changes to the groups run one after the other; two at once would each create a group.
let queue = Promise.resolve();
function inTurn(work) {
  const result = queue.then(work);
  queue = result.catch(() => {});
  return result;
}

// The assistant's groups that still exist. Kept for the browser session only, so a restored group gives no access by itself.
async function groups() {
  const { groups: ids = [] } = await chrome.storage.session.get("groups");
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

// Puts a tab into the assistant's group of its window, creating the group first when the window has none.
export function control(tab) {
  return inTurn(async () => {
    const found = await groups();
    const group = found.find((one) => one.windowId === tab.windowId);
    if (group) {
      await chrome.tabs.group({ tabIds: tab.id, groupId: group.id });
      return;
    }
    const groupId = await chrome.tabs.group({ tabIds: tab.id, createProperties: { windowId: tab.windowId } });
    await chrome.tabGroups.update(groupId, { title: TITLE, color: "orange" });
    await chrome.storage.session.set({ groups: [...found.map((one) => one.id), groupId] });
  });
}

// Takes a tab back from the assistant.
export function release(tabId) {
  return inTurn(async () => {
    if (await isControlled(tabId)) await chrome.tabs.ungroup(tabId);
  });
}

// Opens a new tab for the assistant in the window the user used last, without bringing it to the front.
export async function createTab(url) {
  const window = await chrome.windows.getLastFocused({ windowTypes: ["normal"] }).catch(() => null);
  const tab = window
    ? await chrome.tabs.create({ windowId: window.id, url, active: false })
    : (await chrome.windows.create({ url, focused: false })).tabs[0];
  await control(tab);
  return tab;
}
