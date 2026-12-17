//! The application: startup, windows and key bindings. `apps/gcode-desktop` only calls [`run`].

pub mod keymap;
mod shortcuts;

use gpui_kit::*;
pub use shortcuts::platform_binding;
use std::sync::Arc;
use ws_extensions::{Extension, Info, Registry};
use ws_ui::{
  AddLineComment, Assets, ClearBuffer, CloseTab, CopySelection, CutEditorText, DebugNodeFile, DeleteLine, DuplicateLineDown, DuplicateLineUp,
  FindInFile, FindReferences, FormatDocument, FormatSelection, GoToFile, GoToLine, MentionProjects, MoveLineDown, MoveLineUp, NewTerminal,
  NextProblem, OpenCommandPalette, OpenSearchResults, OpenSettings, PasteClipboard, PreviousProblem, Quit, RemoveLineComment, ReplaceInFile,
  SaveFile, SearchProject, SelectNextOccurrence, SelectNextRow, SelectPreviousRow, ShowOutline, SplitDown, SplitRight, ToggleBlockComment,
  ToggleLineComment, ToggleTerminal, ViewOnHost,
};

/// How long a window must stay up before the launch counts as finished.
const LAUNCH_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Every extension the app is built with, in the order the Extensions view lists them. Each lives in its own crate under `extensions/`;
/// the sketches at the end are announced and do nothing yet.
fn extensions() -> Registry {
  let sketch = |id, name, description, icon| ws_extensions::planned(Info::new(id, name, description, "gcode", "0.0.0", icon));
  let built: [Arc<dyn Extension>; 3] = [ws_issues::extension(), ws_notes::extension(), ws_simulator::extension()];
  Registry::new(built.into_iter().chain([
    sketch("spotify", "Spotify", "Spotify, inside the app. In development.", "icons/music.svg"),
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

/// Starts the application and runs it until it quits.
pub fn run() {
  // After an update on Linux or Windows the replaced executable is started only to watch the new one.
  if ws_updater::run_watcher(std::env::args_os()) {
    return;
  }
  // A crash is written to the logs folder of the data directory before the process ends.
  ws_storage::install_panic_hook();
  // A launch that never finishes makes the next one start in safe mode; see `ws_storage::begin_launch`.
  ws_storage::begin_launch();
  let app = gpui_kit::application().with_assets(Assets);
  app.on_reopen(|cx| {
    if cx.windows().is_empty() {
      ws_ui::open_last_window(cx);
    }
    cx.activate(true);
  });
  app.run(move |cx| {
    gpui_kit::init(cx);
    cx.activate(true);
    let shipped = vec![
      bind("cmd-q", Quit, None),
      bind("cmd-,", OpenSettings, None),
      bind("cmd-t", NewTerminal, None),
      bind("cmd-p", GoToFile, None),
      bind("cmd-shift-p", OpenCommandPalette, None),
      bind("cmd-s", SaveFile, None),
      bind("ctrl-.", gpui_kit::base::input::ToggleCodeActions, Some("Input && mode == editor")),
      bind("ctrl-space", gpui_kit::base::input::ShowCompletions, Some("Input && mode == editor")),
      bind("cmd-k cmd-c", AddLineComment, Some("Input && mode == editor")),
      bind("cmd-k cmd-u", RemoveLineComment, Some("Input && mode == editor")),
      bind("cmd-f", FindInFile, Some("Input && mode == editor")),
      bind("cmd-alt-f", ReplaceInFile, Some("Input && mode == editor")),
      bind("cmd-shift-f", SearchProject, Some("Input && mode == editor")),
      bind("cmd-d", SelectNextOccurrence, Some("Input && mode == editor")),
      bind("cmd-/", ToggleLineComment, Some("Input && mode == editor")),
      // Match the macOS block comment shortcut in code editors.
      bind("shift-alt-a", ToggleBlockComment, Some("Input && mode == editor")),
      // Match the standard macOS line commands, scoped to code editors.
      bind("alt-up", MoveLineUp, Some("Input && mode == editor")),
      bind("alt-down", MoveLineDown, Some("Input && mode == editor")),
      bind("shift-alt-up", DuplicateLineUp, Some("Input && mode == editor")),
      bind("shift-alt-down", DuplicateLineDown, Some("Input && mode == editor")),
      bind("cmd-shift-k", DeleteLine, Some("Input && mode == editor")),
      bind("cmd-x", CutEditorText, Some("Input && mode == editor")),
      bind("cmd-k cmd-w", ws_ui::CloseAllEditorTabs, Some("EditorGroup")),
      bind("cmd-k cmd-u", ws_ui::CloseSavedEditorTabs, Some("EditorGroup")),
      // Editor navigation and debugging follow the standard desktop bindings.
      bind("cmd-shift-o", ShowOutline, Some("Input && mode == editor")),
      bind("shift-alt-f", FormatDocument, Some("Input && mode == editor")),
      bind("cmd-k cmd-f", FormatSelection, Some("Input && mode == editor")),
      bind("alt-f8", NextProblem, Some("Input && mode == editor")),
      bind("shift-alt-f8", PreviousProblem, Some("Input && mode == editor")),
      bind("ctrl-g", GoToLine, Some("Input && mode == editor")),
      bind("shift-f12", FindReferences, Some("Input && mode == editor")),
      bind("f5", DebugNodeFile, Some("Input && mode == editor")),
      bind("cmd-w", CloseTab, None),
      // The Changes and History lists of the Git view, while one has the keyboard.
      bind("up", SelectPreviousRow, Some("ChangesList")),
      bind("down", SelectNextRow, Some("ChangesList")),
      bind("up", SelectPreviousRow, Some("HistoryList")),
      bind("down", SelectNextRow, Some("HistoryList")),
      bind("cmd-j", ToggleTerminal, None),
      bind("cmd-alt-j", ws_ui::ToggleTerminalDock, None),
      bind("cmd-alt-z", ws_ui::ToggleZenMode, None),
      bind("cmd-shift-g", ViewOnHost, None),
      bind("cmd-shift-m", MentionProjects, None),
      bind("cmd-shift-alt-b", ws_ui::BackUpNow, None),
      bind("cmd-shift-f", SearchProject, None),
      bind("cmd-enter", OpenSearchResults, Some("ProjectSearch")),
      // A binding without a context counts as the deepest match and would win over the editor's own ⌘D (add next occurrence), so
      // splitting is bound to the terminal only.
      bind("cmd-d", SplitRight, Some("Terminal")),
      bind("cmd-shift-d", SplitDown, None),
      // The terminal's own: they act on the selection and the screen of the shell that has the keyboard.
      bind("cmd-c", CopySelection, Some("Terminal")),
      // A diff table: copy the text or the lines chosen in it.
      bind("cmd-c", CopySelection, Some("DiffTable")),
      // Read-only extension details share the clipboard action with other selectable views.
      bind("cmd-c", CopySelection, Some("ExtensionPage")),
      bind("cmd-v", PasteClipboard, Some("Terminal")),
      bind("cmd-k", ClearBuffer, Some("Terminal")),
    ];
    // The user's changes (`keybindings.json`) replace the keys of the commands they name.
    let changes = ws_storage::KeyOverrides::load(&ws_storage::KeyOverrides::default_path());
    let keymap = keymap::apply(shipped, &changes, |name| cx.build_action(name, None).ok());
    ws_ui::publish_keymap(keymap.iter().map(keymap::Bound::entry).collect(), cx);
    for bound in keymap {
      install(bound, cx);
    }
    // Control+J is a line feed in a shell, so showing and hiding the terminal has the usual second key that works inside it.
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("ctrl-`", ToggleTerminal, None)]);
    // The extensions are known before the first window opens, and the ones that need a restart are decided here, for the whole run.
    ws_ui::use_extensions(extensions(), cx);
    ws_ui::init(cx);
    cx.on_action(|_: &Quit, cx| cx.defer(ws_ui::quit));
    // The Profiles menu is handled by `ws_ui::init`.
    ws_ui::open_last_window(cx);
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
