//! The keys bound on each system: macOS keeps ⌘, Windows and Linux use Control without taking keys from the shell.

use ws_app::platform_binding;

/// The keystrokes and context of a binding elsewhere than on macOS.
fn elsewhere(keys: &str, context: Option<&str>) -> (String, Option<String>) {
  platform_binding(false, keys, context)
}

/// The expected pair, written with plain strings.
fn expected(keys: &str, context: Option<&str>) -> (String, Option<String>) {
  (keys.to_string(), context.map(str::to_string))
}

/// macOS bindings are bound as they are written.
#[test]
fn macos_keeps_the_written_keys() {
  assert_eq!(platform_binding(true, "cmd-s", None), expected("cmd-s", None));
  assert_eq!(platform_binding(true, "cmd-c", Some("Terminal")), expected("cmd-c", Some("Terminal")));
}

/// Control with a letter is left to the shell; with Shift or Alt it also works inside a terminal.
#[test]
fn global_control_keys_stay_out_of_the_terminal() {
  assert_eq!(elsewhere("cmd-w", None), expected("ctrl-w", Some("!Terminal")));
  assert_eq!(elsewhere("cmd-shift-p", None), expected("ctrl-shift-p", None));
  assert_eq!(elsewhere("cmd-alt-j", None), expected("ctrl-alt-j", None));
  assert_eq!(elsewhere("cmd-k cmd-c", Some("Input && mode == editor")), expected("ctrl-k ctrl-c", Some("Input && mode == editor")));
  assert_eq!(elsewhere("alt-up", Some("Input && mode == editor")), expected("alt-up", Some("Input && mode == editor")));
}

/// Inside a terminal, Control+C stays the interrupt: copy, paste, clear, split and select all take other keys.
#[test]
fn terminal_commands_leave_control_letters_to_the_program() {
  assert_eq!(elsewhere("cmd-c", Some("Terminal")), expected("ctrl-shift-c", Some("Terminal")));
  assert_eq!(elsewhere("cmd-v", Some("Terminal")), expected("ctrl-shift-v", Some("Terminal")));
  assert_eq!(elsewhere("cmd-k", Some("Terminal")), expected("ctrl-shift-k", Some("Terminal")));
  assert_eq!(elsewhere("cmd-d", Some("Terminal")), expected("ctrl-shift-5", Some("Terminal")));
  assert_eq!(elsewhere("cmd-a", Some("Terminal")), expected("ctrl-shift-a", Some("Terminal")));
  assert_eq!(elsewhere("cmd-c", Some("DiffTable")), expected("ctrl-c", Some("DiffTable")));
}
