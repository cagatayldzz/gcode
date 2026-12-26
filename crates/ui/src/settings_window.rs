//! The Settings view: pages grouped by what they are for in a list on the left (with a search that finds a page by the settings on
//! it), and on the right the chosen page as titled cards of rows. A row is a setting's name and description with its control at the
//! right. It looks like the project settings view and uses the app's own text size.

use crate::components::KeyboardStop as _;
use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_accounts::AgentAccountsPage,
  agent_settings::AgentSettings,
  backup_page::BackupPage,
  components::{display_path, soft_input},
  connections::AccountsList,
  disk_usage::DiskUsage,
  language_servers::LanguageServers,
  profiles::ProfileManager,
  secrets_list::SecretsList,
  settings::{choose_projects_folder, SettingsModel, Store},
  theme::{colors, Colors, FONT_SIZE, FONT_SIZE_SM},
  trust_list::TrustList,
  updates::UpdatePanel,
  usage_window::UsageView,
  workspace::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
  },
  *,
};
use look::{tile, Mark};
use std::path::PathBuf;
use ws_storage::{FontChoice, Preferences, DEFAULT_TERMINAL_SCROLLBACK, FONT_SIZES, MAX_WINDOW_OPACITY, MIN_WINDOW_OPACITY, TERMINAL_SCROLLBACK};

mod appearance;
mod general;
mod layout;
mod library;
pub(crate) mod look;
mod mobile;
mod models;
mod profile;
mod shortcuts;
mod system;

/// The pages of Settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
  Profile,
  General,
  Appearance,
  Layout,
  Conversations,
  Models,
  Skills,
  Connectors,
  ComputerUse,
  AppSnap,
  Mobile,
  Storage,
  Archive,
  Privacy,
  Advanced,
  Shortcuts,
  Editor,
  Terminal,
  LanguageServers,
  Commits,
  Accounts,
  Agents,
  Usage,
  AgentAccounts,
  ProjectsFolder,
  Secrets,
  Trust,
  Profiles,
  Backup,
  About,
}

/// One line of the list on the left. Pages that belong together share a line and are listed at the right of its content.
struct Entry {
  name: &'static str,
  icon: &'static str,
  pages: &'static [Page],
}

impl Entry {
  /// The page a click on the line opens: the first one the search finds, else the first.
  fn target(&self, query: &str) -> Page {
    self.pages.iter().copied().find(|page| page.matches(query)).unwrap_or(self.pages[0])
  }

  /// Whether the search finds the line, by its own name or by one of its pages.
  fn matches(&self, query: &str) -> bool {
    tr(self.name).to_lowercase().contains(query) || self.pages.iter().any(|page| page.matches(query))
  }
}

/// A line of the list, written short.
const fn entry(name: &'static str, icon: &'static str, pages: &'static [Page]) -> Entry {
  Entry { name, icon, pages }
}

/// The headings of the list on the left and the lines under each.
/// The first group has no heading: it is about the person and their sign-ins. The list is kept short on purpose: a new page joins
/// the line it belongs to before it gets a line of its own.
const SECTIONS: [(&str, &[Entry]); 5] = [
  (
    "",
    &[entry("Profile", "icons/user-round.svg", &[Page::Profile]), entry("Accounts", "icons/key-round.svg", &[Page::AgentAccounts, Page::Accounts])],
  ),
  (
    ws_product::NAME,
    &[
      entry("General", "icons/sliders-horizontal.svg", &[Page::General, Page::Privacy, Page::Advanced, Page::About]),
      entry("Appearance", "icons/palette.svg", &[Page::Appearance, Page::Layout]),
      entry("Conversations", "icons/message-square.svg", &[Page::Conversations]),
      entry("Keyboard shortcuts", "icons/keyboard.svg", &[Page::Shortcuts]),
      entry("Code", "icons/code.svg", &[Page::Editor, Page::Terminal, Page::LanguageServers, Page::Commits]),
    ],
  ),
  (
    "Agents",
    &[
      entry("Agents", "icons/bot.svg", &[Page::Agents, Page::Models, Page::Skills]),
      entry("Usage", "icons/gauge.svg", &[Page::Usage]),
      entry("Connections", "icons/plug.svg", &[Page::Connectors, Page::ComputerUse, Page::AppSnap, Page::Mobile]),
    ],
  ),
  ("Workspace", &[entry("Storage", "icons/hard-drive.svg", &[Page::Storage]), entry("Archive", "icons/archive.svg", &[Page::Archive])]),
  (
    "System",
    &[
      entry("Projects", "icons/folder-cog.svg", &[Page::ProjectsFolder]),
      entry("Security", "icons/shield-check.svg", &[Page::Secrets, Page::Trust]),
      entry("Data and profiles", "icons/users.svg", &[Page::Profiles, Page::Backup]),
    ],
  ),
];

/// Every line of the list, in order.
fn entries() -> impl Iterator<Item = &'static Entry> {
  SECTIONS.iter().flat_map(|(_, entries)| entries.iter())
}

/// Every page, in the order the list and its tabs show them.
fn pages() -> impl Iterator<Item = Page> {
  entries().flat_map(|entry| entry.pages.iter().copied())
}

impl Page {
  /// The page a caller names ("Git accounts", "Backup", …); General when the name is not known.
  pub(crate) fn named(name: &str) -> Self {
    pages().find(|page| page.english() == name).unwrap_or(Self::General)
  }

  /// Name the settings page in navigation and search results, in the interface language.
  fn label(self) -> &'static str {
    tr(self.english())
  }

  /// The page's English name: what callers ask for it by, whatever language is shown.
  fn english(self) -> &'static str {
    match self {
      Self::Profile => "Profile",
      Self::Layout => "Layout",
      Self::Conversations => "Conversations",
      Self::Models => "Models",
      Self::Skills => "Skills",
      Self::Connectors => "Connectors",
      Self::ComputerUse => "Computer use",
      Self::AppSnap => "AppSnap",
      Self::Mobile => "Mobile",
      Self::Storage => "Storage",
      Self::Archive => "Archive",
      Self::Privacy => "Privacy",
      Self::Advanced => "Advanced",
      Self::General => "General",
      Self::Appearance => "Appearance",
      Self::Editor => "Editor",
      Self::Terminal => "Terminal",
      Self::Commits => "Commits",
      Self::Shortcuts => "Keyboard shortcuts",
      Self::LanguageServers => "Language servers",
      Self::ProjectsFolder => "Projects folder",
      Self::Profiles => "Profiles",
      Self::Accounts => "Git accounts",
      Self::Agents => "Agents",
      Self::Usage => "Usage",
      Self::AgentAccounts => "Agent accounts",
      Self::Secrets => "Secrets",
      Self::Trust => "Trust",
      Self::Backup => "Backup",
      Self::About => "About",
    }
  }

  /// The icon of the page's tab.
  fn icon(self) -> &'static str {
    match self {
      Self::Profile => "icons/user-round.svg",
      Self::General => "icons/sliders-horizontal.svg",
      Self::Appearance => "icons/palette.svg",
      Self::Layout => "icons/panel-left.svg",
      Self::Conversations => "icons/message-square.svg",
      Self::Shortcuts => "icons/keyboard.svg",
      Self::Editor => "icons/code.svg",
      Self::Terminal => "icons/square-terminal.svg",
      Self::LanguageServers => "icons/server.svg",
      Self::Commits => "icons/git-commit-horizontal.svg",
      Self::Accounts => "icons/key-round.svg",
      Self::AgentAccounts => "icons/shield.svg",
      Self::Agents => "icons/bot.svg",
      Self::Models => "icons/cpu.svg",
      Self::Skills => "icons/book-open.svg",
      Self::Usage => "icons/gauge.svg",
      Self::Connectors => "icons/plug.svg",
      Self::ComputerUse => "icons/monitor.svg",
      Self::AppSnap => "icons/camera.svg",
      Self::Mobile => "icons/smartphone.svg",
      Self::ProjectsFolder => "icons/folder-cog.svg",
      Self::Storage => "icons/hard-drive.svg",
      Self::Archive => "icons/archive.svg",
      Self::Secrets => "icons/lock-keyhole.svg",
      Self::Trust => "icons/shield-check.svg",
      Self::Privacy => "icons/eye-off.svg",
      Self::Advanced => "icons/wrench.svg",
      Self::Profiles => "icons/users.svg",
      Self::Backup => "icons/download.svg",
      Self::About => "icons/info.svg",
    }
  }

  /// Build the descriptive text used to match a settings search.
  fn description(self) -> String {
    match self {
      Self::Profile => tr("settingsProfilePage").into(),
      Self::Layout => tr("settingsLayoutPage").into(),
      Self::Conversations => tr("settingsConversationsPage").into(),
      Self::Models => tr("settingsModelsPage").into(),
      Self::Skills => tr("settingsSkillsPage").into(),
      Self::Connectors => tr("settingsConnectorsPage").into(),
      Self::ComputerUse => tr("settingsComputerPage").into(),
      Self::AppSnap => tr("settingsAppSnapPage").into(),
      Self::Mobile => trf("settingsMobilePage", &[&ws_product::NAME]),
      Self::Storage => tr("settingsStoragePage").into(),
      Self::Archive => tr("settingsArchivePage").into(),
      Self::Privacy => tr("settingsPrivacyPage").into(),
      Self::Advanced => tr("settingsAdvancedPage").into(),
      Self::General => tr("settingsLanguageNotifications").into(),
      Self::Shortcuts => tr("settingsEveryCommand").into(),
      Self::Appearance => tr("settingsThemeColors").into(),
      Self::Editor => tr("settingsHowFilesSaved").into(),
      Self::Terminal => tr("settingsNewTerminals").into(),
      Self::Commits => tr("settingsHowCommit").into(),
      Self::LanguageServers => tr("settingsProgramsFind").into(),
      Self::ProjectsFolder => tr("settingsWhereNewCloned").into(),
      Self::Profiles => tr("settingsEachProfile").into(),
      Self::Agents => tr("settingsCodingAgents").into(),
      Self::Usage => tr("settingsHowMuchUsed").into(),
      Self::AgentAccounts => tr("settingsSignInsAgents").into(),
      Self::Accounts => trf("settingsConnectedAccount", &[&ws_product::NAME]),
      Self::Secrets => tr("settingsPasswordsKeys").into(),
      Self::Trust => tr("settingsProjectsTrust").into(),
      Self::Backup => tr("settingsBackUpSettings").into(),
      Self::About => trf("settingsVersionUpdates", &[&ws_product::NAME]),
    }
  }

  /// Words that find the page in the search besides its name.
  fn keywords(self) -> &'static str {
    match self {
      Self::Profile => "profile activity streak tokens heatmap statistics",
      Self::Layout => "layout sidebar terminal position preview tabs",
      Self::Conversations => "conversations chat steps unfold collapse",
      Self::Models => "models model effort commit message",
      Self::Skills => "skills skill claude codex",
      Self::Connectors => "connectors mcp server linear notion sentry vercel supabase stripe",
      Self::ComputerUse => "computer use desktop accessibility screen recording",
      Self::AppSnap => "appsnap screenshot window capture",
      Self::Mobile => "mobile phone iphone ios remote pair qr code",
      Self::Storage => "storage disk size data folder conversations attachments",
      Self::Archive => "archive archived conversations restore",
      Self::Privacy => "privacy analytics telemetry environment variables updates",
      Self::Advanced => "advanced quit data folder welcome",
      Self::General => "language notification command finished notice keep awake sleep power caffeinate",
      Self::Shortcuts => "keyboard shortcuts keys keymap bindings commands",
      Self::Appearance => "appearance theme opacity transparency glass carbon github light dark system color mode font size text code explorer preview",
      Self::Editor => "auto save minimap files",
      Self::Terminal => "terminal shell integration history scrollback zsh bash command",
      Self::Commits => "git commit conventional message branch merge pull request turn conversation automatic",
      Self::LanguageServers => "lsp language server rust analyzer typescript python pyright go gopls swift sourcekit clangd c++ install restart",
      Self::ProjectsFolder => "folder directory location path clone new create add all repositories change reset disk space size storage clean cleanup target node_modules build cache free",
      Self::Profiles => "profile window accounts separate",
      Self::Agents => "agent assistant claude codex opencode model effort permission mode plan chat command provider default",
      Self::Usage => "usage limits five hour week cost price spend tokens sessions statistics",
      Self::AgentAccounts => "agent account sign in out login usage limit",
      Self::Accounts => "github gitlab azure devops token keychain connect pull request permission",
      Self::Secrets => {
        "password key token environment variable env keychain signing api secret terminal import export backup bundle dotenv rename select"
      }
      Self::Trust => "trust trusted project revoke permission access secret grant language server script agent extension security",
      Self::Backup => "backup restore export import archive schedule automatic destination icloud dropbox sync retention recovery key password secrets migrate new machine",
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
  profiles: Entity<ProfileManager>,
  accounts: Entity<AccountsList>,
  secrets: Entity<SecretsList>,
  trust: Entity<TrustList>,
  backup: Entity<BackupPage>,
  disk: Entity<DiskUsage>,
  updates: Entity<UpdatePanel>,
  language_servers: Entity<LanguageServers>,
  /// The agent pages are made when first shown: making them runs the agents' programs.
  agents: Option<Entity<AgentSettings>>,
  agent_accounts: Option<Entity<AgentAccountsPage>>,
  /// Made anew each time the page is chosen, so that it asks for current figures.
  usage: Option<Entity<UsageView>>,
  /// The view of the shown page, for the pages that are made anew each time they are chosen so that they read what is there now.
  view: Option<(Page, AnyView)>,
  /// Made when first shown: it needs a window for its search field.
  shortcuts: Option<Entity<shortcuts::ShortcutList>>,
  search: Entity<InputState>,
  /// The window opacity slider.
  opacity: Entity<SliderState>,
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
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearch")));
    let percent = model.read(cx).preferences.window_opacity;
    let opacity = cx.new(|_| SliderState::new().min(MIN_WINDOW_OPACITY as f32).max(MAX_WINDOW_OPACITY as f32).step(1.).default_value(percent as f32));
    let subscriptions = vec![
      // Dragging the slider changes the window as it moves.
      cx.subscribe(&opacity, |this: &mut Self, _, event: &SliderEvent, cx| {
        if let SliderEvent::Change(value) = event {
          let percent = value.end().round() as u32;
          this.store.update(cx, |preferences| preferences.window_opacity = percent);
        }
      }),
      // A change made here or in another window of the profile redraws the controls.
      cx.observe(&model, |_, _, cx| cx.notify()),
      // The pairing code appears once it is made, and changes with a new secret.
      cx.observe_global::<crate::remote::RemoteAccess>(|_, cx| cx.notify()),
      cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| match event {
        InputEvent::Change => cx.notify(),
        // Enter opens the first page that matches.
        InputEvent::PressEnter { .. } => {
          let query = this.query(cx);
          // A page asked for by its own name wins over one that only mentions the words.
          match pages().find(|page| page.label().to_lowercase() == query).or_else(|| pages().find(|page| page.matches(&query))) {
            Some(page) => this.select(page, cx),
            None => cx.notify(),
          }
        }
        _ => {}
      }),
    ];
    let page = Page::named(page);
    let mut settings = Self {
      page,
      store: Store(model),
      workspace,
      fallback_dir,
      profiles,
      accounts,
      secrets,
      trust,
      backup,
      disk,
      updates,
      language_servers,
      agents: None,
      agent_accounts: None,
      usage: None,
      view: None,
      shortcuts: None,
      search: {
        // The search field has the keyboard when Settings opens, so pages can be chosen without the mouse.
        search.update(cx, |search, cx| search.focus(window, cx));
        search
      },
      scroll: ScrollHandle::new(),
      opacity,
      _subscriptions: subscriptions,
    };
    settings.select(page, cx);
    settings
  }

  /// Shows the page a caller names, when the window is already open.
  pub(crate) fn show_page(&mut self, name: &str, cx: &mut Context<Self>) {
    self.select(Page::named(name), cx);
  }

  /// Shows `page`, and gets what it needs from the application's window.
  fn select(&mut self, page: Page, cx: &mut Context<Self>) {
    self.page = page;
    self.view = None;
    self.scroll.set_offset(Default::default());
    if page == Page::Usage {
      // The window may be the one asking for this page, and then it can only be asked back once it is done.
      let (settings, workspace) = (cx.weak_entity(), self.workspace.clone());
      cx.defer(move |cx| {
        let view = workspace.update(cx, |workspace, cx| workspace.usage_view(cx));
        let _ = settings.update(cx, |settings, cx| {
          settings.usage = Some(view);
          cx.notify();
        });
      });
    }
    cx.notify();
  }

  /// Puts the keyboard in the search field.
  pub(crate) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
    self.search.update(cx, |search, cx| search.focus(window, cx));
  }

  /// Read the current settings search text.
  fn query(&self, cx: &App) -> String {
    self.search.read(cx).value().trim().to_lowercase()
  }

  /// Move to the page before or after the shown one among those matching the search.
  fn step_page(&mut self, forward: bool, cx: &mut Context<Self>) {
    let query = self.query(cx);
    let pages: Vec<Page> = pages().filter(|page| page.matches(&query)).collect();
    if pages.is_empty() {
      return;
    }
    let next = match pages.iter().position(|page| *page == self.page) {
      Some(index) => (index + if forward { 1 } else { pages.len() - 1 }) % pages.len(),
      None => 0,
    };
    self.select(pages[next], cx);
  }

  /// One line of the list on the left.
  fn nav_item(&self, entry: &'static Entry, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let selected = entry.pages.contains(&self.page);
    h_flex()
      .id(SharedString::from(format!("settings-page-{}", tr(entry.name))))
      .keyboard_row(cx)
      .aria_label(tr(entry.name))
      .gap_2p5()
      .mx_3()
      .px_2()
      .py_1()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(selected, |row| row.bg(palette.explorer_selected))
      .when(!selected, |row| row.hover(|row| row.bg(palette.hover)))
      .child(tile(entry.icon, cx).size_6().rounded_md())
      .child(Label::new(tr(entry.name)).text_color(if selected { palette.explorer_selected_text } else { palette.text }))
      .on_click(cx.listener(move |this, _, _, cx| {
        let page = entry.target(&this.query(cx));
        this.select(page, cx)
      }))
  }

  /// The pages that share the shown page's line, as a list down the right of the page: a line runs along it and marks the shown
  /// one. It lies over the right side of the scrolled area and stays while the page scrolls; a line with one page has none.
  fn page_menu(&self, entry: &'static Entry, cx: &mut Context<Self>) -> Option<Div> {
    if entry.pages.len() < 2 {
      return None;
    }
    let palette = colors(cx);
    let items: Vec<_> = entry
      .pages
      .iter()
      .map(|&page| {
        let chosen = page == self.page;
        div()
          .id(SharedString::from(format!("settings-tab-{}", page.label())))
          .test_support()
          .keyboard_stop(cx)
          .aria_label(page.label())
          .pl_4()
          .pr_2()
          .py_1p5()
          // The mark lies over the line of the list.
          .border_l_2()
          .border_color(if chosen { palette.text } else { palette.border })
          .cursor_pointer()
          .text_color(if chosen { palette.text } else { palette.text_secondary })
          .when(chosen, |item| item.font_weight(FontWeight::MEDIUM))
          .hover(|item| item.text_color(palette.text))
          .child(div().truncate().child(page.label()))
          .on_click(cx.listener(move |this, _, _, cx| this.select(page, cx)))
      })
      .collect();
    // The padding on the right leaves the window's edge to the page's scrollbar.
    Some(v_flex().absolute().top_0().right_0().bottom_0().w_48().pt_6().pr_4().children(items))
  }

  /// Render the settings navigation for the available pages.
  fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let query = self.query(cx);
    let mut any = false;
    let mut list = v_flex().gap_0p5().pb_3();
    for (heading, entries) in SECTIONS {
      let shown: Vec<&'static Entry> = entries.iter().filter(|entry| entry.matches(&query)).collect();
      if shown.is_empty() {
        continue;
      }
      any = true;
      let title = (!heading.is_empty()).then(|| {
        div()
          .px_6()
          .pt_3()
          .pb_1()
          .text_size(FONT_SIZE_SM)
          .font_weight(FontWeight::SEMIBOLD)
          .text_color(palette.text_secondary)
          .child(crate::strings::uppercase(tr(heading)))
      });
      list = list.children(title).children(shown.into_iter().map(|entry| self.nav_item(entry, cx)));
    }
    v_flex()
      .size_full()
      .bg(palette.rail)
      .child(
        v_flex()
          .gap_3()
          .px_4()
          .pt_5()
          .pb_2()
          // The arrows are unused by a one-line field, so from the search they walk the list of pages.
          .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
            "up" | "down" => {
              this.step_page(event.keystroke.key == "down", cx);
              cx.stop_propagation();
            }
            _ => {}
          }))
          .child(
            soft_input(&self.search, cx).bg(palette.surface_alt).prefix(Icon::empty().path("icons/search.svg").size_4()).suffix(
              Label::new(if cfg!(target_os = "macos") { "⌘F" } else { tr("settingsWindowCtrlF") })
                .text_size(FONT_SIZE_SM)
                .text_color(palette.text_secondary),
            ),
          ),
      )
      .child(
        div()
          .id("settings-pages")
          .flex_1()
          .min_h_0()
          .overflow_y_scroll()
          .child(list)
          .when(!any, |column| column.child(div().px_6().py_2().text_color(palette.text_secondary).child(tr("settingsNoSettings")))),
      )
  }

  /// One of a row of choices: filled with the accent while chosen, outlined otherwise.
  fn choice(id: impl Into<ElementId>, label: impl Into<SharedString>, chosen: bool, cx: &App) -> Button {
    let palette = colors(cx);
    let button = Button::new(id).label(label.into()).small();
    if chosen {
      button
        .custom(
          ButtonCustomVariant::new(cx).color(palette.accent).foreground(palette.on_accent).hover(palette.accent_hover).active(palette.accent_hover),
        )
        .bg(palette.accent)
    } else {
      button.outline()
    }
  }

  /// The choice of interface language.
  fn language_control(&self, cx: &App) -> impl IntoElement {
    let current = crate::strings::Locale::from_tag(&self.store.0.read(cx).preferences.locale);
    h_flex().gap_1().children(crate::strings::Locale::ALL.map(|locale| {
      let store = self.store.clone();
      Self::choice(SharedString::from(format!("language-{}", locale.tag())), locale.name(), current == locale, cx)
        .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.locale = locale.tag().to_owned()))
    }))
  }

  /// The history new terminals keep.
  fn scrollback_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.terminal_scrollback;
    h_flex().gap_1().children([1_000, DEFAULT_TERMINAL_SCROLLBACK, 50_000, *TERMINAL_SCROLLBACK.end()].map(|lines| {
      let store = self.store.clone();
      Self::choice(("scrollback", lines), format!("{}k", lines / 1_000), current == lines, cx)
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
        .tooltip(if delta < 0 { tr("settingsWindowSmaller") } else { tr("settingsWindowLarger") })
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
      .child(div().w_12().text_center().child(trf("settingsWindowValuePx", &[&value])))
      .child(step(1, value < max, "plus"))
      .when(value != default, |row| {
        row.child(
          Button::new(SharedString::from(format!("{id}-reset")))
            .ghost()
            .small()
            .label(tr("commonReset"))
            .on_click(move |_, _, cx| reset.update(cx, |preferences| *size(preferences) = default)),
        )
      })
  }

  /// The slider of the window's opacity with its percentage in a small box before it.
  fn opacity_control(&self, cx: &App) -> impl IntoElement {
    let percent = self.store.0.read(cx).preferences.window_opacity;
    let palette = colors(cx);
    h_flex()
      .gap_3()
      .items_center()
      // A fixed width: a label that grew and shrank with the digits would move the slider under the pointer while it is dragged.
      .child(
        div()
          .w_12()
          .flex_none()
          .py_0p5()
          .text_center()
          .rounded_md()
          .bg(palette.surface_alt)
          .font_family(cx.theme().mono_font_family.clone())
          .text_size(FONT_SIZE_SM)
          .child(format!("{percent}%")),
      )
      .child(div().w_48().child(Slider::new(&self.opacity).accessibility_label(tr("commonWindowOpacity"))))
  }

  /// The menu of the interface fonts.
  fn font_picker(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.font;
    let store = self.store.clone();
    let names = [(FontChoice::Geist, "Geist"), (FontChoice::Inter, "Inter"), (FontChoice::GitHub, tr("commonSystem"))];
    let label = names.iter().find(|(choice, _)| *choice == current).map_or("Geist", |(_, name)| *name);
    Button::new("interface-font").small().outline().label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
      for (choice, name) in names {
        let store = store.clone();
        menu = menu.item(
          PopupMenuItem::new(name).checked(choice == current).on_click(move |_, _, cx| store.update(cx, |preferences| preferences.font = choice)),
        );
      }
      menu
    })
  }

  /// The menu of the code fonts; without a choice the code follows the interface font.
  fn code_font_picker(&self, cx: &App) -> impl IntoElement {
    let preferences = &self.store.0.read(cx).preferences;
    let current = preferences.code_font.clone();
    let follows = preferences.font.mono_family();
    let store = self.store.clone();
    let label = if current.is_empty() { follows.to_string() } else { current.clone() };
    Button::new("code-font").small().outline().label(label).dropdown_caret(true).native_dropdown_menu(move |mut menu, _, _| {
      for family in ["Geist Mono", "Menlo", "Monaco"] {
        let store = store.clone();
        let chosen = if current.is_empty() { family == follows } else { family == current };
        menu = menu.item(
          PopupMenuItem::new(family)
            .checked(chosen)
            .on_click(move |_, _, cx| store.update(cx, |preferences| preferences.code_font = family.to_string())),
        );
      }
      menu
    })
  }

  /// A few changed lines in the chosen code font and size.
  fn font_preview(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let size = self.store.0.read(cx).preferences.code_font_size;
    let lines = include_str!("../assets/font_preview.txt").lines().map(|line| {
      let tint = match line.chars().next() {
        Some('+') => Some(palette.new),
        Some('-') => Some(palette.deleted),
        _ => None,
      };
      div().px_3().whitespace_nowrap().when_some(tint, |row, tint| row.bg(tint.opacity(0.12))).child(line.to_string())
    });
    v_flex().px_4().py_3().gap_2().child(Label::new(tr("commonPreview")).font_weight(FontWeight::MEDIUM)).child(
      v_flex()
        .py_2()
        .rounded_md()
        .overflow_hidden()
        .bg(palette.background)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(size as f32))
        .children(lines),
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
        Button::new("choose-projects-folder")
          .label(tr("commonChange"))
          .small()
          .outline()
          .on_click(move |_, _, cx| choose_projects_folder(choose.clone(), cx)),
      )
      .when(chosen.is_some(), |row| {
        row.child(
          Button::new("reset-projects-folder")
            .label(tr("commonReset"))
            .small()
            .ghost()
            .on_click(move |_, _, cx| reset.update(cx, |preferences| preferences.projects_dir = None)),
        )
      });
    card(
      &palette,
      vec![
        row("icons/folder-cog.svg", tr("settingsProjectsFolder"), tr("settingsNewCloned"), folder, cx),
        row(
          "icons/folder-plus.svg",
          tr("settingsAddEvery"),
          tr("settingsAddsEveryGit"),
          Button::new("add-all-projects")
            .label(tr("settingsWindowAddAll"))
            .small()
            .outline()
            .on_click(move |_, window, cx| workspace.update(cx, |workspace, cx| workspace.add_projects_from_folder(window, cx))),
          cx,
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
        plain_row("icons/tag.svg", tr("commonVersion"), value(env!("CARGO_PKG_VERSION").into()), cx),
        plain_row("icons/folder.svg", tr("settingsDataFolder"), value(display_path(&ws_storage::data_dir())), cx),
      ],
    );
    let launch_check = card(
      &palette,
      vec![row(
        "icons/refresh-cw.svg",
        tr("settingsCheckUpdates"),
        trf("settingsAsksGithubApi", &[&ws_product::NAME]),
        Switch::new("check-updates")
          .accessibility_label(tr("settingsCheckUpdates"))
          .checked(checking)
          .on_click(move |value, _, cx| store.update(cx, |preferences| preferences.check_updates = *value)),
        cx,
      )],
    );
    // The links come from the repository the releases are published from.
    let links = ws_updater::repository_slug().map(|slug| {
      let link = |mark: Mark, id: &'static str, title: &'static str, address: String| {
        let open = address.clone();
        plain_row(
          mark,
          title,
          Button::new(id)
            .label(address.trim_start_matches("https://").to_string())
            .small()
            .ghost()
            .icon(Icon::empty().path("icons/external-link.svg"))
            .on_click(move |_, _, cx| cx.open_url(&open)),
          cx,
        )
      };
      let base = format!("https://github.com/{slug}");
      card(
        &palette,
        vec![
          link("icons/book-marked.svg", "link-repository", tr("commonRepository"), base.clone()),
          link("icons/package.svg", "link-releases", tr("settingsWindowReleases"), format!("{base}/releases")),
          link("icons/circle-dot.svg", "link-issues", tr("commonIssues"), format!("{base}/issues")),
          plain_row(
            "icons/message-square.svg",
            tr("settingsReportProblem"),
            Button::new("send-feedback").label(tr("commonSendFeedback")).small().on_click(|_, _, cx| cx.dispatch_action(&crate::SendFeedback)),
            cx,
          ),
        ],
      )
    });
    v_flex().gap_4().child(self.updates.clone()).child(launch_check).child(info).children(links)
  }
}

/// The small quiet name over a block of a page.
pub(crate) fn section_title(title: &'static str) -> Div {
  div().px_1().font_weight(FontWeight::SEMIBOLD).opacity(0.65).child(title)
}

/// A heading of a page with, under it, what belongs to it.
pub(crate) fn section(title: &'static str, content: impl IntoElement) -> Div {
  v_flex().gap_2().child(section_title(title)).child(content)
}

/// A card under its heading.
pub(crate) fn group(title: &'static str, card: Div) -> Div {
  section(title, card)
}

/// The widest the column of a settings page gets.
const PAGE_WIDTH: Rems = Rems(44.);

/// A setting: its mark, its name and what it does at the left, its control at the right.
pub(crate) fn row(
  mark: impl Into<Option<Mark>>,
  title: &'static str,
  description: impl Into<SharedString>,
  control: impl IntoElement,
  cx: &App,
) -> Div {
  let palette = colors(cx);
  h_flex()
    .gap_3()
    .px_4()
    .py_3()
    .items_center()
    .justify_between()
    .children(mark.into().map(|icon| tile(icon, cx)))
    .child(
      v_flex()
        .gap_0p5()
        .flex_1()
        .min_w_0()
        .child(Label::new(title).font_weight(FontWeight::MEDIUM))
        .child(Label::new(description.into()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
    )
    .child(div().flex_none().ml_3().child(control))
}

/// A row that only states a value.
pub(crate) fn plain_row(mark: impl Into<Option<Mark>>, title: &'static str, value: impl IntoElement, cx: &App) -> Div {
  let palette = colors(cx);
  h_flex()
    .gap_3()
    .px_4()
    .py_3()
    .items_center()
    .children(mark.into().map(|icon| tile(icon, cx)))
    .child(div().flex_1().min_w_0().child(Label::new(title).text_color(palette.text_secondary)))
    .child(value)
}

/// Rows in one bordered box, separated by lines.
pub(crate) fn card(palette: &Colors, rows: Vec<Div>) -> Div {
  let last = rows.len().saturating_sub(1);
  v_flex()
    .w_full()
    .rounded_xl()
    .border_1()
    .border_color(palette.border)
    .bg(palette.surface)
    .overflow_hidden()
    .children(rows.into_iter().enumerate().map(|(index, row)| row.when(index < last, |row| row.border_b_1().border_color(palette.border))))
}

impl SettingsWindow {
  /// The button that puts the settings of a page back as they shipped, while any of them differs.
  fn restore_defaults(&self, page: Page, cx: &App) -> Option<Button> {
    let restore: fn(&mut Preferences) = match page {
      Page::General => |preferences| {
        let defaults = Preferences::default();
        preferences.locale = defaults.locale;
        preferences.command_finished_notice = defaults.command_finished_notice;
        preferences.keep_awake = defaults.keep_awake;
      },
      Page::Layout => |preferences| {
        let defaults = Preferences::default();
        preferences.preview_editors = defaults.preview_editors;
      },
      Page::Conversations => |preferences| {
        let defaults = Preferences::default();
        preferences.expand_tool_steps = defaults.expand_tool_steps;
      },
      Page::Advanced => |preferences| preferences.confirm_quit = Preferences::default().confirm_quit,
      Page::Appearance => |preferences| {
        let defaults = Preferences::default();
        preferences.theme = defaults.theme;
        preferences.palette = defaults.palette;
        preferences.window_opacity = defaults.window_opacity;
        preferences.font = defaults.font;
        preferences.code_font = defaults.code_font;
        preferences.code_font_size = defaults.code_font_size;
        preferences.explorer_font_size = defaults.explorer_font_size;
      },
      Page::Editor => |preferences| {
        let defaults = Preferences::default();
        preferences.auto_save = defaults.auto_save;
        preferences.hide_minimap = defaults.hide_minimap;
      },
      Page::Terminal => |preferences| {
        let defaults = Preferences::default();
        preferences.shell_integration = defaults.shell_integration;
        preferences.persistent_terminals = defaults.persistent_terminals;
        preferences.terminal_scrollback = defaults.terminal_scrollback;
      },
      Page::Commits => |preferences| {
        let defaults = Preferences::default();
        preferences.conventional_commits = defaults.conventional_commits;
        preferences.branch_after_turn = defaults.branch_after_turn;
        preferences.merge_after_turn = defaults.merge_after_turn;
        preferences.comment_on_issues = defaults.comment_on_issues;
      },
      _ => return None,
    };
    let current = self.store.preferences(cx);
    let mut restored = current.clone();
    restore(&mut restored);
    let store = self.store.clone();
    (restored != current).then(|| {
      Button::new("settings-restore").small().outline().label(tr("settingsRestoreDefaults")).on_click(move |_, _, cx| store.update(cx, restore))
    })
  }

  /// The view of one of the pages that have their own, made when the page is first drawn after being chosen.
  fn made_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
    if let Some((_, view)) = self.view.as_ref().filter(|(page, _)| *page == self.page) {
      return view.clone();
    }
    let (model, workspace) = (self.store.0.clone(), self.workspace.clone());
    let view: AnyView = match self.page {
      Page::Models => cx.new(|cx| models::ModelsPage::new(model, workspace, window, cx)).into(),
      Page::Skills => cx.new(|cx| library::SkillsPage::new(workspace, cx)).into(),
      Page::Connectors => cx.new(|cx| library::ConnectorsPage::new(model, workspace, window, cx)).into(),
      Page::Storage => cx.new(library::StoragePage::new).into(),
      Page::Archive => cx.new(|cx| library::ArchivePage::new(workspace, cx)).into(),
      _ => cx.new(|cx| profile::ProfilePage::new(model, cx)).into(),
    };
    self.view = Some((self.page, view.clone()));
    view
  }

  /// The settings navigation and the page matching the current selection. The workspace puts them in the resizable group it shares
  /// with the sidebar (see `settings::settings_split`), with the activity row over the menu.
  pub(crate) fn parts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
    let palette = colors(cx);
    let content = match self.page {
      Page::Agents => {
        let model = self.store.0.clone();
        self.agents.get_or_insert_with(|| cx.new(|cx| AgentSettings::new(model, cx))).clone().into_any_element()
      }
      Page::AgentAccounts => {
        let (model, workspace) = (self.store.0.clone(), self.workspace.clone());
        self.agent_accounts.get_or_insert_with(|| cx.new(|cx| AgentAccountsPage::new(model, workspace, cx))).clone().into_any_element()
      }
      // Empty for the one frame until the view is made.
      Page::Usage => self.usage.clone().map_or_else(|| div().into_any_element(), IntoElement::into_any_element),
      Page::Shortcuts => self.shortcuts.get_or_insert_with(|| cx.new(|cx| shortcuts::ShortcutList::new(window, cx))).clone().into_any_element(),
      Page::General => self.general(cx).into_any_element(),
      Page::Appearance => self.appearance(cx).into_any_element(),
      Page::Editor => self.editor(cx).into_any_element(),
      Page::Terminal => self.terminal(cx).into_any_element(),
      Page::Commits => self.commits(cx).into_any_element(),
      Page::LanguageServers => self.language_servers.clone().into_any_element(),
      Page::ProjectsFolder => v_flex().gap_6().child(self.projects_folder_page(cx)).child(self.disk.clone()).into_any_element(),
      Page::Profiles => self.profiles.clone().into_any_element(),
      Page::Accounts => self.accounts.clone().into_any_element(),
      Page::Secrets => self.secrets.clone().into_any_element(),
      Page::Trust => self.trust.clone().into_any_element(),
      Page::Backup => self.backup.clone().into_any_element(),
      Page::About => self.about(cx).into_any_element(),
      Page::Layout => self.layout(cx).into_any_element(),
      Page::Conversations => self.conversations(cx).into_any_element(),
      Page::ComputerUse => self.computer_use(cx).into_any_element(),
      Page::AppSnap => self.app_snap(cx).into_any_element(),
      Page::Mobile => self.mobile(cx).into_any_element(),
      Page::Privacy => self.privacy(cx).into_any_element(),
      Page::Advanced => self.advanced(cx).into_any_element(),
      Page::Profile | Page::Models | Page::Skills | Page::Connectors | Page::Storage | Page::Archive => self.made_view(window, cx).into_any_element(),
    };
    let page = self.page;
    let restore = self.restore_defaults(page, cx);
    let entry = entries().find(|entry| entry.pages.contains(&page));
    let title = entry.map_or_else(|| page.label(), |entry| tr(entry.name));
    let page_menu = entry.and_then(|entry| self.page_menu(entry, cx));
    let header = h_flex()
      .w_full()
      .gap_4()
      .items_start()
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .gap_2()
          .child(h_flex().gap_3().items_center().children(entry.map(|_| tile(page.icon(), cx))).child(div().text_xl().font_semibold().child(title)))
          .child(Label::new(page.description()).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      )
      .children(restore);
    // The scrolled area is as wide as the page, so its scrollbar is at the window's edge; the column keeps clear of the menu.
    let has_menu = page_menu.is_some();
    let scrolling = div()
      .relative()
      .flex_1()
      .min_w_0()
      .h_full()
      .child(
        div()
          .id("settings-body")
          .size_full()
          .overflow_y_scroll()
          .track_scroll(&self.scroll)
          // A centered column: rows stay easy to read in a wide window. The title is the first thing in it and scrolls away with
          // the rest.
          .child(
            v_flex()
              .w_full()
              .items_center()
              .when(has_menu, |column| column.pr_48())
              .child(v_flex().w_full().max_w(PAGE_WIDTH).px_6().py_4().gap_4().child(header).child(content)),
          ),
      )
      .child(div().absolute().inset_0().child(
        Scrollbar::new(&self.scroll).id("settings-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Always).viewport_from_layout(),
      ));
    let body = h_flex().relative().flex_1().min_w_0().h_full().child(scrolling).children(page_menu);
    let menu = div().size_full().text_size(FONT_SIZE).child(self.sidebar(cx)).into_any_element();
    (menu, div().size_full().bg(palette.background).text_size(FONT_SIZE).child(body).into_any_element())
  }
}
