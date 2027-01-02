//! Accounts and devices as a paired phone sets them up: Git hosting and assistant sign-ins, simulators and emulators, the
//! computer's own terminal where those ask their questions, and the Spotify player. Anything that adds or removes needs the
//! user's trust in paired phones.

use crate::{
  host,
  remote::RemoteAccess,
  remote_views::Job,
  settings::Store,
  strings::{tr, trf},
  workspace::Workspace,
};
use gpui_kit::*;
use serde_json::{json, Value};
use ws_hosting::{Account, Connection, Provider, TokenStore as _};
use ws_remote::{AgentAccountAction, ComputerTerminalAction, DeviceSetupAction, HostingAccountAction, SpotifyAction};

/// How a connection that a phone asked for stands.
#[derive(Default)]
struct Connecting {
  busy: bool,
  problem: Option<String>,
}

impl Global for Connecting {}

/// Refuses what only a trusted phone may do.
fn trusted(cx: &App) -> Result<(), String> {
  if cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::phones_trusted) {
    Ok(())
  } else {
    Err(tr("remoteTrustOff").to_string())
  }
}

/// The window that answers for the computer.
fn front(cx: &App) -> Result<(AnyWindowHandle, Entity<Workspace>), String> {
  host::windows(cx).into_iter().next().ok_or_else(|| tr("remoteNoProject").to_string())
}

/// Lists the hosting accounts, or connects or disconnects one. A connection is checked with the service in the background; the
/// list says how it went.
pub(crate) fn hosting(action: &HostingAccountAction, cx: &mut App) -> Result<Value, String> {
  let (_, workspace) = front(cx)?;
  let settings = workspace.read(cx).settings_model();
  match action {
    HostingAccountAction::List => {}
    HostingAccountAction::Disconnect { key } => {
      trusted(cx)?;
      settings.update(cx, |model, cx| {
        let keychain = model.accounts.keychain();
        model.accounts.remove(key, &keychain);
        if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
          crate::failures::save_failed(tr("commonTheAccounts"), error, cx);
        }
        cx.notify();
      });
    }
    HostingAccountAction::Connect { provider, host, organization, token } => {
      trusted(cx)?;
      let provider = match provider.as_str() {
        "github" => Provider::GitHub,
        "gitlab" => Provider::GitLab,
        "azure" => Provider::AzureDevOps,
        _ => return Err(tr("remoteSettingUnknown").to_string()),
      };
      let (host, organization, token) = (host.trim().to_string(), organization.trim().to_string(), token.trim().to_string());
      let azure = provider == Provider::AzureDevOps;
      if token.is_empty() {
        return Err(tr("connectPastePersonal").to_string());
      }
      if azure && organization.is_empty() {
        return Err(tr("connectEnterAzure").to_string());
      }
      let account = Account {
        provider,
        host: if host.is_empty() || azure { provider.default_host().to_string() } else { host },
        organization: azure.then_some(organization),
        username: String::new(),
        issue: None,
      };
      let keychain = settings.read(cx).accounts.keychain();
      *cx.default_global::<Connecting>() = Connecting { busy: true, problem: None };
      let work = cx.background_executor().spawn(async move {
        let username = ws_hosting::verify(&Connection { account: account.clone(), token: token.clone() })?;
        let mut verified = Account { username, ..account };
        keychain.set(&verified.key(), &token)?;
        let warnings = ws_hosting::check_access(&Connection { account: verified.clone(), token }).warnings(provider);
        verified.issue = (!warnings.is_empty()).then(|| warnings.join(" "));
        Ok::<_, String>(verified)
      });
      let settings = settings.clone();
      cx.spawn(async move |cx| {
        let result = work.await;
        cx.update(|cx| {
          *cx.default_global::<Connecting>() = Connecting { busy: false, problem: result.as_ref().err().cloned() };
          let Ok(account) = result else { return };
          settings.update(cx, |model, cx| {
            model.accounts.add(account);
            if let Err(error) = model.accounts.save(&model.profile.accounts_path()) {
              crate::failures::save_failed(tr("commonTheAccounts"), error, cx);
            }
            cx.notify();
          });
        });
      })
      .detach();
    }
  }
  let accounts: Vec<Value> = settings
    .read(cx)
    .accounts
    .items
    .iter()
    .map(|account| json!({ "key": account.key(), "label": account.label(), "provider": account.provider.label(), "issue": account.issue }))
    .collect();
  let connecting = cx.try_global::<Connecting>();
  Ok(json!({
    "accounts": accounts,
    "connecting": connecting.is_some_and(|state| state.busy),
    "problem": connecting.and_then(|state| state.problem.clone()),
  }))
}

/// Lists the assistants' sign-ins, or changes one. Signing in and out happens in the computer's terminal.
pub(crate) fn agents(action: &AgentAccountAction, cx: &mut App) -> Result<Value, String> {
  let (window, workspace) = front(cx)?;
  let store = Store(workspace.read(cx).settings_model());
  let unknown = || tr("remoteSettingUnknown").to_string();
  if *action != AgentAccountAction::List {
    trusted(cx)?;
    let preferences = store.preferences(cx).agents;
    let assistants = crate::assistants::configured(&preferences);
    let assistant = |id: &str| assistants.iter().find(|assistant| assistant.id == id).cloned().ok_or_else(unknown);
    let account = |id: &str| preferences.account(id).cloned().ok_or_else(unknown);
    let gone = || tr("remoteNoProject").to_string();
    match action {
      AgentAccountAction::Add { agent } => {
        let assistant = assistant(agent)?;
        window.update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.add_agent_account(assistant, window, cx))).map_err(|_| gone())?;
      }
      AgentAccountAction::SignIn { agent, account: id } | AgentAccountAction::SignOut { agent, account: id } => {
        let assistant = assistant(agent)?;
        let chosen = id.as_deref().map(account).transpose()?;
        let sign_in = matches!(action, AgentAccountAction::SignIn { .. });
        window
          .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.sign_agent_account(&assistant, chosen.as_ref(), sign_in, window, cx)))
          .map_err(|_| gone())?;
      }
      AgentAccountAction::Remove { account: id } => {
        let removed = account(id)?;
        match std::fs::remove_dir_all(removed.folder()) {
          Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(trf("accountRemoveAccountFailed", &[&error])),
          _ => {}
        }
        crate::agent_settings::update_agents(&store, cx, |agents| {
          agents.accounts.retain(|other| other.id != removed.id);
          agents.selected.retain(|_, selected| *selected != removed.id);
        });
      }
      AgentAccountAction::List => {}
    }
  }
  let preferences = store.preferences(cx).agents;
  let assistants: Vec<Value> = crate::assistants::configured(&preferences)
    .into_iter()
    .filter(|assistant| assistant.account.is_some())
    .map(|assistant| {
      let accounts: Vec<Value> = preferences
        .accounts
        .iter()
        .filter(|account| account.agent == assistant.id)
        .map(|account| json!({ "id": account.id, "name": account.name, "selected": preferences.selected.get(&assistant.id) == Some(&account.id) }))
        .collect();
      json!({ "id": assistant.id, "name": assistant.name, "accounts": accounts })
    })
    .collect();
  Ok(json!({ "assistants": assistants }))
}

/// Reads or types into the computer's own terminal.
pub(crate) fn terminal(action: &ComputerTerminalAction, cx: &mut App) -> Result<Value, String> {
  trusted(cx)?;
  let found = host::windows(cx).into_iter().find_map(|(_, workspace)| workspace.read(cx).remote_computer_terminal(cx));
  let Some(terminal) = found else { return Ok(json!({ "open": false, "text": "" })) };
  match action {
    ComputerTerminalAction::Look => {}
    ComputerTerminalAction::Line { text } => terminal.update(cx, |terminal, cx| terminal.run_line(text, cx)),
    ComputerTerminalAction::Interrupt => terminal.read(cx).interrupt(),
  }
  Ok(json!({ "open": true, "text": terminal.read(cx).redacted_tail(60) }))
}

/// Lists what devices can be made of, off the interface thread, or makes one.
pub(crate) fn devices(action: &DeviceSetupAction, cx: &mut App) -> Result<Job, String> {
  if *action != DeviceSetupAction::Options {
    trusted(cx)?;
  }
  match action.clone() {
    DeviceSetupAction::Options => Ok(Box::new(|| {
      let mut answer = json!({ "ios": Value::Null, "android": Value::Null });
      if cfg!(target_os = "macos") {
        let runtimes: Vec<Value> = ws_devices::Simctl::default()
          .runtimes()?
          .into_iter()
          .map(|runtime| {
            let kinds: Vec<Value> = runtime.device_types.into_iter().map(|kind| json!({ "id": kind.id, "name": kind.name })).collect();
            json!({ "id": runtime.id, "name": runtime.name, "kinds": kinds })
          })
          .collect();
        answer["ios"] = json!({ "runtimes": runtimes });
      }
      if let Some(manager) = ws_devices::AvdManager::system() {
        let images: Vec<Value> = manager.installed_images().into_iter().map(|image| json!({ "id": image.package, "name": image.label() })).collect();
        answer["android"] = json!({ "images": images, "profiles": manager.profiles().unwrap_or_default() });
      }
      Ok(answer)
    })),
    DeviceSetupAction::Create { platform, name, kind, system } => Ok(Box::new(move || {
      match platform.as_str() {
        "ios" => ws_devices::Simctl::default().create(&name, &kind, &system).map(drop)?,
        _ => ws_devices::AvdManager::system().ok_or_else(|| tr("remoteNoAction").to_string())?.create(&name, &system, &kind)?,
      }
      Ok(json!({}))
    })),
    DeviceSetupAction::Download { platform, system } => {
      // The download runs where its progress and questions can be read.
      let line = match platform.as_str() {
        "ios" => format!("xcodebuild {}", ws_devices::runtime_download_arguments(&system)?.join(" ")),
        _ => {
          ws_devices::check_image(&system)?;
          let manager = ws_devices::AvdManager::system().ok_or_else(|| tr("remoteNoAction").to_string())?;
          let tool = manager.root().join("cmdline-tools/latest/bin/sdkmanager");
          format!("{} {}", crate::assistants::quoted(&tool.to_string_lossy()), crate::assistants::quoted(&system))
        }
      };
      let (window, workspace) = front(cx)?;
      window
        .update(cx, |_, window, cx| workspace.update(cx, |this, cx| this.run_in_computer_terminal(line, window, cx)))
        .map_err(|_| tr("remoteNoProject").to_string())?;
      Ok(Box::new(|| Ok(json!({}))))
    }
  }
}

/// What the window's Spotify player plays, after pressing a button when one is named.
pub(crate) fn spotify(action: &SpotifyAction, cx: &mut App) -> Result<Value, String> {
  let button = match action {
    SpotifyAction::Look => None,
    SpotifyAction::Toggle => Some("toggle"),
    SpotifyAction::Next => Some("next"),
    SpotifyAction::Previous => Some("previous"),
  };
  let players: Vec<_> = host::windows(cx).into_iter().map(|(_, workspace)| workspace.read(cx).remote_spotify()).collect();
  let playing = players.iter().find(|player| player.read(cx).now_playing().is_some()).cloned();
  if let (Some(button), Some(player)) = (button, &playing) {
    player.update(cx, |player, _| player.press(button));
  }
  let track = playing.and_then(|player| player.read(cx).now_playing());
  Ok(match track {
    Some((playing, title, artist)) => json!({ "playing": playing, "title": title, "artist": artist }),
    None => json!({}),
  })
}
