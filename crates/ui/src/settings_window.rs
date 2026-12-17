//! The Settings view: pages grouped by what they are for in a list on the left (with a search that finds a page by the settings on
//! it), and on the right the chosen page as titled cards of rows. A row is a setting's name and description with its control at the
//! right. It looks like the project settings view and uses the app's own text size.

use crate::{
  backup_page::BackupPage,
  components::{display_path, soft_input},
  connections::AccountsList,
  disk_usage::DiskUsage,
  language_servers::LanguageServers,
  profiles::ProfileManager,
  project_manager::ProjectManager,
  secrets_list::SecretsList,
  settings::{activity_layout, activity_row, choose_projects_folder, SettingsModel, Store},
  theme::{colors, Colors, FONT_SIZE, FONT_SIZE_SM},
  trust_list::TrustList,
  updates::UpdatePanel,
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
  },
  *,
};
use std::path::PathBuf;
use ws_storage::{
  Experiment, FontChoice, Preferences, ThemeChoice, DEFAULT_CODE_FONT_SIZE, DEFAULT_EXPLORER_FONT_SIZE, DEFAULT_TERMINAL_SCROLLBACK, FONT_SIZES,
  TERMINAL_SCROLLBACK,
};

/// The pages of Settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
  General,
  Editor,
  LanguageServers,
  ActivityBar,
  ProjectsFolder,
  Projects,
  Profiles,
  Accounts,
  Secrets,
  Trust,
  Backup,
  Experimental,
  About,
}

/// The headings of the list on the left and the pages under each.
const SECTIONS: [(&str, &[Page]); 5] = [
  ("Application", &[Page::General, Page::Editor, Page::LanguageServers, Page::ActivityBar]),
  ("Workspace", &[Page::ProjectsFolder, Page::Projects, Page::Profiles]),
  ("Connections", &[Page::Accounts, Page::Secrets, Page::Trust, Page::Backup]),
  ("Labs", &[Page::Experimental]),
  ("Product", &[Page::About]),
];

impl Page {
  /// The page a caller names ("Accounts", "Projects", …); General when the name is not known.
  pub(crate) fn named(name: &str) -> Self {
    SECTIONS.iter().flat_map(|(_, pages)| pages.iter()).copied().find(|page| page.label() == name).unwrap_or(Self::General)
  }

  /// Name the settings page in navigation and search results.
  fn label(self) -> &'static str {
    match self {
      Self::General => "General",
      Self::Editor => "Editor",
      Self::LanguageServers => "Language servers",
      Self::ActivityBar => "Activity bar",
      Self::ProjectsFolder => "Projects folder",
      Self::Projects => "Projects",
      Self::Profiles => "Profiles",
      Self::Accounts => "Accounts",
      Self::Secrets => "Secrets",
      Self::Trust => "Trust",
      Self::Backup => "Backup",
      Self::Experimental => "Experimental",
      Self::About => "About",
    }
  }

  /// Choose a bundled icon for the settings navigation item.
  fn icon(self) -> &'static str {
    match self {
      Self::General => "icons/sliders-horizontal.svg",
      Self::Editor => "icons/code.svg",
      Self::LanguageServers => "icons/server.svg",
      Self::ActivityBar => "icons/panel-left.svg",
      Self::ProjectsFolder => "icons/folder-cog.svg",
      Self::Projects => "icons/folder-git-2.svg",
      Self::Profiles => "icons/users.svg",
      Self::Accounts => "icons/key-round.svg",
      Self::Secrets => "icons/lock-keyhole.svg",
      Self::Trust => "icons/shield-check.svg",
      Self::Backup => "icons/download.svg",
      Self::Experimental => "icons/flask-conical.svg",
      Self::About => "icons/info.svg",
    }
  }

  /// Build the descriptive text used to match a settings search.
  fn description(self) -> String {
    match self {
      Self::General => "How the app looks.".into(),
      Self::Editor => "The size of text in the editor, in a file's changes and in Explorer.".into(),
      Self::LanguageServers => "The programs that find errors, complete and navigate code. Each is off until you turn it on, here or from the notice that offers it when you first open a file of that language. A server runs code of its project, so it starts only in a trusted project. Nothing is installed for you.".into(),
      Self::ActivityBar => "Order the buttons of the bar at the left edge and choose which ones show. A hidden button's shortcut still works.".into(),
      Self::ProjectsFolder => "Where new and cloned projects are created, and where the Add project dialog starts. Add every Git repository in that folder to the project menu. See what the projects take on disk and clean the build output.".into(),
      Self::Projects => {
        "The projects of the menu in the title bar: rename, recolor, reorder, group or remove them. Right-click a project in that menu to move it to a category.".into()
      }
      Self::Profiles => "Each profile keeps its own projects, settings and connected accounts, like a browser profile. Choose one from the Profiles menu to open its window.".into(),
      Self::Accounts => format!(
        "A connected account lets {} list your repositories to clone, list and open pull requests, and gives Git the token for that host over HTTPS. Tokens are kept in the macOS Keychain.",
        ws_product::NAME
      ),
      Self::Secrets => "Passwords and keys shared by every project. A program gets one as an environment variable only in a trusted project and with access from the secret's menu. They are kept in the macOS Keychain. Import them from an .env file or a bundle, export them, rename them or move several at once.".into(),
      Self::Trust => "The projects you trust to run their own scripts, language servers and agent instructions, and the secrets each may receive. Everything is denied until you trust a project. Take trust or a secret back here.".into(),
      Self::Backup => "Back up your settings, projects, accounts and (sealed under a password) your secrets to a folder you choose, on a schedule or on demand. Restore them here, on this machine or a new one.".into(),
      Self::Experimental => "New features that are not settled yet. Each is off until you turn it on, and may change or be removed. Tell us which ones you like.".into(),
      Self::About => format!("The version of {}, its updates, where it keeps its files and where to find the project.", ws_product::NAME),
    }
  }

  /// Words that find the page in the search besides its name.
  fn keywords(self) -> &'static str {
    match self {
      Self::General => "appearance theme light dark system color mode",
      Self::Editor => "font size text code explorer files preview",
      Self::LanguageServers => "lsp language server rust analyzer typescript python pyright go gopls swift sourcekit clangd c++ install restart",
      Self::ActivityBar => "buttons order show hide sidebar rail shortcut",
      Self::ProjectsFolder => "folder directory location path clone new create add all repositories change reset disk space size storage clean cleanup target node_modules build cache free",
      Self::Projects => "list rename color icon category group reorder remove menu title bar",
      Self::Profiles => "profile window accounts separate",
      Self::Accounts => "github gitlab azure devops token keychain connect pull request permission",
      Self::Secrets => {
        "password key token environment variable env keychain signing api secret terminal import export backup bundle dotenv rename select"
      }
      Self::Trust => "trust trusted project revoke permission access secret grant language server script agent extension security",
      Self::Backup => "backup restore export import archive schedule automatic destination icloud dropbox sync retention recovery key password secrets migrate new machine",
      Self::Experimental => "experiment experimental beta labs preview feature flag new opt in toggle",
      Self::About => "version update release download restart launch check repository github link issues source data folder location",
    }
  }

  /// Check whether a settings entry matches the search query.
  fn matches(self, query: &str) -> bool {
    query.is_empty() || format!("{} {}", self.label(), self.keywords()).to_lowercase().contains(query)
  }
}

/// The Settings view's content.
pub(crate) struct SettingsWindow {
  page: Page,
  store: Store,
  /// The window of the application that does what some settings ask for (adding projects).
  workspace: Entity<Workspace>,
  fallback_dir: PathBuf,
  projects: Entity<ProjectManager>,
  profiles: Entity<ProfileManager>,
  accounts: Entity<AccountsList>,
  secrets: Entity<SecretsList>,
  trust: Entity<TrustList>,
  backup: Entity<BackupPage>,
  disk: Entity<DiskUsage>,
  updates: Entity<UpdatePanel>,
  language_servers: Entity<LanguageServers>,
  search: Entity<InputState>,
  scroll: ScrollHandle,
  _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
  /// Initialize settings using the shared profile model and its workspace-owned pages.
  #[allow(clippy::too_many_arguments)]
  pub fn new(
    model: Entity<SettingsModel>,
    workspace: Entity<Workspace>,
    fallback_dir: PathBuf,
    projects: Entity<ProjectManager>,
    profiles: Entity<ProfileManager>,
    accounts: Entity<AccountsList>,
    updates: Entity<UpdatePanel>,
    page: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let secrets = cx.new(|cx| SecretsList::new(model.clone(), window, cx));
    let trust = cx.new(|cx| TrustList::new(model.clone(), workspace.clone(), cx));
    let backup = cx.new(|cx| BackupPage::new(window, cx));
    let disk = cx.new(|_| DiskUsage::new(model.clone(), fallback_dir.clone()));
    let language_servers = cx.new(|cx| LanguageServers::new(model.clone(), workspace.clone(), cx));
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
    let subscriptions = vec![
      // A change made here or in another window of the profile redraws the controls.
      cx.observe(&model, |_, _, cx| cx.notify()),
      cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| match event {
        InputEvent::Change => cx.notify(),
        // Enter opens the first page that matches.
        InputEvent::PressEnter { .. } => {
          let query = this.query(cx);
          if let Some(page) = SECTIONS.iter().flat_map(|(_, pages)| pages.iter()).copied().find(|page| page.matches(&query)) {
            this.page = page;
          }
          cx.notify();
        }
        _ => {}
      }),
    ];
    Self {
      page: Page::named(page),
      store: Store(model),
      workspace,
      fallback_dir,
      projects,
      profiles,
      accounts,
      secrets,
      trust,
      backup,
      disk,
      updates,
      language_servers,
      search: {
        // The search field has the keyboard when Settings opens, so pages can be chosen without the mouse.
        search.update(cx, |search, cx| search.focus(window, cx));
        search
      },
      scroll: ScrollHandle::new(),
      _subscriptions: subscriptions,
    }
  }

  /// Shows the page a caller names, when the window is already open.
  pub(crate) fn show_page(&mut self, name: &str, cx: &mut Context<Self>) {
    self.page = Page::named(name);
    cx.notify();
  }

  /// Read the current settings search text.
  fn query(&self, cx: &App) -> String {
    self.search.read(cx).value().trim().to_lowercase()
  }

  /// Move to the page before or after the shown one among those matching the search.
  fn step_page(&mut self, forward: bool, cx: &mut Context<Self>) {
    let query = self.query(cx);
    let pages: Vec<Page> = SECTIONS.iter().flat_map(|(_, pages)| pages.iter()).copied().filter(|page| page.matches(&query)).collect();
    if pages.is_empty() {
      return;
    }
    let next = match pages.iter().position(|page| *page == self.page) {
      Some(index) => (index + if forward { 1 } else { pages.len() - 1 }) % pages.len(),
      None => 0,
    };
    self.page = pages[next];
    cx.notify();
  }

  /// One entry of the list on the left.
  fn nav_item(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let selected = self.page == page;
    let tint = if selected { palette.explorer_selected_text } else { cx.theme().muted_foreground };
    h_flex()
      .id(SharedString::from(format!("settings-page-{}", page.label())))
      .gap_2()
      .mx_2()
      .px_2()
      .py_1p5()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.explorer_selected))
      .when(!selected, |row| row.hover(|row| row.bg(palette.hover)))
      .child(Icon::empty().path(page.icon()).size_4().text_color(tint))
      .child(Label::new(page.label()).text_color(if selected { palette.explorer_selected_text } else { palette.text }))
      .on_click(cx.listener(move |this, _, _, cx| {
        this.page = page;
        cx.notify();
      }))
  }

  /// Render the settings navigation for the available pages.
  fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let query = self.query(cx);
    let mut any = false;
    let mut list = v_flex().gap_0p5().pb_3();
    for (heading, pages) in SECTIONS {
      let shown: Vec<Page> = pages.iter().copied().filter(|page| page.matches(&query)).collect();
      if shown.is_empty() {
        continue;
      }
      any = true;
      list = list
        .child(
          div()
            .px_4()
            .pt_3()
            .pb_1()
            .text_size(FONT_SIZE_SM)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette.text_secondary)
            .child(heading.to_uppercase()),
        )
        .children(shown.into_iter().map(|page| self.nav_item(page, cx)));
    }
    v_flex()
      .size_full()
      .bg(palette.rail)
      .child(
        v_flex()
          .gap_3()
          .p_4()
          // The arrows are unused by a one-line field, so from the search they walk the list of pages.
          .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
            "up" | "down" => {
              this.step_page(event.keystroke.key == "down", cx);
              cx.stop_propagation();
            }
            _ => {}
          }))
          .child(soft_input(&self.search, cx).prefix(Icon::empty().path("icons/search.svg").size_4())),
      )
      .child(
        div()
          .id("settings-pages")
          .flex_1()
          .min_h_0()
          .overflow_y_scroll()
          .child(list)
          .when(!any, |column| column.child(div().px_4().py_2().text_color(palette.text_secondary).child("No settings match."))),
      )
  }

  /// The theme: three options side by side.
  fn theme_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.theme;
    let palette = colors(cx);
    h_flex().gap_1().children([("System", ThemeChoice::System), ("Light", ThemeChoice::Light), ("Dark", ThemeChoice::Dark)].map(|(label, choice)| {
      let store = self.store.clone();
      Button::new(SharedString::from(format!("theme-{label}")))
        .label(label)
        .small()
        .when(current == choice, |button| {
          // The kit paints a custom button's own background at a fifth of its strength, so the fill is set apart.
          button
            .custom(
              ButtonCustomVariant::new(cx)
                .color(palette.accent)
                .foreground(palette.on_accent)
                .hover(palette.accent_hover)
                .active(palette.accent_hover),
            )
            .bg(palette.accent)
        })
        .when(current != choice, |button| button.outline())
        .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.theme = choice))
    }))
  }

  /// The choice of interface language.
  fn language_control(&self, cx: &App) -> impl IntoElement {
    let current = crate::strings::Locale::from_tag(&self.store.0.read(cx).preferences.locale);
    let palette = colors(cx);
    h_flex().gap_1().children(crate::strings::Locale::ALL.map(|locale| {
      let store = self.store.clone();
      Button::new(SharedString::from(format!("language-{}", locale.tag())))
        .label(locale.name())
        .small()
        .when(current == locale, |button| {
          button
            .custom(
              ButtonCustomVariant::new(cx)
                .color(palette.accent)
                .foreground(palette.on_accent)
                .hover(palette.accent_hover)
                .active(palette.accent_hover),
            )
            .bg(palette.accent)
        })
        .when(current != locale, |button| button.outline())
        .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.locale = locale.tag().to_owned()))
    }))
  }

  /// The choice of fonts for the interface and the code.
  fn font_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.font;
    let palette = colors(cx);
    h_flex().gap_1().children([("GitHub", FontChoice::GitHub), ("Geist", FontChoice::Geist), ("Inter", FontChoice::Inter)].map(|(label, choice)| {
      let store = self.store.clone();
      Button::new(SharedString::from(format!("font-{label}")))
        .label(label)
        .small()
        .when(current == choice, |button| {
          // The kit paints a custom button's own background at a fifth of its strength, so the fill is set apart.
          button
            .custom(
              ButtonCustomVariant::new(cx)
                .color(palette.accent)
                .foreground(palette.on_accent)
                .hover(palette.accent_hover)
                .active(palette.accent_hover),
            )
            .bg(palette.accent)
        })
        .when(current != choice, |button| button.outline())
        .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.font = choice))
    }))
  }

  /// The history new terminals keep.
  fn scrollback_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.terminal_scrollback;
    h_flex().gap_1().children([1_000, DEFAULT_TERMINAL_SCROLLBACK, 50_000, *TERMINAL_SCROLLBACK.end()].map(|lines| {
      let store = self.store.clone();
      Button::new(("scrollback", lines))
        .label(format!("{}k", lines / 1_000))
        .small()
        .when(current == lines, |button| button.primary())
        .when(current != lines, |button| button.outline())
        .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.terminal_scrollback = lines))
    }))
  }

  /// A size in pixels with buttons to make it smaller and larger, and one to bring back the default.
  fn size_control(&self, id: &'static str, default: u32, size: fn(&mut Preferences) -> &mut u32, cx: &App) -> impl IntoElement {
    let value = *size(&mut self.store.preferences(cx));
    let (min, max) = (*FONT_SIZES.start(), *FONT_SIZES.end());
    let step = |delta: i32, enabled: bool, icon: &'static str| {
      let store = self.store.clone();
      Button::new(SharedString::from(format!("{id}-{icon}")))
        .outline()
        .small()
        .icon(Icon::empty().path(format!("icons/{icon}.svg")))
        .disabled(!enabled)
        .on_click(move |_, _, cx| {
          store.update(cx, |preferences| {
            let target = size(preferences);
            *target = target.saturating_add_signed(delta).clamp(min, max);
          })
        })
    };
    let reset = self.store.clone();
    h_flex()
      .gap_1()
      .items_center()
      .child(step(-1, value > min, "minus"))
      .child(div().w_12().text_center().child(format!("{value} px")))
      .child(step(1, value < max, "plus"))
      .when(value != default, |row| {
        row.child(
          Button::new(SharedString::from(format!("{id}-reset")))
            .ghost()
            .small()
            .label("Reset")
            .on_click(move |_, _, cx| reset.update(cx, |preferences| *size(preferences) = default)),
        )
      })
  }

  /// Build the profile's general preferences controls.
  fn general(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let worktrees = self.store.0.read(cx).preferences.worktrees;
    let store = self.store.clone();
    card(
      &palette,
      vec![
        row("Theme", "System follows the macOS appearance.", self.theme_control(cx), &palette),
        row(
          "Language",
          "The language of the welcome dialog; more of the interface follows as it is translated. Texts without a translation stay English.",
          self.language_control(cx),
          &palette,
        ),
        row(
          "Worktrees",
          "Shows the Worktrees button in the branch menu and the Git: Manage Worktrees command, to work on several branches side by side.",
          Switch::new("worktrees").checked(worktrees).on_click(move |value, _, cx| store.update(cx, |preferences| preferences.worktrees = *value)),
          &palette,
        ),
        row(
          "Shell integration",
          "Record where commands start and how they end in new zsh and bash terminals.",
          Switch::new("shell-integration").checked(self.store.0.read(cx).preferences.shell_integration).on_click({
            let store = self.store.clone();
            move |value, _, cx| store.update(cx, |preferences| preferences.shell_integration = *value)
          }),
          &palette,
        ),
        row(
          "Command finished notice",
          "Show a notification when a command that ran for more than 10 seconds finishes while you are looking elsewhere.",
          Switch::new("command-finished-notice").checked(self.store.0.read(cx).preferences.command_finished_notice).on_click({
            let store = self.store.clone();
            move |value, _, cx| store.update(cx, |preferences| preferences.command_finished_notice = *value)
          }),
          &palette,
        ),
        row("Terminal history", "Lines each new terminal keeps to scroll back to.", self.scrollback_control(cx), &palette),
      ],
    )
  }

  /// Build the page of experimental features: one switch for each, all off until the user turns them on.
  fn experimental(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let rows = Experiment::ALL
      .iter()
      .copied()
      .map(|experiment| {
        let store = self.store.clone();
        row(
          experiment.title(),
          experiment.description(),
          Switch::new(experiment.id())
            .checked(self.store.0.read(cx).preferences.experiment_enabled(experiment))
            .on_click(move |value, _, cx| store.update(cx, |preferences| preferences.set_experiment(experiment, *value))),
          &palette,
        )
      })
      .collect();
    card(&palette, rows)
  }

  /// Build the appearance and behavior settings for the editor.
  fn editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let code = self.store.0.read(cx).preferences.code_font_size;
    let auto_save = self.store.0.read(cx).preferences.auto_save;
    let conventional = self.store.0.read(cx).preferences.conventional_commits;
    let (store, commit_store) = (self.store.clone(), self.store.clone());
    let theme = cx.theme().clone();
    let preview = div()
      .px_4()
      .py_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .bg(palette.surface)
      .font_family(theme.mono_font_family.clone())
      .text_size(px(code as f32))
      .text_color(palette.text)
      .child("fn main() { println!(\"Hello, world\"); }");
    v_flex()
      .gap_4()
      .child(card(
        &palette,
        vec![
          row(
            "Font",
            "GitHub: the system font and Menlo. Geist: Geist and Geist Mono. Inter: Inter, with Geist Mono for code.",
            self.font_control(cx),
            &palette,
          ),
          row(
            "Code font size",
            "The size of code in the editor and in a file's changes.",
            self.size_control("code-size", DEFAULT_CODE_FONT_SIZE, |preferences| &mut preferences.code_font_size, cx),
            &palette,
          ),
          row(
            "Explorer font size",
            "The size of file and folder names in Explorer.",
            self.size_control("explorer-size", DEFAULT_EXPLORER_FONT_SIZE, |preferences| &mut preferences.explorer_font_size, cx),
            &palette,
          ),
          row(
            "Auto Save",
            "Save edited files after a short pause in typing.",
            Switch::new("auto-save").checked(auto_save).on_change(move |value, _, cx| store.update(cx, |preferences| preferences.auto_save = *value)),
            &palette,
          ),
          row(
            "Conventional Commits",
            "Refuse a commit whose subject is not type(scope): description.",
            Switch::new("conventional-commits")
              .checked(conventional)
              .on_change(move |value, _, cx| commit_store.update(cx, |preferences| preferences.conventional_commits = *value)),
            &palette,
          ),
        ],
      ))
      .child(preview)
  }

  /// Build the controls for visibility and order of activity buttons.
  fn activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let layout = activity_layout(&self.store.0, cx);
    let count = layout.len();
    let rows: Vec<Div> = layout
      .into_iter()
      .enumerate()
      .map(|(index, (id, name, shown))| div().px_4().py_1p5().child(activity_row(&self.store, index, count, id, name, shown, cx)))
      .collect();
    let store = self.store.clone();
    v_flex().gap_3().child(card(&palette, rows)).child(
      h_flex().child(
        Button::new("activity-reset")
          .label("Reset to default")
          .small()
          .outline()
          .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.activity_bar = Default::default())),
      ),
    )
  }

  /// Show the settings view that chooses the projects folder and adds the repositories inside it.
  fn projects_folder_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let chosen = self.store.0.read(cx).preferences.projects_dir.clone();
    let path = chosen.clone().unwrap_or_else(|| self.fallback_dir.clone());
    let (choose, reset, workspace) = (self.store.clone(), self.store.clone(), self.workspace.clone());
    let folder = h_flex()
      .gap_2()
      .items_center()
      .child(div().max_w_64().truncate().text_color(palette.text_secondary).child(display_path(&path)))
      .child(
        Button::new("choose-projects-folder").label("Change…").small().outline().on_click(move |_, _, cx| choose_projects_folder(choose.clone(), cx)),
      )
      .when(chosen.is_some(), |row| {
        row.child(
          Button::new("reset-projects-folder")
            .label("Reset")
            .small()
            .ghost()
            .on_click(move |_, _, cx| reset.update(cx, |preferences| preferences.projects_dir = None)),
        )
      });
    card(
      &palette,
      vec![
        row("Projects folder", "New and cloned projects are created here, and the Add project dialog starts here.", folder, &palette),
        row(
          "Add every project in the folder",
          "Adds every Git repository directly inside the projects folder to the project menu.",
          Button::new("add-all-projects")
            .label("Add all")
            .small()
            .outline()
            .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.add_projects_from_folder(window, cx))),
          &palette,
        ),
      ],
    )
  }

  /// Show release information and update controls.
  fn about(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let value = |text: String| div().max_w_80().truncate().text_color(palette.text_secondary).child(text);
    let checking = self.store.0.read(cx).preferences.check_updates;
    let store = self.store.clone();
    let info = card(
      &palette,
      vec![
        plain_row("Version", value(env!("CARGO_PKG_VERSION").into()), &palette),
        plain_row("Data folder", value(display_path(&ws_storage::data_dir())), &palette),
      ],
    );
    let launch_check = card(
      &palette,
      vec![row(
        "Check for updates on launch",
        format!(
          "{} asks GitHub (api.github.com) for the latest release of its repository. Nothing about you or your projects is sent. An update is only downloaded when you choose to.",
          ws_product::NAME
        ),
        Switch::new("check-updates").checked(checking).on_click(move |value, _, cx| store.update(cx, |preferences| preferences.check_updates = *value)),
        &palette,
      )],
    );
    // The links come from the repository the releases are published from.
    let links = ws_updater::repository_slug().map(|slug| {
      let link = |id: &'static str, title: &'static str, address: String| {
        let open = address.clone();
        plain_row(
          title,
          Button::new(id)
            .label(address.trim_start_matches("https://").to_string())
            .small()
            .ghost()
            .icon(Icon::empty().path("icons/external-link.svg"))
            .on_click(move |_, _, cx| cx.open_url(&open)),
          &palette,
        )
      };
      let base = format!("https://github.com/{slug}");
      card(
        &palette,
        vec![
          link("link-repository", "Repository", base.clone()),
          link("link-releases", "Releases", format!("{base}/releases")),
          link("link-issues", "Report an issue", format!("{base}/issues")),
        ],
      )
    });
    v_flex().gap_4().child(self.updates.clone()).child(launch_check).child(info).children(links)
  }
}

/// A setting: its name and what it does at the left, its control at the right.
pub(crate) fn row(title: &'static str, description: impl Into<SharedString>, control: impl IntoElement, palette: &Colors) -> Div {
  h_flex()
    .gap_6()
    .px_4()
    .py_3()
    .items_center()
    .justify_between()
    .child(
      v_flex()
        .gap_0p5()
        .flex_1()
        .min_w_0()
        .child(Label::new(title).font_weight(FontWeight::MEDIUM))
        .child(Label::new(description.into()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
    )
    .child(div().flex_none().child(control))
}

/// A row that only states a value.
pub(crate) fn plain_row(title: &'static str, value: impl IntoElement, palette: &Colors) -> Div {
  h_flex().gap_6().px_4().py_3().items_center().justify_between().child(Label::new(title).text_color(palette.text_secondary)).child(value)
}

/// Rows in one bordered box, separated by lines.
pub(crate) fn card(palette: &Colors, rows: Vec<Div>) -> Div {
  let last = rows.len().saturating_sub(1);
  v_flex()
    .w_full()
    .rounded_md()
    .border_1()
    .border_color(palette.border)
    .overflow_hidden()
    .children(rows.into_iter().enumerate().map(|(index, row)| row.when(index < last, |row| row.border_b_1().border_color(palette.border))))
}

impl SettingsWindow {
  /// The settings navigation and the page matching the current selection. The workspace puts them in the resizable group it shares
  /// with the sidebar (see `settings::settings_split`), with the activity row over the menu.
  pub(crate) fn parts(&mut self, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
    let palette = colors(cx);
    let content = match self.page {
      Page::General => self.general(cx).into_any_element(),
      Page::Editor => self.editor(cx).into_any_element(),
      Page::LanguageServers => self.language_servers.clone().into_any_element(),
      Page::ActivityBar => self.activity_bar(cx).into_any_element(),
      Page::ProjectsFolder => v_flex().gap_6().child(self.projects_folder_page(cx)).child(self.disk.clone()).into_any_element(),
      Page::Projects => self.projects.clone().into_any_element(),
      Page::Profiles => self.profiles.clone().into_any_element(),
      Page::Accounts => self.accounts.clone().into_any_element(),
      Page::Secrets => self.secrets.clone().into_any_element(),
      Page::Trust => self.trust.clone().into_any_element(),
      Page::Backup => self.backup.clone().into_any_element(),
      Page::Experimental => self.experimental(cx).into_any_element(),
      Page::About => self.about(cx).into_any_element(),
    };
    let page = self.page;
    // The title scrolls with the page, and the scrollbar runs the whole height of the view.
    let header = v_flex()
      .gap_1()
      .pt_6()
      .pb_4()
      .child(div().text_lg().font_semibold().child(page.label()))
      .child(Label::new(page.description()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary));
    let scrolling = div()
      .relative()
      .flex_1()
      .min_h_0()
      .child(
        div()
          .id("settings-body")
          .size_full()
          .overflow_y_scroll()
          .track_scroll(&self.scroll)
          .child(v_flex().w_full().px_8().pb_6().child(header).child(content)),
      )
      .child(div().absolute().inset_0().child(
        Scrollbar::new(&self.scroll).id("settings-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Always).viewport_from_layout(),
      ));
    let body = v_flex().flex_1().min_w_0().h_full().child(scrolling);
    let menu = div().size_full().text_size(FONT_SIZE).child(self.sidebar(cx)).into_any_element();
    (menu, div().size_full().bg(palette.background).text_size(FONT_SIZE).child(body).into_any_element())
  }
}
