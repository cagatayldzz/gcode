//! Why an `ssh` session ended. `ssh` uses the exit status 255 for its own failures and otherwise passes on the status of the
//! remote shell, and it prints the reason in the last lines, so both are read here. Nothing is sent anywhere or stored.

/// How many of the last lines are read: the message of `ssh` is the last thing it prints.
const TAIL: usize = 8;

/// The exit status `ssh` uses when the connection itself failed.
const SSH_FAILED: i32 = 255;

/// A failed or lost connection, told in words a person can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SshFailure {
  pub reason: &'static str,
  pub advice: &'static str,
}

/// What `ssh` prints, in lower case, with what it means. The first match wins, so the more specific lines come first.
const CAUSES: [(&str, &str, &str); 12] = [
  (
    "remote host identification has changed",
    "The server's key is not the one recorded for this host.",
    "The server may have been reinstalled, or someone may be in between. Check with its owner before removing the old line from known_hosts.",
  ),
  (
    "host key verification failed",
    "The server's key was not accepted.",
    "Check the fingerprint, then answer the question ssh asks or add the key to known_hosts.",
  ),
  (
    "too many authentication failures",
    "The server refused after too many keys were offered.",
    "Set the key file for this connection, or IdentitiesOnly in ~/.ssh/config.",
  ),
  ("permission denied", "The server refused the sign-in.", "Check the user name, the key loaded in your SSH agent and the server's authorized keys."),
  ("could not resolve hostname", "The host name could not be found.", "Check the spelling, your network and any VPN the host needs."),
  ("connection refused", "Nothing accepts SSH connections on that port.", "Check the port and that the SSH server is running."),
  ("operation timed out", "The server did not answer in time.", "Check the address, your network and any firewall or VPN."),
  ("connection timed out", "The server did not answer in time.", "Check the address, your network and any firewall or VPN."),
  ("no route to host", "The network has no way to reach the host.", "Check your network and any VPN the host needs."),
  ("network is unreachable", "This computer is not connected to the network.", "Check your connection, then reconnect."),
  ("broken pipe", "The connection was lost.", "Reconnect. Programs that were running on the server may have stopped."),
  ("connection reset", "The connection was lost.", "Reconnect. Programs that were running on the server may have stopped."),
];

/// Reads how an `ssh` process ended. `None` when it was not a connection failure: the person logged out, the remote shell
/// ended with its own status, or the terminal was stopped.
pub fn ssh_failure(code: Option<i32>, screen: &str) -> Option<SshFailure> {
  if code != Some(SSH_FAILED) {
    return None;
  }
  let tail: Vec<String> = screen.lines().rev().filter(|line| !line.trim().is_empty()).take(TAIL).map(str::to_ascii_lowercase).collect();
  let known = CAUSES.iter().find(|(text, _, _)| tail.iter().any(|line| line.contains(text)));
  Some(match known {
    Some(&(_, reason, advice)) => SshFailure { reason, advice },
    None if tail.iter().any(|line| line.contains("closed by") || line.contains("connection to") && line.contains("closed")) => {
      SshFailure { reason: "The server closed the connection.", advice: "Reconnect, or check the server's logs if it happens again." }
    }
    None => SshFailure { reason: "The SSH connection failed.", advice: "The last lines of the terminal say what ssh reported." },
  })
}
