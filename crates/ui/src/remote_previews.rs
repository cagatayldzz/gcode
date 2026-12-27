//! The development servers offered to the paired phone and the picture it sends back. Only the servers switched on in
//! Settings → Mobile can be reached, and the list lives with the running mobile service: nothing is kept between launches.

use crate::host;
use crate::remote::RemoteAccess;
use gpui_kit::*;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf, sync::mpsc::Sender};

/// The local servers found by the last look, each with its port and what it is called.
#[derive(Default)]
struct Found(BTreeMap<u16, String>);

impl Global for Found {}

/// A server the settings page lists.
pub(crate) struct Listed {
  pub port: u16,
  pub name: SharedString,
  pub shared: bool,
}

/// The servers to show: those found running and those shared, so that a share can be ended after its server stopped.
pub(crate) fn listed(cx: &App) -> Vec<Listed> {
  let mut servers: BTreeMap<u16, (String, bool)> = cx.try_global::<Found>().map_or_else(BTreeMap::new, |found| {
    let unshared = |(port, name): (&u16, &String)| (*port, (name.clone(), false));
    found.0.iter().map(unshared).collect()
  });
  if let Some(previews) = cx.try_global::<RemoteAccess>().and_then(RemoteAccess::previews) {
    for (port, name) in previews.shared() {
      servers.insert(port, (name, true));
    }
  }
  servers.into_iter().map(|(port, (name, shared))| Listed { port, name: name.into(), shared }).collect()
}

/// Shares a server with the paired phone or ends the share, which closes what the phone has open to it.
pub(crate) fn share(port: u16, name: &str, on: bool, cx: &mut App) {
  let Some(previews) = cx.try_global::<RemoteAccess>().and_then(RemoteAccess::previews) else { return };
  if on {
    previews.share(port, name.to_string());
  } else {
    previews.revoke(port);
  }
  cx.refresh_windows();
}

/// Looks for the servers this app's programs run in the listed projects. The look runs programs, so it is done off the
/// interface thread.
pub(crate) fn look(cx: &mut App) {
  let projects = host::projects(cx);
  let work = cx.background_executor().spawn(async move {
    let mut found = BTreeMap::new();
    for (path, project) in projects {
      for server in ws_process::listening(&PathBuf::from(path)) {
        found.insert(server.port, format!("{} · {project}", server.program));
      }
    }
    found
  });
  cx.spawn(async move |cx| {
    let found = work.await;
    cx.update(|cx| {
      cx.set_global(Found(found));
      cx.refresh_windows();
    });
  })
  .detach();
}

/// Writes the picture the phone sent and then puts the message with it into the conversation.
pub(crate) fn attach(thread: String, text: String, image: String, reply: Sender<Result<Value, String>>, cx: &mut App) {
  // Looked up first, so that nothing is written for a conversation that is gone.
  if let Err(error) = host::find(&thread, cx) {
    let _ = reply.send(Err(error));
    return;
  }
  let folder = ws_storage::data_dir().join("attachments");
  let work = cx.background_executor().spawn(async move { ws_remote::save_picture(&folder, &image) });
  cx.spawn(async move |cx| {
    let saved = work.await.map_err(|error| error.to_string());
    let answer = cx.update(|cx| {
      let file = saved?;
      let sent = host::find(&thread, cx).and_then(|(chat, _)| chat.update(cx, |chat, cx| chat.remote_attach(&text, file.clone(), cx)));
      // A picture that reached no conversation is not kept.
      if sent.is_err() {
        let _ = std::fs::remove_file(&file);
      }
      sent.map(|()| json!({}))
    });
    let _ = reply.send(answer);
  })
  .detach();
}
