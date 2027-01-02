//! What a paired phone does to organize conversations: pin and archive them, change what waits in their queue, ask a message
//! again, branch a new one off, search all of them and follow where one came from. Everything goes through the same conversation
//! the windows show, so both sides read one state.

use crate::{chat::Chat, host, mentions::readable_title, remote_views::Job, strings::tr, strings::trf};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::{collections::BTreeMap, collections::HashMap, sync::Arc};
use ws_conversation::{Conversation, Item};
use ws_remote::Method;

/// The most conversations one search or one list of branches answers with; the rest is told as left out.
const FOUND: usize = 50;

/// The lowercased transcripts that were searched, by conversation id, each with the state it was made from, so that typing on
/// the phone does not build them again. The work of matching them runs off the interface thread.
#[derive(Default)]
struct Searched(HashMap<String, (Stamp, Arc<String>)>);

impl Global for Searched {}

/// Tells that a transcript changed: the number of its entries and the time of the latest activity.
type Stamp = (usize, u64);

/// Answers a request that changes or reads how conversations are organized; search has a job of its own.
pub(crate) fn run(method: Method, cx: &mut App) -> Result<Value, String> {
  let done = json!({});
  match method {
    Method::Organize { thread, pinned, archived } => {
      let chat = host::find(&thread, cx)?.0;
      chat.update(cx, |chat, cx| {
        if let Some(pinned) = pinned {
          chat.set_pinned(pinned, cx);
        }
        if let Some(archived) = archived {
          chat.set_archived(archived, cx);
        }
      });
      Ok(done)
    }
    Method::EditQueued { thread, message, text } => {
      let text = text.trim().to_string();
      if text.is_empty() {
        return Err(tr("remoteEmpty").to_string());
      }
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.edit_queued(&message, text, cx)).map(|()| done)
    }
    Method::CancelQueued { thread, message } => host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.cancel_queued(&message, cx)).map(|()| done),
    Method::Regenerate { thread, position, at } => {
      host::find(&thread, cx)?.0.update(cx, |chat, cx| chat.remote_regenerate(position, at, cx)).map(|()| done)
    }
    Method::Branch { thread, text } => branch(&thread, &text, cx),
    Method::Lineage { thread } => lineage(&thread, cx),
    _ => Err(tr("remoteGone").to_string()),
  }
}

/// Starts a new conversation that refers to another one, as *Branch in new thread* does. The assistant is handed what was said
/// there as a reference; no session is forked and the original is not touched.
fn branch(thread: &str, text: &str, cx: &mut App) -> Result<Value, String> {
  let text = text.trim();
  if text.is_empty() {
    return Err(tr("remoteEmpty").to_string());
  }
  let chat = host::find(thread, cx)?.0;
  let conversation = &chat.read(cx).conversation;
  let project = conversation.project.to_string_lossy().into_owned();
  let message = format!("{}\n\n{text}", trf("chatsContinueThread", &[&conversation.id]));
  let id = host::start(project, message, cx)?;
  Ok(json!({ "thread": id }))
}

/// One conversation per id, the copy that changed last when several windows hold it.
fn distinct(cx: &App) -> BTreeMap<String, (Entity<Chat>, String)> {
  let mut all: BTreeMap<String, (Entity<Chat>, String)> = BTreeMap::new();
  for (chat, project) in host::conversations(cx) {
    let conversation = &chat.read(cx).conversation;
    // One that never began is nothing to find.
    if conversation.items.is_empty() {
      continue;
    }
    let newer = all.get(&conversation.id).is_none_or(|(known, _)| known.read(cx).conversation.updated < conversation.updated);
    if newer {
      all.insert(conversation.id.clone(), (chat, project));
    }
  }
  all
}

/// The line of a found or related conversation, shaped like the phone's list.
fn line(conversation: &Conversation, project: &str, memberships: &BTreeMap<PathBuf, Vec<String>>) -> Value {
  let mut summary = ws_remote::summary(conversation, &readable_title(&conversation.title), project);
  summary["archived"] = conversation.archived.into();
  host::tag_profiles(&mut summary, &conversation.project, memberships);
  summary
}

/// What a search looks through for one conversation: the text made of it, or the conversation to make it of.
enum Said {
  Text(Arc<String>),
  Unread(Box<Conversation>),
}

/// The work of a search over every conversation, by title, project and what was said. Without words it lists the archived ones.
pub(crate) fn find(query: &str, archived: bool, cx: &mut App) -> Result<Job, String> {
  let wanted = query.trim().to_lowercase();
  let mut searched = std::mem::take(&mut cx.default_global::<Searched>().0);
  let mut candidates: Vec<(u64, Value, String, Said)> = Vec::new();
  let memberships = host::memberships(cx);
  for (id, (chat, project)) in distinct(cx) {
    let conversation = &chat.read(cx).conversation;
    // Words are looked for everywhere unless archived ones were left out; without words only the archive is listed.
    if (conversation.archived && !archived) || (wanted.is_empty() && !conversation.archived) {
      continue;
    }
    let said = if wanted.is_empty() {
      Said::Text(Arc::default())
    } else if conversation.items.is_loaded() {
      let stamp = (conversation.items.len(), conversation.updated);
      let kept = searched.entry(id).or_default();
      if kept.0 != stamp {
        *kept = (stamp, Arc::new(conversation.search_text()));
      }
      Said::Text(kept.1.clone())
    } else {
      // A history on disk is read by the job, off the interface thread, and not kept; the copy of one costs nothing.
      searched.remove(&id);
      Said::Unread(Box::new(conversation.clone()))
    };
    let named = format!("{}\n{project}", readable_title(&conversation.title));
    candidates.push((conversation.updated, line(conversation, &project, &memberships), named, said));
  }
  cx.default_global::<Searched>().0 = searched;
  Ok(Box::new(move || {
    candidates.retain(|(_, _, named, said)| {
      wanted.is_empty()
        || named.to_lowercase().contains(&wanted)
        || match said {
          Said::Text(text) => text.contains(&wanted),
          Said::Unread(conversation) => conversation.search_text().contains(&wanted),
        }
    });
    candidates.sort_by_key(|(updated, ..)| std::cmp::Reverse(*updated));
    let more = candidates.len() > FOUND;
    let threads: Vec<Value> = candidates.into_iter().take(FOUND).map(|(_, summary, ..)| summary).collect();
    Ok(json!({ "threads": threads, "more": more }))
  }))
}

/// The conversation this one came from: the one whose assistant opened it, else one its first message refers to on its first
/// line, which is how a branch is written.
fn parent_of(conversation: &Conversation, known: &BTreeMap<String, (Entity<Chat>, String)>) -> Option<String> {
  if let Some(parent) = &conversation.started_by {
    return Some(parent.clone());
  }
  let first = conversation.items.opening().iter().find_map(|item| match item {
    Item::User { text, .. } => text.lines().next(),
    _ => None,
  })?;
  let mut named = ws_conversation::referenced_ids(first).into_iter();
  named.find(|id| *id != conversation.id && known.contains_key(*id)).map(str::to_string)
}

/// Where a conversation came from and what was branched off it, with where it works and the session its assistant goes on with.
fn lineage(thread: &str, cx: &mut App) -> Result<Value, String> {
  let all = distinct(cx);
  let memberships = host::memberships(cx);
  let (chat, _) = all.get(thread).ok_or_else(|| tr("remoteGone").to_string())?;
  let conversation = &chat.read(cx).conversation;
  let parent =
    parent_of(conversation, &all).and_then(|id| all.get(&id)).map(|(chat, project)| line(&chat.read(cx).conversation, project, &memberships));
  let mut children: Vec<(u64, Value)> = all
    .values()
    .map(|(chat, project)| (&chat.read(cx).conversation, project))
    .filter(|(other, _)| parent_of(other, &all).as_deref() == Some(thread))
    .map(|(other, project)| (other.updated, line(other, project, &memberships)))
    .collect();
  children.sort_by_key(|(updated, _)| std::cmp::Reverse(*updated));
  let more = children.len() > FOUND;
  let children: Vec<Value> = children.into_iter().take(FOUND).map(|(_, line)| line).collect();
  // The folder is named, not located: the phone needs to tell a worktree apart, not to reach it.
  let worktree =
    (conversation.folder != conversation.project).then(|| conversation.folder.file_name().map(|name| name.to_string_lossy().into_owned())).flatten();
  Ok(json!({ "parent": parent, "children": children, "more": more, "worktree": worktree, "session": conversation.session }))
}
