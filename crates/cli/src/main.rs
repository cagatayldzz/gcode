//! Entry point of the command line tool; the commands live in `ws_hosting::secrets_cli`.

/// Runs the command given on the command line and exits with its status.
fn main() {
  std::process::exit(ws_hosting::secrets_cli::run(std::env::args().skip(1).collect()));
}
