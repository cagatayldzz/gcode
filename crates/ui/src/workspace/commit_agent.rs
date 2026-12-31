//! Who writes a commit message: the API of `ws_commitgen`, or an AI agent of the app run once for each request.

use super::terminals::Launch;
use super::*;
use crate::assistants::{self, Assistant};
use crate::commit_settings::WritingAgent;
use ws_commitgen::{ApiCall, Config, Drafts, Message, Source};
use ws_conversation::{HelperRequest, Ledger, Observation, Open, Purpose, Reply, Start};
use ws_process::CancelToken;

/// How long one answer of an agent is waited for; starting the program alone takes seconds.
const PATIENCE: Duration = Duration::from_secs(120);

/// The answers already paid for, shared by every window and every way of asking for a message.
pub(super) static DRAFTS: Drafts = Drafts::new();

/// The agents that are switched on and can write a message.
fn writing_agents(preferences: &ws_storage::AgentPreferences) -> Vec<Assistant> {
  let writes =
    |assistant: &Assistant| ws_conversation::provider(&assistant.id).is_some_and(|provider| provider.writing_arguments("", None).is_some());
  assistants::enabled(preferences).into_iter().filter(writes).collect()
}

/// The agent that writes: the one chosen for commit messages, else the app's default one, else the first that can.
fn writing_agent(config: &Config, preferences: &ws_storage::AgentPreferences) -> Option<Assistant> {
  let mut offered = writing_agents(preferences);
  let at = [&config.agent, &preferences.default_agent].into_iter().find_map(|id| offered.iter().position(|assistant| assistant.id == *id));
  (!offered.is_empty()).then(|| offered.swap_remove(at.unwrap_or(0)))
}

/// The word a program knows a model by: what the choice's own `--model` option names, which can differ from the shown name.
fn model_word(choice: &assistants::Choice) -> &str {
  choice.args.iter().skip_while(|word| *word != "--model").nth(1).map_or(choice.name.as_str(), String::as_str)
}

/// The agent as the settings offer it, with the models it can be asked to write with.
fn writing_choice(assistant: Assistant, config: &Config) -> WritingAgent {
  let default = ws_conversation::provider(&assistant.id).and_then(|provider| provider.default_writing_model());
  let mut models: Vec<(String, String)> =
    assistant.models.iter().map(|choice| (model_word(choice).to_string(), choice.title.clone().unwrap_or_else(|| choice.name.clone()))).collect();
  // The default is the first entry, stored as no choice, so it is not listed a second time under its own name.
  let default_title = default.map(|default| match models.iter().position(|(word, _)| word == default) {
    Some(at) => models.remove(at).1,
    None => default.to_string(),
  });
  // A saved model the program no longer lists stays visible, so that saving the form does not drop it.
  if let Some(saved) = config.agent_models.get(&assistant.id).filter(|saved| !models.iter().any(|(word, _)| word == *saved)) {
    models.push((saved.clone(), saved.clone()));
  }
  WritingAgent { id: assistant.id, name: assistant.name, default_model: default_title, models }
}

/// Each agent the settings offer, and the one in use.
pub(super) fn agent_choices(config: &Config, preferences: &ws_storage::AgentPreferences) -> (Vec<WritingAgent>, String) {
  let offered = writing_agents(preferences).into_iter().map(|assistant| writing_choice(assistant, config)).collect();
  let chosen = writing_agent(config, preferences).map_or_else(String::new, |assistant| assistant.id);
  (offered, chosen)
}

/// The name of the agent in use, when an agent writes and one can.
pub(crate) fn agent_name(config: &Config, preferences: &ws_storage::AgentPreferences) -> Option<String> {
  writing_agent(config, preferences).filter(|_| config.source == Source::Agent).map(|assistant| assistant.name)
}

/// Everything needed to start the agent, gathered on the interface thread.
pub(crate) struct AgentRun {
  id: String,
  /// What the run is for, which also says how the list of running processes shows it.
  purpose: Purpose,
  account: Option<String>,
  /// The model asked for; empty when the program chooses.
  model: String,
  program: String,
  words: Vec<String>,
  environment: Vec<(String, String)>,
}

impl AgentRun {
  /// Runs the agent for one request and returns what it printed. Blocking: call it off the interface thread.
  pub(crate) fn ask(&self, system: &str, request: &str, cancel: &CancelToken) -> Result<String, String> {
    let provider = ws_conversation::provider(&self.id).ok_or("This agent cannot write text.")?;
    // It starts outside the project, so that no instructions, hooks or tool servers of the repository take part.
    let invocation = self.environment.iter().fold(
      ws_process::Invocation::new(self.program.clone())
        .args(self.words.clone())
        .current_dir(ws_storage::data_dir())
        .input(provider.writing_input(system, request))
        .timeout(PATIENCE)
        .label(match self.purpose {
          Purpose::Automation => "Write an automation",
          Purpose::Title => "Name a conversation",
          Purpose::CommitMessage => "Write a commit message",
        }),
      |invocation, (name, value)| invocation.env(name.clone(), value.clone()),
    );
    // Written down before the run, so that one that is stopped or never answers stays in the accounting.
    let call = Ledger::in_folder(&ws_storage::data_dir()).start(HelperRequest {
      purpose: self.purpose,
      agent: &self.id,
      account: self.account.as_deref(),
      model: &self.model,
      conversation: None,
    });
    let output = ws_process::run(&invocation, Some(cancel)).map_err(|error| format!("The AI agent did not answer: {error}"))?;
    let reply = provider.reply(&output.stdout);
    call.finish(&reply);
    if !output.success || reply.failed {
      // Some programs report a failure such as a missing sign-in on the output rather than as an error.
      let said = reply.text.lines().rev().find(|line| !line.trim().is_empty()).map(str::to_owned);
      let detail = said.filter(|_| reply.failed).unwrap_or_else(|| output.last_line().to_string());
      return Err(format!("The AI agent failed. {detail}"));
    }
    Ok(reply.text)
  }
}

/// Writes down each request to the chat API: sent, then what its answer says it used.
fn record_api_call(ledger: &Ledger, model: &str, open: &mut Option<Open>, told: ApiCall) {
  let reply = match told {
    ApiCall::Sent => {
      let request = HelperRequest { purpose: Purpose::CommitMessage, agent: "api", account: None, model, conversation: None };
      *open = Some(ledger.start(request));
      return;
    }
    // Turned away before a model ran: a verified zero.
    ApiCall::Rejected => Reply { used: vec![Observation::default()], ..Reply::default() },
    ApiCall::Answered { id, model, usage } => {
      // Without any count the usage stays unknown.
      let reported = usage.input.is_some() || usage.output.is_some();
      let cached = usage.cached.unwrap_or(0);
      let used = Observation {
        model: model.unwrap_or_default(),
        input: usage.input.unwrap_or(0).saturating_sub(cached),
        cache_read: cached,
        output: usage.output.unwrap_or(0),
        thinking: usage.reasoning.unwrap_or(0),
        incomplete: usage.input.is_none() || usage.output.is_none(),
        ..Observation::default()
      };
      Reply { request: id, used: reported.then_some(used).into_iter().collect(), ..Reply::default() }
    }
  };
  if let Some(open) = open.take() {
    open.finish(&reply);
  }
}

/// What a message is written with. It can move to a background thread.
pub(super) struct Generator {
  config: Config,
  instructions: String,
  /// `None` when the API writes.
  agent: Option<Result<AgentRun, String>>,
}

impl Generator {
  /// Whether an API key is still missing, so nothing can be asked.
  pub(super) fn needs_api_key(&self) -> bool {
    self.config.needs_api_key()
  }

  /// Writes the message for `diff`. Blocking: call it off the interface thread.
  pub(super) fn generate(mut self, store: &impl ws_hosting::TokenStore, diff: &str, cancel: &CancelToken) -> Result<(Message, bool), String> {
    let cancelled = || cancel.is_cancelled();
    match self.agent {
      Some(agent) => {
        let agent = agent?;
        // A draft is reused only for the same agent, account and model.
        let scope = format!("{}\n{:?}\n{}", agent.id, agent.account, agent.model);
        let ask = |system: &str, request: &str| agent.ask(system, request, cancel);
        ws_commitgen::generate_with_agent(&self.config, &self.instructions, diff, &DRAFTS, &scope, cancelled, ask)
      }
      None => {
        // Reading the key starts a system program, which is why it happens here.
        self.config.resolve_api_key(store);
        let (ledger, mut open) = (Ledger::in_folder(&ws_storage::data_dir()), None);
        let meter = |told| record_api_call(&ledger, &self.config.model, &mut open, told);
        ws_commitgen::generate_metered(&self.config, &self.instructions, diff, &DRAFTS, cancelled, meter)
      }
    }
  }
}

impl Workspace {
  /// Takes the settings as they are now; `project` says which credentials an agent may be started with.
  pub(super) fn commit_generator(&self, project: &Path, cx: &App) -> Generator {
    let model = self.settings.read(cx);
    let config = model.commitgen.clone();
    let instructions = model.preferences.commit_instructions.clone().unwrap_or_else(|| ws_commitgen::DEFAULT_INSTRUCTIONS.to_string());
    let agent = (config.source == Source::Agent).then(|| self.agent_run(project, &config, &instructions, cx));
    Generator { config, instructions, agent }
  }

  /// Whoever writes commit messages here, ready to be asked off the interface thread by a paired phone's request.
  pub(crate) fn remote_commit_writer(&self, project: &Path, cx: &App) -> Result<crate::remote_git::Writer, String> {
    let generator = self.commit_generator(project, cx);
    if generator.needs_api_key() {
      return Err(tr("commitBoxAddApiKey").into());
    }
    let store = super::commit_box::commit_key_store(cx);
    Ok(Box::new(move |diff| {
      let (message, truncated) = generator.generate(&store, diff, &CancelToken::default())?;
      Ok((message.summary, message.description, truncated))
    }))
  }

  /// The command line and variables of the agent that writes, signed in as the account new conversations use.
  fn agent_run(&self, project: &Path, config: &Config, instructions: &str, cx: &App) -> Result<AgentRun, String> {
    let preferences = &self.settings.read(cx).preferences.agents;
    let assistant = writing_agent(config, preferences).ok_or("No AI agent that can write commit messages is switched on.")?;
    // The rules are an option of some programs, so they have to be known before the start.
    let system = ws_commitgen::system_prompt(config, instructions);
    let model = config.agent_models.get(&assistant.id).map(String::as_str);
    self.writing_run(project, &assistant, &system, model, Purpose::CommitMessage, cx)
  }

  /// The command line and variables that make `assistant` answer one written request under the rules `system`, without a session
  /// or tools, signed in as the account new conversations use. Without a `model` the assistant's writing default answers.
  pub(crate) fn writing_run(
    &self,
    project: &Path,
    assistant: &Assistant,
    system: &str,
    model: Option<&str>,
    purpose: Purpose,
    cx: &App,
  ) -> Result<AgentRun, String> {
    let preferences = &self.settings.read(cx).preferences.agents;
    let arguments = ws_conversation::provider(&assistant.id)
      .and_then(|provider| provider.writing_arguments(system, model))
      .ok_or("This agent cannot write text.")?;
    let launch = Launch { project: project.to_path_buf(), kind: ProcessKind::Agent };
    let (Some((program, words)), mut environment) = self.launch_parts(Some(Start::login_shell(&assistant.program, &arguments)), &launch, cx) else {
      return Err("The AI agent cannot be started.".into());
    };
    let mut used_account = None;
    if let Some((commands, account)) = assistant.account.as_ref().zip(preferences.selected_account(&assistant.id)) {
      environment.push((commands.variable.clone(), account.folder().to_string_lossy().into_owned()));
      used_account = Some(account.id.clone());
    }
    let asked = model.or_else(|| ws_conversation::provider(&assistant.id).and_then(|provider| provider.default_writing_model()));
    let (id, model) = (assistant.id.clone(), asked.unwrap_or_default().to_string());
    Ok(AgentRun { id, purpose, account: used_account, model, program, words, environment })
  }
}
