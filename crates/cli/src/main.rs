//! Entry point of the command line tool; the secrets commands live in `ws_hosting::secrets_cli`, the issues commands in `ws_cli::issues` and
//! the backup commands in `ws_cli::backup`.

/// Runs the command given on the command line and exits with its status.
fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  // `issues` reads from the service of the repository and `backup` works on the data folder; everything else is about the shared secrets.
  let status = match args.first().map(String::as_str) {
    Some("issues") => ws_cli::issues::run(args[1..].to_vec()),
    Some("backup") => ws_cli::backup::run(args[1..].to_vec()),
    _ => ws_hosting::secrets_cli::run(args),
  };
  std::process::exit(status);
}
