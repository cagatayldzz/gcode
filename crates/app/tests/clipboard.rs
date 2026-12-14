//! Writes to and reads from the real clipboard of the system, through the toolkit the app uses. It replaces what the clipboard holds,
//! so it only runs where `REQUIRE_SYSTEM_CLIPBOARD` says that this is wanted (the runners of `platforms.yml`).

use gpui_kit::*;

/// Text with what tends to get lost on the way: several lines and letters outside ASCII.
const TEXT: &str = "clipboard check\nsecond line: görsel şeması ✓";

/// Starts the application without a window, round-trips the text and exits with a failure when it came back changed.
fn main() {
  if std::env::var_os("REQUIRE_SYSTEM_CLIPBOARD").is_none() {
    println!("skipped: set REQUIRE_SYSTEM_CLIPBOARD to use the system's clipboard");
    return;
  }
  gpui_kit::application().run(|cx| {
    cx.write_to_clipboard(ClipboardItem::new_string(TEXT.to_string()));
    let read = cx.read_from_clipboard().and_then(|item| item.text());
    if read.as_deref() != Some(TEXT) {
      eprintln!("the clipboard gave back {read:?}");
      std::process::exit(1);
    }
    println!("the clipboard kept the text");
    cx.quit();
  });
}
