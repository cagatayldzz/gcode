//! Says which macOS SDK the executable counts as built with, and gives the Windows executable its icon.

/// The newest SDK whose behaviour the app takes. Linked against the macOS 27 one, the system leaves the icons out of every menu, and
/// the menus the app uses give no way to ask for them per row.
const SDK: &str = "26.0";

/// Passes the linker the version, keeping the oldest system the build is made for, and embeds the Windows icon.
fn main() {
  // The window toolkit loads the icon of the title bar and the taskbar from resource 1 of the executable, which Explorer shows
  // too. Without it Windows falls back to its blank program icon.
  println!("cargo:rerun-if-changed=resources/app.rc");
  println!("cargo:rerun-if-changed=resources/app.ico");
  if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
    embed_resource::compile("resources/app.rc", embed_resource::NONE).manifest_required().expect("embed the Windows icon");
  }
  println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
  if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
    let oldest = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "15.0".into());
    // Given after the compiler's own, so this one is what is written into the executable.
    println!("cargo:rustc-link-arg-bins=-Wl,-platform_version,macos,{oldest},{SDK}");
  }
}
