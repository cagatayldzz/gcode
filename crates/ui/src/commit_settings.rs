//! The commit message settings dialog: how commit messages are generated. The draft is applied when Save is pressed.

use crate::strings::{tr, trf};
use crate::{
  components::display_path,
  menu::MenuButton as _,
  theme::{colors, FONT_SIZE, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputState, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    switch::Switch,
    v_flex, ActiveTheme as _, Side, Sizable as _, WindowExt as _,
  },
  *,
};
use ws_commitgen::{config_path, Config, Source, DEFAULT_INSTRUCTIONS, DEFAULT_MAX_INPUT_TOKENS, LANGUAGES, MODELS, TOKEN_LIMITS};

/// The tallest the form gets before it scrolls, so the buttons stay in view.
const BODY_MAX_HEIGHT: Pixels = px(520.);

/// The settings the user saved: the saved values and the text of the commit instructions (`None` is the built-in one).
pub(crate) struct CommitSettingsSaved {
  pub config: Config,
  pub instructions: Option<String>,
}

/// An agent that can write a message, as the form offers it.
pub(crate) struct WritingAgent {
  pub id: String,
  pub name: String,
  /// The title of the model that writes when none is chosen; `None` when the program decides it.
  pub default_model: Option<String>,
  /// The word each other model is asked for with, and its title.
  pub models: Vec<(String, String)>,
}

/// Edits the commit-message generator's credentials, model, and prompt options.
pub(crate) struct CommitSettings {
  config: Config,
  api_key: Entity<InputState>,
  api_url: Entity<InputState>,
  /// The values each menu offers, the saved one among them.
  models: Vec<String>,
  limits: Vec<u32>,
  languages: Vec<(String, String)>,
  /// Each agent that can write a message, and the id of the one shown as chosen.
  agents: Vec<WritingAgent>,
  agent: String,
  instructions: Entity<TextareaState>,
}

impl EventEmitter<CommitSettingsSaved> for CommitSettings {}

/// The label of a limit of input tokens, marking the recommended one.
fn token_label(tokens: u32) -> String {
  let mut digits = tokens.to_string();
  if digits.len() > 3 {
    digits.insert(digits.len() - 3, ',');
  }
  match tokens == DEFAULT_MAX_INPUT_TOKENS {
    true => trf("commitSettingsDigitsTokensRecommended", &[&digits]),
    false => trf("commitSettingsDigitsTokens", &[&digits]),
  }
}

impl CommitSettings {
  /// Seed the form with the saved settings and prompt preferences.
  pub fn new(
    config: Config,
    instructions: Option<String>,
    agents: Vec<WritingAgent>,
    agent: String,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let mut models: Vec<String> = MODELS.iter().map(|model| model.to_string()).collect();
    if !models.contains(&config.model) {
      models.insert(0, config.model.clone());
    }
    let mut limits: Vec<u32> = TOKEN_LIMITS.to_vec();
    if !limits.contains(&config.max_input_tokens) {
      limits.push(config.max_input_tokens);
      limits.sort_unstable();
    }
    let mut languages: Vec<(String, String)> = LANGUAGES.iter().map(|(code, name)| (code.to_string(), format!("{name} ({code})"))).collect();
    if !languages.iter().any(|(code, _)| *code == config.language) {
      languages.insert(0, (config.language.clone(), config.language.clone()));
    }
    let api_key = {
      let value = config.api_key.clone();
      cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("sk-…").default_value(value))
    };
    let api_url = {
      let value = config.api_url.clone();
      cx.new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1").default_value(value))
    };
    let text = instructions.unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string());
    let instructions = cx.new(|cx| TextareaState::new(window, cx).rows(4).placeholder(tr("commitSettingsOptionalInstructions")).default_value(text));
    Self { config, api_key, api_url, models, limits, languages, agents, agent, instructions }
  }

  /// Validate the form before emitting the settings for the workspace to persist.
  fn save(&mut self, cx: &mut Context<Self>) {
    let mut config = self.config.clone();
    config.api_key = self.api_key.read(cx).value().trim().to_string();
    config.api_url = self.api_url.read(cx).value().trim().to_string();
    let text = self.instructions.read(cx).value().trim().to_string();
    let instructions = (text != DEFAULT_INSTRUCTIONS).then_some(text);
    cx.emit(CommitSettingsSaved { config, instructions });
  }

  /// A button naming the chosen value, whose menu offers `labels` and writes the position picked with `change`.
  fn picker(
    &self,
    id: &'static str,
    labels: Vec<SharedString>,
    chosen: usize,
    change: fn(&mut Self, usize),
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let label = labels.get(chosen).cloned().unwrap_or_default();
    let form = cx.entity().downgrade();
    Button::new(id).small().outline().w_full().label(label).dropdown_caret(true).native_dropdown_menu(move |menu, _, _| {
      labels.iter().enumerate().fold(menu.check_side(Side::Right).max_h(px(256.)).scrollable(true), |menu, (at, label)| {
        let form = form.clone();
        menu.item(PopupMenuItem::new(label.clone()).checked(at == chosen).on_click(move |_, _, cx| {
          let _ = form.update(cx, |this, cx| {
            change(this, at);
            cx.notify();
          });
        }))
      })
    })
  }

  /// The models of the agent at `agent`. The first entry is its default, which is kept as no choice at all.
  fn agent_model_picker(&self, agent: usize, cx: &mut Context<Self>) -> impl IntoElement {
    let offered = &self.agents[agent];
    let default = match &offered.default_model {
      Some(title) => trf("commitSettingsDefaultModel", &[title]),
      None => tr("agentAgentDefault").to_string(),
    };
    let labels = std::iter::once(default.into()).chain(offered.models.iter().map(|(_, title)| title.clone().into())).collect();
    let saved = self.config.agent_models.get(&offered.id);
    let chosen = saved.and_then(|saved| offered.models.iter().position(|(word, _)| word == saved)).map_or(0, |at| at + 1);
    self.picker(
      "commit-settings-agent-model",
      labels,
      chosen,
      |this, at| {
        // The list belongs to the agent shown, so the choice is kept under that one.
        let Some(agent) = this.agents.iter().find(|agent| agent.id == this.agent) else { return };
        match at.checked_sub(1).and_then(|at| agent.models.get(at)) {
          Some((word, _)) => this.config.agent_models.insert(agent.id.clone(), word.clone()),
          None => this.config.agent_models.remove(&agent.id),
        };
      },
      cx,
    )
  }

  /// A titled group of rows with a line between them.
  fn section(title: &'static str, rows: Vec<AnyElement>, help: Option<SharedString>, cx: &App) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme();
    v_flex()
      .gap_1p5()
      .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
      .child(
        v_flex().rounded_md().border_1().border_color(palette.border).children(
          rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| div().px_3p5().py_2p5().when(index > 0, |row| row.border_t_1().border_color(palette.border)).child(row)),
        ),
      )
      .when_some(help, |section, help| section.child(Label::new(help).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground)))
  }

  /// Use the same label and control layout throughout commit settings.
  fn row(label: &'static str, control: impl IntoElement) -> AnyElement {
    h_flex().gap_3().items_center().justify_between().child(Label::new(label)).child(control).into_any_element()
  }

  /// Build a settings switch that writes its change to the in-progress configuration.
  fn toggle(&self, id: &'static str, label: &'static str, checked: bool, change: fn(&mut Config, bool), cx: &mut Context<Self>) -> AnyElement {
    Self::row(
      label,
      Switch::new(id).accessibility_label(label).checked(checked).on_change(cx.listener(move |this, checked: &bool, _, cx| {
        change(&mut this.config, *checked);
        cx.notify();
      })),
    )
  }
}

impl Render for CommitSettings {
  /// Display the service's fields and the prompt configuration controls.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let chosen = self.models.iter().position(|model| *model == self.config.model).unwrap_or(0);
    let labels = self.models.iter().map(|model| model.clone().into()).collect();
    let models = self.picker("commit-settings-model", labels, chosen, |this, at| this.config.model = this.models[at].clone(), cx);
    let chosen = self.limits.iter().position(|limit| *limit == self.config.max_input_tokens).unwrap_or(0);
    let labels = self.limits.iter().map(|limit| token_label(*limit).into()).collect();
    let tokens = self.picker("commit-settings-tokens", labels, chosen, |this, at| this.config.max_input_tokens = this.limits[at], cx);
    let chosen = self.languages.iter().position(|(code, _)| *code == self.config.language).unwrap_or(0);
    let labels = self.languages.iter().map(|(_, label)| label.clone().into()).collect();
    let languages = self.picker("commit-settings-language", labels, chosen, |this, at| this.config.language = this.languages[at].0.clone(), cx);
    let by_agent = self.config.source == Source::Agent;
    let labels = vec![tr("commitSettingsApiKey").into(), tr("commitSettingsSourceAgent").into()];
    let sources = self.picker(
      "commit-settings-source",
      labels,
      usize::from(by_agent),
      |this, at| this.config.source = if at == 1 { Source::Agent } else { Source::Api },
      cx,
    );
    let mut generation_rows = vec![Self::row(tr("commitSettingsWriteWith"), div().w_64().child(sources))];
    // Each source shows only what it uses: an agent brings its own sign-in and model.
    if !by_agent {
      generation_rows.extend([
        Self::row(tr("commitSettingsApiKey"), div().w_64().child(crate::components::soft_input(&self.api_key, cx).mask_toggle())),
        Self::row(tr("commitSettingsApiUrl"), div().w_64().child(crate::components::soft_input(&self.api_url, cx))),
        Self::row(tr("commonModel"), div().w_64().child(models)),
      ]);
    } else if self.agents.is_empty() {
      generation_rows.push(Self::row(tr("toolStepsAgent"), Label::new(tr("commitSettingsNoAgent")).text_color(muted)));
    } else {
      let chosen = self.agents.iter().position(|agent| agent.id == self.agent).unwrap_or(0);
      let labels = self.agents.iter().map(|agent| agent.name.clone().into()).collect();
      let agents = self.picker(
        "commit-settings-agent",
        labels,
        chosen,
        |this, at| {
          this.agent = this.agents[at].id.clone();
          this.config.agent = this.agent.clone();
        },
        cx,
      );
      generation_rows.push(Self::row(tr("toolStepsAgent"), div().w_64().child(agents)));
      generation_rows.push(Self::row(tr("commonModel"), div().w_64().child(self.agent_model_picker(chosen, cx))));
    }
    generation_rows.extend([
      Self::row(tr("commitSettingsLargestDiff"), div().w_64().child(tokens)),
      self.toggle("deep-analysis", tr("commitSettingsReadInParts"), self.config.deep_analysis, |config, value| config.deep_analysis = value, cx),
      Self::row(tr("commonLanguage"), div().w_64().child(languages)),
      Self::row(tr("commitSettingsCommitFormat"), Label::new(tr("commonConventionalCommits")).text_color(muted)),
    ]);
    let help = if by_agent { tr("commitSettingsAgentHelp") } else { tr("commitSettingsLargerDiff") };
    let generation = Self::section(tr("commitSettingsGeneration"), generation_rows, Some(help.into()), cx);
    let message = Self::section(
      tr("commitSettingsMessage"),
      vec![
        self.toggle("one-line", tr("commitSettingsOneLine"), self.config.one_line, |config, value| config.one_line = value, cx),
        self.toggle("description", tr("commitSettingsAddDescription"), self.config.description, |config, value| config.description = value, cx),
        self.toggle("why", tr("commitSettingsExplainWhy"), self.config.why, |config, value| config.why = value, cx),
        self.toggle("emoji", tr("commitSettingsUseGitmoji"), self.config.emoji, |config, value| config.emoji = value, cx),
        self.toggle("omit-scope", tr("commitSettingsOmitScope"), self.config.omit_scope, |config, value| config.omit_scope = value, cx),
      ],
      None,
      cx,
    );
    let instructions = v_flex()
      .gap_1p5()
      .child(Label::new(tr("commitSettingsCommitInstructions")).font_weight(FontWeight::SEMIBOLD))
      .child(crate::components::soft_textarea(&self.instructions, cx))
      .child(Label::new(tr("commitSettingsSentModel")).text_size(FONT_SIZE_SM).text_color(muted));
    let git = Self::section(
      "Git",
      vec![self.toggle("git-push", tr("commitSettingsPushAfter"), self.config.git_push, |config, value| config.git_push = value, cx)],
      Some(trf("commitSettingsSavedWithout", &[&(display_path(&config_path()))]).into()),
      cx,
    );
    v_flex()
      .text_size(FONT_SIZE)
      .gap_4()
      .child(
        v_flex()
          .id("commit-settings-body")
          .max_h(BODY_MAX_HEIGHT)
          .gap_4()
          .pr_3()
          .overflow_y_scrollbar()
          .child(generation)
          .child(message)
          .child(instructions)
          .child(git),
      )
      .child(
        h_flex()
          .gap_2()
          .justify_between()
          .child(Button::new("commit-settings-cancel").label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
          .child(Button::new("commit-settings-save").label(tr("commonSave")).primary().on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
      )
  }
}
