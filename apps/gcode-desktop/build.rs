//! Says which macOS SDK the executable counts as built with.

/// The newest SDK whose behaviour the app takes. Linked against the macOS 27 one, the system leaves the icons out of every menu, and
/// the menus the app uses give no way to ask for them per row.
const SDK: &str = "26.0";

/// Passes the linker the version, keeping the oldest system the build is made for.
fn main() {
  println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
  if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
    let oldest = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "15.0".into());
    // Given after the compiler's own, so this one is what is written into the executable.
    println!("cargo:rustc-link-arg-bins=-Wl,-platform_version,macos,{oldest},{SDK}");
  }
}
