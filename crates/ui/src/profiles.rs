//! Profiles: the list shared by the whole application, opening a window for a profile, and the Profiles page of Settings.

use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf, trn};
use crate::{
  theme::{colors, FONT_SIZE_SM},
  workspace::{Workspace, TOOLBAR_HEIGHT},
  SwitchProfile,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    avatar::Avatar,
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme, Icon, Sizable as _, TitleBar,
  },
  *,
};
use std::{collections::HashMap, path::PathBuf};
use ws_storage::{Profile, ProfileList, WindowMode, WindowPlacement};

/// The profiles, loaded when first needed. Every change is written to `profiles.json` at once.
struct ProfilesGlobal(ProfileList);

impl Global for ProfilesGlobal {}

/// Initialize the shared profile list before the first profile lookup.
fn ensure_loaded(cx: &mut App) {
  if !cx.has_global::<ProfilesGlobal>() {
    cx.set_global(ProfilesGlobal(ProfileList::load(&ProfileList::default_path())));
  }
}

/// The profiles as they are now.
pub(crate) fn profile_list(cx: &mut App) -> ProfileList {
  ensure_loaded(cx);
  cx.global::<ProfilesGlobal>().0.clone()
}

/// Changes the list and saves it; a failed save is shown and the change stays for this run.
pub(crate) fn update_profiles<T>(cx: &mut App, change: impl FnOnce(&mut ProfileList) -> T) -> T {
  ensure_loaded(cx);
  let list = &mut cx.global_mut::<ProfilesGlobal>().0;
  let previous_profiles = list.profiles.clone();
  let result = change(list);
  let saved = list.save(&ProfileList::default_path());
  let changed = list.profiles != previous_profiles;
  if let Err(error) = saved {
    crate::failures::save_failed(tr("profilesTheProfiles"), error, cx);
  }
  if changed {
    crate::recent::refresh_dock_menu(cx);
  }
  result
}

/// The profile of a window, if it is an app window that can be read right now (not the one being updated).
fn window_profile(handle: AnyWindowHandle, cx: &App) -> Option<Profile> {
  // The window's root is the Kit's `Root`, which holds the workspace as its view.
  let root = handle.downcast::<gpui_kit::base::Root>()?;
  let root = root.read(cx).ok()?;
  root.view().clone().downcast::<Workspace>().ok().map(|workspace| workspace.read(cx).profile().clone())
}

/// The window as it was when it was last closed, if it still fits on a screen that is connected; else a centered default.
fn initial_bounds(cx: &App) -> WindowBounds {
  // A safe start ignores the saved placement, which may be what keeps the window from opening.
  if ws_storage::safe_start_pending() {
    return WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx));
  }
  let saved = WindowPlacement::load(&WindowPlacement::default_path()).and_then(|placement| {
    let bounds = Bounds::new(point(px(placement.x), px(placement.y)), size(px(placement.width), px(placement.height)));
    // Its center must be on a screen, so that a window saved on a display that is gone does not open out of sight.
    let visible = cx.displays().iter().any(|display| display.bounds().contains(&bounds.center()));
    visible.then_some(match placement.mode {
      WindowMode::Windowed => WindowBounds::Windowed(bounds),
      WindowMode::Maximized => WindowBounds::Maximized(bounds),
      WindowMode::Fullscreen => WindowBounds::Fullscreen(bounds),
    })
  });
  saved.unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx)))
}

/// The window that shows the profile, if one is open and can be read right now.
fn profile_window(id: &str, cx: &App) -> Option<AnyWindowHandle> {
  cx.windows().into_iter().find(|handle| window_profile(*handle, cx).is_some_and(|shown| shown.id == id))
}

/// Shows `profile`: brings its window forward if it has one, else opens one. A profile never has two windows.
pub fn open_window(profile: Profile, cx: &mut App) {
  if let Some(handle) = profile_window(&profile.id, cx) {
    let _ = handle.update(cx, |_, window, _| window.activate_window());
    return;
  }
  let options = WindowOptions {
    window_bounds: Some(initial_bounds(cx)),
    window_min_size: Some(size(px(800.), px(500.))),
    titlebar: Some(TitlebarOptions { traffic_light_position: Some(point(px(18.), TOOLBAR_HEIGHT / 2. - px(6.))), ..TitleBar::title_bar_options() }),
    ..TitleBar::window_options()
  };
  update_profiles(cx, |list| list.set_last(&profile.id));
  let opening = gpui_kit::open_window(options, cx, move |window, cx| {
    // Building the window is the part of a launch that holds the interface thread, so the startup benchmark times it by itself.
    crate::startup::mark("workspace_begin");
    let workspace = cx.new(|cx| Workspace::new(profile.clone(), window, cx));
    crate::startup::mark("workspace_end");
    workspace
  });
  // The Kit reports the finished window through a task, so the setup that needs the window handle runs once it resolves.
  cx.spawn(async move |cx| {
    // A window that fails to open leaves the app running without it, as a failed launch must not take the whole app down.
    let Ok((handle, workspace)) = opening.await else { return };
    // The keyboard starts in the window, so its shortcuts work before anything is clicked.
    let _ = handle.update(cx, |_, window, cx| {
      // The close button minimizes the window, so the terminals and agents keep running; ⌘Q quits the app.
      window.on_window_should_close(cx, |window, _| {
        window.minimize_window();
        false
      });
      workspace.update(cx, |workspace, cx| workspace.warm_index(cx));
      let (profile, active) = workspace.read_with(cx, |workspace, _| (workspace.profile().id.clone(), workspace.project_list().active.clone()));
      if let Some(active) = active {
        crate::recent::record_project(&profile, &active, cx);
      }
      let focus = workspace.read(cx).focus_handle().clone();
      focus.focus(window, cx);
      measure_first_frame(window);
    });
  })
  .detach();
}

/// For the startup benchmark: marks when the window has been shown and when it takes its first keystroke. Does nothing otherwise.
fn measure_first_frame(window: &mut Window) {
  if !crate::startup::tracing() {
    return;
  }
  crate::startup::mark("window_open");
  // Callbacks run before their frame is drawn, so the second one runs after the first frame has been handed to the screen.
  window.on_next_frame(|window, _| {
    window.on_next_frame(|window, cx| {
      crate::startup::mark("first_frame");
      // A key that no command uses goes the way typed keys go; it counts only if something in the window has the keyboard.
      if let Ok(key) = Keystroke::parse("f20") {
        window.dispatch_keystroke(key, cx);
        if window.focused(cx).is_some() {
          crate::startup::mark(crate::startup::INPUT_ACCEPTED);
        }
      }
    });
  });
}

/// Opens a recent file or project from the Dock menu: the window of the profile comes forward (or opens), and shows the project.
pub(crate) fn open_recent(profile: &str, path: PathBuf, file: bool, cx: &mut App) {
  switch_profile(profile, cx);
  let Some(handle) = profile_window(profile, cx) else { return };
  let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { return };
  let _ = root.update(cx, |root, window, cx| {
    if let Ok(workspace) = root.view().clone().downcast::<Workspace>() {
      workspace.update(cx, |workspace, cx| workspace.open_recent(path, file, window, cx));
    }
  });
}

/// Opens a window with the profile that was used last (at startup, and when the Dock icon is clicked with no window open).
pub fn open_last_window(cx: &mut App) {
  let id = profile_list(cx).last_used().id;
  switch_profile(&id, cx);
}

/// Preserves unsaved text from every profile; `false` when one of them could not be preserved and the user was told to save first.
pub(crate) fn preserve_unsaved_text(action: &str, cx: &mut App) -> bool {
  let mut preserved = true;
  for handle in cx.windows() {
    let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { continue };
    let result = root.update(cx, |root, window, cx| {
      let Ok(workspace) = root.view().clone().downcast::<Workspace>() else { return true };
      if let Err(error) = workspace.update(cx, |workspace, cx| workspace.flush_editor_recovery(cx)) {
        use gpui_kit::component::WindowExt as _;

        window.activate_window();
        window.push_notification(crate::failure(trf("profilesPreserveUnsavedFailed", &[&error, &action])), cx);
        return false;
      }
      true
    });
    preserved &= result.unwrap_or(false);
  }
  preserved
}

/// The most commands a question before a restart names; the rest are counted.
const NAMED_COMMANDS: usize = 6;

/// Runs `proceed` when no window's terminals are running anything. Otherwise the front window first says what would be ended,
/// since these cannot be kept over a restart, and `proceed` runs only when the user agrees.
pub(crate) fn confirm_ending_commands(cx: &mut App, proceed: impl Fn(&mut App) + 'static) {
  let mut windows = cx.windows();
  if let Some(active) = cx.active_window() {
    windows.sort_by_key(|handle| *handle != active);
  }
  let mut running = Vec::new();
  let mut front = None;
  for handle in windows {
    let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { continue };
    let Ok(root_view) = root.read(cx) else { continue };
    let Ok(workspace) = root_view.view().clone().downcast::<Workspace>() else { continue };
    running.extend(workspace.read(cx).unfinished_work(cx));
    front.get_or_insert(handle);
  }
  let Some(front) = front.filter(|_| !running.is_empty()) else { return proceed(cx) };
  let mut named = running.iter().take(NAMED_COMMANDS).cloned().collect::<Vec<_>>().join(", ");
  if running.len() > NAMED_COMMANDS {
    named.push_str(&trf("commonAndMore", &[&(running.len() - NAMED_COMMANDS)]));
  }
  let description = SharedString::from(trf("profilesKeptOverFailed", &[&named]));
  let proceed = std::rc::Rc::new(proceed);
  let _ = front.update(cx, |_, window, cx| {
    use crate::components::CenteredModal as _;
    use gpui_kit::component::{button::ButtonVariant, WindowExt as _};

    window.activate_window();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let proceed = proceed.clone();
      alert
        .centered_modal()
        .title(tr("profilesRestartEnd"))
        .description(description.clone())
        .confirm()
        .ok_text(tr("commonRestart"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, _, cx| {
          let proceed = proceed.clone();
          // Deferred: what follows reads and updates the windows, this one among them.
          cx.defer(move |cx| proceed(cx));
          true
        })
    });
  });
}

/// Leaves the running turns of every window to the next version of the app, which an update is about to start.
pub(crate) fn hand_over_chats(cx: &mut App) {
  for handle in cx.windows() {
    let Some(handle) = handle.downcast::<gpui_kit::base::Root>() else { continue };
    let _ = handle.update(cx, |root, _, cx| {
      if let Ok(workspace) = root.view().clone().downcast::<Workspace>() {
        workspace.update(cx, |workspace, cx| workspace.hand_over_chats(cx));
      }
    });
  }
}

/// Runs `proceed` unless an assistant is at work and the preference asks first; then the front window says so and `proceed` runs
/// only when the user agrees.
fn confirm_stopping_assistants(cx: &mut App, proceed: impl Fn(&mut App) + 'static) {
  let mut windows = cx.windows();
  if let Some(active) = cx.active_window() {
    windows.sort_by_key(|handle| *handle != active);
  }
  let mut working = 0;
  let mut front = None;
  for handle in windows {
    let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { continue };
    let Ok(root_view) = root.read(cx) else { continue };
    let Ok(workspace) = root_view.view().clone().downcast::<Workspace>() else { continue };
    let workspace = workspace.read(cx);
    if workspace.asks_before_quit(cx) {
      working += workspace.working_conversations(cx);
    }
    front.get_or_insert(handle);
  }
  let Some(front) = front.filter(|_| working > 0) else { return proceed(cx) };
  let description = SharedString::from(trn(working, "quitOneAssistant", "quitManyAssistants"));
  let proceed = std::rc::Rc::new(proceed);
  let _ = front.update(cx, |_, window, cx| {
    use crate::components::CenteredModal as _;
    use gpui_kit::component::{button::ButtonVariant, WindowExt as _};

    window.activate_window();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let proceed = proceed.clone();
      alert
        .centered_modal()
        .title(tr("quitAsk"))
        .description(description.clone())
        .confirm()
        .ok_text(tr("quitAnyway"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, _, cx| {
          let proceed = proceed.clone();
          // Deferred: what follows reads and updates the windows, this one among them.
          cx.defer(move |cx| proceed(cx));
          true
        })
    });
  });
}

/// Preserves unsaved text from every profile before closing the application.
pub fn quit(cx: &mut App) {
  confirm_stopping_assistants(cx, close_application);
}

/// Closes the application once unsaved text is safe.
fn close_application(cx: &mut App) {
  if preserve_unsaved_text("quitting", cx) {
    // A deliberate quit is not a failed launch, even when it comes right after startup.
    ws_storage::finish_launch();
    cx.quit();
  }
}

/// Preserves unsaved text from every profile, then starts the application again; extensions that need a restart take effect then.
pub(crate) fn restart(cx: &mut App) {
  if preserve_unsaved_text("restarting", cx) {
    ws_storage::finish_launch();
    cx.restart();
  }
}

/// Brings forward a window that shows the profile, or opens one.
fn switch_profile(id: &str, cx: &mut App) {
  let Some(profile) = profile_list(cx).get(id).cloned() else { return };
  open_window(profile, cx);
  cx.activate(true);
}

/// Opens the window of a profile that was just created or chosen. Windows read each other, so call it outside the update of
/// the window that asks (`cx.defer`).
pub(crate) fn show_profile(id: String, cx: &mut App) {
  switch_profile(&id, cx);
}

/// The ids of the profiles that have a window open, other than the window being updated.
pub(crate) fn other_open_profiles(cx: &App) -> Vec<String> {
  cx.windows().into_iter().filter_map(|handle| window_profile(handle, cx)).map(|profile| profile.id).collect()
}

/// Registers the application-wide actions of profiles and windows.
pub(crate) fn init(cx: &mut App) {
  ensure_loaded(cx);
  crate::keep_awake::init(cx);
  // The language is chosen before anything is named: it is the same in every profile, and the default one keeps it.
  let stored = ws_storage::Preferences::load(&Profile::default_profile().preferences_path());
  crate::strings::set_locale(crate::strings::Locale::from_tag(&stored.locale));
  // The menu bar until the first window sets its own.
  let list = profile_list(cx);
  cx.set_menus(crate::menus(None, &list.profiles, &list.last));
  crate::recent::refresh_dock_menu(cx);
  cx.on_action(|action: &SwitchProfile, cx| {
    let id = action.id.clone();
    cx.defer(move |cx| switch_profile(&id, cx));
  });
  // The menu greys an item whose action nothing in the focused part of the window handles, and a window whose focus is nowhere (a
  // dialog just closed, a click on a bare area) handles none: so the item that does not depend on what is focused is handled here too.
  cx.on_action(|action: &crate::ViewOnHost, cx| {
    let mut windows = cx.windows();
    // The window in front first.
    if let Some(active) = cx.active_window() {
      windows.sort_by_key(|handle| *handle != active);
    }
    for handle in windows {
      let Some(root) = handle.downcast::<gpui_kit::base::Root>() else { continue };
      let handled = root
        .update(cx, |root, window, cx| match root.view().clone().downcast::<Workspace>() {
          Ok(workspace) => {
            workspace.update(cx, |workspace, cx| workspace.view_on_host(action, window, cx));
            true
          }
          Err(_) => false,
        })
        .unwrap_or(false);
      if handled {
        break;
      }
    }
  });
}

/// How many projects and connected accounts a profile has.
#[derive(Clone, Copy, Default)]
struct ProfileStats {
  projects: usize,
  accounts: usize,
}

/// The Profiles page of Settings: every profile as a card with what it holds, whether it is open, and its actions.
pub(crate) struct ProfileManager {
  workspace: Entity<Workspace>,
  /// What each profile holds, read off the interface thread; shown as soon as it arrives.
  stats: HashMap<String, ProfileStats>,
  /// What the stats were read for: the profiles and this window's project count, so that a change reads them again.
  seen: (Vec<Profile>, usize),
  _stats_task: Task<()>,
  _observer: Subscription,
}

impl ProfileManager {
  /// Observe profile changes and load project and account counts in the background.
  pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    let observer = cx.observe(&workspace, |this, workspace, cx| {
      let seen = (profile_list(cx).profiles, workspace.read(cx).project_list().projects.len());
      if seen != this.seen {
        this.seen = seen;
        this.reload_stats(cx);
      }
      cx.notify();
    });
    // The page is made while the workspace is being updated (Settings opens from it), so the workspace cannot be read here: the project count
    // is filled in by the first change the workspace reports.
    let seen = (profile_list(cx).profiles, 0);
    let mut manager = Self { workspace, stats: HashMap::new(), seen, _stats_task: Task::ready(()), _observer: observer };
    manager.reload_stats(cx);
    manager
  }

  /// Reads the projects and accounts of every profile in the background.
  fn reload_stats(&mut self, cx: &mut Context<Self>) {
    let profiles = profile_list(cx).profiles;
    let work = cx.background_executor().spawn(async move {
      profiles
        .iter()
        .map(|profile| {
          let projects = ws_storage::ProjectList::load(&profile.projects_path()).projects.len();
          let accounts = ws_hosting::Accounts::load_in(&profile.accounts_path(), profile.keychain_namespace()).items.len();
          (profile.id.clone(), ProfileStats { projects, accounts })
        })
        .collect::<HashMap<_, _>>()
    });
    self._stats_task = cx.spawn(async move |this, cx| {
      let stats = work.await;
      let _ = this.update(cx, |this, cx| {
        this.stats = stats;
        cx.notify();
      });
    });
  }
}

/// A small label after a profile's name: `tint` is its color.
fn chip(text: &'static str, tint: Hsla) -> Div {
  h_flex().px_1p5().rounded_md().bg(tint.opacity(0.14)).text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM).text_color(tint).child(text)
}

impl Render for ProfileManager {
  /// Present each profile with its open-window state and available actions.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let palette = colors(cx);
    let list = profile_list(cx);
    let current = self.workspace.read(cx).profile().id.clone();
    let open_elsewhere = other_open_profiles(cx);
    let cards = list.profiles.iter().map(|profile| {
      let id = profile.id.clone();
      let is_current = id == current;
      let is_open = is_current || open_elsewhere.contains(&id);
      let (open, rename, delete) = (id.clone(), id.clone(), id.clone());
      let initial: SharedString = profile.name.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>().into();
      let summary = self.stats.get(&id).map(|stats| {
        [
          ("icons/folder-git-2.svg", trn(stats.projects, "profilesProject", "profilesProjects")),
          ("icons/user-round.svg", trn(stats.accounts, "profilesConnectedAccount", "profilesConnectedAccounts")),
        ]
      });
      h_flex()
        .id(SharedString::from(format!("profile-{id}")))
        .gap_3()
        .p_4()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(if is_current { theme.primary.opacity(0.6) } else { palette.border })
        .bg(palette.surface)
        .child(Avatar::new().name(initial).size(PROFILE_CARD_AVATAR))
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
              h_flex()
                .gap_2()
                .items_center()
                .child(Label::new(profile.name.clone()).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis())
                .when(is_current, |row| row.child(chip(tr("profilesThisWindow"), theme.primary)))
                .when(is_open && !is_current, |row| row.child(chip(tr("commonOpen"), palette.new)))
                .when(profile.is_default(), |row| row.child(chip(tr("commonDefault"), theme.muted_foreground))),
            )
            .child(
              h_flex().gap_4().text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).children(
                summary
                  .into_iter()
                  .flatten()
                  .map(|(icon, text)| h_flex().gap_1p5().items_center().child(Icon::empty().path(icon).size_3p5()).child(text)),
              ),
            ),
        )
        .when(!is_current, |row| {
          row.child(
            Button::new(SharedString::from(format!("profile-open-{id}")))
              .label(if is_open { tr("profilesSwitchTo") } else { tr("commonOpen") })
              .small()
              .outline()
              .on_click(cx.listener(move |_, _, _, cx| {
                let id = open.clone();
                cx.defer(move |cx| show_profile(id, cx));
              })),
          )
        })
        .child(
          Button::new(SharedString::from(format!("profile-rename-{id}")))
            .ghost()
            .small()
            .icon(Icon::empty().path("icons/pencil.svg"))
            .tooltip(tr("commonRename"))
            .on_click(cx.listener(move |this, _, window, cx| {
              this.workspace.update(cx, |workspace, cx| workspace.rename_profile(rename.clone(), window, cx));
            })),
        )
        .when(!profile.is_default(), |row| {
          row.child(
            Button::new(SharedString::from(format!("profile-delete-{id}")))
              .ghost()
              .small()
              .icon(Icon::empty().path("icons/trash.svg"))
              .tooltip(tr("profilesDeleteProfile"))
              .on_click(cx.listener(move |this, _, window, cx| {
                this.workspace.update(cx, |workspace, cx| workspace.confirm_delete_profile(delete.clone(), window, cx));
              })),
          )
        })
    });
    // The last card adds one, drawn as an empty place.
    let add = h_flex()
      .id("profile-add")
      .test_support()
      .keyboard_stop(cx)
      .aria_label(tr("profilesAddProfile"))
      .h_12()
      .gap_2()
      .items_center()
      .justify_center()
      .rounded_md()
      .border_1()
      .border_dashed()
      .border_color(palette.border)
      .cursor_pointer()
      .text_color(theme.muted_foreground)
      .hover(|tile| tile.bg(palette.hover))
      .child(Icon::empty().path("icons/plus.svg").size_4())
      .child(tr("profilesAddProfile"))
      .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::AddProfile), cx));
    v_flex().gap_2().children(cards).child(add)
  }
}

/// The avatar of a profile card: the Kit's small avatar (24 px) stretched, as in the activity bar, to sit beside two lines of text.
const PROFILE_CARD_AVATAR: Pixels = px(40.);
