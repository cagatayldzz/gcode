//! Builds a window: its entities, its subscriptions and its recurring tasks.

use super::file_actions::FileActions;
use super::{
  account_usage, projects, thread_selection, GitView, SidebarTab, Workspace, ACTIVITY_LOG_HEIGHT, BACKGROUND_REFRESH_EVERY, COMMIT_PLACEHOLDER,
  HISTORY_PAGE, PANEL_REFRESH_EVERY, REFRESH_INTERVAL, RIGHT_PANEL_WIDTH, WATCHED_REFRESH_EVERY,
};
use crate::project_state::Retained;
use crate::strings::{tr, trf};
use crate::{
  all_changes::AllChanges,
  change_view::ChangeView,
  commit_view::CommitView,
  editor::{ActiveTab, BreadcrumbClicked, BufferEdited, EditorPanel, LanguageHint, LanguageSettingsRequested, OpenLocation},
  extensions,
  settings::settings_for,
  theme::apply_theme,
};
use gpui_kit::{
  component::{
    dock::{panel_handle, DockLayout},
    input::{InputEvent, InputState, TextareaState},
    VirtualListScrollHandle,
  },
  *,
};
use std::{
  cell::{Cell, RefCell},
  collections::{HashMap, HashSet},
  rc::Rc,
};
use ws_storage::{Profile, ProjectList};

impl Workspace {
  /// Initialize and wire the editor, panels, and persisted state for a profile window.
  pub fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
    // The first window of a profile loads its settings; later windows of it share them.
    let history_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("constructSearchCommits")));
    let settings = settings_for(&profile, cx);
    // Label the simulated workspace in the system window title and the visible title band.
    let title_suffix = if ws_simulations::is_active(cx) { tr("constructSimulation") } else { "" };
    window.set_window_title(&trf("constructTitleSuffix", &[&ws_product::NAME, &profile.name, &title_suffix]));
    {
      let preferences = settings.read(cx).preferences.clone();
      apply_theme(&preferences, window, cx);
    }
    let placement = Rc::new(Cell::new(None));
    let dock = crate::dock_skin::dock_area("workspace-dock", window, cx);
    let editor_panel = cx.new(|cx| EditorPanel::new(window, cx));
    editor_panel.update(cx, |editor, _| editor.set_tab_preferences(settings.clone()));
    let mut projects = ProjectList::load(&profile.projects_path());
    // After a launch that did not finish, the first window opens without the project that was open: it may be what crashed. The saved
    // list stays as it is, so the project is one pick away.
    let safe_start = ws_storage::take_safe_start();
    if safe_start.is_some() {
      crate::session_host::leave_kept_terminals();
    }
    if safe_start.is_some() {
      projects.active = None;
    }
    editor_panel.update(cx, |editor, cx| {
      for project in &projects.projects {
        editor.set_editor_preferences(project.path.clone(), project.editor, cx);
      }
      editor.start_recovery(&profile, &projects, window, cx);
    });
    dock.update(cx, |area, cx| {
      area.set_center(DockLayout::h_split().child(DockLayout::tabs().panel_view(panel_handle(editor_panel.clone()), cx), None), window, cx);
    });
    let commit_view = cx.new({
      let settings = settings.clone();
      |_| CommitView::new(settings)
    });
    let change_view = cx.new({
      let settings = settings.clone();
      |_| ChangeView::new(settings)
    });
    let composer_model_search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearchModels")));
    let composer_input = cx.new(|cx| {
      let (fewest, most) = crate::message_box::MESSAGE_LINES;
      TextareaState::new(window, cx).auto_grow(fewest, most).placeholder(tr("commonAskAnythingFiles"))
    });
    let navigator_search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("constructSearchSessions")));
    let project_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("constructFindAProject")));
    let account_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("footerFindAccount")));
    let commit_message = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).placeholder(tr(COMMIT_PLACEHOLDER)));
    let branch_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonFindOrCreate")));
    let changes_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonFilter")));
    let extensions_panel = cx.new(|cx| extensions::ExtensionsPanel::new(window, cx));
    // Made with the window and idle until its card is first opened: no Keychain read and no web view before that.
    let keychain = settings.read(cx).accounts.keychain();
    let spotify = cx.new(|cx| ws_spotify::Spotify::new(crate::spotify_shell::vault(keychain), window, cx));
    let extension_page = cx.new(|cx| extensions::ExtensionPage::new(extensions_panel.clone(), cx));
    let compare_filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("constructSelectBranch")));
    let mut this = Self {
      projects,
      profile,
      settings: settings.clone(),
      git: None,
      file_status: Rc::default(),
      expanded: HashSet::new(),
      rows: Vec::new(),
      folder_states: Vec::new(),
      selected_entry: None,
      explorer_selection: HashSet::new(),
      selection_anchor: None,
      selected_change: None,
      sidebar_visible: !settings.read(cx).preferences.sidebar_hidden,
      zen: false,
      sidebar_tab: SidebarTab::default(),
      pane_tabs: Vec::new(),
      terminal_pane_tab: false,
      device_pane: false,
      device_before: Default::default(),
      device_screen: None,
      device_second: None,
      device_split: false,
      _usage: Self::watch_usage(account_usage::FIRST, cx),
      _usage_now: Task::ready(()),
      limit_warned: Default::default(),
      limit_quiet: Default::default(),
      window_handle: window.window_handle(),
      _account_names: Task::ready(()),
      usage_logs: Default::default(),
      hovered_file: None,
      hovered_folder: None,
      retained: Retained::default(),
      focus_handle: cx.focus_handle(),
      _setup_subscription: None,
      _clone_subscription: None,
      clone_task: None,
      clone_work: None,
      _dialog_subscription: None,
      _favorite_subscription: None,
      references_task: None,
      app_settings: None,
      explorer_scroll: UniformListScrollHandle::default(),
      search_open: false,
      explorer_search: false,
      search_state: cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearch"))),
      search_subscriptions: Vec::new(),
      search_replace: cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonReplace"))),
      search_include: cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonEGRsSrc"))),
      search_exclude: cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonEGLockVendor"))),
      search_options: Default::default(),
      search_show_replace: false,
      search_preserve_case: false,
      search_occurrences: 0,
      search_files: 0,
      search_error: None,
      replacement_task: None,
      search_collapsed: HashSet::new(),
      search_results: Vec::new(),
      search_scroll: UniformListScrollHandle::default(),
      search_task: None,
      search_cancellation: None,
      jobs: Default::default(),
      search_epoch: 0,
      excluded: HashSet::new(),
      chosen_changes: HashSet::new(),
      choice_anchor: None,
      composer: None,
      composer_input: composer_input.clone(),
      composer_attachments: Vec::new(),
      composer_marked: Vec::new(),
      composer_pasted: Vec::new(),
      composer_context: None,
      confirmed_large: None,
      measuring: None,
      thread_drafts: Vec::new(),
      left_draft: None,
      unsaved_drafts: HashSet::new(),
      draft_writer: None,
      composer_model_search: composer_model_search.clone(),
      video_preview: None,
      chats: Vec::new(),
      shown_chat: None,
      picked: thread_selection::Picked::new(cx),
      // Every change of the conversation on screen notifies the window, so this follows it wherever it is changed.
      // The notifications of a conversation follow it on and off the screen.
      _chat_subscriptions: vec![
        cx.observe_self(Self::mark_shown_chat),
        cx.observe_in(&cx.entity(), window, |this, _, window, cx| this.sync_chat_notices(window, cx)),
      ],
      chat_notices: Default::default(),
      chat_listeners: HashMap::new(),
      chat_sync: Default::default(),
      _automations: None,
      history_filter: history_filter.clone(),
      automations_open: false,
      automations_page: None,
      run_panel: None,
      inbox_open: false,
      inbox_page: None,
      _inbox: Vec::new(),
      _inbox_watch: None,
      feed: Default::default(),
      feed_open: false,
      feed_fresh: 0,
      navigator_search: navigator_search.clone(),
      thread_search: Default::default(),
      projects_menu_open: false,
      projects_menu_bounds: Rc::default(),
      projects_menu_column_bounds: Rc::default(),
      projects_menu_from_column: false,
      project_filter: project_filter.clone(),
      projects_with_changes: HashSet::new(),
      _projects_changes_reads: Vec::new(),
      navigator_project_filter: Vec::new(),
      navigator_statuses: HashSet::new(),
      navigator_period: Default::default(),
      navigator_hidden_providers: HashSet::new(),
      navigator_archived: false,
      navigator_done_limit: super::navigator_sessions::DONE_PAGE,
      navigator_undo: None,
      _navigator_undo_expiry: None,
      // The approved ones are out of the way until asked for.
      project_branches: HashMap::new(),
      commit_message: commit_message.clone(),
      git_tree: false,
      commit_files: HashMap::new(),
      line_counts: HashMap::new(),
      line_counts_read: None,
      full_read: None,
      committing: false,
      project_config: ws_storage::ProjectConfig::default(),
      refresh_started: 0,
      refresh_gate: crate::refresh_gate::RefreshGate::new(),
      refresh_shown: 0,
      returned: None,
      settling: None,
      discarding: false,
      git_view: GitView::Changes,
      history: Vec::new(),
      compare: None,
      compare_choices: None,
      compare_choices_task: None,
      head_repair: None,
      head_repair_task: None,
      compare_open: false,
      compare_filter: compare_filter.clone(),
      compare_epoch: 0,
      compare_choices_epoch: 0,
      merge_task: None,
      stash_task: None,
      stage_task: None,
      merge_dialog: None,
      selected_commit: None,
      commit_file_chosen: false,
      commit_view: commit_view.clone(),
      change_view: change_view.clone(),
      all_changes: cx.new({
        let settings = settings.clone();
        |_| AllChanges::new(settings)
      }),
      all_changes_open: false,
      history_epoch: 0,
      history_stamp: None,
      history_loaded: None,
      history_loading: false,
      history_unpushed_only: false,
      history_list: Default::default(),
      history_error: None,
      switching_branch: None,
      main_branch_task: None,
      history_limit: HISTORY_PAGE,
      history_scroll: ScrollHandle::new(),
      changes_focus: cx.focus_handle(),
      history_focus: cx.focus_handle(),
      branch_scroll: ScrollHandle::new(),
      compare_scroll: ScrollHandle::new(),
      changes_scroll: VirtualListScrollHandle::new(),
      navigator_scroll: ScrollHandle::new(),
      navigator_glide: None,
      change_sizes: RefCell::new(Rc::new(Vec::new())),
      index_task: Task::ready(()),
      window_active: true,
      menu_host: None,
      menu_profiles: Vec::new(),
      problems_open: false,
      debugging: None,
      activity_log: None,
      activity_log_height: ACTIVITY_LOG_HEIGHT,
      terminal_open: false,
      drawer_open: false,
      side_panels: HashMap::new(),
      drawer_maximized: false,
      system_terminal: false,
      terminal_place: settings.read(cx).preferences.terminal_dock,
      right_panel_width: RIGHT_PANEL_WIDTH,
      split_open: false,
      split_expanded: false,
      split_maximized: false,
      first_maximized: false,
      second_device_active: false,
      project_status: HashMap::new(),
      project_status_read: None,
      badge_holds: HashMap::new(),
      project_status_gate: Default::default(),
      line_counts_gate: Default::default(),
      commit_generation: None,
      branch_jobs: HashMap::new(),
      issue_jobs: HashMap::new(),
      issue_holds: HashMap::new(),
      report_holds: HashMap::new(),
      returning_work: HashSet::new(),
      combining: None,
      folder_claims: HashMap::new(),
      merge_check: None,
      base_checks: Default::default(),
      merge_checked: None,
      remote_work: None,
      remote_task: None,
      tracking_refreshes: Default::default(),
      stale_remotes: Default::default(),
      remote_finish: None,
      remote_runs: 0,
      branch_menu_open: false,
      branch_trigger_bounds: Rc::default(),
      composer_branch_bounds: Rc::default(),
      branch_menu_at_composer: false,
      sidebar_edge: Rc::default(),
      split_edge: Rc::default(),
      branches: Vec::new(),
      branch_filter: branch_filter.clone(),
      changes_filter: changes_filter.clone(),
      extensions_panel: extensions_panel.clone(),
      extension_page,
      contributed: Vec::new(),
      contributed_tab: None,
      spotify,
      spotify_open: false,
      spotify_page: None,
      window_save: Task::ready(()),
      placement: placement.clone(),
      _window_bounds: cx.observe_window_bounds(window, |this, window, cx| this.remember_window(window, cx)),
      _backup_events: Self::listen_to_backups(window, cx),
      _placement_on_quit: cx.on_app_quit(|this, cx| {
        this.save_placement_now();
        // Runs before the windows are dropped, so their terminals know the app is ending.
        this.release_terminals(cx);
        // The last words typed may still wait for the pause that saves them.
        this.flush_drafts(cx);
        // Searches and other board jobs stop with the app.
        this.jobs.shutdown();
        for editor in this.editor_panels() {
          if let Err(error) = editor.update(cx, |editor, cx| editor.flush_recovery(cx)) {
            crate::failures::report(format!("Could not checkpoint unsaved edits: {error}"), cx);
          }
        }
        async {}
      }),
      _placement_on_close: {
        let window_id = window.window_handle().window_id();
        cx.on_window_closed(move |_, closed| {
          if closed == window_id {
            projects::save_placement(&placement);
          }
        })
      },
      _commit_subscriptions: vec![
        cx.subscribe_in(&change_view, window, |this, _, _: &crate::change_view::CloseChange, _, cx| {
          this.selected_change = None;
          cx.notify();
        }),
        cx.subscribe_in(&change_view, window, |this, _, request: &crate::change_view::StageRequest, window, cx| {
          this.stage_change(request, window, cx);
        }),
        // Refresh commit readiness when the summary changes, including programmatic edits that do not emit InputEvent.
        cx.observe(&history_filter, |this, _, cx| this.rebuild_history(cx)),
        cx.observe(&commit_message, |_, _, cx| cx.notify()),
        cx.observe(&navigator_search, |_, _, cx| cx.notify()),
        cx.observe(&project_filter, |_, _, cx| cx.notify()),
        cx.observe(&account_filter, |_, _, cx| cx.notify()),
        // ⌘↩ in the message of a new conversation sends it.
        // Typing in the branch search filters the list as it is written.
        // Typing in the model search narrows the models of the card.
        cx.subscribe(&composer_model_search, |_, _, event: &InputEvent, cx| {
          if matches!(event, InputEvent::Change) {
            cx.notify();
          }
        }),
        // Every change of the message, typed or put in by the app, is kept in its draft. Observing covers both kinds.
        cx.observe_in(&composer_input, window, |this, input, window, cx| {
          let count = this.composer_attachments.len();
          crate::attachment_view::drop_deleted(&input, &mut this.composer_attachments, &mut this.composer_marked, window, cx);
          if this.composer_attachments.len() != count {
            cx.notify();
          }
          crate::attachment_view::sync_tokens(&input, &this.composer_attachments, cx);
          this.keep_draft(cx);
        }),
        cx.subscribe_in(&composer_input, window, |this, _, event: &InputEvent, window, cx| {
          // Enter starts the conversation, as it sends a message in one; Shift+Enter only adds a line break.
          match event {
            InputEvent::PressEnter { shift: false, .. } => this.start_conversation(window, cx),
            // A hash opens the project list while it is being typed; ordinary text closes it.
            InputEvent::Change => this.refresh_composer_projects(cx),
            _ => {}
          }
        }),
        // ⌘↩ in the message commits.
        cx.subscribe_in(&commit_message, window, |this, _, event: &InputEvent, window, cx| {
          if matches!(event, InputEvent::PressEnter { secondary: true, .. }) {
            this.commit_changes(window, cx);
          }
        }),
        // The menus list what the filter field matches.
        cx.subscribe(&branch_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&changes_filter, |_, _, _: &InputEvent, cx| cx.notify()),
        // Keep the right panel open and refresh its extension setup prompt when availability changes.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionsChanged, cx| cx.notify()),
        // Installing, removing, switching on or off an extension, in any window, adds or takes away the views it contributes.
        cx.observe_global_in::<extensions::ExtensionState>(window, |this, window, cx| this.reconcile_extension_views(window, cx)),
        // Choosing an extension shows its page in the main area.
        cx.subscribe(&extensions_panel, |_, _, _: &extensions::ExtensionSelected, cx| cx.notify()),
        // Choosing the field lists the branches if they are not listed yet; typing narrows them; Enter takes the first one.
        cx.subscribe_in(&compare_filter, window, |this, _, event: &InputEvent, window, cx| match event {
          InputEvent::Focus => this.open_compare_list(cx),
          InputEvent::PressEnter { .. } => this.choose_first_compare_branch(window, cx),
          _ => cx.notify(),
        }),
      ],
      _settings_subscriptions: vec![
        // Any change to a setting is saved and applied in every window.
        cx.observe_in(&settings, window, |this, settings, window, cx| {
          this.announce_update(window, cx);
          this.report_rail_update(window, cx);
          // Saved first: the save takes in what another running copy of the app changed, which is then applied below.
          let saved = settings.update(cx, |model, _| model.file.save(&mut model.preferences));
          if let Err(error) = saved {
            crate::failures::save_failed(tr("constructTheSettings"), error, cx);
          }
          let preferences = settings.read(cx).preferences.clone();
          // An account may have been added, removed or signed in while a new conversation is being written.
          if this.composer.is_some() {
            this.read_account_names(cx);
          }
          // Turning Auto Save off cancels every write that is still waiting on a timer.
          if !preferences.auto_save {
            this.editor_autosaves.clear();
          }
          // Keep an existing preview open as a normal tab in each group when previews are disabled.
          if !preferences.preview_editors {
            for editor in this.editor_panels() {
              editor.update(cx, |editor, cx| editor.keep_preview_when_disabled(cx));
            }
          }
          // The theme, colors, fonts, opacity, agents and their accounts are the same in every profile.
          crate::settings::share_across_profiles(&settings, cx);
          apply_theme(&preferences, window, cx);
          // A newly chosen language redraws every window and rebuilds the menus, which are not drawn from the views.
          if crate::strings::set_locale(crate::strings::Locale::from_tag(&preferences.locale)) {
            cx.refresh_windows();
            this.sync_menus(true, cx);
            crate::recent::refresh_dock_menu(cx);
          }
          // A changed choice of language servers applies to the open files at once.
          for editor in this.editor_panels() {
            editor.update(cx, |editor, cx| editor.refresh_language_servers(window, cx));
          }
          cx.notify();
        }),
      ],
      dock,
      editor_panel: editor_panel.clone(),
      split_editor: None,
      split_focused: false,
      // A view that is replaced can take the focused field with it. The window holds the keyboard then, so clicks and shortcuts
      // go on working.
      _focus_lost: cx.on_focus_lost(window, |this, window, cx| this.focus_handle.focus(window, cx)),
      _primary_editor_focus: cx.on_focus_in(&editor_panel.read(cx).focus_handle(cx), window, |this, _, cx| {
        this.split_focused = false;
        cx.notify();
      }),
      split_subscriptions: Vec::new(),
      editor_saves: HashMap::new(),
      editor_autosaves: HashMap::new(),
      editor_formats: HashMap::new(),
      save_dialog_task: None,
      file_actions: FileActions::default(),
      terminal_tabs: HashMap::new(),
      script_runs: HashMap::new(),
      scripts_discovery: None,
      servers: Vec::new(),
      stopping_servers: HashSet::new(),
      _servers: Self::watch_servers(cx),
      _list_changes: Self::watch_list_changes(cx),
      shared_actions: HashMap::new(),
      card_changes: None,
      footer_usage: false,
      automation_usage: false,
      account_filter: account_filter.clone(),
      composer_checked_out: None,
      recent_authors: Vec::new(),
      browsers: Vec::new(),
      agent_tabs: Default::default(),
      drawer_browser: None,
      split_browser: None,
      side_shells: Vec::new(),
      // Only Unix has a session host to bring terminals back from.
      #[cfg(unix)]
      adopted_terminals: Default::default(),
      kept_discoveries: Default::default(),
      side_views: Default::default(),
      terminal_subscriptions: HashMap::new(),
      _appearance: cx.observe_window_appearance(window, |this, window, cx| {
        let preferences = this.settings.read(cx).preferences.clone();
        apply_theme(&preferences, window, cx)
      }),
      // Changes made in another app (an editor, another Git client, a terminal) show up as soon as the window is back.
      _editor: cx.observe(&editor_panel, |_, _, cx| cx.notify()),
      _active_tab: cx.subscribe_in(&editor_panel, window, |this, editor, shown: &ActiveTab, window, cx| {
        match shown {
          ActiveTab::File(path) => {
            editor.update(cx, |editor, cx| editor.sync_shown_file(path, window, cx));
            this.selected_entry = Some(path.clone());
            this.selected_change = None;
            // The Explorer shows where the file is: its folders open and the tree scrolls to it only if it is out of sight.
            if let Some(root) = this.projects.active.clone() {
              this.show_explorer_entry(&root, path.clone(), ScrollStrategy::Nearest, cx);
            }
          }
          ActiveTab::Nothing => {
            this.selected_entry = None;
            this.selected_change = None;
          }
        }
        // Closing the tab that held the focus leaves nothing focused, and then no shortcut (⌘W, ⌘S) reaches the window.
        if window.focused(cx).is_none() {
          this.focus_handle.focus(window, cx);
        }
        cx.notify();
      }),
      _buffer_edited: cx.subscribe_in(&editor_panel, window, |this, _, edit: &BufferEdited, window, cx| {
        this.schedule_autosave(edit.0.clone(), window, cx);
      }),
      _open_location: cx.subscribe_in(&editor_panel, window, |this, _, target: &OpenLocation, window, cx| {
        this.open_definition(target, window, cx);
      }),
      _breadcrumb: cx.subscribe(&editor_panel, |this, _, step: &BreadcrumbClicked, cx| this.show_breadcrumb_step(step.0.clone(), cx)),
      _language_settings: cx.subscribe_in(&editor_panel, window, |this, _, _: &LanguageSettingsRequested, window, cx| {
        this.open_settings_page("Language servers", window, cx);
      }),
      _language_hint: cx.subscribe_in(&editor_panel, window, |this, _, hint: &LanguageHint, window, cx| {
        this.explain_language_servers(hint, window, cx);
      }),
      _activation: cx.observe_window_activation(window, |this, window, cx| {
        this.window_active = window.is_window_active();
        if window.is_window_active() {
          // Menu items and shortcuts reach the window through what has the keyboard: with nothing focused they would find no handler.
          if window.focused(cx).is_none() {
            this.focus_handle.focus(window, cx);
          }
          let id = this.profile.id.clone();
          crate::profiles::update_profiles(cx, |list| list.set_last(&id));
          // Coming back to the window reads the conversation it shows.
          this.see_shown_chat(window, cx);
          this.sync_menus(true, cx);
          this.announce_update(window, cx);
          // Timed from before the read is asked for, so that the wait behind a read in flight counts.
          this.returned = crate::return_trace::Return::begin(this.refresh_started);
          // A measured return times a whole read; otherwise a walk is only made when the last one is not recent.
          if this.returned.is_some() {
            this.refresh_in_background(cx);
          } else {
            this.refresh_if_due(crate::refresh_gate::RETURN_AGE, cx);
          }
          this.sync_projects(window, cx);
          // A pushed branch may have been merged in the browser meanwhile.
          this.check_merged(true, cx);
          // An issue move that gave up while the connection was away gets another try.
          this.wake_issue_moves(window, cx);
          // What the services say may have changed while another window was in front.
          this.refresh_panels(cx);
        }
      }),
      watched: false,
      _refresh_task: cx.spawn_in(window, async move |this, cx| {
        let mut round = 0u32;
        loop {
          cx.background_executor().timer(REFRESH_INTERVAL).await;
          round = round.wrapping_add(1);
          let refreshed = this.update_in(cx, |this, window, cx| {
            if this.window_active || round.is_multiple_of(BACKGROUND_REFRESH_EVERY) {
              if std::env::var_os("WS_PERF_PERIODIC").is_some() {
                this.refresh_in_background(cx);
              } else if !this.watched || round.is_multiple_of(WATCHED_REFRESH_EVERY) {
                this.refresh_if_due(crate::refresh_gate::FALLBACK_AGE, cx);
              }
              this.sync_projects(window, cx);
            }
            // Panels that show a service's data read it more slowly than the repository, and only while the window is in front.
            if this.window_active && round.is_multiple_of(PANEL_REFRESH_EVERY) {
              this.refresh_panels(cx);
            }
          });
          if refreshed.is_err() {
            break;
          }
        }
      }),
      syncing: false,
      missing_projects: HashSet::new(),
      recovering: false,
      welcome_open: false,
    };
    let safe_start_happened = safe_start.is_some();
    if let Some(outcome) = safe_start {
      this.announce_safe_start(outcome, window, cx);
    }
    this.offer_welcome(safe_start_happened, cx);
    this.reconcile_extension_views(window, cx);
    this.apply_language_approval(window, cx);
    this.reload_project_config(window, cx);
    this.sync_projects(window, cx);
    // Worktrees among the projects are not rows of their own in the navigator.
    this.load_chats(window, cx);
    this.load_thread_drafts(cx);
    this._automations = Some(Self::watch_automations(window, cx));
    this._inbox_watch = Some(Self::watch_inbox(window, cx));
    // Read after the window has its profile; the badge shows what came while the app was closed.
    this.feed = ws_storage::Feed::load(&this.profile.dir().join("feed.json"));
    this.refresh_after_change(cx);
    this.warm_index(cx);
    // A shell launch failure is shown in the notification layer, which the Kit attaches after construction.
    cx.defer_in(window, |this, window, cx| {
      this.ensure_shown_terminal(window, cx);
      crate::failures::show_waiting(window, cx);
      cx.notify();
    });
    this
  }
}
