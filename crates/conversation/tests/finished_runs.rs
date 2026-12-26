//! Which run folders of the relays the cleanup may remove.

use std::fs;
use ws_conversation::{finished_runs, remove_finished_runs};

#[test]
fn only_finished_runs_of_conversations_nobody_holds_are_removed() {
  let relays = tempfile::tempdir().unwrap();
  let relays = relays.path();
  // A conversation folder with one run; `done` marks the run as over.
  let run = |conversation: &str, done: bool| {
    let folder = relays.join(conversation).join("1");
    fs::create_dir_all(&folder).unwrap();
    fs::write(relays.join(conversation).join("owner"), "").unwrap();
    if done {
      fs::write(folder.join("done"), "").unwrap();
    }
    folder
  };
  let (over, running, held, handed) = (run("over", true), run("running", false), run("held", true), run("handed", true));
  fs::write(relays.join("handed/handoff.json"), "{}").unwrap();
  let owner = fs::File::open(relays.join("held/owner")).unwrap();
  owner.lock_shared().unwrap();

  assert_eq!(finished_runs(relays), vec![over.clone()]);
  remove_finished_runs(relays).unwrap();
  assert!(!over.exists());
  assert!(running.exists() && held.exists() && handed.exists());
}
