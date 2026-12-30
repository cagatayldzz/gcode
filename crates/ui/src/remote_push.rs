//! Push to paired phones (`ws-push`): registers them, watches the conversations while any is registered and has the configured
//! sender deliver what is new. Without `push.json` naming a sender, no phone can register and nothing is looked at or sent.

use crate::remote::RemoteAccess;
use crate::{host, strings::tr};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  collections::BTreeMap,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use ws_conversation::Status;
use ws_push::{Config, Failure, Hub, Job, Link, Registration, Work, PUSH_CONFIG_FILE, PUSH_DEVICES_FILE};
use ws_remote::Method;

/// How often the conversations are looked at while a phone is registered.
const LOOK_PAUSE: Duration = Duration::from_secs(2);

/// The registered phones of the running application.
struct RemotePush(Hub);

impl Global for RemotePush {}

/// The registrations, read on first use.
fn hub(cx: &mut App) -> &mut Hub {
  if !cx.has_global::<RemotePush>() {
    cx.set_global(RemotePush(Hub::load(&ws_storage::data_file(&ws_storage::data_dir(), PUSH_DEVICES_FILE))));
  }
  &mut cx.global_mut::<RemotePush>().0
}

/// The sender the user named, if any.
fn config() -> Option<Config> {
  Config::load(&ws_storage::data_file(&ws_storage::data_dir(), PUSH_CONFIG_FILE))
}

/// The time in seconds since 1970.
fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Answers a phone's push requests.
pub(crate) fn run(method: Method, cx: &mut App) -> Result<Value, String> {
  match method {
    Method::PushRegister { device, token, environment, tag, activity } => {
      if config().is_none() {
        return Err(tr("remotePushNoSender").to_string());
      }
      let registration = Registration { device, token, environment, tag, activity };
      let hub = hub(cx);
      hub.register(registration, now()).map_err(|error| error.to_string())?;
      // The phone shows why the last delivery failed, if it did.
      Ok(json!({ "problem": hub.problem() }))
    }
    Method::PushRevoke { device } => hub(cx).revoke(&device).map(|()| json!({})).map_err(|error| error.to_string()),
    Method::PushEvent { event } => {
      let target = hub(cx).target(&event).ok_or_else(|| tr("remoteGone").to_string())?;
      Ok(json!({ "thread": target.thread, "request": target.request, "waits": target.waits }))
    }
    _ => Err(tr("remoteGone").to_string()),
  }
}

/// Drops every registration, when phones are unpaired or mobile access is switched off.
pub(crate) fn forget_all(cx: &mut App) {
  if let Err(error) = hub(cx).revoke_all() {
    crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
  }
}

/// What of every conversation decides whether there is something to tell. Each window holds its own copy, and the one at work
/// on it counts.
fn work(cx: &App) -> Vec<Work> {
  let mut all: BTreeMap<String, Work> = BTreeMap::new();
  for (chat, _) in host::conversations(cx) {
    let shown = chat.read(cx);
    let conversation = &shown.conversation;
    if conversation.archived || conversation.items.is_empty() {
      continue;
    }
    let found = Work {
      thread: conversation.id.clone(),
      waiting: conversation.waiting.iter().map(|request| request.id.clone()).collect(),
      unseen: conversation.unseen,
      working: shown.shown_status() == Status::Working || conversation.working,
      updated: conversation.updated,
    };
    let busier = |other: &Work| (!other.waiting.is_empty(), other.working, other.updated);
    if all.get(&found.thread).is_none_or(|known| busier(known) < busier(&found)) {
      all.insert(found.thread.clone(), found);
    }
  }
  all.into_values().collect()
}

/// Looks at the conversations and asks the sender for what follows, one round after the other, for as long as the app runs.
pub(crate) fn start(cx: &mut App) {
  // The refusal that was last said, so that one that goes on is not said again at every try.
  let mut said = None;
  cx.spawn(async move |cx| loop {
    cx.background_executor().timer(LOOK_PAUSE).await;
    let jobs = cx.update(|cx| {
      let serving = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::serving);
      if hub(cx).is_idle() {
        hub(cx).pause();
        return Vec::new();
      }
      // Switched off, only what was revoked is still told to the sender.
      if serving {
        let work = work(cx);
        hub(cx).observe(&work, now());
      } else {
        hub(cx).pause();
      }
      let mut jobs = hub(cx).jobs(now());
      jobs.retain(|job| serving || matches!(job, Job::Delete { .. }));
      jobs
    });
    if jobs.is_empty() {
      continue;
    }
    // The network is used off the interface thread.
    let results = cx.background_executor().spawn(async move { deliver(jobs) }).await;
    cx.update(|cx| {
      for (job, result) in results {
        let result_ok = result.is_ok();
        let problem = match &result {
          Err(Failure::Refused(reason)) => Some(reason.clone()),
          _ => None,
        };
        if let Err(error) = hub(cx).done(&job, result, now()) {
          crate::failures::save_failed(tr("remoteTheSettings"), error, cx);
        }
        // A refusal is something the user has to set right, such as a wrong key; a sender that is away is not.
        match problem {
          Some(problem) if said.as_ref() != Some(&problem) => {
            said = Some(problem.clone());
            crate::failures::report(problem, cx);
          }
          Some(_) => {}
          None if result_ok => said = None,
          None => {}
        }
      }
    });
  })
  .detach();
}

/// Asks the sender to do each job, and stops at the first sign that it is away, so that nothing waits on it job after job.
fn deliver(jobs: Vec<Job>) -> Vec<(Job, Result<(), Failure>)> {
  let Some(link) = config().map(Link::new) else { return Vec::new() };
  let mut results = Vec::new();
  for job in jobs {
    let result = link.run(&job);
    let away = matches!(result, Err(Failure::Temporary(_)));
    results.push((job, result));
    if away {
      break;
    }
  }
  results
}
