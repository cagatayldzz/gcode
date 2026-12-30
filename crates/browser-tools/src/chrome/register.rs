//! Registers the application as the extension's native messaging host, and remembers that an extension has connected to it.

use super::EXTENSION_ORIGIN;
use serde_json::json;
use std::{fs, io, path::Path};

/// The host's name; `background.js` of the extension and `scripts/dev/chrome-host.sh` have the same one.
const HOST_NAME: &str = "dev.browser_bridge";

/// The file in the socket folder that says an extension has connected at least once.
pub(super) const CONNECTED_FILE: &str = "connected";

/// Whether an extension ever connected to a host of `folder`. Registering happens without the user, so it alone does not say
/// that there is an extension to work with.
pub fn is_connected(folder: &Path) -> bool {
  folder.join(CONNECTED_FILE).is_file()
}

/// Tells the Chrome whose data is in `chrome` to start `executable` for the extension, with the hosts' sockets in `folder`. Does
/// nothing when Chrome is not installed, and writes nothing when it is registered already.
pub fn register_host(chrome: &Path, folder: &Path, executable: &Path, description: &str) -> io::Result<()> {
  if !chrome.is_dir() {
    return Ok(());
  }
  // Only this user may reach the sockets.
  fs::create_dir_all(folder)?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
  }
  let manifest = json!({
    "name": HOST_NAME,
    "description": description,
    "path": executable.to_string_lossy(),
    "type": "stdio",
    "allowed_origins": [EXTENSION_ORIGIN],
  })
  .to_string();
  let hosts = chrome.join("NativeMessagingHosts");
  let file = hosts.join(format!("{HOST_NAME}.json"));
  // An app that was moved or renamed is registered again; an unchanged one is left alone.
  if fs::read_to_string(&file).is_ok_and(|written| written == manifest) {
    return Ok(());
  }
  fs::create_dir_all(&hosts)?;
  fs::write(file, manifest)
}
