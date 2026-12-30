//! Runs the push sender. It is run by whoever holds the app team's key, apart from the desktop app, which never has it.
//! Settings come from environment variables named with the product's prefix:
//!
//! - `PUSH_KEY_FILE`, `PUSH_KEY_ID`, `PUSH_TEAM_ID`: the `.p8` key of Apple's push service
//! - `PUSH_ACCESS_KEY`: what computers present to use this sender
//! - `PUSH_LISTEN`: the address, `127.0.0.1:8787` unless named
//! - `PUSH_TOPIC`: the app's bundle identifier, the product's own unless named

use std::{io, net::TcpListener, sync::Arc};
use ws_push::{
  apns::{Apns, Signer},
  server::Service,
};

/// A variable that has to be set.
fn required(name: &str) -> io::Result<String> {
  let value = ws_product::env_var(name).and_then(|value| value.into_string().ok()).filter(|value| !value.is_empty());
  value.ok_or_else(|| io::Error::other(format!("{} is not set", ws_product::env_name(name))))
}

/// Reads the settings and serves.
fn main() -> io::Result<()> {
  let pem = std::fs::read_to_string(required("PUSH_KEY_FILE")?)?;
  let signer = Signer::new(&pem, required("PUSH_KEY_ID")?, required("PUSH_TEAM_ID")?)?;
  let key = required("PUSH_ACCESS_KEY")?;
  // A short key could be guessed.
  if key.len() < 32 {
    return Err(io::Error::other("the access key needs at least 32 characters"));
  }
  let topic = required("PUSH_TOPIC").unwrap_or_else(|_| format!("{}.ios", ws_product::BUNDLE_ID));
  let address = required("PUSH_LISTEN").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
  let apns = Apns::new(signer, topic)?;
  let listener = TcpListener::bind(&address)?;
  eprintln!("Listening on {address}");
  Arc::new(Service::new(key, move |delivery, now| apns.send(delivery, now))).serve(listener)
}
