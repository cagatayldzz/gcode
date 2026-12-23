//! Assistants that outlive the app: where their relays keep their files, and handing running turns to the next version.

use gpui_kit::*;
use std::path::PathBuf;
use ws_conversation::Relayed;

/// Set by the desktop app; without it (tests, other hosts) an assistant ends with the app.
pub(crate) struct BackgroundChats {
  /// The executable that runs as the relay.
  executable: PathBuf,
}

impl Global for BackgroundChats {}

// Where each conversation's relay lives.
impl BackgroundChats {
  /// The relay folder of the conversation with this id.
  pub(crate) fn folder(&self, id: &str) -> PathBuf {
    ws_storage::data_dir().join("relays").join(id)
  }

  /// How the assistant of this conversation is started.
  pub(crate) fn relayed(&self, id: &str) -> Relayed {
    Relayed { executable: self.executable.clone(), folder: self.folder(id) }
  }
}

/// Lets assistants run on while the app is replaced by an update. The executable must call [`crate::run_relay`] first.
pub fn enable_background_chats(cx: &mut App) {
  match std::env::current_exe() {
    Ok(executable) => cx.set_global(BackgroundChats { executable }),
    Err(error) => ws_activity::error("chat", || format!("assistants end with the app, the executable is unknown: {error}")),
  }
}
