//! The limit on idle assistants across every window. A resting assistant only saves the time to start the next one, so the app
//! keeps those of the most recently used conversations and ends the others. An assistant at work is never counted or ended.

use crate::chat::Chat;
use gpui_kit::*;
use std::time::Duration;

/// The most idle assistants kept. Each holds 130–210 MB and another starts in under 0.2 s (see `docs/workspace.md`).
pub const WARM_LIMIT: usize = 3;

/// The most memory idle assistants and what they started may hold together, for those that grew large. The most recently used one
/// is kept whatever it holds, so that the conversation the user is in does not restart after every turn.
pub const WARM_BUDGET: u64 = 1 << 30;

/// How long an assistant is kept after its last turn. Each process holds a few hundred megabytes; the next message starts
/// another one, which goes on with the same session.
pub const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Replaces [`IDLE_LIMIT`] while it is set. Tests set a short one, since moving their clock runs every repeating timer on the way.
pub struct IdleLimit(pub Duration);

impl Global for IdleLimit {}

/// How many assistants to end, given what each idle one holds, the least recently used first.
pub fn excess(memory: &[u64]) -> usize {
  let mut ended = memory.len().saturating_sub(WARM_LIMIT);
  while memory.len() - ended > 1 && memory[ended..].iter().sum::<u64>() > WARM_BUDGET {
    ended += 1;
  }
  ended
}

/// The conversations whose assistants rest, the least recently used first.
#[derive(Default)]
struct WarmSessions {
  resting: Vec<WeakEntity<Chat>>,
  /// The running measurement; a newer one replaces it, since it covers the same assistants and more.
  _measure: Option<Task<()>>,
}

impl Global for WarmSessions {}

/// Takes in an assistant that came to rest, and ends those beyond the limits. No conversation may be in an update when this is
/// called, since each listed one is read.
pub(crate) fn rested(chat: WeakEntity<Chat>, cx: &mut App) {
  let sessions = cx.default_global::<WarmSessions>();
  sessions.resting.retain(|other| *other != chat);
  sessions.resting.push(chat);
  // The count needs no measurement, so it is applied at once.
  let resting = eligible(cx);
  let kept = end_oldest(&resting, resting.len().saturating_sub(WARM_LIMIT), cx);
  let processes: Vec<u32> = kept.iter().filter_map(|chat| chat.read(cx).process_id()).collect();
  // Asking the system for sizes takes a moment, so it happens off the interface thread.
  let measure = cx.spawn(async move |cx| {
    let ids = processes.clone();
    let sizes = cx.background_spawn(async move { ws_process::tree_memory(&ids) }).await;
    cx.update(|cx| {
      // Looked at again: a conversation may have started to work or been used meanwhile.
      let resting = eligible(cx);
      let memory: Vec<u64> = resting
        .iter()
        .map(|chat| {
          let id = chat.read(cx).process_id();
          processes.iter().position(|process| Some(*process) == id).map_or(0, |at| sizes[at])
        })
        .collect();
      end_oldest(&resting, excess(&memory), cx);
    });
  });
  cx.default_global::<WarmSessions>()._measure = Some(measure);
}

/// Counts a conversation that is opened again as the most recently used one.
pub(crate) fn visited(chat: &WeakEntity<Chat>, cx: &mut App) {
  let resting = &mut cx.default_global::<WarmSessions>().resting;
  if let Some(at) = resting.iter().position(|other| other == chat) {
    let chat = resting.remove(at);
    resting.push(chat);
  }
}

/// The listed conversations whose assistant may be ended now; the rest leave the list until they rest again.
fn eligible(cx: &mut App) -> Vec<Entity<Chat>> {
  let listed = std::mem::take(&mut cx.default_global::<WarmSessions>().resting);
  let chats: Vec<Entity<Chat>> = listed.iter().filter_map(WeakEntity::upgrade).filter(|chat| chat.read(cx).is_resting()).collect();
  cx.default_global::<WarmSessions>().resting = chats.iter().map(Entity::downgrade).collect();
  chats
}

/// Ends the assistants of the first `count` conversations and returns the others.
fn end_oldest(chats: &[Entity<Chat>], count: usize, cx: &mut App) -> Vec<Entity<Chat>> {
  for chat in &chats[..count] {
    chat.update(cx, |chat, _| chat.end_resting());
  }
  chats[count..].to_vec()
}
