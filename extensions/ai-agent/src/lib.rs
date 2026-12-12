//! The AI Agent extension: Codex and Claude sessions in their own view, and AI commit messages in the commit box.
//!
//! This crate holds what does not draw in the window: the agents and their session tabs, the Codex daemon, the records of agent
//! worktrees and the commit message generator. The commands, panes and dialogs are in `ui/` next to it, built into the interface because
//! they work on the window's own terminals and commit box. It adds commands, menu items and shortcuts that the app registers once at
//! startup, so switching it on or off takes effect after a restart.

pub mod agents;
pub mod commit;
pub mod daemon;
pub mod worktree;

use std::sync::Arc;
use ws_extensions::{Extension, Info};

/// The id the app and the interface know the extension by.
pub const ID: &str = "ai-agent";

/// What the Extensions view says about the extension.
const INFO: Info = Info::new(
  ID,
  "AI Agent",
  "Codex and Claude sessions in their own view, and AI commit messages in the commit box.",
  "gcode",
  "0.1.0",
  "icons/bot-message-square.svg",
)
.restart()
.contributes(&["Agents: Codex, Claude", "View menu and command palette: AI agent commands", "Commit box: AI commit messages"]);

/// The AI Agent extension.
pub struct AiAgent;

/// The extension to register with the app.
pub fn extension() -> Arc<dyn Extension> {
  Arc::new(AiAgent)
}

impl Extension for AiAgent {
  /// Who the extension is.
  fn info(&self) -> &Info {
    &INFO
  }
}
