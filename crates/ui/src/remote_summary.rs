//! What the paired phone is told about the computer itself: the usage of a profile's accounts and its settings. Looking at
//! another profile on the phone changes nothing on the computer. `ws_remote` defines what is sent; nothing else of the
//! preferences leaves the computer. A few settings can be changed, once the user has switched that on.

use crate::backup_service::BackupService;
use crate::host;
use crate::profiles::profile_list;
use crate::remote::RemoteAccess;
use crate::remote_views::Job;
use crate::settings::Store;
use crate::strings::tr;
use crate::usage_window::{now, Answer, DAYS};
use crate::workspace::{RemoteUsage, Workspace};
use gpui_kit::*;
use jiff::tz::TimeZone;
use serde_json::{json, Value};
use std::{
  collections::HashMap,
  path::PathBuf,
  time::{Duration, Instant},
};
use ws_language::ADAPTERS;
use ws_remote::{
  AccountUsage, AssistantSettings, AssistantTotals, GeneralSettings, LanguageStatus, LimitState, ProfileEntry, SettingsSummary, Totals, UsageSummary,
};
use ws_storage::{Health, KeepAwake, Preferences};

/// One change to the preferences.
type Change = Box<dyn FnOnce(&mut Preferences)>;

/// How long the last question about the limits stands before a phone's look asks again.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// When each profile's assistants were last asked for a phone. A phone looks again while it waits for an answer, and asking
/// anew each time would end the question that is under way.
#[derive(Default)]
struct Asked(HashMap<String, Instant>);

impl Global for Asked {}

/// Every profile, and whether it has a window that can be read.
pub(crate) fn profiles(cx: &mut App) -> Vec<ProfileEntry> {
  let open: Vec<String> = host::windows(cx).into_iter().map(|(_, workspace)| workspace.read(cx).profile().id.clone()).collect();
  let listed = profile_list(cx).profiles.into_iter();
  listed.map(|profile| ProfileEntry { open: open.contains(&profile.id), id: profile.id, name: profile.name }).collect()
}

/// The window of the named profile; without a name, of the one used last, else of any open one.
fn window_of(profile: Option<&str>, cx: &mut App) -> Result<(Entity<Workspace>, ProfileEntry), String> {
  let wanted = profile.map_or_else(|| profile_list(cx).last, str::to_owned);
  let mut windows = host::windows(cx);
  let at = windows.iter().position(|(_, workspace)| workspace.read(cx).profile().id == wanted);
  // A profile the phone named is never answered with another one's figures.
  let at = at.or_else(|| (profile.is_none() && !windows.is_empty()).then_some(0));
  let Some(at) = at else { return Err(tr("remoteNoProfile").to_string()) };
  let (_, workspace) = windows.swap_remove(at);
  let shown = workspace.read(cx).profile();
  let entry = ProfileEntry { id: shown.id.clone(), name: shown.name.clone(), open: true };
  Ok((workspace, entry))
}

/// The work that answers a look at a profile's usage over the last `days`.
pub(crate) fn usage(profile: Option<&str>, days: u32, cx: &mut App) -> Result<Job, String> {
  // The periods of the desktop's page, which the logs are kept for.
  if !DAYS.contains(&(days as usize)) {
    return Err(tr("remoteNoPeriod").to_string());
  }
  let (workspace, profile) = window_of(profile, cx)?;
  let asked = cx.default_global::<Asked>().0.get(&profile.id).is_some_and(|at| at.elapsed() < ASK_AGAIN);
  if !asked {
    cx.default_global::<Asked>().0.insert(profile.id.clone(), Instant::now());
    workspace.update(cx, |workspace, cx| workspace.remote_ask_usage(cx));
  }
  let RemoteUsage { accounts, homes, logs } = workspace.read(cx).remote_usage(cx);
  let to = now();
  let accounts: Vec<_> = accounts
    .into_iter()
    .map(|(assistant, answer, chosen)| {
      let (limits, read, windows) = match answer {
        Some(Answer::Said(usage)) => (LimitState::Known, usage.read_at, ws_remote::limit_windows(&usage, to)),
        Some(Answer::Waiting) => (LimitState::Waiting, 0, Vec::new()),
        // A simulated run asks nobody, so there is nothing to wait for.
        Some(Answer::Silent) | None => (LimitState::Silent, 0, Vec::new()),
      };
      let id = assistant.account.as_ref().map_or_else(|| assistant.id.clone(), |account| format!("{}/{account}", assistant.id));
      let account = AccountUsage {
        id,
        assistant: assistant.name.to_string(),
        account: assistant.label.map_or_else(|| tr("commonBuiltIn").to_string(), |label| label.to_string()),
        chosen,
        limits,
        read,
        windows,
        totals: None,
      };
      ((assistant.agent, assistant.account), account)
    })
    .collect();
  // Reading the logs can take long the first time.
  Ok(Box::new(move || {
    let zone = TimeZone::system();
    let days_shown = days as usize;
    let folders: Vec<_> = homes.iter().map(|(agent, _, home)| (*agent, home.clone())).collect();
    let since = to.saturating_sub(DAYS[DAYS.len() - 1] as u64 * 86_400);
    // Read for the longest period, as the desktop's page does, so that the shared cache serves both.
    let scanned = {
      let mut cache = logs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      ws_conversation::scan_homes(&folders, since, &mut cache)
    };
    // The app's background requests keep no log; its own record adds them, as on the desktop's page.
    let calls = ws_conversation::Ledger::in_folder(&ws_storage::data_dir()).calls();
    let mut all = scanned.concat();
    ws_conversation::add_calls(&mut all, &calls, since);
    let report = ws_conversation::period_report(&all, days_shown, to, &zone);
    let assistants = report.agents.iter().map(|(agent, sum)| {
      let named = accounts.iter().find(|((of, _), _)| of == agent).map(|(_, account)| account.assistant.clone());
      AssistantTotals { name: named.unwrap_or_else(|| agent.0.to_string()), totals: Totals::from(sum) }
    });
    let assistants = assistants.collect();
    let accounts = accounts.into_iter().map(|((agent, id), mut account)| {
      let of = |home: &&(ws_conversation::Agent, Option<String>, PathBuf)| home.0 == agent && home.1 == id;
      // Without the folder there are no logs to add up, which is not the same as nothing used.
      account.totals = homes.iter().position(|home| of(&home) && home.2.is_dir()).map(|at| {
        let mut entries = scanned[at].clone();
        let mine: Vec<_> = calls.iter().filter(|call| call.agent == agent.0 && call.account == id).cloned().collect();
        ws_conversation::add_calls(&mut entries, &mine, since);
        let own = ws_conversation::period_report(&entries, days_shown, to, &zone);
        Totals::from(&own.total)
      });
      account
    });
    Ok(ws_remote::encoded(&UsageSummary {
      profile,
      days,
      from: ws_conversation::period_start(days_shown, to, &zone),
      to,
      total: (!homes.is_empty()).then(|| Totals::from(&report.total)),
      assistants,
      accounts: accounts.collect(),
    }))
  }) as Job)
}

/// Changes one setting of a profile. Only the names listed here are taken: what would give an assistant or a program more
/// rights, such as the permission mode, is chosen at the computer.
pub(crate) fn change(profile: Option<&str>, setting: &str, value: &Value, cx: &mut App) -> Result<Value, String> {
  let allowed = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::settings_allowed);
  if !allowed {
    return Err(tr("remoteSettingsOff").to_string());
  }
  // Merging by itself publishes work, which has a switch of its own.
  if setting == "merge_after_turn" && !cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::merge_allowed) {
    return Err(tr("remoteMergeOff").to_string());
  }
  let (workspace, _) = window_of(profile, cx)?;
  let unknown = || tr("remoteSettingUnknown").to_string();
  let store = Store(workspace.read(cx).settings_model());
  // The sign-in new conversations of an assistant use: the assistant's id, and an added account's after a slash.
  if setting == "account" {
    let (agent, account) =
      value.as_str().map(|id| id.split_once('/').map_or((id, None), |(agent, account)| (agent, Some(account)))).ok_or_else(unknown)?;
    let agents = store.preferences(cx).agents;
    let known = crate::assistants::configured(&agents).iter().any(|assistant| assistant.id == agent);
    // An account that was removed meanwhile, or belongs to another assistant, is not chosen.
    if !known || account.is_some_and(|id| agents.account(id).is_none_or(|account| account.agent != agent)) {
      return Err(unknown());
    }
    crate::agent_accounts::use_for_new(&store, agent.to_string(), account.map(str::to_owned), cx);
    return Ok(json!({}));
  }
  // A language server is switched on or off; which program it is stays the computer's choice.
  if let Some(family) = setting.strip_prefix("language:") {
    let on = value.as_bool().ok_or_else(unknown)?;
    let family = ADAPTERS.iter().find(|adapter| adapter.family == family).ok_or_else(unknown)?.family;
    store.update(cx, |preferences| {
      preferences.enabled_language_servers.retain(|name| name != family);
      if on {
        preferences.enabled_language_servers.push(family.to_owned());
      }
    });
    return Ok(json!({}));
  }
  // The choices about backups live in their own file, which the backup service reads each time.
  if let Some(name) = setting.strip_prefix("backup_") {
    let data = ws_storage::data_dir();
    let mut settings = ws_storage::BackupSettings::load(&data);
    if name == "interval" {
      settings.interval = match value.as_str() {
        Some("off") => None,
        Some("daily") => Some(ws_storage::Interval::Daily),
        Some("weekly") => Some(ws_storage::Interval::Weekly),
        _ => return Err(unknown()),
      };
    } else {
      let on = value.as_bool().ok_or_else(unknown)?;
      match name {
        "on_quit" => settings.on_quit = on,
        "after_changes" => settings.after_changes = on,
        "remind" => settings.remind = on,
        _ => return Err(unknown()),
      }
    }
    settings.save(&data).map_err(|error| error.to_string())?;
    return Ok(json!({}));
  }
  let change: Change = match setting {
    "keep_awake" => {
      let name = value.as_str().filter(|name| ["off", "agent", "on"].contains(name)).ok_or_else(unknown)?;
      let keep = KeepAwake::from_name(name);
      Box::new(move |preferences| preferences.keep_awake = keep)
    }
    "cap_turn" | "cap_thread" | "cap_workflow" => {
      let tokens = value.as_u64().ok_or_else(unknown)?;
      let field: fn(&mut Preferences) -> &mut u64 = match setting {
        "cap_turn" => |preferences| &mut preferences.cap_turn,
        "cap_thread" => |preferences| &mut preferences.cap_thread,
        _ => |preferences| &mut preferences.cap_workflow,
      };
      Box::new(move |preferences| *field(preferences) = tokens)
    }
    _ => {
      let on = value.as_bool().ok_or_else(unknown)?;
      let field: fn(&mut Preferences) -> &mut bool = match setting {
        "check_updates" => |preferences| &mut preferences.check_updates,
        "check_usage" => |preferences| &mut preferences.check_usage,
        "auto_save" => |preferences| &mut preferences.auto_save,
        "confirm_quit" => |preferences| &mut preferences.confirm_quit,
        "shell_integration" => |preferences| &mut preferences.shell_integration,
        "persistent_terminals" => |preferences| &mut preferences.persistent_terminals,
        "branch_after_turn" => |preferences| &mut preferences.branch_after_turn,
        "merge_after_turn" => |preferences| &mut preferences.merge_after_turn,
        "comment_on_issues" => |preferences| &mut preferences.comment_on_issues,
        "verify_issues" => |preferences| &mut preferences.verify_issues,
        _ => return Err(unknown()),
      };
      Box::new(move |preferences| *field(preferences) = on)
    }
  };
  store.update(cx, change);
  // The computer is held awake, or let go, by the new choice at once.
  cx.defer(crate::keep_awake::refresh);
  Ok(json!({}))
}

/// Trusts a listed project, and with `full_access` also confirms full access for it, which is otherwise asked at the computer.
pub(crate) fn trust(project: &str, full_access: bool, cx: &mut App) -> Result<Value, String> {
  if !cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::phones_trusted) {
    return Err(tr("remoteTrustOff").to_string());
  }
  crate::remote_views::listed(project, cx)?;
  let workspace = host::windows(cx)
    .into_iter()
    .map(|(_, workspace)| workspace)
    .find(|workspace| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project))
    .ok_or_else(|| tr("remoteNoProject").to_string())?;
  let key = crate::trust_gate::key(std::path::Path::new(project));
  let settings = workspace.read(cx).remote_settings().clone();
  settings
    .update(cx, |model, cx| {
      model.change_trust(
        |trust| {
          trust.trust(&key);
          if full_access {
            trust.confirm_full_access(&key);
          }
        },
        cx,
      )
    })
    .map_err(|_| tr("remoteNoTrustSave").to_string())?;
  Ok(json!({}))
}

/// How the backups stand. The reason of a failure can name folders of the computer, so only its kind is said.
pub(crate) fn backup(cx: &mut App) -> Result<Value, String> {
  let service = BackupService::global(cx).ok_or_else(|| tr("remoteNoBackup").to_string())?;
  let service = service.read(cx);
  let (health, days) = match service.health() {
    Health::Fine => ("fine", None),
    Health::Missing => ("missing", None),
    Health::Stale(days) => ("stale", Some(*days)),
    Health::Failed(_) => ("failed", None),
  };
  let settings = ws_storage::BackupSettings::load(&ws_storage::data_dir());
  let interval = match settings.interval {
    None => "off",
    Some(ws_storage::Interval::Daily) => "daily",
    Some(ws_storage::Interval::Weekly) => "weekly",
  };
  Ok(json!({
    "health": health,
    "days": days,
    "running": service.running(),
    "interval": interval,
    "on_quit": settings.on_quit,
    "after_changes": settings.after_changes,
    "remind": settings.remind,
  }))
}

/// Starts a backup as the button of the computer does; one that is under way is left to finish.
pub(crate) fn back_up_now(cx: &mut App) -> Result<Value, String> {
  let service = BackupService::global(cx).ok_or_else(|| tr("remoteNoBackup").to_string())?;
  service.update(cx, |service, cx| service.back_up_now(cx));
  Ok(json!({}))
}

/// The work that answers a look at the settings in force for a profile.
pub(crate) fn settings(profile: Option<&str>, cx: &mut App) -> Result<Job, String> {
  let (workspace, profile) = window_of(profile, cx)?;
  let profiles = profiles(cx);
  let editable = cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::settings_allowed);
  let workspace = workspace.read(cx);
  let running = workspace.running_language_servers(cx);
  let preferences = workspace.remote_preferences(cx);
  let agents = &preferences.agents;
  let chosen = crate::assistants::chosen(agents).map(|(assistant, _)| assistant);
  let mode = chosen.as_ref().and_then(|assistant| crate::assistants::default_mode(assistant, agents).map(|at| assistant.modes[at].name.clone()));
  let assistant = AssistantSettings { name: chosen.map(|assistant| assistant.name), conversations: agents.chat, mode, plan: agents.plan };
  let general = GeneralSettings {
    check_updates: preferences.check_updates,
    auto_save: preferences.auto_save,
    confirm_quit: preferences.confirm_quit,
    keep_awake: preferences.keep_awake.name(),
    persistent_terminals: preferences.persistent_terminals,
    shell_integration: preferences.shell_integration,
    branch_after_turn: preferences.branch_after_turn,
    merge_after_turn: preferences.merge_after_turn,
    comment_on_issues: preferences.comment_on_issues,
    verify_issues: preferences.verify_issues,
    cap_turn: preferences.cap_turn,
    cap_thread: preferences.cap_thread,
    cap_workflow: preferences.cap_workflow,
  };
  let servers = crate::editor::problems::server_settings(preferences);
  let enabled = preferences.enabled_language_servers.clone();
  // Looking for the programs reads the disk.
  Ok(Box::new(move || {
    let languages = ADAPTERS.iter().map(|adapter| {
      let found = ws_language::installed_program(adapter.family, &servers).is_some();
      LanguageStatus {
        family: adapter.family,
        name: adapter.label,
        enabled: enabled.iter().any(|family| family == adapter.family),
        // A project may bring its own TypeScript server, so its absence here says little.
        program: match found {
          true => "found",
          false if adapter.family == "typescript" => "project",
          false => "missing",
        },
        chosen: servers.programs.contains_key(adapter.family),
        running: running.iter().filter(|(_, family)| *family == adapter.family).count(),
      }
    });
    let languages = languages.collect();
    Ok(ws_remote::encoded(&SettingsSummary { profiles, profile: profile.id, assistant, general, languages, editable }))
  }) as Job)
}
