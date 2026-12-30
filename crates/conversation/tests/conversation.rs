//! A conversation with a stand-in assistant, from the first message to the saved file.

use futures::{executor::block_on, StreamExt as _};
use std::{io::Write as _, path::PathBuf, sync::mpsc, time::Duration};
use ws_conversation::{
  allow_line, load_all, remove, save, user_line, BackgroundTask, Conversation, Event, Item, NoticeEvent, Process, Protocol as _, Reach, Request,
  Start, Status, StreamJsonProtocol, Unsent, WorkBranch,
};

/// Fails the test run when the returned guard is still held after half a minute. A turn whose request is never answered waits
/// forever, and whoever runs the tests would wait with it.
fn time_limit(test: &'static str) -> mpsc::Sender<()> {
  let (guard, released) = mpsc::channel();
  std::thread::spawn(move || {
    // Dropping the guard disconnects the channel, so only a test that is still running times out.
    if released.recv_timeout(Duration::from_secs(30)) == Err(mpsc::RecvTimeoutError::Timeout) {
      // Written past the harness's capture, which would lose it on exit.
      let _ = writeln!(std::io::stderr(), "{test} did not finish in 30 seconds");
      std::process::exit(1);
    }
  });
  guard
}

/// The message is answered, the tool waits for permission and runs, and the transcript says all of it.
#[test]
fn a_turn_with_a_permission_is_followed_to_its_end() {
  let _limit = time_limit("a_turn_with_a_permission_is_followed_to_its_end");
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/assistant.sh");
  let folder = tempfile::tempdir().unwrap();
  let start = Start {
    program: ("/bin/sh".into(), vec![script.display().to_string()]),
    folder: folder.path().into(),
    environment: Vec::new(),
    relay: None,
    protocol: &ws_conversation::StreamJsonProtocol,
  };
  let (mut process, mut events) = Process::start(&start).unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  conversation.said("list the files\nplease");
  process.send(&user_line("list the files")).unwrap();
  block_on(async {
    while let Some(event) = events.next().await {
      // The events of one line arrive together, so each of them is looked at for a request that waits for an answer.
      if let Event::Line(events, _) = &event {
        for event in events {
          if let Event::Permission(request) = event {
            process.send(&allow_line(request)).unwrap();
          }
        }
      }
      let end = matches!(event, Event::Closed(_));
      conversation.apply(event);
      if end {
        break;
      }
    }
  });
  assert_eq!(conversation.title, "list the files");
  assert_eq!(conversation.session.as_deref(), Some("s1"));
  assert_eq!((conversation.context_used, conversation.context_window), (5, 1000));
  assert_eq!(conversation.limits.five_hours.map(|limit| limit.used), Some(0.5));
  assert!(!conversation.working && conversation.waiting.is_empty() && conversation.writing.is_empty());
  assert!(matches!(&conversation.items[1], Item::Reply { text, .. } if text == "Hello"));
  assert!(matches!(&conversation.items[2], Item::Tool { output: Some(output), failed: false, .. } if output.is_empty()));
  assert_eq!(conversation.items[3], Item::Worked { milliseconds: 1200 });
}

/// What a command is for is reported beside the command, and kept under the id of its call.
#[test]
fn a_command_reports_what_it_is_for() {
  let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls","description":"Look around"}}]}}"#;
  let mut conversation = Conversation::default();
  for event in ws_conversation::parse(line) {
    conversation.apply(event);
  }
  assert_eq!(conversation.running_tool(), Some(("Bash", "ls")));
  assert_eq!(conversation.about.get("t1").map(String::as_str), Some("Look around"));
}

/// A conversation comes back from its file as it was, without what only lasts while it runs, and can be deleted.
#[test]
fn a_saved_conversation_is_read_again() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "helper");
  conversation.said("hello");
  save(folder.path(), &conversation).unwrap();
  let loaded = load_all(folder.path());
  assert_eq!(loaded.len(), 1);
  assert_eq!(loaded[0].items, conversation.items);
  assert!(!loaded[0].working);
  remove(folder.path(), &conversation.id).unwrap();
  assert!(load_all(folder.path()).is_empty());
}

/// A process that dies during a turn says why.
#[test]
fn an_early_end_is_explained() {
  let mut conversation = Conversation::default();
  conversation.said("hello");
  conversation.apply(Event::Closed("not found".into()));
  assert!(matches!(conversation.items.last(), Some(Item::Notice { text, event: None }) if text == "not found"));
  assert!(!conversation.working);
}

/// Runs one turn that writes `file`, or only talks.
fn turn(conversation: &mut Conversation, file: Option<&str>) {
  conversation.said("do it");
  if let Some(file) = file {
    conversation.apply(Event::Tool { id: "1".into(), name: "Write".into(), summary: file.into() });
    conversation.apply(Event::Output { id: "1".into(), text: "done".into(), failed: false });
  }
  conversation.apply(Event::Finished { milliseconds: 1, window: None, error: None, cost: None });
}

/// A conversation goes from draft over working, changed code and the merge to done, each by what happens to it.
#[test]
fn a_conversation_goes_from_draft_to_done() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
  assert_eq!(conversation.board_status(), Status::Draft);
  conversation.said("do it");
  assert_eq!(conversation.board_status(), Status::Working);
  assert!(!conversation.approvable() && !conversation.awaits_user());
  // A question in the middle of the turn waits for the user, and the answer lets the work go on.
  let request = Request { id: "1".into(), tool: "Bash".into(), summary: "ls".into(), input: Default::default(), suggestions: Default::default() };
  conversation.apply(Event::Permission(request));
  assert_eq!(conversation.board_status(), Status::Approval);
  assert!(conversation.awaits_user() && !conversation.approvable(), "answering is not approving the work");
  conversation.waiting.clear();
  assert_eq!(conversation.board_status(), Status::Working);
  turn(&mut conversation, Some("a.rs"));
  assert_eq!(conversation.board_status(), Status::Changed);
  assert!(conversation.approvable() && conversation.awaits_user());
  // Talking about it does not approve it.
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Changed);
  conversation.pushing = true;
  assert_eq!(conversation.board_status(), Status::PullRequest);
  assert!(!conversation.approvable() && !conversation.awaits_user(), "it is approved once");
  conversation.pushing = false;
  conversation.said("more");
  conversation.settle();
  assert!(conversation.changed && conversation.board_status() == Status::Working, "work that goes on is not done");
  conversation.working = false;
  conversation.settle();
  assert_eq!(conversation.board_status(), Status::Done);
  assert!(!conversation.approvable() && conversation.loose_files().is_empty());
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Done, "talk leaves nothing to approve");
  turn(&mut conversation, Some("a.rs"));
  assert_eq!(conversation.board_status(), Status::Changed);
}

/// Conversations of earlier versions find their place: unmerged work waits for approval whatever status was chosen, and merged work is
/// done.
#[test]
fn conversations_of_earlier_versions_join_the_flow() {
  let folder = tempfile::tempdir().unwrap();
  let cases = [
    ("done", true, Status::Changed),
    ("branched", true, Status::Changed),
    ("in-review", true, Status::Changed),
    ("merged", true, Status::Done),
    ("draft", false, Status::Done),
  ];
  for (status, changed, expected) in cases {
    let text = format!(
      r#"{{"id":"old","status":"{status}","changed":{changed},"pending":true,"touched":["/p/a.rs"],"items":[{{"kind":"user","text":"x","at":1}}]}}"#
    );
    std::fs::write(folder.path().join("old.json"), text).unwrap();
    let conversation = load_all(folder.path()).remove(0);
    assert_eq!(conversation.board_status(), expected, "{status}");
    assert_eq!(conversation.loose_files().len(), usize::from(expected == Status::Changed), "{status}");
  }
}

/// Files changed by a command count like written ones, and both wait to be committed.
#[test]
fn files_changed_by_commands_are_work_too() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
  conversation.touch(Vec::new());
  assert_eq!(conversation.board_status(), Status::Draft);
  turn(&mut conversation, Some("a.rs"));
  conversation.touch(vec!["/project/a.rs".into(), "/project/b.rs".into()]);
  assert_eq!(conversation.board_status(), Status::Changed);
  let files = [PathBuf::from("/project/a.rs"), PathBuf::from("/project/b.rs")];
  assert_eq!((conversation.own_files(), conversation.loose_files()), (files.to_vec(), files.to_vec()));
  // Once committed they are its work still, but wait no longer until they change again.
  conversation.loose = Some(Vec::new());
  turn(&mut conversation, Some("a.rs"));
  assert_eq!(conversation.loose_files(), files[..1]);
}

/// The folder is looked at after a tool that may have changed it, and only in the file the tool names.
#[test]
fn a_tool_says_where_it_may_have_changed_files() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
  let cases = [
    ("Edit", false, Some(Reach::File("/project/a.rs".into()))),
    ("Edit", true, None),
    ("Read", false, None),
    ("Bash", false, Some(Reach::Folder)),
    ("Bash", true, Some(Reach::Folder)),
  ];
  for (at, (name, failed, reach)) in cases.into_iter().enumerate() {
    let id = at.to_string();
    conversation.apply(Event::Tool { id: id.clone(), name: name.into(), summary: "a.rs".into() });
    conversation.apply(Event::Output { id: id.clone(), text: String::new(), failed });
    assert_eq!(conversation.reach(&id), reach, "{name} {failed}");
  }
  assert_eq!(conversation.reach("unknown"), None);
}

/// The branch is kept with the conversation until it is merged, and more talk does not forget it.
#[test]
fn work_on_a_branch_waits_to_be_merged() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  assert!(conversation.open_branch().is_none());
  // A name the app once chose by itself shows nothing, even after code work.
  conversation.branch_name = Some("ab-7".into());
  conversation.coded = true;
  assert_eq!(conversation.own_branch(), None);
  assert_eq!(conversation.branch_for_work(), None);
  // A name the user chose shows before anything is committed, and is no branch that waits to be merged.
  conversation.branch_named = true;
  assert_eq!(conversation.branch_for_work(), Some("ab-7"));
  assert_eq!(conversation.own_branch(), Some("ab-7"));
  assert!(conversation.open_branch().is_none());
  conversation.branch = Some(WorkBranch { name: "ab-1".into(), base: "main".into(), merged: false, pushed: false, pull_request: None, aside: false });
  save(folder.path(), &conversation).unwrap();
  let mut loaded = load_all(folder.path()).remove(0);
  assert_eq!(loaded.board_status(), Status::Changed);
  assert_eq!((loaded.own_branch(), loaded.branch_name.as_deref()), (Some("ab-1"), Some("ab-7")));
  assert_eq!(loaded.open_branch().map(|branch| branch.name.as_str()), Some("ab-1"));
  turn(&mut loaded, None);
  assert_eq!(loaded.board_status(), Status::Changed);
  loaded.branch.as_mut().unwrap().merged = true;
  assert!(loaded.open_branch().is_none());
}

/// An archived conversation stays archived after it is saved and loaded, and a file saved before archiving existed loads as active.
#[test]
fn the_archived_flag_survives_saving_and_older_files_are_active() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  assert!(!conversation.archived);
  conversation.archived = true;
  save(folder.path(), &conversation).unwrap();
  assert!(load_all(folder.path()).iter().all(|saved| saved.archived));
  // A file written before the flag existed has no such key.
  let older = folder.path().join("older.json");
  std::fs::write(&older, r#"{"id":"older","title":"before"}"#).unwrap();
  let loaded = load_all(folder.path());
  assert!(loaded.iter().find(|saved| saved.id == "older").is_some_and(|saved| !saved.archived));
}

/// Talk that changed no code is not called done, while work stays done after nothing of it waits any longer.
#[test]
fn talk_is_told_apart_from_finished_work() {
  let mut talk = Conversation::new("/project".into(), "/project".into(), "helper");
  turn(&mut talk, None);
  assert_eq!(talk.board_status(), Status::Chat);
  assert!(!talk.board_status().finished() && !talk.awaits_user());
  // Only the user finishes talk, and the next message opens it again.
  assert!(talk.closable());
  talk.marked_done = true;
  assert_eq!(talk.board_status(), Status::Done);
  assert!(talk.closable());
  talk.said("one more thing");
  assert!(!talk.marked_done && !talk.closable());
  let mut work = Conversation::new("/project".into(), "/project".into(), "helper");
  turn(&mut work, Some("a.rs"));
  work.settle();
  turn(&mut work, None);
  assert_eq!(work.board_status(), Status::Done);
  assert!(!work.closable(), "merged work is done by itself");
}

/// The user can call work done that waits for approval. The work stays, and taking the mark back or writing again shows it.
#[test]
fn work_that_waits_for_approval_can_be_marked_done() {
  let mut work = Conversation::new("/project".into(), "/project".into(), "helper");
  turn(&mut work, Some("a.rs"));
  assert_eq!(work.board_status(), Status::Changed);
  assert!(work.closable());
  work.marked_done = true;
  assert_eq!(work.board_status(), Status::Done);
  assert!(!work.awaits_user() && !work.approvable());
  assert!(work.unmerged() && work.closable(), "the work is kept and the mark can be taken back");
  work.marked_done = false;
  assert_eq!(work.board_status(), Status::Changed);
  work.marked_done = true;
  turn(&mut work, None);
  assert_eq!(work.board_status(), Status::Changed);
}

/// What waits for the user is told apart: a question for permission, and work to be reviewed, with or without a pull request.
#[test]
fn a_question_is_told_apart_from_work_to_review() {
  assert_eq!(Status::Approval.shown(), Status::Approval);
  assert_eq!(Status::Changed.shown(), Status::Changed);
  assert_eq!(Status::PullRequest.shown(), Status::Changed);
  assert!(Status::SHOWN.contains(&Status::Approval) && Status::SHOWN.contains(&Status::Changed));
}

/// Only a turn that wrote inside the working folder counts as changed code; talking and notes elsewhere do not.
#[test]
fn a_conversation_that_changed_code_says_so() {
  for (path, expected) in [("notes.rs", Status::Changed), ("/elsewhere/memory.md", Status::Chat)] {
    let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
    turn(&mut conversation, Some(path));
    assert_eq!(conversation.board_status(), expected, "{path}");
  }
}

/// A summary of the thinking is read as it streams and as a finished block; an empty one is nothing to show.
#[test]
fn thinking_is_reported_when_it_has_words() {
  let streamed = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"Splitting."}}}"#;
  assert_eq!(ws_conversation::parse(streamed), [ws_conversation::Event::Pondering("Splitting.".into())]);
  let empty = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":""}}}"#;
  assert!(ws_conversation::parse(empty).is_empty());
  let finished = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"Split the modulus."}]}}"#;
  assert_eq!(ws_conversation::parse(finished), [ws_conversation::Event::Thought("Split the modulus.".into())]);
}

/// The assistant's commands, its questions and the answers to them are carried as its protocol has them.
#[test]
fn commands_and_questions_are_read_and_answered() {
  let listed = r#"{"type":"control_response","response":{"response":{"commands":[{"name":"compact","description":"Summarize"}]}}}"#;
  let command = ws_conversation::Command { name: "compact".into(), description: "Summarize".into() };
  assert_eq!(ws_conversation::parse(listed), [ws_conversation::Event::Commands(vec![command])]);

  let asked = r#"{"type":"control_request","request_id":"1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion",
    "input":{"questions":[{"question":"Which?","multiSelect":false,"options":[{"label":"A","description":"first"}]}]}}}"#;
  let events = ws_conversation::parse(asked);
  let [ws_conversation::Event::Permission(request)] = events.as_slice() else { panic!("a request") };
  let questions = ws_conversation::questions_of(request);
  assert_eq!(questions[0].options, [("A".to_string(), "first".to_string())]);
  let answer = ws_conversation::answers_line(request, &[("Which?".into(), "A".into())]);
  assert!(answer.contains(r#""answers":{"Which?":"A"}"#));
}

/// The last message can be taken back until a tool runs for it; an assistant that already heard one is told so once.
#[test]
fn the_last_message_can_be_taken_back_until_a_tool_runs() {
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "claude");
  conversation.said("first");
  conversation.session = Some("session".into());
  assert_eq!(conversation.withdraw().as_deref(), Some("first"));
  // Nothing else was said, so the session that heard it is dropped with it.
  assert!(conversation.items.is_empty() && conversation.title.is_empty() && !conversation.working);
  assert_eq!(conversation.session, None);
  assert_eq!(conversation.take_withdrawn_note(), None);

  conversation.said("first");
  conversation.apply(Event::Reply("answer".into()));
  conversation.session = Some("session".into());
  conversation.said("second");
  assert_eq!(conversation.withdraw().as_deref(), Some("second"));
  assert_eq!(conversation.items.len(), 2);
  assert!(conversation.take_withdrawn_note().is_some());
  assert_eq!(conversation.take_withdrawn_note(), None);

  conversation.said("third");
  conversation.apply(Event::Tool { id: "1".into(), name: "Bash".into(), summary: "ls".into() });
  assert_eq!(conversation.withdraw(), None);
}

/// The call that has not returned is named, so that a quiet turn can say what it waits for; heartbeats are no progress.
#[test]
fn a_quiet_turn_knows_its_running_tool_and_ignores_heartbeats() {
  let mut conversation = ws_conversation::Conversation::new("/project".into(), "/project".into(), "helper");
  conversation.said("Build it");
  conversation.apply(ws_conversation::Event::Tool { id: "1".into(), name: "Bash".into(), summary: "cargo build".into() });
  assert_eq!(conversation.running_tool(), Some(("Bash", "cargo build")));
  conversation.apply(ws_conversation::Event::Output { id: "1".into(), text: "done".into(), failed: false });
  assert_eq!(conversation.running_tool(), None);
  assert!(ws_conversation::is_heartbeat(r#"{"type":"keep_alive"}"#));
  assert!(!ws_conversation::is_heartbeat(r#"{"type":"assistant"}"#));
}

/// A pin is saved with the conversation, and a file saved before pinning existed loads without one.
#[test]
fn the_pin_survives_saving_and_older_files_have_none() {
  let folder = tempfile::tempdir().unwrap();
  std::fs::write(folder.path().join("older.json"), r#"{ "id": "older" }"#).unwrap();
  assert!(load_all(folder.path()).iter().all(|saved| !saved.pinned));
  let mut pinned = load_all(folder.path()).remove(0);
  pinned.pinned = true;
  save(folder.path(), &pinned).unwrap();
  assert!(load_all(folder.path()).iter().all(|saved| saved.pinned));
}

#[test]
fn discarded_work_no_longer_waits_and_the_next_message_hears_of_it() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "assistant");
  conversation.said("change it");
  conversation.working = false;
  conversation.touch(vec!["/project/a.txt".into()]);
  conversation.name_branch("gc-1");

  conversation.discard("Gone.".into(), true);
  assert_eq!(conversation.board_status(), Status::Done);
  assert!(conversation.loose_files().is_empty() && conversation.own_branch().is_none());
  assert!(conversation.discarded);
  assert!(conversation.take_discard_note().is_some());
  assert!(!conversation.discarded);
  assert!(conversation.take_discard_note().is_none());
}

#[test]
fn a_conversation_takes_in_another_with_both_histories_in_order() {
  let mut kept = Conversation::new("/project".into(), "/project".into(), "assistant");
  kept.title = "Kept".into();
  kept.items = vec![Item::User { text: "first".into(), at: 1 }, Item::User { text: "third".into(), at: 3 }].into();
  kept.name_branch("ticket");
  let mut other = Conversation::new("/project".into(), "/project".into(), "assistant");
  other.title = "Other".into();
  other.items = vec![Item::User { text: "second".into(), at: 2 }, Item::Reply { text: "done".into(), at: 2 }].into();
  other.name_branch("gc-1");
  other.touch(vec!["/project/a.txt".into()]);
  other.pinned = true;

  kept.absorb(&mut other);

  let said: Vec<&str> = kept
    .items
    .iter()
    .filter_map(|item| match item {
      Item::User { text, .. } | Item::Reply { text, .. } => Some(text.as_str()),
      _ => None,
    })
    .collect();
  assert_eq!(said, ["first", "second", "done", "third"]);
  assert_eq!(kept.loose_files(), [PathBuf::from("/project/a.txt")]);
  assert!(kept.own_files().contains(&PathBuf::from("/project/a.txt")) && kept.pinned);
  assert!(other.archived && !other.pinned && !other.unmerged() && other.own_branch().is_none());
  assert_eq!(other.items.len(), 3, "its own history stays, with where it went");

  let note = kept.take_handoff_note().unwrap();
  assert!(note.contains("Other") && note.contains("- second") && note.contains("a.txt"), "{note}");
  assert_eq!(kept.take_handoff_note(), None);

  kept.forget_files(&PathBuf::from("/project"));
  assert!(kept.loose_files().is_empty());
}

/// A conversation started in the wrong project goes on in the right one: its history goes along and nothing of the old folder does.
#[test]
fn a_conversation_moves_to_another_project() {
  let mut conversation = Conversation::new("/wrong".into(), "/wrong".into(), "helper");
  conversation.said("first");
  conversation.session = Some("old".into());
  conversation.checkpoints.insert(0);
  conversation.name_branch("ticket");

  conversation.move_to("/right".into(), "Moved".into());
  assert_eq!(conversation.items.last(), Some(&Item::event(NoticeEvent::Moved, "Moved")), "a move is not told as a failure");

  assert_eq!((conversation.project.clone(), conversation.folder.clone()), (PathBuf::from("/right"), PathBuf::from("/right")));
  assert!(conversation.session.is_none() && conversation.sessions().any(|session| session == "old"));
  assert!(conversation.checkpoints.is_empty() && conversation.own_branch().is_none() && !conversation.unmerged());
  conversation.said("second");
  let note = conversation.carried_note().expect("the history goes along");
  assert!(note.contains("first") && note.contains("/right"), "{note}");
}

/// A notice saved before notices told what they are of is read as a failure, and a failure is saved as it was then.
#[test]
fn a_notice_without_an_event_is_a_failure() {
  let saved = r#"{"kind":"notice","text":"Lost"}"#;
  let notice: Item = serde_json::from_str(saved).unwrap();
  assert_eq!(notice, Item::failure("Lost"));
  assert_eq!(serde_json::to_string(&notice).unwrap(), saved);
}

/// What can be put back after a message is what was written since it, and a withdrawn message takes its checkpoint with it.
#[test]
fn a_checkpoint_covers_what_was_written_since_its_message() {
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "helper");
  let write = |conversation: &mut Conversation, id: &str, file: &str| {
    conversation.apply(Event::Tool { id: id.into(), name: "Write".into(), summary: file.into() });
    conversation.apply(Event::Output { id: id.into(), text: String::new(), failed: false });
  };
  conversation.said("first");
  write(&mut conversation, "a", "one");
  conversation.said("second");
  write(&mut conversation, "b", "two");
  conversation.touched.push("/p/made-by-a-command".into());
  assert_eq!(conversation.files_since(2), [PathBuf::from("/p/two"), "/p/made-by-a-command".into()]);
  conversation.said("third");
  conversation.checkpoints.extend([0, 2, 4]);
  conversation.withdraw();
  assert_eq!(conversation.checkpoints.iter().copied().collect::<Vec<_>>(), [0, 2]);
}

/// Only the first message's issue line of the same repository links a conversation to an issue.
#[test]
fn a_conversation_started_from_an_issue_names_it() {
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "helper");
  conversation.said("Work on this issue.\n\nIssue #7: https://github.com/Owner/name/issues/7\nA title");
  conversation.said("Issue #8: https://github.com/owner/name/issues/8");
  assert_eq!(ws_conversation::linked_issue(&conversation.items, "owner/name"), Some(7));
  assert_eq!(ws_conversation::linked_issue(&conversation.items, "other/name"), None);
}

/// Several steps on one file count from what it held before the first, and a file put back leaves the list.
#[test]
fn a_turn_keeps_one_entry_for_each_changed_file() {
  let mut conversation = ws_conversation::Conversation::default();
  let step = |before: &str, after: &str| {
    let (path, before, after) = ("notes.txt".into(), Some(before.to_string()), Some(after.to_string()));
    vec![ws_conversation::TurnFile { path, before, after, ..Default::default() }]
  };

  conversation.record_changes(7, "/project".into(), step("one", "two"));
  let stale = conversation.record_changes(7, "/project".into(), step("two", "three"));
  conversation.set_line_counts(7, &[ws_conversation::TurnFile { added: 2, removed: 1, ..stale[0].clone() }]);
  let file = &conversation.turn_changes[&7].files[0];
  assert_eq!((file.before.as_deref(), file.after.as_deref()), (Some("one"), Some("three")));
  assert_eq!((file.added, file.removed), (2, 1));

  assert!(conversation.record_changes(7, "/project".into(), step("three", "one")).is_empty());
  assert!(conversation.turn_changes[&7].files.is_empty());
}

/// A removal that was undone leaves the turns that list it; a removal of other content and other changes stay.
#[test]
fn a_removal_that_was_undone_leaves_its_turn() {
  let mut conversation = ws_conversation::Conversation::default();
  let removed = |path: &str, held: &str| ws_conversation::TurnFile { path: path.into(), before: Some(held.into()), ..Default::default() };
  conversation.record_changes(7, "/project".into(), vec![removed("a.json", "one"), removed("b.json", "two")]);

  let undone = [("a.json".into(), "one".into()), ("b.json".into(), "other".into())];
  assert!(conversation.retract_removals(std::path::Path::new("/elsewhere"), &undone).is_empty());
  assert_eq!(conversation.retract_removals(std::path::Path::new("/project"), &undone), [std::path::PathBuf::from("a.json")]);
  assert_eq!(conversation.turn_changes[&7].files, [removed("b.json", "two")]);
}

/// A conversation that moves to another assistant drops what belongs to the old session and carries what was said, until a turn
/// there completes.
#[test]
fn moving_to_another_assistant_carries_the_history_until_a_turn_completes() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "codex");
  conversation.said("Add a button");
  conversation.apply(Event::Reply("Added".into()));
  (conversation.session, conversation.model) = (Some("old".into()), Some("model".into()));
  assert_eq!(conversation.carried_note(), None, "nothing is carried while it stays");

  conversation.hand_to("claude", Some("2".into()), Some("Plan".into()), "Continued".into());
  assert_eq!((conversation.assistant.as_str(), conversation.account.as_deref()), ("claude", Some("2")));
  assert_eq!((conversation.session.as_deref(), conversation.model.as_deref(), conversation.mode.as_deref()), (None, None, Some("Plan")));

  conversation.said("Make it blue");
  let note = conversation.carried_note().expect("the history goes along");
  assert!(note.contains("Add a button") && note.contains("Added"), "{note}");
  assert!(!note.contains("Make it blue"), "the message being sent is not part of its own history: {note}");

  // A turn that failed leaves it to be carried again.
  conversation.apply(Event::Finished { milliseconds: 1, window: None, error: Some("limit".into()), cost: None });
  assert!(conversation.carried);
  conversation.apply(Event::Finished { milliseconds: 1, window: None, error: None, cost: None });
  assert!(!conversation.carried);
}

#[test]
fn only_a_tool_that_may_change_files_counts_as_changing_them() {
  let tool = |name: &str, output: Option<&str>| Item::Tool {
    id: name.into(),
    name: name.into(),
    summary: String::new(),
    output: output.map(str::to_string),
    failed: false,
  };
  // Start with only finished or read-only tools, so nothing counts as changing files yet.
  let mut conversation = Conversation { items: vec![tool("Read", None), tool("Bash", Some("done"))].into(), ..Default::default() };
  assert!(!conversation.changing_files());
  conversation.items.push(tool("Bash", None));
  assert!(conversation.changing_files());
}

/// What was written and not sent is read again with its conversation, and does not come back after the box was emptied.
#[test]
fn an_unsent_message_is_kept_until_the_box_is_emptied() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new("/p".into(), "/p".into(), "helper");
  conversation.said("hello");
  conversation.unsent = Some(Unsent { text: "not yet".into(), attachments: vec!["/p/shot.png".into()], ..Unsent::default() });
  save(folder.path(), &conversation).unwrap();
  assert_eq!(load_all(folder.path())[0].unsent, conversation.unsent);
  conversation.unsent = None;
  save(folder.path(), &conversation).unwrap();
  assert_eq!(load_all(folder.path())[0].unsent, None);
}

/// The list of background work is read whole, and an empty one says that all of it ended.
#[test]
fn background_work_is_read_as_a_whole_list() {
  let line = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b1","description":"Build","start_time":5000}]}"#;
  let task = BackgroundTask { id: "b1".into(), description: "Build".into(), started: 5 };
  assert_eq!(StreamJsonProtocol.parse(line), [Event::Background(vec![task])]);
  let ended = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#;
  assert_eq!(StreamJsonProtocol.parse(ended), [Event::Background(Vec::new())]);
}

/// A delivering commit names its issue once, and work without one is described as it was.
#[test]
fn closing_line_is_added_once() {
  assert_eq!(ws_conversation::closing_description("Fix it", Some(7)), "Fix it\n\nCloses #7");
  assert_eq!(ws_conversation::closing_description("", Some(7)), "Closes #7");
  assert_eq!(ws_conversation::closing_description("Fix it\n\nCloses #7", Some(7)), "Fix it\n\nCloses #7");
  assert_eq!(ws_conversation::closing_description("Fix it", None), "Fix it");
}
