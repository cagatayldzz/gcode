//! The application: startup, windows and key bindings. `apps/gcode-mac` only calls [`run`].

use gpui_kit::*;
use std::sync::Arc;
use ws_extensions::{Extension, Info, Registry};
use ws_ui::{
  AddLineComment, Assets, ClearBuffer, CloseTab, CopySelection, CutEditorText, DebugNodeFile, DeleteLine, DuplicateLineDown, DuplicateLineUp,
  FindInFile, FindReferences, FormatDocument, FormatSelection, GoToFile, GoToLine, MentionProjects, MoveLineDown, MoveLineUp, NewTerminal,
  NextProblem, OpenCommandPalette, OpenSearchResults, OpenSettings, PasteClipboard, PreviousProblem, Quit, RemoveLineComment, ReplaceInFile,
  SaveFile, SearchProject, SelectNextOccurrence, SelectNextRow, SelectPreviousRow, ShowOutline, SplitDown, SplitRight, ToggleAgents,
  ToggleBlockComment, ToggleLineComment, ToggleTerminal, ViewOnHost,
};

/// How long a window must stay up before the launch counts as finished.
const LAUNCH_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Every extension the app is built with, in the order the Extensions view lists them. Each lives in its own crate under `extensions/`;
/// the sketches at the end are announced and do nothing yet.
fn extensions() -> Registry {
  let sketch = |id, name, description, icon| ws_extensions::planned(Info::new(id, name, description, "gcode", "0.0.0", icon));
  let built: [Arc<dyn Extension>; 4] = [ws_ai_agent::extension(), ws_issues::extension(), ws_notes::extension(), ws_simulator::extension()];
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

/// Starts the application and runs it until it quits.
pub fn run() {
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
    cx.bind_keys([
      KeyBinding::new("cmd-q", Quit, None),
      KeyBinding::new("cmd-,", OpenSettings, None),
      KeyBinding::new("cmd-t", NewTerminal, None),
      KeyBinding::new("cmd-p", GoToFile, None),
      KeyBinding::new("cmd-shift-p", OpenCommandPalette, None),
      KeyBinding::new("cmd-s", SaveFile, None),
      KeyBinding::new("ctrl-.", gpui_kit::base::input::ToggleCodeActions, Some("Input && mode == editor")),
      KeyBinding::new("ctrl-space", gpui_kit::base::input::ShowCompletions, Some("Input && mode == editor")),
      KeyBinding::new("cmd-k cmd-c", AddLineComment, Some("Input && mode == editor")),
      KeyBinding::new("cmd-k cmd-u", RemoveLineComment, Some("Input && mode == editor")),
      KeyBinding::new("cmd-f", FindInFile, Some("Input && mode == editor")),
      KeyBinding::new("cmd-alt-f", ReplaceInFile, Some("Input && mode == editor")),
      KeyBinding::new("cmd-shift-f", SearchProject, Some("Input && mode == editor")),
      KeyBinding::new("cmd-d", SelectNextOccurrence, Some("Input && mode == editor")),
      KeyBinding::new("cmd-/", ToggleLineComment, Some("Input && mode == editor")),
      // Match the macOS block comment shortcut in code editors.
      KeyBinding::new("shift-alt-a", ToggleBlockComment, Some("Input && mode == editor")),
      // Match the standard macOS line commands, scoped to code editors.
      KeyBinding::new("alt-up", MoveLineUp, Some("Input && mode == editor")),
      KeyBinding::new("alt-down", MoveLineDown, Some("Input && mode == editor")),
      KeyBinding::new("shift-alt-up", DuplicateLineUp, Some("Input && mode == editor")),
      KeyBinding::new("shift-alt-down", DuplicateLineDown, Some("Input && mode == editor")),
      KeyBinding::new("cmd-shift-k", DeleteLine, Some("Input && mode == editor")),
      KeyBinding::new("cmd-x", CutEditorText, Some("Input && mode == editor")),
      KeyBinding::new("cmd-k cmd-w", ws_ui::CloseAllEditorTabs, Some("EditorGroup")),
      KeyBinding::new("cmd-k cmd-u", ws_ui::CloseSavedEditorTabs, Some("EditorGroup")),
      // Editor navigation and debugging follow the standard desktop bindings.
      KeyBinding::new("cmd-shift-o", ShowOutline, Some("Input && mode == editor")),
      KeyBinding::new("shift-alt-f", FormatDocument, Some("Input && mode == editor")),
      KeyBinding::new("cmd-k cmd-f", FormatSelection, Some("Input && mode == editor")),
      KeyBinding::new("alt-f8", NextProblem, Some("Input && mode == editor")),
      KeyBinding::new("shift-alt-f8", PreviousProblem, Some("Input && mode == editor")),
      KeyBinding::new("ctrl-g", GoToLine, Some("Input && mode == editor")),
      KeyBinding::new("shift-f12", FindReferences, Some("Input && mode == editor")),
      KeyBinding::new("f5", DebugNodeFile, Some("Input && mode == editor")),
      KeyBinding::new("cmd-w", CloseTab, None),
      // The Changes and History lists of the Git view, while one has the keyboard.
      KeyBinding::new("up", SelectPreviousRow, Some("ChangesList")),
      KeyBinding::new("down", SelectNextRow, Some("ChangesList")),
      KeyBinding::new("up", SelectPreviousRow, Some("HistoryList")),
      KeyBinding::new("down", SelectNextRow, Some("HistoryList")),
      KeyBinding::new("cmd-j", ToggleTerminal, None),
      KeyBinding::new("cmd-alt-j", ws_ui::ToggleTerminalDock, None),
      KeyBinding::new("cmd-shift-g", ViewOnHost, None),
      KeyBinding::new("cmd-shift-m", MentionProjects, None),
      KeyBinding::new("cmd-shift-f", SearchProject, None),
      KeyBinding::new("cmd-enter", OpenSearchResults, Some("ProjectSearch")),
      // A binding without a context counts as the deepest match and would win over the editor's own ⌘D (add next occurrence), so
      // splitting is bound to the terminal only.
      KeyBinding::new("cmd-d", SplitRight, Some("Terminal")),
      KeyBinding::new("cmd-shift-d", SplitDown, None),
      // The terminal's own: they act on the selection and the screen of the shell that has the keyboard.
      KeyBinding::new("cmd-c", CopySelection, Some("Terminal")),
      // A diff table: copy the text or the lines chosen in it.
      KeyBinding::new("cmd-c", CopySelection, Some("DiffTable")),
      // Read-only extension details share the clipboard action with other selectable views.
      KeyBinding::new("cmd-c", CopySelection, Some("ExtensionPage")),
      KeyBinding::new("cmd-v", PasteClipboard, Some("Terminal")),
      KeyBinding::new("cmd-k", ClearBuffer, Some("Terminal")),
    ]);
    // The extensions are known before the first window opens, and the ones that need a restart are decided here, for the whole run.
    ws_ui::use_extensions(extensions(), cx);
    // The shortcut of the AI agents exists only while the extension that brings the command is running.
    if ws_ui::extension_active(ws_ai_agent::ID, cx) {
      cx.bind_keys([KeyBinding::new("cmd-shift-a", ToggleAgents, None)]);
    }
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
