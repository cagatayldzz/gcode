//! What the paired phone is told about the computer itself: the usage of a profile's accounts and its settings. Both are read
//! only, so looking at another profile on the phone changes nothing on the computer. `ws_remote` defines what is sent; nothing
//! else of the preferences leaves the computer.

use crate::host;
use crate::profiles::profile_list;
use crate::remote_views::Job;
use crate::strings::tr;
use crate::usage_window::{now, Answer, DAYS};
use crate::workspace::{RemoteUsage, Workspace};
use gpui_kit::*;
use jiff::tz::TimeZone;
use std::{
  collections::HashMap,
  path::PathBuf,
  time::{Duration, Instant},
};
use ws_language::ADAPTERS;
use ws_remote::{
  AccountUsage, AssistantSettings, AssistantTotals, GeneralSettings, LanguageStatus, LimitState, ProfileEntry, SettingsSummary, Totals, UsageSummary,
};

/// How long the last question about the limits stands before a phone's look asks again.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// When each profile's assistants were last asked for a phone. A phone looks again while it waits for an answer, and asking
/// anew each time would end the question that is under way.
#[derive(Default)]
struct Asked(HashMap<String, Instant>);

impl Global for Asked {}

/// Every profile, and whether it has a window that can be read.
fn profiles(cx: &mut App) -> Vec<ProfileEntry> {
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

/// The work that answers a look at the settings in force for a profile.
pub(crate) fn settings(profile: Option<&str>, cx: &mut App) -> Result<Job, String> {
  let (workspace, profile) = window_of(profile, cx)?;
  let profiles = profiles(cx);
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
    Ok(ws_remote::encoded(&SettingsSummary { profiles, profile: profile.id, assistant, general, languages }))
  }) as Job)
}
