//! The Settings view, shown in a large modal over the window: pages grouped by what they are for in a flat list on the left (with a
//! search that finds a page by the settings on it), and on the right the chosen page as titled groups of cards. A row of a card is a
//! setting's name and description with its control at the right.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_accounts::AgentAccountsPage,
  agent_settings::AgentSettings,
  backup_page::BackupPage,
  components::{choice_menu, display_path},
  connections::AccountsList,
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
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Enter, InputEvent, InputState},
    label::Label,
    menu::PopupMenuItem,
    scroll::ScrollableElement as _,
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
  },
  *,
};
use look::{tile, Mark};
use std::path::PathBuf;
use std::rc::Rc;
use ws_storage::{FontChoice, Preferences, DEFAULT_TERMINAL_SCROLLBACK, FONT_SIZES, MAX_WINDOW_OPACITY, MIN_WINDOW_OPACITY, TERMINAL_SCROLLBACK};

mod appearance;
mod archive;
mod general;
mod layout;
mod library;
pub(crate) mod look;
mod mobile;
// The browser tabs a phone may be given, one switch each.
mod mobile_browser;
mod models;
mod nav;
mod parts;
mod profile;
mod shortcuts;
mod storage;
pub(crate) use storage::remote_storage;
mod storage_contents;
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
  Shortcuts,
  Experimental,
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
}

/// The headings of the list on the left and the pages under each. Every page has a line of its own, so nothing is hidden behind
/// another page.
const SECTIONS: [(&str, &[Page]); 7] = [
  ("Accounts", &[Page::Profile, Page::AgentAccounts, Page::Accounts, Page::Profiles]),
  ("Application", &[Page::General, Page::Appearance, Page::Layout, Page::Conversations, Page::Shortcuts, Page::Experimental]),
  ("Code", &[Page::Editor, Page::Terminal, Page::LanguageServers, Page::Commits]),
  ("Agents", &[Page::Agents, Page::Models, Page::Skills, Page::Usage]),
  ("Connections", &[Page::Connectors, Page::ComputerUse, Page::AppSnap, Page::Mobile]),
  ("Projects and data", &[Page::ProjectsFolder, Page::Storage, Page::Archive, Page::Backup]),
  ("Security", &[Page::Secrets, Page::Trust, Page::Privacy]),
];

/// Every page, in the order the list shows them.
fn pages() -> impl Iterator<Item = Page> {
  SECTIONS.iter().flat_map(|(_, pages)| pages.iter().copied())
}

impl Page {
  /// The page a caller names ("Git accounts", "Backup", …); General when the name is not known.
  pub(crate) fn named(name: &str) -> Self {
    pages().find(|page| page.english() == name).unwrap_or(Self::General)
  }

  /// Name the settings page in navigation and search results, in the interface language.
  fn label(self) -> &'static str {
    match self {
      // The English name is also what the archive action of a conversation says, which other languages word as a verb.
      Self::Archive => tr("settingsNameArchive"),
      // Named for what it shows, so that it is not mistaken for Profiles.
      Self::Profile => tr("commonActivity"),
      _ => tr(self.english()),
    }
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
      Self::General => "General",
      Self::Appearance => "Appearance",
      Self::Editor => "Editor",
      Self::Terminal => "Terminal",
      Self::Commits => "Commits",
      Self::Shortcuts => "Keyboard shortcuts",
      Self::Experimental => "Experimental",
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
    }
  }

  /// The icon of the page in the list and over it.
  fn icon(self) -> &'static str {
    match self {
      Self::Profile => "icons/user-round.svg",
      Self::General => "icons/sliders-horizontal.svg",
      Self::Appearance => "icons/palette.svg",
      Self::Layout => "icons/panel-left.svg",
      Self::Conversations => "icons/message-square.svg",
      Self::Shortcuts => "icons/keyboard.svg",
      Self::Experimental => "icons/flask-conical.svg",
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
      Self::Profiles => "icons/users.svg",
      Self::Backup => "icons/download.svg",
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
      Self::General => tr("settingsLanguageNotifications").into(),
      Self::Shortcuts => tr("settingsEveryCommand").into(),
      Self::Experimental => tr("settingsExperimentalPage").into(),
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
    }
  }

  /// Words that find the page in the search besides its name.
  fn keywords(self) -> &'static str {
    match self {
      Self::Profile => "profile activity streak tokens heatmap statistics",
      Self::Layout => "layout sidebar terminal position",
      Self::Conversations => "conversations chat steps unfold collapse",
      Self::Models => "models model effort",
      Self::Skills => "skills skill claude codex",
      Self::Connectors => "connectors mcp server linear notion sentry vercel supabase stripe",
      Self::ComputerUse => "computer use desktop accessibility screen recording",
      Self::AppSnap => "appsnap screenshot window capture",
      Self::Mobile => "mobile phone iphone ios remote pair qr code",
      Self::Storage => "storage disk size data folder conversations attachments space clean cleanup cache logs free",
      Self::Archive => "archive archived conversations restore",
      Self::Privacy => "privacy analytics telemetry environment variables updates",
      Self::General => {
        "language notification command finished notice keep awake sleep power caffeinate version update about release download restart launch check repository github link issues feedback advanced quit data folder welcome"
      }
      Self::Shortcuts => "keyboard shortcuts keys keymap bindings commands",
      Self::Experimental => "experimental labs beta notification inbox center",
      Self::Appearance => "appearance theme opacity transparency glass carbon github vercel azure devops gitlab light dark system color mode font size text code explorer preview",
      Self::Editor => "auto save files preview tabs open",
      Self::Terminal => "terminal shell integration history scrollback zsh bash command",
      Self::Commits => "git commit conventional message model ai generate branch merge pull request turn conversation automatic",
      Self::LanguageServers => "lsp language server rust analyzer typescript python pyright go gopls swift sourcekit clangd c++ install restart",
      Self::ProjectsFolder => "folder directory location path clone new create add all repositories change reset",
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
  /// The search over the list of pages.
  search: Entity<InputState>,
  /// Where the list of pages is scrolled to.
  nav_scroll: ScrollHandle,
  /// Where the shown page is scrolled to.
  page_scroll: ScrollHandle,
  /// The window opacity slider.
  opacity: Entity<SliderState>,
  /// Holds the keyboard inside the modal, so that Escape and Tab reach it and not what is under it.
  focus: FocusHandle,
  /// Gets the keyboard back when the modal is closed.
  previous_focus: Option<FocusHandle>,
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
    let language_servers = cx.new(|cx| LanguageServers::new(model.clone(), workspace.clone(), cx));
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("settingsSearch")));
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
      // A search that hides the shown page moves to the first one it leaves.
      cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
          let query = this.query(cx);
          match pages().find(|page| page.matches(&query)).filter(|_| !this.page.matches(&query)) {
            Some(page) => this.select(page, cx),
            None => this.reveal_row(cx),
          }
          cx.notify();
        }
      }),
    ];
    let page = Page::named(page);
    // Read before the search takes the keyboard.
    let previous_focus = window.focused(cx);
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
      updates,
      language_servers,
      agents: None,
      agent_accounts: None,
      usage: None,
      view: None,
      shortcuts: None,
      search,
      nav_scroll: ScrollHandle::new(),
      page_scroll: ScrollHandle::new(),
      opacity,
      focus: cx.focus_handle(),
      previous_focus,
      _subscriptions: subscriptions,
    };
    settings.select(page, cx);
    // The search field has the keyboard when Settings opens, so pages can be chosen without the mouse.
    settings.focus_search(window, cx);
    settings
  }

  /// Shows the page a caller names, when the window is already open.
  pub(crate) fn show_page(&mut self, name: &str, cx: &mut Context<Self>) {
    self.select(Page::named(name), cx);
  }

  /// Shows `page` from its top, with its row of the list in sight.
  fn select(&mut self, page: Page, cx: &mut Context<Self>) {
    self.page_scroll.set_offset(Point::default());
    self.enter(page, cx);
    self.reveal_row(cx);
  }

  /// Gets what `page` needs from the application's window as it comes to be shown.
  fn enter(&mut self, page: Page, cx: &mut Context<Self>) {
    self.page = page;
    self.view = None;
    // The servers that can be shared with a phone are looked for when the page is opened.
    if page == Page::Mobile {
      cx.defer(crate::remote_previews::look);
      cx.defer(crate::remote_browser::look);
    }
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
    self.search.read(cx).focus_handle(cx).focus(window, cx);
  }

  /// What had the keyboard before Settings opened.
  pub(crate) fn previous_focus(&self) -> Option<FocusHandle> {
    self.previous_focus.clone()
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

  /// Enter in the search opens the page asked for by its own name, or else the first one that matches.
  fn open_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    // Enter in a field of a page belongs to that field.
    if !self.search.read(cx).focus_handle(cx).is_focused(window) {
      cx.propagate();
      return;
    }
    let query = self.query(cx);
    if let Some(page) = pages().find(|page| page.label().to_lowercase() == query).or_else(|| pages().find(|page| page.matches(&query))) {
      self.select(page, cx);
    }
  }

  /// The shown page: a one-line heading with its name, its restore button and the close button, over what it is
  /// for and its blocks.
  fn page_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let page = self.page;
    // A search that finds nothing leaves no page to show; the list says so.
    let found = pages().any(|listed| listed.matches(&self.query(cx)));
    let parts = if found { self.parts(page, cx) } else { Vec::new() };
    let blocks: Vec<AnyElement> = parts.into_iter().map(|part| self.block(part, window, cx)).collect();
    // The heading stands in the same centered column as the blocks under it.
    let column = || div().w_full().max_w(PAGE_WIDTH).mx_auto();
    let title = found.then(|| {
      column().child(
        h_flex()
          .id(SharedString::from(format!("settings-title-{}", page.english())))
          .test_support()
          .gap_3()
          .items_center()
          .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(page.label()))
          .children(self.restore_defaults(page, cx)),
      )
    });
    // What the page is for scrolls with its blocks, so the heading above stays one line tall.
    let description = found.then(|| column().flex_none().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(page.description()));
    // Closing sits at the far right of the window, and is there also when a search finds no page.
    let close = Button::new("settings-close")
      .ghost()
      .small()
      .icon(Icon::new(IconName::Close))
      .tooltip(tr("commonCloseEsc"))
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::CloseSettings), cx));
    // The padding is the same on both sides, so the name stays centered with the blocks and clear of the button.
    let header = h_flex()
      .relative()
      .flex_none()
      .h_12()
      .px_12()
      .items_center()
      .border_b_1()
      .border_color(palette.border)
      .children(title)
      .child(h_flex().absolute().top_0().bottom_0().right_3().items_center().child(close));
    v_flex().flex_1().min_w_0().h_full().child(header).child(
      div()
        .flex_1()
        .min_h_0()
        .relative()
        .child(
          v_flex()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.page_scroll)
            .p_4()
            .gap_6()
            .children(description)
            .children(blocks.into_iter().map(|block| column().flex_none().child(block))),
        )
        .vertical_scrollbar(&self.page_scroll),
    )
  }

  /// The choice of interface language.
  fn language_control(&self, cx: &App) -> impl IntoElement {
    let current = crate::strings::Locale::from_tag(&self.store.0.read(cx).preferences.locale);
    let locales = crate::strings::Locale::ALL;
    let chosen = locales.iter().position(|locale| *locale == current).unwrap_or(0);
    let store = self.store.clone();
    let pick = Rc::new(move |position: usize, cx: &mut App| store.update(cx, |preferences| preferences.locale = locales[position].tag().to_owned()));
    choice_menu("language", locales.iter().map(|locale| locale.name().into()).collect(), chosen, pick)
  }

  /// The history new terminals keep.
  fn scrollback_control(&self, cx: &App) -> impl IntoElement {
    let current = self.store.0.read(cx).preferences.terminal_scrollback;
    let mut sizes = vec![1_000, DEFAULT_TERMINAL_SCROLLBACK, 50_000, *TERMINAL_SCROLLBACK.end()];
    // A size written into the preferences by hand is offered too, so the button never names another one.
    if !sizes.contains(&current) {
      sizes.push(current);
      sizes.sort_unstable();
    }
    let labels = sizes.iter().map(|lines| format!("{}k", lines / 1_000).into()).collect();
    let chosen = sizes.iter().position(|lines| *lines == current).unwrap_or(0);
    let store = self.store.clone();
    let pick = Rc::new(move |position: usize, cx: &mut App| store.update(cx, |preferences| preferences.terminal_scrollback = sizes[position]));
    choice_menu("scrollback", labels, chosen, pick)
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

  /// The update status, its actions and the check at launch.
  fn updates_card(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let checking = self.store.0.read(cx).preferences.check_updates;
    let store = self.store.clone();
    let version = div().text_color(palette.text_secondary).child(env!("CARGO_PKG_VERSION"));
    card(
      &palette,
      vec![
        div().px_4().py_3().child(self.updates.clone()),
        row(
          "icons/refresh-cw.svg",
          tr("settingsCheckUpdates"),
          trf("settingsAsksGithubApi", &[&ws_product::NAME]),
          Switch::new("check-updates")
            .accessibility_label(tr("settingsCheckUpdates"))
            .checked(checking)
            .on_click(move |value, _, cx| store.update(cx, |preferences| preferences.check_updates = *value)),
          cx,
        ),
        plain_row("icons/tag.svg", tr("commonVersion"), version, cx),
      ],
    )
  }

  /// Where to find the project and report a problem; none in a build that has no repository.
  fn project_links(&self, cx: &App) -> Option<Div> {
    let palette = colors(cx);
    // The links come from the repository the releases are published from.
    ws_updater::repository_slug().map(|slug| {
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
    })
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

/// A setting: its mark, its name and what it does at the left, its control at the right. A setting whose name says it all
/// has an empty description, which takes no line.
pub(crate) fn row(
  mark: impl Into<Option<Mark>>,
  title: impl Into<SharedString>,
  description: impl Into<SharedString>,
  control: impl IntoElement,
  cx: &App,
) -> Div {
  let palette = colors(cx);
  let description: SharedString = description.into();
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
        // Only a description with words gets the second line.
        .children((!description.is_empty()).then(|| Label::new(description).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))),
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
        preferences.confirm_quit = defaults.confirm_quit;
      },
      Page::Experimental => |preferences| {
        let defaults = Preferences::default();
        preferences.notification_center = defaults.notification_center;
      },
      Page::Conversations => |preferences| {
        let defaults = Preferences::default();
        preferences.expand_tool_steps = defaults.expand_tool_steps;
        preferences.assistant_titles = defaults.assistant_titles;
        preferences.app_tools = defaults.app_tools;
        (preferences.cap_turn, preferences.cap_thread, preferences.cap_workflow) = (defaults.cap_turn, defaults.cap_thread, defaults.cap_workflow);
      },
      Page::Appearance => |preferences| {
        let defaults = Preferences::default();
        preferences.theme = defaults.theme;
        preferences.palette = defaults.palette;
        preferences.window_opacity = defaults.window_opacity;
        preferences.window_auto_dim = defaults.window_auto_dim;
        preferences.font = defaults.font;
        preferences.code_font = defaults.code_font;
        preferences.code_font_size = defaults.code_font_size;
        preferences.explorer_font_size = defaults.explorer_font_size;
      },
      Page::Editor => |preferences| {
        let defaults = Preferences::default();
        preferences.auto_save = defaults.auto_save;
        preferences.preview_editors = defaults.preview_editors;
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
        preferences.verify_issues = defaults.verify_issues;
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
  fn made_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    if let Some((_, view)) = self.view.as_ref().filter(|(page, _)| *page == self.page) {
      return view.clone().into_any_element();
    }
    let (model, workspace) = (self.store.0.clone(), self.workspace.clone());
    let view: AnyView = match self.page {
      Page::Models => cx.new(|cx| models::ModelsPage::new(model, window, cx)).into(),
      Page::Skills => cx.new(|cx| library::SkillsPage::new(workspace, cx)).into(),
      Page::Connectors => cx.new(|cx| library::ConnectorsPage::new(model, workspace, window, cx)).into(),
      Page::Storage => cx.new(|cx| storage::StoragePage::new(window, cx)).into(),
      Page::Archive => cx.new(|cx| archive::ArchivePage::new(workspace, window, cx)).into(),
      _ => cx.new(|cx| profile::ProfilePage::new(model, cx)).into(),
    };
    self.view = Some((self.page, view.clone()));
    view.into_any_element()
  }
}

// The modal itself: the list of pages beside the chosen page.
impl Render for SettingsWindow {
  /// Draw the list beside the chosen page.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div()
      .id("settings-body")
      .test_support()
      .size_full()
      .text_size(FONT_SIZE)
      // The arrows are unused by a one-line field, so from the search they walk the list of pages.
      .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
        if matches!(event.keystroke.key.as_str(), "up" | "down") && this.search.read(cx).focus_handle(cx).is_focused(window) {
          this.step_page(event.keystroke.key == "down", cx);
          cx.stop_propagation();
        }
      }))
      .capture_action(cx.listener(|this, _: &Enter, window, cx| this.open_match(window, cx)))
      .child(h_flex().size_full().items_start().child(self.nav(cx)).child(self.page_view(window, cx)))
  }
}

impl SettingsWindow {
  /// The handle that keeps the keyboard inside the modal.
  pub(crate) fn focus_handle(&self) -> FocusHandle {
    self.focus.clone()
  }
}
