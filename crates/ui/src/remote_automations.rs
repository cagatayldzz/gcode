//! The scheduled tasks as the paired phone manages them. They stay on the computer: the phone reads them, changes their words and
//! schedule, and asks for a run, which starts here as one of the Automations page would. Each profile has its own, so a request
//! goes to a window of the profile that has the automation or lists its project.

use crate::{
  agent_settings::update_agents,
  automations_page::{chat_agents, templates},
  host,
  settings::Store,
  strings::tr,
  workspace::Workspace,
};
use gpui_kit::*;
use serde_json::{json, Value};
use std::{
  collections::{BTreeMap, HashSet},
  path::PathBuf,
  time::{SystemTime, UNIX_EPOCH},
};
use ws_remote::AutomationDraft;
use ws_storage::{Automation, ScheduleError};

/// The id of the extension that switches automations on.
const EXTENSION: &str = "automations";

/// One window of a profile.
type Profile = (AnyWindowHandle, Entity<Workspace>);

/// The time since the epoch.
fn since_epoch() -> std::time::Duration {
  SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Whether the computer runs automations. While the extension is off they are kept and listed, and nothing changes or starts them.
fn on(cx: &App) -> bool {
  crate::extensions::is_active(EXTENSION, cx)
}

/// Refuses a change while the extension is off.
fn refuse_when_off(cx: &App) -> Result<(), String> {
  if on(cx) {
    Ok(())
  } else {
    Err(tr("remoteAutomationsOff").to_string())
  }
}

/// One window for each profile, since the windows of a profile share its settings.
fn profiles(cx: &App) -> Vec<Profile> {
  let mut seen = HashSet::new();
  host::windows(cx).into_iter().filter(|(_, workspace)| seen.insert(workspace.read(cx).settings_model().entity_id())).collect()
}

/// The settings of a profile's window.
fn store(profile: &Profile, cx: &App) -> Store {
  Store(profile.1.read(cx).settings_model())
}

/// The automation of this id and the profile that has it.
fn find(id: &str, cx: &App) -> Result<(Profile, Automation), String> {
  profiles(cx)
    .into_iter()
    .find_map(|profile| {
      let saved = store(&profile, cx).preferences(cx).agents.automations.into_iter().find(|automation| automation.id == id)?;
      Some((profile, saved))
    })
    .ok_or_else(|| tr("remoteNoAutomation").to_string())
}

/// The automations of every profile, with what the phone needs to write one.
pub(crate) fn list(cx: &App) -> Value {
  let now = since_epoch().as_secs();
  let projects = host::projects(cx);
  let conversations: HashSet<String> = host::conversations(cx).into_iter().map(|(chat, _)| chat.read(cx).conversation.id.clone()).collect();
  let mut agents = BTreeMap::new();
  let mut lines = Vec::new();
  for profile in profiles(cx) {
    let store = store(&profile, cx);
    agents.extend(chat_agents(&store, cx).into_iter().map(|assistant| (assistant.id, assistant.name)));
    for saved in store.preferences(cx).agents.automations {
      let project = projects.get(&*saved.project.to_string_lossy()).map_or(tr("autoProjectNotListed"), String::as_str);
      let agent = agents.get(&saved.agent).map_or(saved.agent.as_str(), |name| name.as_str());
      lines.push(ws_remote::automation(&saved, project, agent, now, |id| conversations.contains(id)));
    }
  }
  let templates =
    templates().into_iter().map(|template| json!({ "name": tr(&template.name), "every": template.every, "prompt": tr(&template.prompt) })).collect();
  let zone = jiff::tz::TimeZone::system().iana_name().unwrap_or_default().to_string();
  ws_remote::automations(on(cx), &zone, projects, agents, templates, lines)
}

/// Keeps what the phone's form holds, as a new automation or over the one of `id`.
pub(crate) fn save(id: Option<String>, draft: AutomationDraft, cx: &mut App) -> Result<Value, String> {
  refuse_when_off(cx)?;
  let (name, prompt) = (draft.name.trim().to_string(), draft.prompt.trim().to_string());
  if name.is_empty() || prompt.is_empty() {
    return Err(tr("autoGiveAutomationName").to_string());
  }
  let lists = |profile: &Profile, cx: &App| profile.1.read(cx).remote_projects().iter().any(|(path, _)| *path == draft.project);
  let now = since_epoch();
  let (profile, mut automation) = match &id {
    Some(id) => find(id, cx)?,
    None => {
      let profile = profiles(cx).into_iter().find(|profile| lists(profile, cx)).ok_or_else(|| tr("remoteNoProject").to_string())?;
      (profile, Automation { id: now.as_nanos().to_string(), enabled: true, ..Default::default() })
    }
  };
  // A phone never names a folder of its own. One that was saved and is no longer listed may stay.
  let project = PathBuf::from(&draft.project);
  if project != automation.project && !lists(&profile, cx) {
    return Err(tr("remoteNoProject").to_string());
  }
  let store = store(&profile, cx);
  if draft.agent != automation.agent && !chat_agents(&store, cx).iter().any(|assistant| assistant.id == draft.agent) {
    return Err(tr("remoteNoAssistant").to_string());
  }
  let schedule = draft.schedule().ok_or_else(|| tr("autoWriteTimeHours").to_string())?;
  automation.set_schedule(now.as_secs(), &schedule).map_err(|error| {
    match error {
      ScheduleError::Zone => tr("remoteNoTimeZone"),
      ScheduleError::Time => tr("autoWorkOutFirstFailed"),
    }
    .to_string()
  })?;
  // The models of one agent mean nothing to another.
  if automation.agent != draft.agent {
    // Models and accounts belong to one agent.
    (automation.model, automation.effort, automation.account) = (String::new(), String::new(), String::new());
  }
  (automation.name, automation.prompt, automation.project, automation.agent) = (name, prompt, project, draft.agent);
  automation.same_conversation &= !automation.once;
  // An edit calls off a waiting retry.
  automation.retry_at = 0;
  let saved = automation.id.clone();
  update_agents(&store, cx, |agents| match agents.automations.iter_mut().find(|other| other.id == automation.id) {
    Some(other) => *other = automation,
    None => agents.automations.push(automation),
  });
  Ok(json!({ "automation": saved }))
}

/// Pauses or resumes one.
pub(crate) fn switch(id: &str, enabled: bool, cx: &mut App) -> Result<Value, String> {
  refuse_when_off(cx)?;
  let (profile, automation) = find(id, cx)?;
  if automation.completed {
    return Err(tr("autoEditScheduleAgain").to_string());
  }
  let store = store(&profile, cx);
  update_agents(&store, cx, |agents| {
    agents.automations.iter_mut().filter(|other| other.id == id).for_each(|other| other.switch(enabled, since_epoch().as_secs()));
  });
  Ok(json!({}))
}

/// Removes one for good, as the Automations page does after asking. One that is already gone is removed as far as the phone is
/// concerned, so that asking again after a lost answer is no error.
pub(crate) fn delete(id: &str, cx: &mut App) -> Result<Value, String> {
  refuse_when_off(cx)?;
  let Ok((profile, _)) = find(id, cx) else { return Ok(json!({})) };
  let store = store(&profile, cx);
  // The deletion is noted with its time, so that another copy of the app does not bring the automation back.
  update_agents(&store, cx, |agents| agents.delete_automation(id, since_epoch().as_secs()));
  Ok(json!({}))
}

/// Starts one run now and names its conversation. What the computer shows is left as it is.
pub(crate) fn run(id: &str, cx: &mut App) -> Result<Value, String> {
  refuse_when_off(cx)?;
  let ((window, workspace), automation) = find(id, cx)?;
  let started = window.update(cx, |_, window, cx| {
    workspace.update(cx, |this, cx| {
      let chat = this.run_automation(automation, false, window, cx)?;
      let conversation = chat.read(cx).conversation.id.clone();
      Ok(json!({ "thread": conversation }))
    })
  });
  started.map_err(|_| tr("remoteNoAutomation").to_string())?
}
