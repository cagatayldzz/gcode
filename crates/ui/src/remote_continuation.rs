//! A paired phone moving one conversation between the chat and a terminal. While the terminal the computer started for it
//! runs, it is the only writer: the chat takes no message, here or from a phone. What the terminal runs ends with the app, so
//! what is held is kept in memory only.

use crate::{
  chat::Chat, host, remote_terminals::allowed, remote_views::Job, remote_work::in_window, strings::tr, terminal::Terminal, workspace::shell_id,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};
use ws_remote::{continuation_answer, continuation_revision, terminal_blocked, Blocked, ChatFacts, ContinuationAction, Holder};

/// How long the system may take to list its processes.
const PROCESS_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The terminal a conversation was handed to, and the project whose terminals it is one of.
struct Hold {
  terminal: WeakEntity<Terminal>,
  project: String,
}

/// The conversations that are in a terminal, by id, for every window of the app.
#[derive(Default)]
struct Holds(HashMap<String, Hold>);

impl Global for Holds {}

/// The running terminal that holds a conversation, with its project. A closed or ended one holds nothing.
fn holder(thread: &str, cx: &App) -> Option<(Entity<Terminal>, String)> {
  let hold = cx.try_global::<Holds>()?.0.get(thread)?;
  let terminal = hold.terminal.upgrade().filter(|terminal| !terminal.read(cx).has_exited())?;
  Some((terminal, hold.project.clone()))
}

/// Whether a conversation goes on in a terminal now, so that the chat must not write to its session.
pub(crate) fn held(thread: &str, cx: &App) -> bool {
  holder(thread, cx).is_some()
}

/// The words for why a conversation cannot change hands.
fn words(reason: Blocked) -> String {
  tr(match reason {
    Blocked::Unsupported => "continuationUnsupported",
    Blocked::NoSession => "continuationNoSession",
    Blocked::TerminalsOff => "remoteTerminalsOff",
    Blocked::Unlisted => "continuationUnlisted",
    Blocked::Busy => "remoteBusy",
    Blocked::Elsewhere => "remoteElsewhere",
    Blocked::NeedsPermission => "remoteNeedsPermission",
    Blocked::NotReady => "continuationNotReady",
    Blocked::Ambiguous => "continuationAmbiguous",
    Blocked::OtherProcess => "continuationOtherProcess",
    Blocked::TerminalBusy => "continuationTerminalBusy",
    Blocked::TerminalUnknown => "continuationTerminalUnknown",
  })
  .to_string()
}

/// What a look at one conversation found.
struct Seen {
  chat: Entity<Chat>,
  /// The assistant's name as the phone shows it.
  assistant: String,
  session: Option<String>,
  holder: Holder,
  /// Why it cannot change hands now.
  blocked: Option<Blocked>,
  /// What the revision of a change is made of.
  stamp: String,
}

// Turning a look into an answer.
impl Seen {
  /// The answer for the phone.
  fn answer(&self) -> Value {
    let message = self.blocked.map(words).unwrap_or_default();
    continuation_answer(&self.assistant, &self.holder, self.blocked.map(|reason| (reason, message.as_str())), &self.stamp)
  }

  /// Refuses a change the phone did not agree to as it stands now.
  fn agreed(&self, revision: &str) -> Result<(), String> {
    if let Some(reason) = self.blocked {
      return Err(words(reason));
    }
    if continuation_revision(&self.stamp) != revision {
      return Err(tr("remoteStale").to_string());
    }
    Ok(())
  }
}

/// Looks at where a conversation is and what stands in the way of moving it.
fn seen(thread: &str, cx: &mut App) -> Result<Seen, String> {
  let (chat, _) = host::find(thread, cx)?;
  let conversation = &chat.read(cx).conversation;
  let (id, session, project) = (conversation.id.clone(), conversation.session.clone(), conversation.project.clone());
  let stamp = format!("{id}:{}:{}:{}", session.as_deref().unwrap_or_default(), conversation.updated, conversation.items.len());
  let assistant = chat.read(cx).assistant(cx).map_or_else(|| conversation.assistant.clone(), |assistant| assistant.name.clone());
  if let Some((terminal, project)) = holder(&id, cx) {
    let shown = terminal.read(cx);
    // Codex names a pending approval in its title; a program that reports nothing is not ended from here.
    let asking = shown.title().contains("Action Required");
    let blocked = terminal_blocked(allowed(cx), shown.reported_work(), asking);
    let stamp = format!("terminal:{id}:{}", shell_id(&terminal));
    let holder = Holder::Terminal { project, terminal: shell_id(&terminal) };
    return Ok(Seen { chat, assistant, session, holder, blocked, stamp });
  }
  let shared_session = session.is_some()
    && host::conversations(cx).iter().any(|(other, _)| {
      let other = &other.read(cx).conversation;
      other.id != id && other.session == session
    });
  let allowed = allowed(cx);
  let facts = in_window(thread, cx, |this, chat, _, cx| {
    let shown = chat.read(cx);
    let conversation = &shown.conversation;
    let supported = shown.assistant(cx).and_then(|assistant| ws_conversation::provider(&assistant.id)).is_some_and(|provider| {
      // Asked with a made-up name, so that a program without a session yet is not taken for one that cannot resume.
      let opening = ws_conversation::Opening { folder: &conversation.folder, project: &conversation.project, session: None };
      provider.terminal_arguments("session", Vec::new(), &opening).is_some()
    });
    let aside = conversation.open_branch().is_some_and(|branch| branch.aside);
    Ok(ChatFacts {
      supported,
      session: conversation.session.is_some(),
      allowed,
      listed: this.remote_projects().iter().any(|(path, _)| Path::new(path) == project),
      busy: shown.continuation_busy() || this.remote_branch_busy(&conversation.id, cx),
      elsewhere: shown.open_elsewhere()
        || shown.relay_folder(cx).is_some_and(|folder| shown.process_id().is_none() && ws_conversation::busy_elsewhere(&folder)),
      needs_permission: shown.permission_needed(cx).is_some(),
      ready: conversation.folder.is_dir() && !aside && this.resume_account(&chat, cx).is_ok(),
      shared_session,
    })
  })?;
  Ok(Seen { chat, assistant, session, holder: Holder::Chat, blocked: facts.blocked(), stamp })
}

/// Where the terminal of a conversation is, as a change answers it.
fn placed(terminal: &Entity<Terminal>, project: &str) -> Value {
  json!({ "terminal": { "project": project, "id": shell_id(terminal) } })
}

/// Moves a conversation to a terminal. Asked again once it is there, it names that terminal and starts nothing.
fn to_terminal(thread: &str, revision: &str, cx: &mut App) -> Result<Value, String> {
  if let Some((terminal, project)) = holder(thread, cx) {
    return Ok(placed(&terminal, &project));
  }
  let found = seen(thread, cx)?;
  found.agreed(revision)?;
  let project = found.chat.read(cx).conversation.project.to_string_lossy().into_owned();
  let terminal = in_window(thread, cx, |this, chat, window, cx| this.start_continuation(&chat, window, cx))?;
  let answer = placed(&terminal, &project);
  cx.default_global::<Holds>().0.insert(thread.to_string(), Hold { terminal: terminal.downgrade(), project });
  Ok(answer)
}

/// Ends the program in the conversation's terminal and closes it. Asked again once that is done, it does nothing.
fn to_chat(thread: &str, revision: &str, cx: &mut App) -> Result<Value, String> {
  let Some((terminal, project)) = holder(thread, cx) else { return Ok(json!({})) };
  seen(thread, cx)?.agreed(revision)?;
  // The program ends first: nothing may still write when the chat takes over.
  terminal.read(cx).terminate().map_err(|error| error.to_string())?;
  for (window, workspace) in host::windows(cx) {
    if workspace.read(cx).remote_terminals(Path::new(&project)).contains(&terminal) {
      let terminal = terminal.clone();
      let _ = window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.close_pane(terminal, window, cx)));
    }
  }
  cx.default_global::<Holds>().0.remove(thread);
  Ok(json!({}))
}

/// The conversation that was handed to a terminal. Any other terminal's conversation cannot be told apart from another of the
/// same program, so it is said to be unknown rather than guessed.
fn find(project: &str, terminal: &str, cx: &App) -> Value {
  let found = cx
    .try_global::<Holds>()
    .and_then(|holds| holds.0.keys().find(|thread| holder(thread, cx).is_some_and(|(held, of)| of == project && shell_id(&held) == terminal)));
  match found {
    Some(thread) => json!({ "thread": thread }),
    None => json!({ "thread": null, "reason": { "code": "unidentified", "message": tr("continuationUnidentified") } }),
  }
}

/// The work that answers one request about where a conversation goes on.
pub(crate) fn job(action: &ContinuationAction, cx: &mut App) -> Result<Job, String> {
  let answer = match action {
    ContinuationAction::Find { project, terminal } => find(project, terminal, cx),
    ContinuationAction::ToTerminal { thread, revision } => to_terminal(thread, revision, cx)?,
    ContinuationAction::ToChat { thread, revision } => to_chat(thread, revision, cx)?,
    ContinuationAction::Look { thread } => {
      let mut found = seen(thread, cx)?;
      let session = found.session.clone().filter(|_| found.holder == Holder::Chat && found.blocked.is_none());
      // The system's processes are listed off the interface thread.
      return Ok(Box::new(move || {
        let in_use = session.is_some_and(|session| {
          let invocation = ws_process::Invocation::new("/bin/ps").args(["-axo", "command="]).timeout(PROCESS_LIMIT);
          ws_process::run(&invocation, None).is_ok_and(|done| ws_remote::session_in_use(&done.stdout, &session))
        });
        if in_use {
          found.blocked = Some(Blocked::OtherProcess);
        }
        Ok(found.answer())
      }));
    }
  };
  Ok(Box::new(move || Ok(answer)))
}
