//! The keys of a command on each system. Bindings are written once, as they are on macOS; on Windows and Linux ⌘ becomes Control,
//! and keys that a shell reads itself are left to the terminal.

/// Terminal commands whose Control key belongs to the running program there, with the keys they use instead on Windows and Linux.
const TERMINAL: [(&str, &str); 5] =
  [("cmd-c", "ctrl-shift-c"), ("cmd-v", "ctrl-shift-v"), ("cmd-k", "ctrl-shift-k"), ("cmd-d", "ctrl-shift-5"), ("cmd-a", "ctrl-shift-a")];

/// The keystrokes and context to bind for a macOS binding, on macOS (`mac`) or elsewhere.
pub fn platform_binding(mac: bool, keys: &str, context: Option<&str>) -> (String, Option<String>) {
  let unchanged = (keys.to_string(), context.map(str::to_string));
  if mac || !keys.contains("cmd-") {
    return unchanged;
  }
  if context == Some("Terminal") {
    if let Some((_, other)) = TERMINAL.iter().find(|(mac_keys, _)| *mac_keys == keys) {
      return (other.to_string(), context.map(str::to_string));
    }
  }
  let keys = keys.replace("cmd-", "ctrl-");
  // Control with a letter or a sign is input for the shell (end of line, previous command, stop output…), so a command bound
  // everywhere stays out of a terminal. With Shift or Alt the keys mean nothing to a shell and work there too.
  let context = match context {
    None if !keys.contains("shift-") && !keys.contains("alt-") => Some("!Terminal".to_string()),
    other => other.map(str::to_string),
  };
  (keys, context)
}
