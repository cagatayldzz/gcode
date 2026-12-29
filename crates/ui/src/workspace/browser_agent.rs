//! What an assistant does with the browser of its conversation. It sees the tabs of that conversation only, those in its panel and
//! those moved into windows of their own; the drawer and the second editor group belong to the window.

use super::browser_pane::BrowserPlace;
use super::side_panel::SideOwner;
use super::*;
use crate::browser::{address_of, Browser};
use serde_json::{json, Value};
use std::time::Duration;

/// The longest a page is waited for after something was done to it.
const LOAD_LIMIT: Duration = Duration::from_secs(15);

/// The pause before looking whether something started to load, and between two looks.
const SETTLE: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(100);

/// One tab an assistant works with, and the window it is in.
#[derive(Clone)]
struct AgentTab {
  page: Entity<Browser>,
  window: AnyWindowHandle,
}

impl AgentTab {
  /// Works with the page inside its window.
  fn update<T>(&self, cx: &mut AsyncApp, work: impl FnOnce(&mut Browser, &mut Window, &mut Context<Browser>) -> T) -> Result<T, String> {
    let page = self.page.clone();
    self.window.update(cx, |_, window, cx| page.update(cx, |page, cx| work(page, window, cx))).map_err(|_| "The tab is gone.".to_string())
  }

  /// Waits until nothing is loading, or long enough.
  async fn loaded(&self, cx: &mut AsyncApp) -> Result<(), String> {
    cx.background_executor().timer(SETTLE).await;
    let mut waited = Duration::ZERO;
    while waited < LOAD_LIMIT && self.update(cx, |page, _, _| page.loading())? {
      cx.background_executor().timer(POLL).await;
      waited += POLL;
    }
    match self.update(cx, |page, _, _| page.unreachable().then(|| page.url().to_string()))? {
      Some(url) => Err(format!("Nothing is listening at {url}. Start the server first.")),
      None => Ok(()),
    }
  }

  /// Asks the page's script for one thing.
  async fn act(&self, request: Value, cx: &mut AsyncApp) -> Result<String, String> {
    let answer = self.update(cx, |page, _, cx| page.act(&request, cx))?;
    answer.await
  }
}

/// Runs a tool of `conversation`'s assistant in the window that has the conversation.
pub(crate) async fn run_browser_call(conversation: &str, tool: &str, input: &Value, cx: &mut AsyncApp) -> Result<String, String> {
  let (main, workspace) = cx.update(|cx| window_of(conversation, cx)).ok_or("The conversation is not open in the app.")?;
  let text = |key: &str| input.get(key).and_then(Value::as_str);
  let id = conversation.to_string();
  // The two tools that change which tabs there are come first; the others need a current one.
  if tool == "open" {
    let url = address_of(text("url").ok_or("`url` is missing.")?);
    let new_tab = input.get("new_tab").and_then(Value::as_bool).unwrap_or(false);
    let tab = main
      .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.agent_open(&id, url, new_tab, window, cx)))
      .map_err(|_| "The window is gone.".to_string())?;
    tab.loaded(cx).await?;
    return tab.act(json!({ "action": "snapshot" }), cx).await;
  }
  if tool == "tabs" {
    let wanted = input.get("tab").and_then(Value::as_u64);
    let action = text("action").unwrap_or("list").to_string();
    return cx.update(|cx| workspace.update(cx, |this, cx| this.agent_tabs_call(&id, &action, wanted, cx)));
  }
  let tab = cx.update(|cx| workspace.update(cx, |this, _| this.agent_current(&id, main))).ok_or("No tab is open; use `open` first.")?;
  if tool == "window" {
    let page = tab.page.entity_id();
    let moved = main
      .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.pop_out(page, window, cx)))
      .map_err(|_| "The window is gone.".to_string())?;
    moved.await;
    return Ok("The tab is in a window of its own.".into());
  }
  if tool == "history" {
    let action = text("action").unwrap_or_default().to_string();
    tab.update(cx, |page, window, cx| page.travel(&action, window, cx))??;
    tab.loaded(cx).await?;
    return tab.act(json!({ "action": "snapshot" }), cx).await;
  }
  tab.loaded(cx).await?;
  match tool {
    "snapshot" | "read" | "scroll" => {
      let mut request = input.clone();
      request["action"] = tool.into();
      tab.act(request, cx).await
    }
    "click" | "type" | "press" => {
      let mut request = input.clone();
      request["action"] = tool.into();
      let done = tab.act(request, cx).await?;
      // What was done may have led to another page.
      tab.loaded(cx).await?;
      Ok(done)
    }
    "wait" => {
      let seconds = input.get("seconds").and_then(Value::as_f64).unwrap_or(if text("text").is_some() { 30. } else { 1. });
      let limit = Duration::from_secs_f64(seconds.clamp(0., 30.));
      let Some(wanted) = text("text") else {
        cx.background_executor().timer(limit).await;
        return Ok("Waited.".into());
      };
      let mut waited = Duration::ZERO;
      loop {
        if tab.act(json!({ "action": "contains", "text": wanted }), cx).await.is_ok_and(|found| !found.is_empty()) {
          return Ok("The text is on the page.".into());
        }
        if waited >= limit {
          return Err("The text did not appear in time.".into());
        }
        cx.background_executor().timer(POLL * 2).await;
        waited += POLL * 2;
      }
    }
    "evaluate" => {
      let script = text("script").ok_or("`script` is missing.")?;
      tab.act(json!({ "action": "evaluate", "script": script }), cx).await
    }
    "screenshot" => {
      let picture = tab.update(cx, |page, window, cx| page.picture(window, cx))?;
      picture.await
    }
    _ => Err(format!("Unknown tool: {tool}")),
  }
}

/// The window that has the conversation, and its workspace.
pub(super) fn window_of(conversation: &str, cx: &App) -> Option<(AnyWindowHandle, Entity<Workspace>)> {
  cx.windows().into_iter().find_map(|handle| {
    let root = handle.downcast::<gpui_kit::base::Root>()?.read(cx).ok()?;
    let workspace = root.view().clone().downcast::<Workspace>().ok()?;
    let has = workspace.read(cx).chats.iter().any(|chat| chat.read(cx).conversation.id == conversation);
    has.then_some((handle, workspace))
  })
}

impl Workspace {
  /// The tab the assistant works with: the one it used last, else the one the panel shows, else the newest.
  fn agent_current(&mut self, conversation: &str, main: AnyWindowHandle) -> Option<AgentTab> {
    let owner = SideOwner::Chat(conversation.to_string());
    let chosen = self.agent_tabs.get(conversation).copied();
    let beside = self.side_panels.get(&owner).and_then(|side| side.browser);
    let mine = || self.browsers.iter().filter(|tab| tab.owner.as_ref() == Some(&owner));
    let found = [chosen, beside].into_iter().flatten().find_map(|id| mine().find(|tab| tab.view.entity_id() == id)).or_else(|| mine().next_back())?;
    let window = match found.place {
      BrowserPlace::Window(window) => window,
      _ => main,
    };
    Some(AgentTab { page: found.view.clone(), window })
  }

  /// Goes to `url` in the current tab, or in a new one of the conversation's panel. The panel opens beside the conversation, but
  /// the screen is not moved to it.
  fn agent_open(&mut self, conversation: &str, url: String, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) -> AgentTab {
    let main = window.window_handle();
    if !new_tab {
      if let Some(tab) = self.agent_current(conversation, main) {
        // Deferred loading would let the wait that follows see the old page, so it starts now.
        if tab.window == main {
          tab.page.update(cx, |page, cx| page.open(url, window, cx));
        } else {
          let page = tab.page.clone();
          let _ = tab.window.update(cx, |_, window, cx| page.update(cx, |page, cx| page.open(url, window, cx)));
        }
        self.show_agent_tab(conversation, tab.page.entity_id(), cx);
        return tab;
      }
    }
    let page = cx.new(|cx| Browser::new(url, window, cx));
    let id = self.add_browser(page.clone(), BrowserPlace::Side, Some(SideOwner::Chat(conversation.to_string())), window, cx);
    self.show_agent_tab(conversation, id, cx);
    AgentTab { page, window: main }
  }

  /// Makes a tab the assistant's current one, and the one the conversation's panel shows when it is in the panel.
  fn show_agent_tab(&mut self, conversation: &str, id: EntityId, cx: &mut Context<Self>) {
    self.agent_tabs.insert(conversation.to_string(), id);
    if self.browsers.iter().any(|tab| tab.view.entity_id() == id && tab.place == BrowserPlace::Side) {
      let side = self.side_panels.entry(SideOwner::Chat(conversation.to_string())).or_default();
      (side.browser, side.shell, side.open) = (Some(id), None, true);
    }
    cx.notify();
  }

  /// Lists, selects or closes the conversation's tabs.
  fn agent_tabs_call(&mut self, conversation: &str, action: &str, wanted: Option<u64>, cx: &mut Context<Self>) -> Result<String, String> {
    let owner = SideOwner::Chat(conversation.to_string());
    if action != "list" {
      let id = self
        .browsers
        .iter()
        .filter(|tab| tab.owner.as_ref() == Some(&owner))
        .map(|tab| tab.view.entity_id())
        .find(|id| Some(id.as_u64()) == wanted)
        .ok_or("There is no such tab.")?;
      match action {
        "select" => self.show_agent_tab(conversation, id, cx),
        "close" => self.close_browser(id, cx),
        _ => return Err(format!("Unknown action: {action}")),
      }
    }
    let current = self.agent_tabs.get(conversation).copied();
    let lines: Vec<String> = self
      .browsers
      .iter()
      .filter(|tab| tab.owner.as_ref() == Some(&owner))
      .map(|tab| {
        let page = tab.view.read(cx);
        let mark = if current == Some(tab.view.entity_id()) { " (current)" } else { "" };
        format!("{} {} {}{mark}", tab.view.entity_id().as_u64(), page.title(), page.url())
      })
      .collect();
    Ok(if lines.is_empty() { "No tab is open.".into() } else { lines.join("\n") })
  }
}
