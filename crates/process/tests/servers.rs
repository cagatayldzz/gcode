//! Reading what the system says about listening programs.

use ws_process::{descendants, parse_folders, parse_sockets};

/// Sockets, folders and the process tree are read from the programs' field output.
#[test]
fn listening_programs_are_read() {
  let sockets = parse_sockets("p41\ncnode\nf23\nn*:3000\np57\ncpostgres\nn127.0.0.1:5432\nn[::1]:5432\n");
  assert_eq!(sockets[0], (41, "node".to_string(), 3000));
  assert_eq!(sockets.len(), 3);
  assert_eq!(parse_folders("p41\nfcwd\nn/work/app\n")[&41], std::path::PathBuf::from("/work/app"));
  let ours = descendants("10 1\n11 10\n  12   11\n13 1\n", 10);
  assert!(ours.contains(&11) && ours.contains(&12) && !ours.contains(&13));
}
