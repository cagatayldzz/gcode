//! The application: startup, windows and key bindings. `apps/gcode-desktop` only calls [`run`].

pub mod build_cleanup;
pub mod keymap;
mod shortcuts;
pub mod startup_bench;

use gpui_kit::*;
pub use shortcuts::platform_binding;
use std::sync::Arc;
use ws_extensions::{Extension, Info, Registry};
use ws_ui::{
  Assets, ClearBuffer, ClearThreadSelection, CloseImagePreview, CloseSettings, CopySelection, CutEditorText, MentionProjects, OpenSearchResults,
  PasteClipboard, Quit, SelectNextRow, SelectPreviousRow,
};

/// How long a window must stay up before the launch counts as finished.
const LAUNCH_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Every extension the app is built with, in the order the Extensions view lists them. Each lives in its own crate under `extensions/`;
/// the sketches at the end are announced and do nothing yet.
pub fn extensions() -> Registry {
  let sketch = |id, name, description, icon| ws_extensions::planned(Info::new(id, name, description, "gcode", "0.0.0", icon));
  let built: [Arc<dyn Extension>; 4] = [ws_automations::extension(), ws_notes::extension(), ws_simulator::extension(), ws_spotify::extension()];
  Registry::new(built.into_iter().chain([
    sketch("youtube-music", "YouTube Music", "YouTube Music, inside the app. In development.", "icons/headphones.svg"),
    sketch(
      "actions",
      "Actions",
      "The CI runs and workflows of the repository's host, with their status and logs. In development.",
      "icons/workflow.svg",
    ),
    sketch(
      "scanning",
      "Scanning",
      "Code analysis, dependency updates like Dependabot, and security alerts for the repository. In development.",
      "icons/shield-check.svg",
    ),
  ]))
}

/// The binding of a command, written with the keys it has on macOS; see [`platform_binding`].
fn bind<A: Action>(keys: &str, action: A, context: Option<&str>) -> keymap::Bound {
  let (keys, context) = platform_binding(cfg!(target_os = "macos"), keys, context);
  keymap::Bound { keys, context, action: Box::new(action) }
}

/// Hands one key to the window system.
fn install(bound: keymap::Bound, cx: &mut App) {
  let predicate = bound.context.as_deref().and_then(|context| KeyBindingContextPredicate::parse(context).ok()).map(std::rc::Rc::new);
  // A key text that does not parse (a hand-edited file) is dropped; the rest of the keymap still works.
  if let Ok(binding) = KeyBinding::load(&bound.keys, bound.action, predicate, false, None, cx) {
    cx.bind_keys([binding]);
  }
}

/// How often a measured launch looks whether everything has been reached.
const MEASURE_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// A launch that the startup benchmark measures quits by itself once there is nothing left to measure. It quits the ordinary way,
/// so the next launch restores what this one saved and is not taken for a crashed one.
fn quit_when_measured(cx: &mut App) {
  if !ws_ui::startup::tracing() {
    return;
  }
  cx.spawn(async move |cx| {
    while !ws_ui::startup::complete() {
      cx.background_executor().timer(MEASURE_POLL).await;
    }
    cx.update(|cx| {
      ws_storage::finish_launch();
      cx.quit();
    });
  })
  .detach();
}

/// Starts the application and runs it until it quits.
pub fn run() {
  // An assistant's relay is this executable too, and it opens no window.
  if ws_ui::run_relay(std::env::args_os()) {
    return;
  }
  // So is the tool server an assistant drives the browser through, whose standard output carries only its messages.
  if ws_ui::run_browser_tools(std::env::args_os()) {
    return;
  }
  // After an update on Linux or Windows the replaced executable is started only to watch the new one.
  if ws_updater::run_watcher(std::env::args_os()) {
    return;
  }
  // The first thing the startup benchmark sees of a launch; the helper processes above are not launches.
  ws_ui::startup::mark("main");
  // Started from a terminal or an agent of the app, this process carries the account in use there. A relay keeps it, so this
  // comes after the relay's way out.
  ws_ui::forget_inherited_accounts();
  // A crash is written to the logs folder of the data directory before the process ends.
  ws_storage::install_panic_hook();
  // Move an earlier product directory before creating anything at the current path.
  if let Err(error) = ws_storage::migrate_legacy_data_dir() {
    ws_activity::error("storage", || format!("the previous data directory could not be moved: {error}"));
  }
  // Closed to other users on every start, so that directories made by earlier versions are closed too.
  if let Err(error) = ws_storage::make_private(&ws_storage::data_dir()) {
    ws_activity::error("storage", || format!("the data directory could not be made private: {error}"));
  }
  // Resolve the on-disk layout before the app opens any document. Report migration errors once the window can show them.
  let layout_error = ws_storage::organize_data_dir(&ws_storage::data_dir()).err();
  // A launch that never finishes makes the next one start in safe mode; see `ws_storage::begin_launch`.
  ws_storage::begin_launch();
  let app = gpui_kit::application().with_assets(Assets);
  app.on_reopen(|cx| {
    if cx.windows().is_empty() {
      ws_ui::open_last_window(cx);
    }
    cx.activate(true);
  });
  // Only a development build has a source tree of its own to keep small.
  #[cfg(debug_assertions)]
  if let Some(mut child) = build_cleanup::prune_when_due(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")) {
    // Waiting on another thread collects the process when it ends without holding up the start.
    std::thread::spawn(move || child.wait());
  }
  app.run(move |cx| {
    ws_ui::startup::mark("app_run");
    gpui_kit::init(cx);
    cx.activate(true);
    // The keys of the commands come from the catalog in `ws_ui`; the ones below belong to no command of the menus or the palette.
    let mut shipped: Vec<keymap::Bound> = ws_ui::shipped_keys()
      .into_iter()
      .map(|key| {
        let (keys, context) = platform_binding(cfg!(target_os = "macos"), key.keys, key.context);
        keymap::Bound { keys, context, action: key.action }
      })
      .collect();
    shipped.extend([
      bind("cmd-f", ws_ui::FocusSettingsSearch, Some("Workspace")),
      // The large picture has the keyboard while it is up.
      // The video player, which closes like a tab too.
      bind("escape", CloseImagePreview, Some("VideoPreview")),
      bind("cmd-w", CloseImagePreview, Some("VideoPreview")),
      // Escape leaves the Settings modal from anywhere inside it.
      bind("escape", CloseSettings, Some("SettingsModal")),
      bind("escape", ClearThreadSelection, Some("ThreadSelection")),
      bind("ctrl-space", gpui_kit::base::input::ShowCompletions, Some("Input && mode == editor")),
      bind("cmd-x", CutEditorText, Some("Input && mode == editor")),
      bind("cmd-k cmd-w", ws_ui::CloseAllEditorTabs, Some("EditorGroup")),
      bind("cmd-k cmd-u", ws_ui::CloseSavedEditorTabs, Some("EditorGroup")),
      // The Changes and History lists of the Git view, while one has the keyboard.
      bind("up", SelectPreviousRow, Some("ChangesList")),
      bind("down", SelectNextRow, Some("ChangesList")),
      bind("up", SelectPreviousRow, Some("HistoryList")),
      bind("down", SelectNextRow, Some("HistoryList")),
      // The changed files of the right panel.
      bind("up", SelectPreviousRow, Some("SideDiffList")),
      bind("down", SelectNextRow, Some("SideDiffList")),
      bind("cmd-shift-m", MentionProjects, None),
      bind("cmd-enter", OpenSearchResults, Some("ProjectSearch")),
      // The terminal's own: they act on the selection and the screen of the shell that has the keyboard.
      bind("cmd-c", CopySelection, Some("Terminal")),
      // A diff table: copy the text or the lines chosen in it.
      bind("cmd-c", CopySelection, Some("DiffTable")),
      // Read-only extension details share the clipboard action with other selectable views.
      bind("cmd-c", CopySelection, Some("ExtensionPage")),
      bind("cmd-v", PasteClipboard, Some("Terminal")),
      bind("cmd-a", gpui_kit::component::input::SelectAll, Some("Terminal")),
      bind("cmd-k", ClearBuffer, Some("Terminal")),
      // The design canvas, while it has the keyboard. They go through `bind` like the rest, which picks the platform's modifier and
      // drops a key that does not parse instead of ending the launch.
      bind("cmd-z", ws_ui::DesignUndo, Some("DesignCanvas")),
      bind("cmd-shift-z", ws_ui::DesignRedo, Some("DesignCanvas")),
      bind("cmd-d", ws_ui::DesignDuplicate, Some("DesignCanvas")),
      bind("backspace", ws_ui::DesignDelete, Some("DesignCanvas")),
      bind("delete", ws_ui::DesignDelete, Some("DesignCanvas")),
      bind("escape", ws_ui::DesignEscape, Some("DesignCanvas")),
    ]);
    // The user's changes (`keybindings.json`) replace the keys of the commands they name.
    let changes = ws_storage::KeyOverrides::load(&ws_storage::KeyOverrides::default_path());
    let keymap = keymap::apply(shipped, &changes, |name| cx.build_action(name, None).ok());
    ws_ui::publish_keymap(keymap.iter().map(keymap::Bound::entry).collect(), cx);
    for bound in keymap {
      install(bound, cx);
    }
    // Control+J is a line feed in a shell, so showing and hiding the terminal has the usual second key that works inside it.
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("ctrl-`", ws_ui::ToggleTerminal, None)]);
    // Source control has the key code editors give it on macOS. Elsewhere the same keys already open the repository on its host.
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("ctrl-shift-g", ws_ui::ShowChangesPane, None)]);
    // The extensions are known before the first window opens, and the ones that need a restart are decided here, for the whole run.
    ws_ui::use_extensions(extensions(), cx);
    ws_ui::init_desktop(cx, layout_error.as_ref());
    // The model picker lists what the installed assistants report.
    ws_ui::enable_model_discovery(cx);
    ws_ui::enable_tool_updates(cx);
    ws_ui::enable_background_chats(cx);
    ws_ui::enable_app_tools(cx);
    ws_ui::enable_remote_access(cx);
    ws_ui::enable_native_menus(cx);
    cx.on_action(|_: &Quit, cx| cx.defer(ws_ui::quit));
    // Feedback needs no window: it only opens the browser on a filled-in issue of the repository.
    cx.on_action(|_: &ws_ui::SendFeedback, cx| {
      if let Some(address) = ws_ui::feedback_url() {
        cx.open_url(&address);
      }
    });
    // The Profiles menu is handled by `ws_ui::init`.
    ws_ui::startup::mark("app_ready");
    ws_ui::open_last_window(cx);
    quit_when_measured(cx);
    // The launch counts as finished once a window has stayed up for a moment: a crash while starting never gets here.
    cx.spawn(async move |cx| loop {
      cx.background_executor().timer(LAUNCH_SETTLE).await;
      if cx.update(|cx| !cx.windows().is_empty()) {
        ws_storage::finish_launch();
        break;
      }
    })
    .detach();
  });
}
