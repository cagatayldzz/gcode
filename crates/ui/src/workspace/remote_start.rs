//! The start of a conversation from a paired phone: what it can be started with in a project, and the start itself. Nothing
//! here changes the choices of the app; what the phone picked belongs to its conversation alone.

use super::*;
use crate::account_names;
use crate::assistants::{chosen, configured, default_mode, named, unrestricted, Assistant};
use crate::strings::{tr, trf};
use ws_conversation::Conversation;
use ws_remote::{StartAccount, StartAssistant, StartChoice, StartMode, StartModel, StartOptions, StartPart, StartRefusal};
use ws_storage::AgentPreferences;

/// The words for why a choice is not started.
fn refused(refusal: StartRefusal) -> String {
  match refusal {
    StartRefusal::Disabled(reason) => reason,
    StartRefusal::Stale(part) => {
      let part = match part {
        StartPart::Assistant => tr("remoteStartAssistant"),
        StartPart::Account => tr("remoteStartAccount"),
        StartPart::Model => tr("remoteStartModel"),
        StartPart::Effort => tr("remoteStartEffort"),
        StartPart::Mode => tr("remoteStartMode"),
      };
      trf("remoteStartStale", &[&part])
    }
  }
}

/// What the settings start this assistant with: the same parts a new conversation on the computer would have.
fn defaults(assistant: &Assistant, agents: &AgentPreferences) -> StartChoice {
  let provider = agents.provider(&assistant.id);
  let model = named(&assistant.models, &provider.model).map(|at| &assistant.models[at]);
  // A level the model does not take is left to the assistant, as the card of the model does.
  let effort = named(&assistant.efforts, &provider.effort)
    .map(|at| assistant.efforts[at].name.clone())
    .filter(|effort| model.is_none_or(|model| model.levels.is_empty() || model.levels.contains(effort)));
  StartChoice {
    assistant: assistant.id.clone(),
    account: agents.selected_account(&assistant.id).map(|account| account.id.clone()).unwrap_or_default(),
    model: model.map(|model| model.name.clone()),
    effort,
    mode: default_mode(assistant, agents).map(|at| assistant.modes[at].name.clone()),
  }
}

// The phone's start.
impl Workspace {
  /// What the phone can pick from in a project. It also asks for what is read off the interface thread, so that a later look
  /// has the installed programs, their models and the names of the accounts.
  pub(crate) fn remote_start_options(&mut self, project: &Path, cx: &mut Context<Self>) -> StartOptions {
    let agents = self.settings.read(cx).preferences.agents.clone();
    crate::model_discovery::refresh(&agents, cx);
    self.read_account_names(cx);
    self.start_offer(project, cx)
  }

  /// What can be started in a project as things stand now.
  fn start_offer(&self, project: &Path, cx: &App) -> StartOptions {
    let settings = self.settings.read(cx);
    let agents = &settings.preferences.agents;
    let off = self.projects.projects.iter().find(|entry| entry.path == project).map(|entry| entry.disabled_assistants.clone()).unwrap_or_default();
    // The same list the box for a new conversation offers, so that a missing program is treated alike.
    let offered = self.enabled_assistants(project, cx);
    // Trust is given on the computer only.
    let blocked = crate::trust_gate::needed(&settings.trust, project, project, false).map(|_| tr("remoteNeedsPermission").to_string());
    let confirmed = settings.trust.full_access_confirmed(&crate::trust_gate::key(project));
    let assistants: Vec<StartAssistant> = configured(agents)
      .into_iter()
      .map(|assistant| {
        let talks = !assistant.chat.is_empty() && ws_conversation::provider(&assistant.id).and_then(|provider| provider.protocol()).is_some();
        // The reason named is the one the user has to deal with first.
        let disabled = if !agents.chat {
          Some(tr("remoteChatsOff"))
        } else if agents.provider(&assistant.id).disabled {
          Some(tr("remoteAssistantOff"))
        } else if off.contains(&assistant.id) {
          Some(tr("remoteAssistantOffProject"))
        } else if !talks {
          Some(tr("remoteAssistantTerminal"))
        } else if !offered.iter().any(|one| one.id == assistant.id) {
          Some(tr("remoteAssistantMissing"))
        } else {
          None
        };
        // An assistant that cannot move its sign-in has only its own.
        let accounts = account_names::labels(agents, &assistant.id, cx)
          .into_iter()
          .filter(|(account, _)| account.is_none() || assistant.account.is_some())
          .map(|(account, name)| StartAccount { id: account.unwrap_or_default(), name })
          .collect();
        let defaults = defaults(&assistant, agents);
        StartAssistant {
          disabled: disabled.map(str::to_string),
          accounts,
          models: assistant
            .models
            .into_iter()
            .map(|model| StartModel { title: model.title.unwrap_or_else(|| model.name.clone()), name: model.name, levels: model.levels })
            .collect(),
          efforts: assistant.efforts.into_iter().map(|effort| effort.name).collect(),
          modes: assistant
            .modes
            .into_iter()
            .map(|mode| StartMode {
              title: mode.title.unwrap_or_else(|| mode.name.clone()),
              description: mode.description.unwrap_or_default(),
              // Full access is confirmed once per project, on the computer.
              disabled: (mode.unrestricted && !confirmed).then(|| tr("remoteNeedsPermission").to_string()),
              name: mode.name,
            })
            .collect(),
          defaults,
          id: assistant.id,
          name: assistant.name,
        }
      })
      .collect();
    // The app's own choice where it can be started here, else the first that can.
    let usable = |one: &&StartAssistant| one.disabled.is_none();
    let preferred = chosen(agents).map(|(assistant, _)| assistant.id);
    let assistant = assistants
      .iter()
      .filter(usable)
      .find(|one| Some(&one.id) == preferred.as_ref())
      .or_else(|| assistants.iter().find(usable))
      .map(|one| one.id.clone());
    StartOptions { blocked, assistant, assistants }
  }

  /// Starts a conversation without changing what the window shows or what the app would start next. Returns its id.
  pub(crate) fn remote_start(
    &mut self,
    project: PathBuf,
    message: String,
    choice: Option<StartChoice>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<String, String> {
    let offer = self.start_offer(&project, cx);
    // A phone that names nothing gets what the settings say.
    let choice = match choice {
      Some(choice) => choice,
      None => {
        let usual = offer.assistants.iter().find(|one| Some(&one.id) == offer.assistant.as_ref());
        usual.map(|one| one.defaults.clone()).ok_or_else(|| tr("remoteNoAssistant").to_string())?
      }
    };
    // What the phone was shown may have changed since.
    offer.check(&choice).map_err(refused)?;
    let agents = self.settings.read(cx).preferences.agents.clone();
    let mut conversation = Conversation::new(project.clone(), project.clone(), &choice.assistant);
    let account = (!choice.account.is_empty()).then_some(choice.account);
    // A conversation on another assistant or account than the app's keeps it, instead of moving with its next message.
    conversation.kept_from = chosen(&agents)
      .map(|(assistant, account)| (assistant.id, account))
      .filter(|(assistant, own)| (assistant, own) != (&conversation.assistant, &account));
    conversation.account = account;
    (conversation.model, conversation.effort, conversation.mode) = (choice.model, choice.effort, choice.mode);
    // Nobody may be at the computer, so what was not agreed to is reported instead of asked for.
    let modes = configured(&agents).into_iter().find(|one| one.id == conversation.assistant).map(|one| one.modes).unwrap_or_default();
    let unrestricted = unrestricted(&modes, conversation.mode.as_deref());
    if crate::trust_gate::needed(&self.settings.read(cx).trust, &project, &project, unrestricted).is_some() {
      return Err(tr("remoteNeedsPermission").to_string());
    }
    let id = conversation.id.clone();
    let chat = self.add_chat(conversation, window, cx);
    chat.update(cx, |chat, cx| chat.send(message.clone(), cx));
    self.name_chat(&chat, message, cx);
    cx.notify();
    Ok(id)
  }
}
