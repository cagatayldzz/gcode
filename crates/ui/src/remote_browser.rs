//! The browser tabs the user shares with paired phones, and what a phone asks of them. `ws_remote` holds the rules (what is
//! shared, which touch still counts, what a picture looks like); this finds the tab in its window and takes the picture. Sharing
//! is per tab, off until switched on in Settings → Mobile, and forgotten whenever the mobile service starts again.

use crate::browser::Browser;
use crate::host;
use crate::strings::tr;
use crate::workspace::Workspace;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{sync::mpsc::Sender, time::Instant};
use ws_remote::{
  browser_address, browser_picture, browser_shown_address, BrowserAction, BrowserArea, BrowserInput, BrowserPageState, BrowserPicture, BrowserShares,
  Method, BROWSER_TEXT_LIMIT,
};

/// The answer to a phone, sent once.
type Reply = Sender<Result<Value, String>>;

/// What is shared, and the tabs the settings page listed last.
#[derive(Default)]
struct PhoneTabs {
  shares: BrowserShares,
  found: Vec<Listed>,
}

impl Global for PhoneTabs {}

/// A tab the settings page lists.
#[derive(Clone)]
pub(crate) struct Listed {
  pub id: SharedString,
  pub title: SharedString,
  pub url: SharedString,
  pub shared: bool,
}

/// One open tab with the window it is shown in and the window whose workspace lists it.
struct Tab {
  id: String,
  page: Entity<Browser>,
  window: AnyWindowHandle,
  main: AnyWindowHandle,
  workspace: Entity<Workspace>,
}

/// Ends every share, for a mobile service that starts anew or stops.
pub(crate) fn reset(cx: &mut App) {
  cx.set_global(PhoneTabs::default());
}

/// The tabs the user shares.
fn shares(cx: &mut App) -> BrowserShares {
  cx.default_global::<PhoneTabs>().shares.clone()
}

/// Every open tab of every window.
fn tabs(cx: &App) -> Vec<Tab> {
  host::windows(cx)
    .into_iter()
    .flat_map(|(main, workspace)| {
      let listed = workspace.read(cx).remote_tabs(main);
      listed.into_iter().map(move |(page, window)| {
        let id = page.entity_id().as_u64().to_string();
        Tab { id, page, window, main, workspace: workspace.clone() }
      })
    })
    .collect()
}

/// The shared tab of this id; `None` when it is not shared or was closed.
fn shared_tab(id: &str, cx: &mut App) -> Option<Tab> {
  if !shares(cx).is_shared(id) {
    return None;
  }
  tabs(cx).into_iter().find(|tab| tab.id == id)
}

/// The tabs the settings page showed last.
pub(crate) fn listed(cx: &App) -> Vec<Listed> {
  cx.try_global::<PhoneTabs>().map_or_else(Vec::new, |phone| phone.found.clone())
}

/// Reads the open tabs for the settings page. Call it deferred: a window that is being updated cannot be read.
pub(crate) fn look(cx: &mut App) {
  let shares = shares(cx);
  let found = tabs(cx)
    .into_iter()
    .map(|tab| {
      let page = tab.page.read(cx);
      let url = browser_shown_address(page.url()).into();
      Listed { shared: shares.is_shared(&tab.id), title: page.title(), url, id: tab.id.into() }
    })
    .collect();
  cx.default_global::<PhoneTabs>().found = found;
  cx.refresh_windows();
}

/// Shares a tab with paired phones or ends that.
pub(crate) fn share(id: &str, on: bool, cx: &mut App) {
  let shares = shares(cx);
  if on {
    shares.share(id);
  } else {
    shares.revoke(id);
  }
  for listed in cx.default_global::<PhoneTabs>().found.iter_mut().filter(|listed| listed.id == id) {
    listed.shared = on;
  }
  cx.refresh_windows();
}

/// Whether a request is one of these.
pub(crate) fn takes(method: &Method) -> bool {
  matches!(method, Method::BrowserTabs | Method::Browser { .. } | Method::BrowserFrame { .. } | Method::BrowserInput { .. })
}

/// Answers a request about shared tabs, at once or when the page has been read.
pub(crate) fn answer(method: Method, reply: Reply, cx: &mut App) {
  match method {
    Method::BrowserTabs => send(&reply, Ok(list(cx))),
    Method::Browser { tab, action } => send(&reply, act(&tab, action, cx)),
    Method::BrowserFrame { tab, max, quality } => frame(tab, max, quality, reply, cx),
    Method::BrowserInput { tab, view, input } => drive(tab, &view, input, reply, cx),
    _ => send(&reply, Err(tr("remoteNoTab").to_string())),
  }
}

/// Hands the answer to the connection, which may be gone.
fn send(reply: &Reply, answer: Result<Value, String>) {
  let _ = reply.send(answer);
}

/// Why a phone is not given or cannot act on a page; the phone words it.
fn blocked(reason: &str) -> Result<Value, String> {
  Ok(json!({ "blocked": reason }))
}

/// The shared tabs, without the parts of their addresses that often carry secrets.
fn list(cx: &mut App) -> Value {
  let shares = shares(cx);
  let tabs: Vec<Value> = tabs(cx)
    .into_iter()
    .filter(|tab| shares.is_shared(&tab.id))
    .map(|tab| {
      let page = tab.page.read(cx);
      json!({
        "id": tab.id,
        "title": page.title().as_ref(),
        "url": browser_shown_address(page.url()),
        "loading": page.busy(),
        "shown": page.surface().is_some(),
      })
    })
    .collect();
  json!({ "tabs": tabs })
}

/// Navigates, selects or closes a shared tab.
fn act(id: &str, action: BrowserAction, cx: &mut App) -> Result<Value, String> {
  let tab = shared_tab(id, cx).ok_or_else(|| tr("remoteNoTab").to_string())?;
  let page = tab.page.clone();
  // Whatever was on the last picture may not be there any more.
  shares(cx).hide(id);
  let done = match action {
    BrowserAction::Select => {
      let workspace = tab.workspace.clone();
      tab.main.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_show_tab(page.entity_id(), window, cx)))
    }
    BrowserAction::Close => {
      shares(cx).revoke(id);
      tab.main.update(cx, |_, _, cx| tab.workspace.update(cx, |this, cx| this.remote_close_tab(page.entity_id(), cx)))
    }
    BrowserAction::Open { url } => {
      let url = browser_address(&url).ok_or_else(|| tr("remoteBadAddress").to_string())?;
      tab.window.update(cx, |_, window, cx| page.update(cx, |page, cx| page.open(url, window, cx)))
    }
    BrowserAction::Back => travel(&tab, "back", cx),
    BrowserAction::Forward => travel(&tab, "forward", cx),
    BrowserAction::Reload => travel(&tab, "reload", cx),
  };
  done.map(|()| json!({})).map_err(|_| tr("remoteNoTab").to_string())
}

/// Goes back, forward or reloads in the tab's window.
fn travel(tab: &Tab, action: &str, cx: &mut App) -> gpui_kit::Result<()> {
  let page = tab.page.clone();
  tab.window.update(cx, |_, window, cx| page.update(cx, |page, cx| page.phone_travel(action, window, cx)))
}

/// What the page says of itself now.
async fn state_of(page: &Entity<Browser>, cx: &mut AsyncApp) -> Result<BrowserPageState, String> {
  let asked = cx.update(|cx| page.read(cx).phone(&json!({ "action": "state" }), cx));
  serde_json::from_value(asked.await?).map_err(|error| error.to_string())
}

/// Pictures the window the page is in and cuts the page out. The file exists only while it is read.
fn picture_of(window: isize, area: BrowserArea, longest: u32, quality: u8) -> Result<BrowserPicture, String> {
  let failed = |error: std::io::Error| error.to_string();
  let file = tempfile::Builder::new().prefix("phone-page-").suffix(".jpg").tempfile().map_err(failed)?;
  // The window's own picture, so that nothing of another app is ever in it, whatever lies over the window.
  let invocation = ws_process::Invocation::new("screencapture")
    .args(["-x".to_string(), "-o".to_string(), "-tjpg".to_string(), format!("-l{window}"), file.path().display().to_string()])
    .timeout(std::time::Duration::from_secs(5))
    .routine();
  let output = ws_process::run(&invocation, None).map_err(|error| error.to_string())?;
  if !output.success {
    return Err(output.last_line());
  }
  browser_picture(&std::fs::read(file.path()).map_err(failed)?, area, longest, quality)
}

/// The picture of a shared tab's page, or why there is none. The page is asked before and after the picture is taken, so that one
/// that came to ask for a password meanwhile is not sent.
fn frame(id: String, longest: u32, quality: u8, reply: Reply, cx: &mut App) {
  let shares = shares(cx);
  let Some(tab) = shared_tab(&id, cx) else { return send(&reply, blocked("revoked")) };
  let surface = tab.page.read(cx).surface();
  let width = tab.window.update(cx, |_, window, _| f32::from(window.viewport_size().width));
  let (Some((number, bounds)), Ok(width)) = (surface, width) else {
    shares.hide(&id);
    return send(&reply, blocked("hidden"));
  };
  let Some(capture) = shares.capture(&id) else { return send(&reply, blocked("busy")) };
  let area = BrowserArea {
    window: width,
    x: f32::from(bounds.origin.x),
    y: f32::from(bounds.origin.y),
    width: f32::from(bounds.size.width),
    height: f32::from(bounds.size.height),
  };
  let page = tab.page;
  cx.spawn(async move |cx| {
    let answer = async {
      let before = state_of(&page, cx).await?;
      if before.sensitive {
        return blocked("sensitive");
      }
      let taken = cx.background_executor().spawn(async move { picture_of(number, area, longest, quality) }).await;
      // A window that is minimized or whose display sleeps has no picture.
      let Ok(picture) = taken else { return blocked("hidden") };
      let after = state_of(&page, cx).await?;
      if after.sensitive {
        return blocked("sensitive");
      }
      // Covered, switched away or moved while the picture was taken.
      if cx.update(|cx| page.read(cx).surface()) != Some((number, bounds)) || after.view() != before.view() {
        return blocked("changing");
      }
      // A share that ended meanwhile has no place to note the picture in, so nothing is sent.
      match capture_note(&id, after, cx) {
        Some(view) => Ok(json!({ "view": view, "width": picture.width, "height": picture.height, "image": STANDARD.encode(picture.jpeg) })),
        None => blocked("revoked"),
      }
    }
    .await;
    if answer.as_ref().map_or(true, |answer| answer.get("blocked").is_some()) {
      cx.update(|cx| self::shares(cx).hide(&id));
    }
    drop(capture);
    send(&reply, answer);
  })
  .detach();
}

/// Notes the page of the picture that is sent.
fn capture_note(id: &str, state: BrowserPageState, cx: &mut AsyncApp) -> Option<String> {
  cx.update(|cx| shares(cx).saw(id, state))
}

/// Does a touch or key on the page, if the tab is still shared and on screen and the picture it was made on still counts.
fn drive(id: String, view: &str, input: BrowserInput, reply: Reply, cx: &mut App) {
  let shares = shares(cx);
  let Some(tab) = shared_tab(&id, cx) else { return send(&reply, blocked("revoked")) };
  if tab.page.read(cx).surface().is_none() {
    return send(&reply, blocked("hidden"));
  }
  let Some(seen) = shares.current(&id, view, Instant::now()) else { return send(&reply, blocked("stale")) };
  let mut request = match input {
    BrowserInput::Tap { x, y } => json!({ "action": "tap", "x": x.min(10_000), "y": y.min(10_000) }),
    BrowserInput::Scroll { x, y, dx, dy } => {
      let distance = |value: i16| value.clamp(-20_000, 20_000);
      json!({ "action": "scroll", "x": x.min(10_000), "y": y.min(10_000), "dx": distance(dx), "dy": distance(dy) })
    }
    BrowserInput::Text { text } => {
      if text.chars().count() > BROWSER_TEXT_LIMIT {
        return send(&reply, Err(tr("remoteTextTooLong").to_string()));
      }
      json!({ "action": "text", "text": text })
    }
    BrowserInput::Key { key } => json!({ "action": "key", "key": key }),
  };
  request["seen"] = json!({
    "mark": seen.mark, "href": seen.href, "width": seen.width, "height": seen.height, "x": seen.x, "y": seen.y,
  });
  let done = tab.page.read(cx).phone(&request, cx);
  cx.spawn(async move |_| {
    let answer = match done.await {
      Ok(_) => Ok(json!({})),
      // The page refused for a reason the phone words itself.
      Err(reason) if reason == "stale" || reason == "sensitive" => blocked(&reason),
      Err(reason) => Err(reason),
    };
    send(&reply, answer);
  })
  .detach();
}
