//! The files a paired phone attaches to a message. The pieces are written by `ws-remote` off the interface thread; this module
//! names the folders, and puts a message that claims them into its conversation.

use crate::chat::with_attachments;
use crate::host;
use crate::remote_views::{self, Job};
use crate::strings::tr;
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  path::{Path, PathBuf},
  sync::mpsc::Sender,
};
use ws_remote::{Claimed, Method, Place, StartChoice, ATTACHMENT_LIMIT};

/// Where uploads wait for their message. A development build has its own, so that starting it removes none of a release's.
pub(crate) fn folder() -> PathBuf {
  ws_storage::data_dir().join(if cfg!(debug_assertions) { "phone-uploads-dev" } else { "phone-uploads" })
}

/// The work of a request about an upload; `None` for any other request.
pub(crate) fn job(method: &Method) -> Option<Result<Job, String>> {
  let folder = folder();
  let job: Job = match method.clone() {
    Method::UploadBegin { upload, name, size } => Box::new(move || ws_remote::begin_upload(&folder, &upload, &name, size)),
    Method::UploadChunk { upload, offset, data } => Box::new(move || ws_remote::append_upload(&folder, &upload, offset, &data)),
    Method::UploadCancel { upload } => Box::new(move || ws_remote::cancel_upload(&folder, &upload)),
    _ => return None,
  };
  Some(Ok(job))
}

/// Where a message with files goes and what it says.
pub(crate) struct Message {
  /// The conversation, or the project a new one starts in.
  pub place: Place,
  pub text: String,
  /// What a new conversation is started with; `None` takes the computer's settings.
  pub choice: Option<StartChoice>,
}

/// The disk work that yields the files of a message.
type Gather = Box<dyn FnOnce() -> Result<(Vec<PathBuf>, Claimed), String> + Send>;

/// Gathers the files of a message: the named ones of the place and the uploads, which are moved to the attachments. What is
/// looked up in the windows happens here; the returned work reads the disk.
fn gather(place: &Place, text: &str, uploads: Vec<String>, references: Vec<String>, cx: &App) -> Result<Gather, String> {
  if place.thread.is_some() == place.project.is_some() {
    return Err(tr("remoteNoProject").to_string());
  }
  if text.trim().is_empty() && uploads.is_empty() && references.is_empty() {
    return Err(tr("remoteEmpty").to_string());
  }
  if uploads.len() + references.len() > ATTACHMENT_LIMIT {
    return Err(tr("remoteTooManyFiles").to_string());
  }
  // Looked up first, so that nothing is moved for a conversation or project that is gone.
  let root = remote_views::root(place, cx)?;
  let (folder, attachments) = (folder(), ws_storage::data_dir().join("attachments"));
  Ok(Box::new(move || {
    let mut files = ws_remote::referenced_files(&root, &references)?;
    let claimed = ws_remote::claim_uploads(&folder, &uploads, &attachments)?;
    files.extend(claimed.files.iter().cloned());
    Ok((files, claimed))
  }))
}

/// Puts the message into its conversation. A refused one leaves the uploads waiting, so that the phone can try again.
fn deliver(message: Message, files: &[PathBuf], claimed: Claimed, cx: &mut App) -> Result<Value, String> {
  let Message { place, text, choice } = message;
  let sent = match (place.thread, place.project) {
    (Some(thread), _) => {
      host::find(&thread, cx).and_then(|(chat, _)| chat.update(cx, |chat, cx| chat.remote_files(&text, files, cx))).map(|()| json!({}))
    }
    (None, Some(project)) => {
      let words = with_attachments(text.trim().to_string(), files, Path::new(&project));
      host::start_chosen(project, words, choice, cx).map(|thread| json!({ "thread": thread }))
    }
    (None, None) => Err(tr("remoteNoProject").to_string()),
  };
  match sent {
    Ok(_) => claimed.keep(),
    Err(_) => claimed.undo(),
  }
  sent
}

/// Sends a message with attached files and answers the phone once it is delivered.
pub(crate) fn submit(message: Message, uploads: Vec<String>, references: Vec<String>, reply: Sender<Result<Value, String>>, cx: &mut App) {
  let work = match gather(&message.place, &message.text, uploads, references, cx) {
    Ok(work) => cx.background_executor().spawn(async move { work() }),
    Err(error) => {
      let _ = reply.send(Err(error));
      return;
    }
  };
  cx.spawn(async move |cx| {
    let gathered = work.await;
    let answer = cx.update(|cx| gathered.and_then(|(files, claimed)| deliver(message, &files, claimed, cx)));
    let _ = reply.send(answer);
  })
  .detach();
}

/// The same at once, for tests that need the answer.
pub(crate) fn submit_now(message: Message, uploads: Vec<String>, references: Vec<String>, cx: &mut App) -> Result<Value, String> {
  let (files, claimed) = gather(&message.place, &message.text, uploads, references, cx)?()?;
  deliver(message, &files, claimed, cx)
}
