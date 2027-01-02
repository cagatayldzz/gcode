//! The application's end of mobile access (`ws-remote`): it listens while the user has it switched on and runs each request of a
//! paired phone in the window that has the conversation. A conversation the phone watches is observed, so that the server hears
//! of its changes without asking.

use crate::chat::{Chat, TextStreamed};
use crate::host;
use crate::mentions::readable_title;
use crate::remote_automations;
use crate::remote_extensions;
use crate::remote_projects;
use crate::remote_terminals;
use crate::remote_uploads;
use crate::remote_views;
use crate::strings::{tr, trf};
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
use ws_conversation::Status;
use ws_remote::{local_hosts, pairing_link, Call, Identity, Method, Server, Signal, DEFAULT_PORT};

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
  /// The simulators and emulators phones are connected to, while listening.
  devices: Option<Arc<ws_remote::Hub>>,
  /// The terminals phones opened lately, by the id of the request that opened each.
  opened: std::collections::VecDeque<(String, String)>,
}

/// What follows one terminal for one connection.
pub(crate) struct TerminalWatch {
  pub watching: Weak<()>,
  pub subscriptions: Vec<Subscription>,
}

// What phones do with finished work.
impl RemoteAccess {
  /// Whether the user lets phones have reviewed work merged.
  pub(crate) fn merge_allowed(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.merge || identity.trusted)
  }
}

/// Lets paired phones merge reviewed work, or stops them, and saves the choice. The next request is judged by the new answer.
pub(crate) fn set_remote_merge(on: bool, cx: &mut App) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(mut next) = remote.identity.clone() else { return };
  next.merge = on;
  if let Err(error) = next.save(&remote.path) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  remote.identity = Some(next);
  cx.refresh_windows();
}

// What phones do with tool servers.
impl RemoteAccess {
  /// Whether the user lets phones add, change and switch on tool servers.
  pub(crate) fn tool_servers_allowed(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.tool_servers || identity.trusted)
  }
}

// What phones do with settings.
impl RemoteAccess {
  /// Whether the user lets phones change the computer's settings.
  pub(crate) fn settings_allowed(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.settings || identity.trusted)
  }
}

// What phones do that only a trusted one may.
impl RemoteAccess {
  /// Whether the user trusts paired phones with everything.
  pub(crate) fn phones_trusted(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.trusted)
  }
}

/// Trusts paired phones with everything, or stops, and saves the choice. The next request is judged by the new answer.
pub(crate) fn set_remote_trusted(on: bool, cx: &mut App) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(mut next) = remote.identity.clone() else { return };
  next.trusted = on;
  if let Err(error) = next.save(&remote.path) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  remote.identity = Some(next);
  cx.refresh_windows();
}

/// Lets paired phones change settings, or stops them, and saves the choice. The next request is judged by the new answer.
pub(crate) fn set_remote_settings(on: bool, cx: &mut App) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(mut next) = remote.identity.clone() else { return };
  next.settings = on;
  if let Err(error) = next.save(&remote.path) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  remote.identity = Some(next);
  cx.refresh_windows();
}

/// Lets paired phones manage tool servers, or stops them, and saves the choice. The next request is judged by the new answer.
pub(crate) fn set_remote_tool_servers(on: bool, cx: &mut App) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(mut next) = remote.identity.clone() else { return };
  next.tool_servers = on;
  if let Err(error) = next.save(&remote.path) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  remote.identity = Some(next);
  cx.refresh_windows();
}

// What phones do with terminals.
impl RemoteAccess {
  /// Whether the user lets phones type into terminals and open them.
  pub(crate) fn terminals_allowed(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.terminals || identity.trusted)
  }

  /// The terminal an earlier request with this id opened.
  pub(crate) fn opened(&self, request: &str) -> Option<String> {
    self.opened.iter().find(|(known, _)| known == request).map(|(_, terminal)| terminal.clone())
  }

  /// Keeps which terminal a request opened, the oldest giving way after `limit`.
  pub(crate) fn remember_opened(&mut self, request: String, terminal: String, limit: usize) {
    self.opened.push_back((request, terminal));
    while self.opened.len() > limit {
      self.opened.pop_front();
    }
  }

  /// Keeps what follows a terminal until its connection ends.
  pub(crate) fn add_watch(&mut self, watch: TerminalWatch) {
    self.watches.retain(|(watching, _)| watching.strong_count() > 0);
    self.watches.push((watch.watching, watch.subscriptions));
  }
}

/// Lets paired phones type into terminals and open them, or stops them, and saves the choice. Connections stay; the next
/// request is judged by the new answer.
pub(crate) fn set_remote_terminals(on: bool, cx: &mut App) {
  if !cx.has_global::<RemoteAccess>() {
    return;
  }
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(mut next) = remote.identity.clone() else { return };
  next.terminals = on;
  if let Err(error) = next.save(&remote.path) {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
    return;
  }
  remote.identity = Some(next);
  cx.refresh_windows();
}

impl Global for RemoteAccess {}

// What the settings page shows.
impl RemoteAccess {
  /// Whether the user switched it on.
  pub(crate) fn enabled(&self) -> bool {
    self.identity.as_ref().is_some_and(|identity| identity.enabled)
  }

  /// Whether phones can reach the app now.
  pub(crate) fn serving(&self) -> bool {
    self.server.is_some()
  }

  /// The development servers shared with paired phones, while listening.
  pub(crate) fn previews(&self) -> Option<ws_remote::Previews> {
    self.server.as_ref().map(|server| server.previews().clone())
  }

  /// The devices a paired phone views and controls, while listening.
  pub(crate) fn devices(&self) -> Option<Arc<ws_remote::Hub>> {
    self.devices.clone()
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

/// How a request is answered: at once, or by work that is done in the background.
enum Outcome {
  Now(Result<Value, String>),
  Later(Result<remote_views::Job, String>),
}

/// Sets up mobile access and starts listening when the user had switched it on.
pub fn enable_remote_access(cx: &mut App) {
  // A development build is paired apart, so that it does not take the port of a release that shares the data folder.
  let (name, port) = if cfg!(debug_assertions) { ("remote-dev.json", DEFAULT_PORT + 1) } else { ("remote.json", DEFAULT_PORT) };
  let path = ws_storage::data_file(&ws_storage::data_dir(), name);
  // Nothing is made before the user switches it on.
  let identity = if path.exists() { Identity::load_or_create(&path, port).ok() } else { None };
  let (calls, mut received) = unbounded::<Call>();
  cx.set_global(RemoteAccess {
    path,
    identity,
    server: None,
    pairing: None,
    error: None,
    calls,
    watches: Vec::new(),
    devices: None,
    opened: Default::default(),
  });
  cx.spawn(async move |cx| {
    while let Some(call) = received.next().await {
      let mut writes_notes = false;
      let outcome = cx.update(|cx| {
        // Observed before the conversation is read, so that no change is missed.
        match (&call.method, call.changes) {
          (Method::Watch { thread }, Some(changes)) => watch(thread, changes, cx),
          (method @ Method::Console { .. }, Some(changes)) => remote_terminals::follow(method, changes, cx),
          _ => {}
        }
        // Shared browser tabs are read from the page on screen, which answers the call when it is done.
        if crate::remote_browser::takes(&call.method) {
          crate::remote_browser::answer(call.method, call.reply.clone(), cx);
          return None;
        }
        // A picture is written off the interface thread and delivered afterwards, which answers the call itself.
        if let Method::Attach { thread, text, image } = call.method {
          crate::remote_previews::attach(thread, text, image, call.reply.clone(), cx);
          return None;
        }
        // Attached files are moved off the interface thread too, and the call is answered once the message is delivered.
        if let Method::Submit { place, text, uploads, references, choice } = call.method {
          remote_uploads::submit(remote_uploads::Message { place, text, choice }, uploads, references, call.reply.clone(), cx);
          return None;
        }
        writes_notes = remote_extensions::writes_notes(&call.method);
        // Reading the disk can take long, so it is only prepared here and done off the interface thread.
        let language = crate::remote_language::job(&call.method, &call.cancel, cx);
        Some(match language.or_else(|| remote_views::job(&call.method, cx)).or_else(|| remote_uploads::job(&call.method)) {
          Some(job) => Outcome::Later(job),
          None => Outcome::Now(run(call.method, cx)),
        })
      });
      let Some(outcome) = outcome else { continue };
      match outcome {
        Outcome::Now(answer) => {
          let _ = call.reply.send(answer);
        }
        Outcome::Later(job) => {
          let reply = call.reply;
          let work = cx.background_executor().spawn(async move { job.and_then(|job| job()) });
          // What the job wrote is read again by the views that show it, once it is saved.
          cx.spawn(async move |cx| {
            let _ = reply.send(work.await);
            if writes_notes {
              cx.update(remote_extensions::notes_changed);
            }
          })
          .detach();
        }
      }
    }
  })
  .detach();
  // Looks for what phones are to be told while any has registered.
  crate::remote_push::start(cx);
  restart(cx);
}

/// Answers a request as a paired phone's would be, without a connection; for tests of what the windows do with it.
#[doc(hidden)]
pub fn answer_remote(method: Method, cx: &mut App) -> Result<Value, String> {
  // Work that a connection would take off the interface thread is done at once, so that the caller has its answer.
  let writes_notes = remote_extensions::writes_notes(&method);
  let language = crate::remote_language::job(&method, &ws_remote::Cancel::default(), cx);
  if crate::remote_browser::takes(&method) {
    let (reply, answered) = std::sync::mpsc::channel();
    crate::remote_browser::answer(method, reply, cx);
    return answered.try_recv().unwrap_or_else(|_| Err(tr("remoteNoTab").to_string()));
  }
  if let Method::Submit { place, text, uploads, references, choice } = method {
    return remote_uploads::submit_now(remote_uploads::Message { place, text, choice }, uploads, references, cx);
  }
  let job = language.or_else(|| remote_views::job(&method, cx)).or_else(|| remote_uploads::job(&method));
  let Some(job) = job else { return run(method, cx) };
  let answer = job.and_then(|job| job());
  if writes_notes {
    remote_extensions::notes_changed(cx);
  }
  answer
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
  // A phone is told nothing while mobile access is off; it registers again when it connects.
  if !on {
    crate::remote_push::forget_all(cx);
  }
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
  // Unpaired phones must receive nothing more.
  crate::remote_push::forget_all(cx);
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
  // Uploads that wait belong to connections that are now closed.
  ws_remote::clear_uploads(&remote_uploads::folder());
  // Clones a phone started stop with the service that started them.
  remote_projects::cancel_all(cx);
  // So do the language servers of phones.
  crate::remote_language::stop(cx);
  let remote = cx.global_mut::<RemoteAccess>();
  // Switching off or renewing the secret also gives up the screens and recordings of phones.
  remote.devices = None;
  // Browser tabs are shared anew each time the service starts.
  crate::remote_browser::reset(cx);
  let remote = cx.global_mut::<RemoteAccess>();
  let Some(identity) = remote.identity.clone().filter(|identity| identity.enabled) else { return };
  let calls = remote.calls.clone();
  match Server::start(&identity, ws_product::NAME.to_string(), move |call| {
    let _ = calls.unbounded_send(call);
  }) {
    Ok(server) => {
      remote.server = Some(server);
      let scratch = std::env::temp_dir().join(format!("phone-devices-{}", std::process::id()));
      remote.devices = Some(Arc::new(ws_remote::Hub::new(scratch, ws_storage::data_dir().join("recordings"))));
    }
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

/// Raises the signal whenever a window's copy of the conversation changes. A closed copy drops its observer and with it the
/// signal; when none is left the connection ends and the phone subscribes again.
fn watch(id: &str, changes: Signal, cx: &mut App) {
  let chats: Vec<_> = host::conversations(cx).into_iter().map(|(chat, _)| chat).filter(|chat| chat.read(cx).conversation.id == id).collect();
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

/// Puts what only the window knows into a summary for the phone: that work runs in the background, and the changed lines its
/// thread list has counted.
fn told_status(chat: &Chat, summary: &mut Value) {
  if let Some((added, removed)) = chat.changed_lines {
    summary["added"] = json!(added);
    summary["removed"] = json!(removed);
  }
  if chat.shown_status() == Status::Working {
    summary["status"] = json!(ws_remote::status_name(Status::Working));
  }
}

/// A line for every conversation there is to follow, in no particular order.
fn listed(cx: &App) -> Vec<Value> {
  let mut threads: BTreeMap<String, (u64, bool, Value)> = BTreeMap::new();
  let memberships = host::memberships(cx);
  for (chat, project) in host::conversations(cx) {
    let shown = chat.read(cx);
    let conversation = &shown.conversation;
    // Set aside or never begun: neither is something to follow.
    if conversation.archived || conversation.items.is_empty() {
      continue;
    }
    let rank = (conversation.updated, !conversation.waiting.is_empty() || conversation.working);
    let known = threads.get(&conversation.id).is_some_and(|(updated, busy, _)| (*updated, *busy) >= rank);
    if !known {
      let mut summary = ws_remote::summary(conversation, &readable_title(&conversation.title), &project);
      told_status(shown, &mut summary);
      // The phone narrows the list to the profile picked on it.
      host::tag_profiles(&mut summary, &conversation.project, &memberships);
      threads.insert(conversation.id.clone(), (rank.0, rank.1, summary));
    }
  }
  threads.into_values().map(|(.., summary)| summary).collect()
}

/// The listed projects and the newest conversations.
fn overview(cx: &mut App) -> Value {
  let (threads, older) = ws_remote::first_page(listed(cx));
  let mut overview = ws_remote::overview(host::projects(cx), threads);
  // Named only when conversations are left out, which the phone then asks for a page at a time.
  if let Some(older) = older {
    overview["older"] = json!(older);
  }
  // The phone picks a profile from these and narrows its lists to the projects and conversations of that one.
  let memberships = host::memberships(cx);
  for project in overview["projects"].as_array_mut().into_iter().flatten() {
    let listing = project["path"].as_str().and_then(|path| memberships.get(std::path::Path::new(path))).cloned();
    project["profiles"] = json!(listing.unwrap_or_default());
  }
  overview["profiles"] = json!(crate::remote_summary::profiles(cx));
  overview["profile"] = json!(crate::profiles::profile_list(cx).last);
  // The phone offers what the running extensions add.
  overview["extensions"] = json!(crate::extensions::active_ids(cx));
  overview
}

/// Runs one request of a phone.
fn run(method: Method, cx: &mut App) -> Result<Value, String> {
  let done = json!({});
  match method {
    Method::Overview => Ok(overview(cx)),
    Method::Threads { before } => ws_remote::older_threads(listed(cx), &before).ok_or_else(|| tr("remoteGone").to_string()),
    // Older entries are looked at, not read anew: the conversation stays unseen or seen as it was.
    Method::Entries { thread, at, mark, before, limit } => {
      let chat = host::find(&thread, cx)?.0;
      Ok(ws_remote::entries(&chat.read(cx).conversation, at, &mark, before, limit))
    }
    Method::ToolOutput { thread, position, mark, offset } => {
      let chat = host::find(&thread, cx)?.0;
      ws_remote::tool_output(&chat.read(cx).conversation, position, &mark, offset).ok_or_else(|| tr("remoteGone").to_string())
    }
    Method::Thread { thread } | Method::Watch { thread } => {
      let (chat, project) = host::find(&thread, cx)?;
      chat.update(cx, |chat, cx| chat.remote_seen(cx));
      let chat = chat.read(cx);
      let title = readable_title(&chat.conversation.title);
      let mut detail = ws_remote::detail(&chat.conversation, &title, &chat.later.texts(), &project);
      told_status(chat, &mut detail["summary"]);
      // Named, so that the phone can change one of them; an earlier phone reads the plain texts beside this.
      detail["queue"] = json!(chat.later.entries());
      if chat.conversation.archived {
        detail["summary"]["archived"] = true.into();
      }
      Ok(detail)
    }
    Method::Send { thread, text } => {
      let text = written(text)?;
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_send(text, cx)).map(|()| done)
    }
    Method::Input { thread, request } => host::find(&thread, cx)?.0.read(cx).remote_input(&request),
    Method::Answer { thread, request, decision, revision } => {
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_answer(&request, decision, revision.as_deref(), cx)).map(|()| done)
    }
    Method::Reply { thread, request, answers } => {
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_reply(&request, &answers, cx)).map(|()| done)
    }
    method @ (Method::Organize { .. }
    | Method::EditQueued { .. }
    | Method::CancelQueued { .. }
    | Method::Regenerate { .. }
    | Method::Branch { .. }
    | Method::Lineage { .. }) => crate::remote_threads::run(method, cx),
    Method::Tasks { before } => crate::remote_tasks::list(before.as_deref(), cx),
    Method::TaskMerge { thread, revision } => crate::remote_tasks::merge(&thread, &revision, cx),
    // Taken by `remote_views::job`, since both read the repository.
    Method::Worktrees { .. } | Method::TaskReview { .. } => Err(tr("remoteNoProject").to_string()),
    Method::ChangeSetting { profile, setting, value } => crate::remote_summary::change(profile.as_deref(), &setting, &value, cx),
    Method::TrustProject { project, full_access } => crate::remote_summary::trust(&project, full_access, cx),
    Method::BackupStatus => crate::remote_summary::backup(cx),
    Method::BackUpNow => crate::remote_summary::back_up_now(cx),
    Method::ToolServers { project } => crate::remote_tool_servers::list(&project, cx),
    Method::ChangeToolServer { project, revision, change } => crate::remote_tool_servers::change(&project, &revision, &change, cx),
    // Taken by `remote_views::job`, since it reads the repository.
    Method::Work { .. } => Err(tr("remoteGone").to_string()),
    // Taken by `remote_views::job`, since a look lists the system's processes.
    Method::Continuation { .. } => Err(tr("remoteGone").to_string()),
    // Taken by `remote_views::job`, since it reads every transcript.
    Method::FindThreads { .. } => Err(tr("remoteGone").to_string()),
    Method::Stop { thread } => host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_stop(cx)).map(|()| done),
    Method::Favorite { project, favorite } => remote_projects::favorite(&project, favorite, cx).map(|()| done),
    Method::OpenProject { project } => remote_projects::open(&project, cx).map(|()| done),
    Method::CloneProject { destination, url, task, profile } => remote_projects::clone(&destination, &url, task, profile, cx),
    Method::CreateProject { destination, name, task, template, profile } => remote_projects::create(&destination, name, template, task, profile, cx),
    Method::ImportProject { path, profile } => remote_projects::import(&path, profile.as_deref(), cx),
    Method::CancelTask { task } => remote_projects::cancel(&task, cx).map(|()| done),
    Method::RunAction { project, name, command } => remote_projects::run_action(&project, &name, &command, cx).map(|()| done),
    Method::StopAction { project, name } => remote_projects::stop_action(&project, &name, cx).map(|()| done),
    Method::Debug { project, action } => crate::remote_debug::debug(&project, &action, cx),
    Method::TrustList => Ok(crate::remote_admin::trust_list(cx)),
    Method::Distrust { project } => crate::remote_admin::distrust(&project, cx),
    Method::Environment { project, action } => crate::remote_admin::environment(&project, &action, cx),
    Method::Profiles { action } => crate::remote_admin::profiles(&action, cx),
    Method::WorkspaceExport => crate::remote_admin::export_workspace(cx),
    Method::WorkspaceImport { text } => crate::remote_admin::import_workspace(&text, cx),
    Method::HostingAccounts { action } => crate::remote_accounts::hosting(&action, cx),
    Method::AgentAccounts { action } => crate::remote_accounts::agents(&action, cx),
    Method::ComputerTerminal { action } => crate::remote_accounts::terminal(&action, cx),
    Method::Spotify { action } => crate::remote_accounts::spotify(&action, cx),
    Method::RunningCommands => Ok(crate::remote_tools::running(cx)),
    Method::StopCommand { terminal, force } => crate::remote_tools::stop(terminal, force, cx),
    Method::Notices => Ok(crate::remote_tools::notices()),
    Method::DismissNotice { time, message } => Ok(crate::remote_tools::dismiss_notice(time, message)),
    Method::Feedback => crate::remote_tools::feedback(),
    Method::RunTest { project, file, name, line } => remote_projects::run_test(&project, &file, &name, line, cx).map(|()| done),
    // Taken by `remote_views::job`, since both read the disk.
    Method::Projects
    | Method::Actions { .. }
    | Method::ProjectTests { .. }
    | Method::Packages { .. }
    | Method::Snippets { .. }
    | Method::Secrets { .. }
    | Method::Skills
    | Method::Storage { .. }
    | Method::Backup { .. }
    | Method::DeviceSetup { .. }
    | Method::Design { .. } => Err(tr("remoteNoProject").to_string()),
    // Taken by `remote_views::job` too; one of them reads a project's tasks.
    Method::Shells { .. } | Method::OpenShell { .. } | Method::CloseShell { .. } | Method::ShellInput { .. } | Method::Console { .. } => {
      Err(tr("remoteNoTerminal").to_string())
    }
    Method::Terminals { project } => remote_views::terminals(&project, cx),
    Method::Screen { project, terminal } => remote_views::screen(&project, &terminal, cx),
    Method::Automations => Ok(remote_automations::list(cx)),
    Method::SaveAutomation { automation, draft } => remote_automations::save(automation, draft, cx),
    Method::SwitchAutomation { automation, enabled } => remote_automations::switch(&automation, enabled, cx),
    Method::RunAutomation { automation } => remote_automations::run(&automation, cx),
    Method::DeleteAutomation { automation } => remote_automations::delete(&automation, cx),
    Method::Toggle { extension, enabled } => crate::extensions::switch(&extension, enabled, cx).map(|_| done),
    // Taken by `remote_views::job` before this is reached.
    Method::Extensions { .. }
    | Method::Notes { .. }
    | Method::Note { .. }
    | Method::CreateNote { .. }
    | Method::EditNote { .. }
    | Method::PinNote { .. }
    | Method::DeleteNote { .. } => Err(tr("remoteNoFile").to_string()),
    Method::FindFiles { .. }
    | Method::Folder { .. }
    | Method::File { .. }
    | Method::Attachment { .. }
    | Method::Buffer { .. }
    | Method::Save { .. }
    | Method::History { .. }
    | Method::Version { .. }
    | Method::Search { .. }
    | Method::ReplacePreview { .. }
    | Method::Replace { .. }
    | Method::PlanChange { .. }
    | Method::ChangeFile { .. }
    | Method::Git { .. }
    | Method::Repository { .. }
    | Method::GitStatus { .. }
    | Method::GitDiff { .. }
    | Method::GitStage { .. }
    | Method::GitRun { .. }
    | Method::GitTask { .. }
    | Method::Usage { .. }
    | Method::Settings { .. } => Err(tr("remoteNoFile").to_string()),
    Method::Pulls { .. }
    | Method::PullDraft { .. }
    | Method::OpenPull { .. }
    | Method::Pull { .. }
    | Method::PullDiff { .. }
    | Method::PullReview { .. }
    | Method::MergePull { .. }
    | Method::Runs { .. }
    | Method::RunJobs { .. }
    | Method::JobLog { .. }
    | Method::RerunRun { .. }
    | Method::Repositories
    | Method::Issues { .. }
    | Method::Issue { .. }
    | Method::CreateIssue { .. }
    | Method::EditIssue { .. }
    | Method::CommentIssue { .. }
    | Method::SetIssueState { .. } => Err(tr("remoteNoProject").to_string()),
    // Taken by `remote_language::job`, since a server takes long.
    Method::Language { .. } | Method::ApplyEdit { .. } => Err(tr("remoteNoFile").to_string()),
    // Taken by `remote_views::job` as well, since the tools of a device take long.
    Method::Devices | Method::Device { .. } | Method::Frame { .. } | Method::Touch { .. } => Err(tr("remoteNoDevices").to_string()),
    method @ (Method::PushRegister { .. } | Method::PushRevoke { .. } | Method::PushEvent { .. }) => crate::remote_push::run(method, cx),
    // Taken by `remote_browser` before this is reached.
    Method::BrowserTabs | Method::Browser { .. } | Method::BrowserFrame { .. } | Method::BrowserInput { .. } => Err(tr("remoteNoTab").to_string()),
    // The server answers the first two itself and a picture is taken before this is reached.
    Method::Previews | Method::Tunnel { .. } | Method::Attach { .. } => Err(tr("remoteNoFile").to_string()),
    // Taken by `remote_uploads` before this is reached.
    Method::UploadBegin { .. } | Method::UploadChunk { .. } | Method::UploadCancel { .. } | Method::Submit { .. } => {
      Err(tr("remoteNoFile").to_string())
    }
    // What the phone offers to pick from is read from the window that would start the conversation.
    Method::Composer { thread } => host::composer(&thread, cx),
    Method::Choose { thread, model, effort, mode } => {
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_choose(model, effort, mode, cx)).map(|()| done)
    }
    Method::StartOptions { project } => host::start_options(&project, cx).map(|options| json!(options)),
    Method::Start { project, text, choice } => {
      let text = written(text)?;
      let id = host::start_chosen(project, text, choice, cx)?;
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
