//! The link that hands a phone everything it needs: where this computer is, the pairing secret and the certificate's fingerprint.

use crate::Identity;
use std::net::UdpSocket;

/// Asking for the route to these finds the address other machines reach this one at: the local network, and Tailscale when it is up.
/// Nothing is sent.
const ROUTES: [&str; 2] = ["192.0.2.1:9", "100.100.100.100:9"];

/// The names and addresses this computer can be reached at, the most stable first.
pub fn local_hosts() -> Vec<String> {
  let mut hosts = Vec::new();
  if let Some(name) = bonjour_name() {
    hosts.push(format!("{name}.local"));
  }
  for target in ROUTES {
    let address = UdpSocket::bind("0.0.0.0:0").and_then(|socket| socket.connect(target).and_then(|()| socket.local_addr()));
    let Ok(address) = address else { continue };
    let address = address.ip();
    if address.is_loopback() || address.is_unspecified() || hosts.contains(&address.to_string()) {
      continue;
    }
    hosts.push(address.to_string());
  }
  hosts
}

/// The name the computer answers to on the local network, when the system has one.
fn bonjour_name() -> Option<String> {
  let output = std::process::Command::new("scutil").args(["--get", "LocalHostName"]).output().ok()?;
  let name = String::from_utf8(output.stdout).ok()?.trim().to_string();
  (output.status.success() && !name.is_empty()).then_some(name)
}

/// The text of the QR code. The scheme is the product's name in lower case, which the mobile app registers, so that the phone's
/// camera opens it.
pub fn pairing_link(identity: &Identity, hosts: &[String]) -> String {
  format!("{}://pair?host={}&port={}&token={}&pin={}", ws_product::slug(), hosts.join(","), identity.port, identity.token, identity.fingerprint())
}
