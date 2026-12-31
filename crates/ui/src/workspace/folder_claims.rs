//! Tells apart what the conversations that share a folder change in it. After each tool call of any of them the folder is looked at,
//! and the difference goes to the conversation that made the call; at the end of its turn that is what its branch gets.

use super::*;
use crate::chat::Chat;
use futures::{channel::mpsc, StreamExt as _};
use ws_conversation::{Reach, TurnFile};

/// What happened in a conversation, in the order it happened in the folder.
enum Step {
  /// A turn began. While no tool of another conversation runs, what nobody has taken yet was not made by any of them.
  Began {
    quiet: bool,
  },
  /// A tool finished that may have changed files, in the turn named by the second field.
  Changed(Reach, Option<u64>),
  Ended,
  /// The app moves work out of or into the folder, in line with the tools so that none is given that change.
  Move {
    work: Box<dyn FnOnce() -> Result<ws_git::MovedWork, String> + Send>,
    done: MoveDone,
  },
}

/// What takes the result of a move on the interface thread.
type MoveDone = Box<dyn FnOnce(&mut Workspace, Result<ws_git::MovedWork, String>, &mut Window, &mut Context<Workspace>)>;

/// The line of steps in one folder and the task that works it off. One after the other, since each look builds on the one before.
pub(super) struct FolderClaims {
  steps: mpsc::UnboundedSender<(WeakEntity<Chat>, Step)>,
  _worker: Task<()>,
}

// Taking in steps and giving the conversations their changes.
impl Workspace {
  /// A turn of the conversation began.
  pub(super) fn turn_began(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let folder = chat.read(cx).conversation.folder.clone();
    // Another conversation that is only thinking changes nothing, and leftovers must not go to the first command of this one.
    let quiet = !self.another_tool_runs(chat, &folder, cx);
    self.add_step(folder, chat.downgrade(), Step::Began { quiet }, window, cx);
  }

  /// A tool of the conversation finished that may have changed files.
  pub(super) fn tool_finished(&mut self, chat: &Entity<Chat>, reach: Reach, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &chat.read(cx).conversation;
    // The turn is noted now: the folder is looked at later, when a queued message may have begun the next one.
    let (folder, turn) = (conversation.folder.clone(), conversation.current_turn());
    // A command names no file, so what another conversation's running tool wrote would be taken for its own. The changes are left
    // until that tool finishes. This is asked now, since the other one may have finished by the time the folder is looked at.
    if reach == Reach::Folder && self.another_tool_runs(chat, &folder, cx) {
      return;
    }
    self.add_step(folder, chat.downgrade(), Step::Changed(reach, turn), window, cx);
  }

  /// Whether a conversation other than `chat` runs a tool in `folder` that may be changing files.
  fn another_tool_runs(&self, chat: &Entity<Chat>, folder: &Path, cx: &App) -> bool {
    self.chats.iter().filter(|other| *other != chat).any(|other| {
      let other = &other.read(cx).conversation;
      other.working && other.folder == folder && other.changing_files()
    })
  }

  /// A turn of the conversation ended. Its work is committed once the changes of its last tools are known.
  pub(super) fn turn_ended(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let folder = chat.read(cx).conversation.folder.clone();
    self.add_step(folder, chat.downgrade(), Step::Ended, window, cx);
  }

  /// Changes files of `folder` in the background and hands the result to `done`.
  pub(super) fn move_in_folder(
    &mut self,
    folder: PathBuf,
    work: impl FnOnce() -> Result<ws_git::MovedWork, String> + Send + 'static,
    done: impl FnOnce(&mut Self, Result<ws_git::MovedWork, String>, &mut Window, &mut Context<Self>) + 'static,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    // A move belongs to the folder and to no conversation in particular.
    self.add_step(folder, WeakEntity::new_invalid(), Step::Move { work: Box::new(work), done: Box::new(done) }, window, cx);
  }

  /// Puts a step in the line of its folder, which is made with the first one.
  fn add_step(&mut self, folder: PathBuf, chat: WeakEntity<Chat>, step: Step, window: &mut Window, cx: &mut Context<Self>) {
    let claims = self.folder_claims.entry(folder.clone()).or_insert_with(|| {
      let (steps, mut line) = mpsc::unbounded::<(WeakEntity<Chat>, Step)>();
      let _worker = cx.spawn_in(window, async move |this, cx| {
        let mut watch: Option<ws_git::FolderWatch> = None;
        while let Some((chat, step)) = line.next().await {
          let (reach, turn) = match step {
            Step::Began { quiet } => {
              if quiet || watch.is_none() {
                watch = begin(&folder, cx).await;
              }
              continue;
            }
            Step::Ended => {
              // A command may have written its removed files again after the last look, so that is checked before the commit.
              if let Some(mut looking) = watch.take() {
                let look = cx.background_executor().spawn(async move {
                  if let Err(error) = looking.look_for_restored() {
                    ws_activity::error("git", || format!("the folder could not be looked at after a turn: {error}"));
                  }
                  looking
                });
                let mut looked = look.await;
                retract(&this, &folder, &mut looked, cx);
                watch = Some(looked);
              }
              let _ = this.update_in(cx, |this, window, cx| {
                if let Some(chat) = chat.upgrade() {
                  this.branch_turn(chat, window, cx);
                }
              });
              continue;
            }
            Step::Move { work, done } => {
              let mut looking = watch.take();
              let moved = cx.background_executor().spawn(async move {
                let result = work();
                // A watch that cannot take the change in is dropped, and the next turn starts a new one.
                if let (Ok(moved), Some(watched)) = (&result, &mut looking) {
                  if let Err(error) = watched.forget(&moved.files) {
                    ws_activity::error("git", || format!("the folder could not be looked at after a move: {error}"));
                    looking = None;
                  }
                }
                (looking, result)
              });
              let (looked, result) = moved.await;
              watch = looked;
              let _ = this.update_in(cx, |this, window, cx| done(this, result, window, cx));
              continue;
            }
            Step::Changed(reach, turn) => (reach, turn),
          };
          let Some(mut looking) = watch.take() else {
            // Without an earlier look nothing can be told apart.
            unclear(&chat, &reach, cx);
            watch = begin(&folder, cx).await;
            continue;
          };
          let place = reach.clone();
          let look = cx.background_executor().spawn(async move {
            let parts = match &reach {
              Reach::File(file) => looking.claim(Some(file)),
              Reach::Folder => looking.claim(None),
            };
            (looking, parts)
          });
          let (mut looked, parts) = look.await;
          retract(&this, &folder, &mut looked, cx);
          match parts {
            Ok(parts) => {
              if !parts.is_empty() {
                let root = looked.root().to_path_buf();
                let stale = chat.update(cx, |chat, cx| chat.claim(turn, &root, parts, cx)).unwrap_or_default();
                // The panel's diff lists only the conversation's files, which this may have added to.
                let _ = this.update(cx, |this, cx| {
                  this.reload_side_diff(cx);
                });
                if let (Some(turn), false) = (turn, stale.is_empty()) {
                  let counted = count_lines(root, stale, cx).await;
                  let _ = chat.update(cx, |chat, cx| chat.set_line_counts(turn, &counted, cx));
                }
              }
              watch = Some(looked);
            }
            Err(error) => {
              ws_activity::error("git", || format!("the changes of a tool could not be read: {error}"));
              unclear(&chat, &place, cx);
              watch = begin(&folder, cx).await;
            }
          }
        }
      });
      FolderClaims { steps, _worker }
    });
    // The line ends only with the window.
    let _ = claims.steps.unbounded_send((chat, step));
  }
}

/// Has every conversation of the folder let go of removals that turned out to be passing: the removal and the return of a file
/// can have gone to different ones.
fn retract(this: &WeakEntity<Workspace>, folder: &Path, watch: &mut ws_git::FolderWatch, cx: &mut AsyncWindowContext) {
  let removals = watch.take_restored();
  if removals.is_empty() {
    return;
  }
  let root = watch.root().to_path_buf();
  let _ = this.update(cx, |this, cx| {
    for chat in this.chats.iter().filter(|chat| chat.read(cx).conversation.folder == folder).cloned().collect::<Vec<_>>() {
      chat.update(cx, |chat, cx| chat.retract_removals(&root, &removals, cx));
    }
    this.reload_side_diff(cx);
  });
}

/// Counts the added and removed lines of changed files, off the interface thread. A file that cannot be counted stays at zero.
async fn count_lines(root: PathBuf, mut files: Vec<TurnFile>, cx: &mut AsyncWindowContext) -> Vec<TurnFile> {
  let counting = cx.background_executor().spawn(async move {
    for file in &mut files {
      match ws_git::version_line_counts(&root, file.before.as_deref(), file.after.as_deref()) {
        Ok((added, removed)) => (file.added, file.removed) = (added, removed),
        Err(error) => ws_activity::error("git", || format!("the lines of a changed file could not be counted: {error}")),
      }
    }
    files
  });
  counting.await
}

/// Notes that the changes a tool made in the file it named are not known, so that later ones are not taken for all of them.
fn unclear(chat: &WeakEntity<Chat>, reach: &Reach, cx: &mut AsyncWindowContext) {
  if let Reach::File(file) = reach {
    let _ = chat.update(cx, |chat, _| chat.unclear.push(file.clone()));
  }
}

/// Looks at a folder for the first time, off the interface thread; `None` outside a repository.
async fn begin(folder: &Path, cx: &mut AsyncWindowContext) -> Option<ws_git::FolderWatch> {
  let folder = folder.to_owned();
  cx.background_executor().spawn(async move { ws_git::FolderWatch::begin(&folder).ok() }).await
}
