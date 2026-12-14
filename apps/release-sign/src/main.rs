//! `ws-release-sign FILE` writes `FILE.sig` with the key in `APPLE_UPDATE_SIGNING_KEY`; `ws-release-sign --generate` prints a new key pair.
//! When `UPDATE_PUBLIC_KEY` is set, the signing key has to belong to it, so a release can never be signed with a key that the built
//! app does not trust.

use std::{env, fs, process::ExitCode};

/// Does what the one argument asks for.
fn run(argument: &str) -> Result<(), String> {
  if argument == "--generate" {
    let (private, public) = ws_updater::generate_key().map_err(|error| error.to_string())?;
    println!("Secret APPLE_UPDATE_SIGNING_KEY: {private}\nVariable UPDATE_PUBLIC_KEY: {public}");
    return Ok(());
  }
  let key = env::var("APPLE_UPDATE_SIGNING_KEY").map_err(|_| "APPLE_UPDATE_SIGNING_KEY is not set.")?;
  let message = fs::read(argument).map_err(|error| format!("Could not read {argument}: {error}"))?;
  let (signature, public) = ws_updater::sign(&key, &message).map_err(|error| error.to_string())?;
  if env::var("UPDATE_PUBLIC_KEY").is_ok_and(|expected| !expected.is_empty() && expected.trim() != public) {
    return Err("APPLE_UPDATE_SIGNING_KEY does not belong to UPDATE_PUBLIC_KEY.".into());
  }
  fs::write(format!("{argument}.sig"), signature).map_err(|error| format!("Could not write the signature: {error}"))
}

/// Runs the one command and reports a failure through the exit code.
fn main() -> ExitCode {
  let arguments: Vec<String> = env::args().skip(1).collect();
  let [argument] = arguments.as_slice() else {
    eprintln!("Usage: ws-release-sign FILE | --generate");
    return ExitCode::from(2);
  };
  match run(argument) {
    Ok(()) => ExitCode::SUCCESS,
    Err(error) => {
      eprintln!("{error}");
      ExitCode::FAILURE
    }
  }
}
