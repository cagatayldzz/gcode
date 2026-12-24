//! The "Add project" dialog: create a new project, clone a repository or import an existing folder.

use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use crate::{
  repository_picker::{RepositoryChosen, RepositoryPicker},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    spinner::Spinner,
    v_flex, ActiveTheme, Disableable as _, Icon, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{collections::HashSet, path::PathBuf};
use ws_hosting::Accounts;

/// Sent when projects are ready to be added to the list: the one that was created, or every folder that was imported. The
/// first is the one to open.
pub(crate) struct ProjectReady(pub Vec<PathBuf>);

/// Requests background clones owned by the workspace after closing the setup dialog.
pub(crate) struct CloneRequested {
  pub urls: Vec<String>,
  pub parent: PathBuf,
}

impl EventEmitter<ProjectReady> for ProjectSetup {}

// The workspace owns clone jobs after the setup form closes.
impl EventEmitter<CloneRequested> for ProjectSetup {}

/// Identifies whether the setup form adds, creates, or clones a project.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupMode {
  New,
  Clone,
  Import,
}

const MODES: [SetupMode; 3] = [SetupMode::New, SetupMode::Clone, SetupMode::Import];

impl SetupMode {
  /// Name the project setup option in the mode selector.
  fn label(self) -> &'static str {
    match self {
      SetupMode::New => tr("projectSetupNew"),
      SetupMode::Clone => tr("projectSetupClone"),
      SetupMode::Import => tr("commonImport"),
    }
  }

  /// Give each setup mode an icon matching its entry action.
  fn icon(self) -> Icon {
    Icon::empty().path(match self {
      SetupMode::New => "icons/folder-plus.svg",
      SetupMode::Clone => "icons/git-fork.svg",
      SetupMode::Import => "icons/folder-input.svg",
    })
  }

  /// A few words under the label on the mode's card.
  fn subtitle(self) -> &'static str {
    match self {
      SetupMode::New => tr("projectSetupEmptyGitRepository"),
      SetupMode::Clone => tr("projectSetupFromAGitAddress"),
      SetupMode::Import => tr("projectSetupExistingFolders"),
    }
  }
}

/// Owns the form and validation for opening a new project.
pub(crate) struct ProjectSetup {
  mode: SetupMode,
  /// The project name (New) or repository URL (Clone).
  input: Entity<InputState>,
  /// The folder a new or cloned project goes into.
  location: PathBuf,
  busy: bool,
  error: Option<SharedString>,
  /// The connected accounts: their repositories can be browsed, and their tokens are used to clone.
  accounts: Accounts,
  /// The list of repositories of the connected accounts, while it is open.
  picker: Option<(Entity<RepositoryPicker>, Subscription)>,
  _subscription: Subscription,
}

impl ProjectSetup {
  /// `location` is where new and cloned projects go unless the user picks another folder.
  pub fn new(location: PathBuf, accounts: Accounts, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("projectSetupProjectName")));
    let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| match event {
      InputEvent::PressEnter { .. } => this.submit(cx),
      InputEvent::Change => {
        // A manually edited URL replaces a single picker choice.
        let edited = matches!(this.selected_urls(cx), [url] if url.as_str() != this.input.read(cx).value().as_ref());
        if let Some((picker, _)) = this.picker.as_ref().filter(|_| edited) {
          picker.update(cx, |picker, cx| picker.clear_choice(cx));
        }
        this.error = None;
        cx.notify();
      }
      _ => {}
    });
    Self { mode: SetupMode::New, input, location, busy: false, error: None, accounts, picker: None, _subscription: subscription }
  }

  /// Switch the form to the controls for the chosen setup mode.
  pub(crate) fn set_mode(&mut self, mode: SetupMode, window: &mut Window, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    self.mode = mode;
    self.error = None;
    // The list is fetched once and kept while the dialog is open, so going back to Clone does not ask the host again.
    if mode == SetupMode::Clone && self.picker.is_none() && !self.accounts.items.is_empty() {
      self.open_picker(window, cx);
    }
    if let Some((picker, _)) = &self.picker {
      picker.update(cx, |picker, cx| picker.clear_choice(cx));
    }
    let placeholder = if mode == SetupMode::Clone { "https://github.com/user/repository.git" } else { tr("projectSetupProjectName") };
    self.input.update(cx, |input, cx| {
      input.set_value("", window, cx);
      input.set_placeholder(placeholder, window, cx);
    });
    cx.notify();
  }

  /// Asks for a folder: the location of a new or cloned project, or the projects to import, of which there may be several.
  fn choose_folder(&mut self, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    let importing = self.mode == SetupMode::Import;
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: importing, prompt: None });
    cx.spawn(async move |this, cx| {
      let Ok(Ok(Some(paths))) = picked.await else { return };
      let Some(path) = paths.first().cloned() else { return };
      let _ = this.update(cx, |this, cx| {
        if importing {
          cx.emit(ProjectReady(paths));
        } else {
          // A new destination gives the user another chance to resolve a clone conflict.
          this.location = path;
          this.error = None;
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Shows the list of the connected accounts' repositories.
  fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let picker = cx.new(|cx| RepositoryPicker::new(self.accounts.items.clone(), self.accounts.keychain(), window, cx));
    let subscription = cx.subscribe_in(&picker, window, |this, picker, _: &RepositoryChosen, window, cx| {
      // Keep the editable URL in sync when the selection shrinks back to one or zero.
      let url = picker.read(cx).selection().first().cloned().unwrap_or_default();
      this.input.update(cx, |input, cx| input.set_value(url, window, cx));
      this.error = None;
      cx.notify();
    });
    self.picker = Some((picker, subscription));
  }

  /// Collect the current setup fields and dispatch the matching project action.
  fn submit(&mut self, cx: &mut Context<Self>) {
    if self.busy || self.mode == SetupMode::Import {
      return;
    }
    let text = self.input.read(cx).value().to_string();
    if self.mode == SetupMode::Clone {
      // Use the editable URL for single clones and the picker selection for a batch.
      let urls = match self.selected_urls(cx) {
        selected @ [_, _, ..] => selected.to_vec(),
        _ => vec![text],
      };
      // Validate the entire batch before closing the form so conflicts can be corrected.
      let mut destinations = HashSet::new();
      for url in &urls {
        let Some(name) = ws_git::repository_name(url) else {
          self.error = Some(tr("commonEnterARepositoryUrl").into());
          cx.notify();
          return;
        };
        let path = self.location.join(name);
        if path.exists() {
          self.error = Some(trf("commonAlreadyExists", &[&path.display()]).into());
          cx.notify();
          return;
        }
        if !destinations.insert(path.clone()) {
          self.error = Some(trf("projectSetupMoreThanOneRepositoryWouldClone", &[&path.display()]).into());
          cx.notify();
          return;
        }
      }
      cx.emit(CloneRequested { urls, parent: self.location.clone() });
      return;
    }
    let location = self.location.clone();
    self.busy = true;
    self.error = None;
    cx.notify();
    let work = cx.background_executor().spawn(async move { ws_git::create_project(&location, &text) });
    cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        match result {
          Ok(path) => cx.emit(ProjectReady(vec![path])),
          Err(message) => this.error = Some(message.into()),
        }
        cx.notify();
      });
    })
    .detach();
  }
}

/// A field with a small caption above it.
pub(crate) fn field(caption: &'static str, muted: Hsla, content: impl IntoElement) -> impl IntoElement {
  v_flex().gap_1p5().child(Label::new(caption).text_color(muted).text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM)).child(content)
}

impl ProjectSetup {
  /// Reads the selection from the picker that owns it.
  fn selected_urls<'a>(&self, cx: &'a App) -> &'a [String] {
    self.picker.as_ref().map_or(&[], |(picker, _)| picker.read(cx).selection())
  }

  /// Where the project will end up, written out as the user types.
  fn destination(&self, cx: &App) -> Option<PathBuf> {
    let text = self.input.read(cx).value();
    let name = match self.mode {
      SetupMode::New => Some(text.trim().to_string()).filter(|name| !name.is_empty()),
      SetupMode::Clone => ws_git::repository_name(&text),
      SetupMode::Import => None,
    }?;
    Some(self.location.join(name))
  }

  /// Render the option that switches project setup modes.
  fn mode_card(&self, mode: SetupMode, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let chosen = mode == self.mode;
    // The icon stands over the words: three cards share the dialog's width, too little for the two side by side. A card may get
    // narrower than its words, which are then cut, so that the row never leaves the dialog.
    v_flex()
      .id(mode.label())
      .keyboard_stop(cx)
      .aria_label(mode.label())
      .flex_1()
      .min_w_0()
      .gap_2()
      .p_2p5()
      .items_start()
      .rounded_md()
      .border_1()
      .cursor_pointer()
      .when(chosen, |card| card.border_color(palette.accent).bg(palette.selected))
      .when(!chosen, |card| card.border_color(palette.border).hover(|card| card.bg(palette.hover).border_color(palette.control_border)))
      .child(
        div()
          .flex_none()
          .size_8()
          .rounded_md()
          .flex()
          .items_center()
          .justify_center()
          .bg(if chosen { palette.accent } else { palette.surface_alt })
          .child(mode.icon().size_4().text_color(if chosen { palette.on_accent } else { theme.muted_foreground })),
      )
      .child(
        v_flex()
          .w_full()
          .min_w_0()
          .child(Label::new(mode.label()).font_weight(FontWeight::SEMIBOLD))
          .child(Label::new(mode.subtitle()).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).truncate()),
      )
      .on_click(cx.listener(move |this, _, window, cx| this.set_mode(mode, window, cx)))
  }
}

impl Render for ProjectSetup {
  /// Show the form fields for the active setup mode.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let importing = self.mode == SetupMode::Import;
    // A batch uses its selected URLs, so show its count in place of the single URL field.
    let count = self.selected_urls(cx).len();
    let multiple = self.mode == SetupMode::Clone && count > 1;
    let (action, action_icon) = match self.mode {
      SetupMode::Clone => {
        (if multiple { trf("projectSetupCloneCountRepositories", &[&count]) } else { tr("projectSetupClone").into() }, "icons/download.svg")
      }
      _ => (tr("projectSetupCreateProject").into(), "icons/folder-plus.svg"),
    };
    let cards = h_flex().gap_2().children(MODES.map(|mode| self.mode_card(mode, cx)));
    let location = h_flex()
      .gap_2()
      .items_center()
      .pl_3()
      .pr_1()
      .py_1()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Icon::empty().path("icons/folder.svg").size_4().flex_none().text_color(theme.muted_foreground))
      .child(Label::new(crate::components::display_path(&self.location)).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
      .child(Button::new("choose-location").label(tr("commonChange")).small().ghost().on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))));
    let summary = if multiple {
      Some(("icons/download.svg", trf("projectSetupClonesIntoSeparateFoldersIn", &[&(crate::components::display_path(&self.location))])))
    } else {
      self.destination(cx).map(|path| {
        if self.mode == SetupMode::Clone {
          ("icons/download.svg", trf("projectSetupClonesInto", &[&(crate::components::display_path(&path))]))
        } else {
          ("icons/git-branch.svg", trf("projectSetupCreatesWithAnEmptyGitRepository", &[&(crate::components::display_path(&path))]))
        }
      })
    };
    let destination = summary.map(|(icon, text)| {
      h_flex()
        .gap_2()
        .items_center()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(palette.surface_alt)
        .child(Icon::empty().path(icon).size_4().flex_none().text_color(theme.muted_foreground))
        .child(
          Label::new(text)
            .flex_1()
            .min_w_0()
            .text_size(FONT_SIZE_SM)
            .text_color(theme.muted_foreground)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis(),
        )
    });
    let choose = v_flex()
      .id("import-card")
      .keyboard_stop(cx)
      .aria_label(tr("projectSetupChooseFolders"))
      .items_center()
      .gap_2()
      .py_8()
      .rounded_md()
      .border_1()
      .border_dashed()
      .border_color(palette.control_border)
      .cursor_pointer()
      .hover(|card| card.bg(palette.hover).border_color(palette.accent))
      .child(
        div()
          .size_12()
          .rounded_full()
          .flex()
          .items_center()
          .justify_center()
          .bg(palette.selected)
          .child(Icon::empty().path("icons/folder-open.svg").size_6().text_color(palette.accent)),
      )
      .child(Label::new(tr("projectSetupChooseFolders")).font_weight(FontWeight::SEMIBOLD))
      .child(Label::new(tr("projectSetupEachOneIsAddedAsA")).text_color(theme.muted_foreground).text_size(FONT_SIZE_SM))
      .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)));
    let footer = h_flex()
      .gap_2()
      .justify_end()
      .px_5()
      .py_3()
      .border_t_1()
      .border_color(palette.border)
      .child(Button::new("cancel").label(tr("commonCancel")).on_click(|_, window, cx| window.close_dialog(cx)))
      .when(!importing, |footer| {
        footer.child(
          Button::new("submit").primary().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.submit(cx))).child(
            h_flex()
              .gap_2()
              .items_center()
              .child(if self.busy { Spinner::new().small().into_any_element() } else { Icon::empty().path(action_icon).size_4().into_any_element() })
              .child(if self.busy { tr("commonWorking").into() } else { action }),
          ),
        )
      });
    // The title is drawn here (the dialog has no padding) so that it has the design's size and spacing.
    v_flex()
      .child(Label::new(tr("projectSetupAddProject")).text_base().font_weight(FontWeight::SEMIBOLD).px_5().pt_4().pb_2())
      .child(
        v_flex()
          .text_size(crate::theme::FONT_SIZE)
          .gap_4()
          .px_5()
          .pb_5()
          .pt_2()
          .child(cards)
          .when(!importing, |form| {
            form
              .when(!multiple, |form| {
                let caption = if self.mode == SetupMode::Clone { tr("projectSetupRepositoryUrl") } else { tr("projectSetupProjectName") };
                form.child(field(caption, theme.muted_foreground, Input::new(&self.input).border_color(palette.border)))
              })
              .child(field(tr("projectSetupLocation"), theme.muted_foreground, location))
          })
          .when_some(destination.filter(|_| !importing), |form, summary| form.child(summary))
          .when(self.mode == SetupMode::Clone, |form| match &self.picker {
            Some((picker, _)) => form.child(field(tr("projectSetupYourRepositories"), theme.muted_foreground, picker.clone())),
            None => form.child(
              h_flex()
                .gap_2()
                .items_start()
                .child(Icon::empty().path("icons/info.svg").size_4().flex_none().text_color(theme.muted_foreground))
                .child(
                  Label::new(tr("projectSetupConnectGithubGitlabOrAzureDevops"))
                    .flex_1()
                    .min_w_0()
                    .text_size(FONT_SIZE_SM)
                    .text_color(theme.muted_foreground),
                ),
            ),
          })
          .when(importing, |form| form.child(choose))
          .when_some(self.error.clone(), |form, error| {
            form.child(
              h_flex()
                .gap_2()
                .items_start()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.danger.opacity(0.4))
                .bg(theme.danger.opacity(0.1))
                .child(Icon::empty().path("icons/triangle-alert.svg").size_4().flex_none().text_color(theme.danger))
                .child(Label::new(error).flex_1().min_w_0().text_color(theme.danger)),
            )
          }),
      )
      .child(footer)
  }
}
