//! Naming the program that runs in a terminal from its command line.

use ws_terminal::command_name;

/// A path is cut to its file, and an interpreter gives way to its script.
#[test]
fn a_command_line_is_named_after_its_program() {
  assert_eq!(command_name("/usr/local/bin/helper --resume").as_deref(), Some("helper"));
  assert_eq!(command_name("node /usr/local/bin/helper.js").as_deref(), Some("helper"));
  assert_eq!(command_name("bun run dev").as_deref(), Some("bun"));
  assert_eq!(command_name("-zsh").as_deref(), Some("zsh"));
  assert_eq!(command_name("  "), None);
}
