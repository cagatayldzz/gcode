//! Commands and menu contributions for the agent extension.

use crate::command_palette::{entry, Entry};
use gpui_kit::{actions, MenuItem};

/// Identity of the bundled agent package.
pub(crate) const EXTENSION_ID: &str = "ai-agent";

actions!(
  app,
  [
    // Toggle the agent panel, or open an agent session.
    ToggleAgents,
    NewCodex,
    NewClaude,
    // Open an isolated worktree session or review its changes.
    NewCodexWorktree,
    NewClaudeWorktree,
    ShowAgentChanges,
  ]
);

/// Provide the extension's actions to the command palette.
pub(crate) fn palette_entries() -> [Entry; 6] {
  [
    entry("Toggle AI Agents", &["codex", "claude", "show", "hide"], ToggleAgents),
    entry("New Codex Session", &["agent", "ai"], NewCodex),
    entry("New Claude Session", &["agent", "ai"], NewClaude),
    entry("New Codex Worktree", &["agent", "isolate", "branch"], crate::NewCodexWorktree),
    entry("New Claude Worktree", &["agent", "isolate", "branch"], crate::NewClaudeWorktree),
    entry("Review Agent Changes", &["agent", "worktree", "diff"], crate::ShowAgentChanges),
  ]
}

/// Provide the extension's menu items to the native View menu.
pub(crate) fn menu_items() -> [MenuItem; 4] {
  [
    MenuItem::action("Toggle AI Agents", ToggleAgents),
    MenuItem::separator(),
    MenuItem::action("New Codex Session", NewCodex),
    MenuItem::action("New Claude Session", NewClaude),
  ]
}
