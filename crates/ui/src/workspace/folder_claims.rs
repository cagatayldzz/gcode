//! Tells apart what the conversations that share a folder change in it. After each tool call of any of them the folder is looked at,
//! and the difference goes to the conversation that made the call; at the end of its turn that is what its branch gets.

use super::*;
use crate::chat::Chat;
use futures::{channel::mpsc, StreamExt as _};
use ws_conversation::Reach;

/// What happened in a conversation, in the order it happened in the folder.
enum Step {
  /// A turn began. Without another conversation at work, what changed since the last one was made by hand.
  Began {
    alone: bool,
  },
  /// A tool finished that may have changed files.
  Changed(Reach),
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
    let alone = !self.chats.iter().filter(|other| *other != chat).any(|other| {
      let other = &other.read(cx).conversation;
      other.working && other.folder == folder
    });
    self.add_step(folder, chat.downgrade(), Step::Began { alone }, window, cx);
  }

  /// A tool of the conversation finished that may have changed files.
  pub(super) fn tool_finished(&mut self, chat: &Entity<Chat>, reach: Reach, window: &mut Window, cx: &mut Context<Self>) {
    let folder = chat.read(cx).conversation.folder.clone();
    self.add_step(folder, chat.downgrade(), Step::Changed(reach), window, cx);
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
          let reach = match step {
            Step::Began { alone } => {
              if alone || watch.is_none() {
                watch = begin(&folder, cx).await;
              }
              continue;
            }
            Step::Ended => {
              let _ = this.update_in(cx, |this, window, cx| {
                if let Some(chat) = chat.upgrade() {
                  // A tool that wrote unwatched has not led to a name yet; without the commit of each turn it is shown from here.
                  this.keep_branch_names(cx);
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
            Step::Changed(reach) => reach,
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
          let (looked, parts) = look.await;
          match parts {
            Ok(parts) => {
              if !parts.is_empty() {
                let _ = chat.update(cx, |chat, cx| chat.claim(looked.root(), parts, cx));
                // The first change of code is where a conversation gets its branch name.
                let _ = this.update(cx, |this, cx| this.keep_branch_names(cx));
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
