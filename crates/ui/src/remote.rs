//! The application's end of mobile access (`ws-remote`): it listens while the user has it switched on and runs each request of a
//! paired phone in the window that has the conversation. A conversation the phone watches is observed, so that the server hears
//! of its changes without asking.

use crate::chat::TextStreamed;
use crate::strings::{tr, trf};
use crate::workspace::{remote_detail, remote_summary, Workspace};
use futures::{
  channel::mpsc::{unbounded, UnboundedSender},
  StreamExt as _,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  collections::BTreeMap,
  path::PathBuf,
  sync::{Arc, Weak},
};
use ws_remote::{local_hosts, pairing_link, Call, Identity, Method, Server, Signal, DEFAULT_PORT};

/// The most conversations listed on the phone, newest first.
const THREADS: usize = 200;

/// The pixels of one square of the QR code's picture.
const MODULE: u32 = 6;

/// How to pair a phone while the server listens.
pub(crate) struct Pairing {
  pub link: SharedString,
  /// The link as a QR code.
  pub code: Arc<Image>,
}

/// Mobile access of the running application.
pub(crate) struct RemoteAccess {
  /// Where the identity is kept.
  path: PathBuf,
  identity: Option<Identity>,
  server: Option<Server>,
  pairing: Option<Pairing>,
  /// Why the server does not listen although it is switched on.
  error: Option<SharedString>,
  calls: UnboundedSender<Call>,
  /// What is observed for each watching connection, until it ends.
  watches: Vec<(Weak<()>, Vec<Subscription>)>,
}

impl Global for RemoteAccess {}

// What the settings page shows.
impl RemoteAccess {
  /// Whether the user switched it on.
  pub(crate) fn enabled(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.enabled)
  }

  /// The link and code to pair with, while listening.
  pub(crate) fn pairing(&self) -> Option<&Pairing> {
    self.pairing.as_ref()
  }

  /// Why it does not listen, if it should.
  pub(crate) fn error(&self) -> Option<&SharedString> {
    self.error.as_ref()
  }
}

/// Sets up mobile access and starts listening when the user had switched it on.
pub fn enable_remote_access(cx: &mut App) {
  // A development build is paired apart, so that it does not take the port of a release that shares the data folder.
  let (name, port) = if cfg!(debug_assertions) { ("remote-dev.json", DEFAULT_PORT + 1) } else { ("remote.json", DEFAULT_PORT) };
  let path = ws_storage::data_dir().join(name);
  // Nothing is made before the user switches it on.
  let identity = if path.exists() { Identity::load_or_create(&path, port).ok() } else { None };
  let (calls, mut received) = unbounded::<Call>();
  cx.set_global(RemoteAccess { path, identity, server: None, pairing: None, error: None, calls, watches: Vec::new() });
  cx.spawn(async move |cx| {
    while let Some(call) = received.next().await {
      let outcome = cx.update(|cx| {
        // Observed before the conversation is read, so that no change is missed.
        if let (Method::Watch { thread }, Some(changes)) = (&call.method, call.changes) {
          watch(thread, changes, cx);
        }
        run(call.method, cx)
      });
      let _ = call.reply.send(outcome);
    }
  })
  .detach();
  restart(cx);
}

/// Switches mobile access on or off and saves the choice.
pub(crate) fn set_remote_enabled(on: bool, cx: &mut App) {
  let port = if cfg!(debug_assertions) { DEFAULT_PORT + 1 } else { DEFAULT_PORT };
  change(cx, |path, identity| {
    let mut next = match identity.clone() {
      Some(identity) => identity,
      None => Identity::load_or_create(path, port)?,
    };
    next.enabled = on;
    next.save(path)?;
    *identity = Some(next);
    Ok(())
  });
}

/// Makes a new pairing secret, so that every paired phone has to pair again.
pub(crate) fn renew_remote_pairing(cx: &mut App) {
  change(cx, |path, identity| {
    let Some(mut next) = identity.clone() else { return Ok(()) };
    next.renew_token()?;
    next.save(path)?;
    *identity = Some(next);
    Ok(())
  });
}

/// Changes the identity and applies it to the server.
fn change(cx: &mut App, edit: impl FnOnce(&std::path::Path, &mut Option<Identity>) -> std::io::Result<()>) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  if let Err(error) = edit(&remote.path, &mut remote.identity) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  restart(cx);
}

/// Stops the server, which closes every connection, and starts it again when it is switched on.
fn restart(cx: &mut App) {
  let remote = cx.global_mut::<RemoteAccess>();
  // Dropped first, so that the port is free again.
  remote.server = None;
  remote.pairing = None;
  remote.error = None;
  remote.watches.clear();
  let Some(identity) = remote.identity.clone().filter(|identity| identity.enabled) else { return };
  let calls = remote.calls.clone();
  match Server::start(&identity, ws_product::NAME.to_string(), move |call| {
    let _ = calls.unbounded_send(call);
  }) {
    Ok(server) => remote.server = Some(server),
    Err(error) => {
      let message = trf("remoteListenFailed", &[&identity.port, &error]);
      ws_activity::error("remote", || message.clone());
      remote.error = Some(message.into());
      return;
    }
  }
  // Finding the addresses runs a program, so it is done off the interface thread.
  let token = identity.token.clone();
  let work = cx.background_executor().spawn(async move {
    let link = pairing_link(&identity, &local_hosts());
    picture(&link).map(|code| (link, code))
  });
  cx.spawn(async move |cx| {
    let Some((link, code)) = work.await else { return };
    cx.update(|cx| {
      let remote = cx.global_mut::<RemoteAccess>();
      // A link made before the secret changed or the server stopped is of no use.
      if remote.server.is_some() && remote.identity.as_ref().is_some_and(|identity| identity.token == token) {
        remote.pairing = Some(Pairing { link: link.into(), code: Arc::new(code) });
      }
    });
  })
  .detach();
}

/// The QR code of a text as an SVG picture, black on white with the quiet border readers need.
fn picture(text: &str) -> Option<Image> {
  let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
  let svg = code.render::<qrcode::render::svg::Color>().module_dimensions(MODULE, MODULE).quiet_zone(true).build();
  Some(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

/// The windows of the application with their workspaces.
fn windows(cx: &App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
  cx.windows()
    .into_iter()
    .filter_map(|handle| {
      let root = handle.downcast::<gpui_kit::base::Root>()?.read(cx).ok()?;
      let workspace = root.view().clone().downcast::<Workspace>().ok()?;
      Some((handle, workspace))
    })
    .collect()
}

/// Raises the signal whenever a window's copy of the conversation changes. A closed copy drops its observer and with it the
/// signal; when none is left the connection ends and the phone subscribes again.
fn watch(id: &str, changes: Signal, cx: &mut App) {
  let chats: Vec<_> = windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| workspace.read(cx).remote_chats().to_vec())
    .filter(|chat| chat.read(cx).conversation.id == id)
    .collect();
  let watching = changes.watching();
  let subscriptions = chats
    .into_iter()
    .flat_map(|chat| {
      let (changed, streamed) = (changes.clone(), changes.clone());
      let observed = cx.observe(&chat, move |_, _| {
        changed.raise();
      });
      let subscribed = cx.subscribe(&chat, move |_, _: &TextStreamed, _| {
        streamed.raise();
      });
      [observed, subscribed]
    })
    .collect();
  let remote = cx.global_mut::<RemoteAccess>();
  // Observers of connections that ended are dropped here, which is the only time their number can grow.
  remote.watches.retain(|(watching, _)| watching.strong_count() > 0);
  remote.watches.push((watching, subscriptions));
}

/// The conversation with this id. Windows of one profile each hold it, so the one at work on it comes first.
fn find(id: &str, cx: &App) -> Result<(Entity<crate::chat::Chat>, Entity<Workspace>), String> {
  windows(cx)
    .into_iter()
    .flat_map(|(_, workspace)| {
      let chats = workspace.read(cx).remote_chats().to_vec();
      chats.into_iter().map(move |chat| (chat, workspace.clone()))
    })
    .filter(|(chat, _)| chat.read(cx).conversation.id == id)
    .max_by_key(|(chat, _)| {
      let conversation = &chat.read(cx).conversation;
      (!conversation.waiting.is_empty(), conversation.working, conversation.updated)
    })
    .ok_or_else(|| tr("remoteGone").to_string())
}

/// The projects and conversations of every window.
fn overview(cx: &App) -> Value {
  let mut projects = BTreeMap::new();
  let mut threads: BTreeMap<String, (u64, bool, Value)> = BTreeMap::new();
  for (_, workspace) in windows(cx) {
    let workspace = workspace.read(cx);
    projects.extend(workspace.remote_projects());
    for chat in workspace.remote_chats() {
      let conversation = &chat.read(cx).conversation;
      // Set aside or never begun: neither is something to follow.
      if conversation.archived || conversation.items.is_empty() {
        continue;
      }
      let rank = (conversation.updated, !conversation.waiting.is_empty() || conversation.working);
      let known = threads.get(&conversation.id).is_some_and(|(updated, busy, _)| (*updated, *busy) >= rank);
      if !known {
        let project = workspace.remote_project_name(&conversation.project);
        threads.insert(conversation.id.clone(), (rank.0, rank.1, remote_summary(conversation, &project)));
      }
    }
  }
  let mut threads: Vec<(u64, bool, Value)> = threads.into_values().collect();
  threads.sort_by_key(|(updated, ..)| std::cmp::Reverse(*updated));
  threads.truncate(THREADS);
  let threads: Vec<Value> = threads.into_iter().map(|(.., summary)| summary).collect();
  let projects: Vec<Value> = projects.into_iter().map(|(path, name)| json!({ "path": path, "name": name })).collect();
  json!({ "projects": projects, "threads": threads })
}

/// Runs one request of a phone.
fn run(method: Method, cx: &mut App) -> Result<Value, String> {
  let done = json!({});
  match method {
    Method::Overview => Ok(overview(cx)),
    Method::Thread { thread } | Method::Watch { thread } => {
      let (chat, workspace) = find(&thread, cx)?;
      chat.update(cx, |chat, cx| chat.remote_seen(cx));
      let chat = chat.read(cx);
      let project = workspace.read(cx).remote_project_name(&chat.conversation.project);
      Ok(remote_detail(&chat.conversation, &chat.later, &project))
    }
    Method::Send { thread, text } => {
      let text = written(text)?;
      find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_send(text, cx)).map(|()| done)
    }
    Method::Input { thread, request } => find(&thread, cx)?.0.read(cx).remote_input(&request),
    Method::Answer { thread, request, decision, revision } => {
      find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_answer(&request, decision, revision.as_deref(), cx)).map(|()| done)
    }
    Method::Reply { thread, request, answers } => {
      find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_reply(&request, &answers, cx)).map(|()| done)
    }
    Method::Stop { thread } => find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_stop(cx)).map(|()| done),
    Method::Start { project, text } => {
      let text = written(text)?;
      // Only a project a window lists: a phone never names a folder of its own.
      let found = windows(cx).into_iter().find(|(_, workspace)| workspace.read(cx).remote_projects().iter().any(|(path, _)| *path == project));
      let Some((window, workspace)) = found else { return Err(tr("remoteNoProject").to_string()) };
      let started = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.remote_start(project.into(), text, window, cx)));
      let id = started.map_err(|_| tr("remoteNoProject").to_string())??;
      Ok(json!({ "thread": id }))
    }
  }
}

/// A message with something in it.
fn written(text: String) -> Result<String, String> {
  let text = text.trim();
  if text.is_empty() {
    return Err(tr("remoteEmpty").to_string());
  }
  Ok(text.to_string())
}
