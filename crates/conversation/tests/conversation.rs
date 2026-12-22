//! A conversation with a stand-in assistant, from the first message to the saved file.

use futures::{executor::block_on, StreamExt as _};
use std::path::PathBuf;
use ws_conversation::{allow_line, load_all, remove, save, user_line, Conversation, Event, Item, Process, Start, Status, WorkBranch};

/// The message is answered, the tool waits for permission and runs, and the transcript says all of it.
#[test]
fn a_turn_with_a_permission_is_followed_to_its_end() {
  let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/assistant.sh");
  let folder = tempfile::tempdir().unwrap();
  let start = Start { program: ("/bin/sh".into(), vec![script.display().to_string()]), folder: folder.path().into(), environment: Vec::new() };
  let (mut process, mut events) = Process::start(&start).unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  conversation.said("list the files\nplease");
  process.send(&user_line("list the files")).unwrap();
  block_on(async {
    while let Some(event) = events.next().await {
      if let Event::Permission(request) = &event {
        process.send(&allow_line(request)).unwrap();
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
  assert!(matches!(&conversation.items[2], Item::Tool { output: Some(output), failed: false, .. } if output == "a.txt"));
  assert_eq!(conversation.items[3], Item::Worked { milliseconds: 1200 });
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
  assert!(matches!(conversation.items.last(), Some(Item::Notice { text }) if text == "not found"));
  assert!(!conversation.working);
}

/// Runs one turn that writes `file`, or only talks.
fn turn(conversation: &mut Conversation, file: Option<&str>) {
  conversation.said("do it");
  if let Some(file) = file {
    conversation.apply(Event::Tool { id: "1".into(), name: "Write".into(), summary: file.into() });
    conversation.apply(Event::Output { id: "1".into(), text: "done".into(), failed: false });
  }
  conversation.apply(Event::Finished { milliseconds: 1, window: None, error: None });
}

/// New code asks for approval, approved code stays open, and only finished work can be merged.
#[test]
fn code_goes_from_approval_over_done_to_merged() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Draft);
  assert_eq!(conversation.approved(), Status::Done);
  turn(&mut conversation, Some("a.rs"));
  assert_eq!(conversation.board_status(), Status::Approval);
  // Talking about it does not approve it.
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Approval);
  conversation.status = Some(conversation.approved());
  assert_eq!(conversation.board_status(), Status::Changed);
  assert!(!conversation.mergeable());
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Changed, "approved code does not ask again");
  turn(&mut conversation, Some("a.rs"));
  assert_eq!(conversation.board_status(), Status::Approval, "the same file written again does");
  conversation.status = Some(Status::Done);
  assert!(conversation.mergeable());
  conversation.status = Some(Status::Merged);
  assert!(!conversation.mergeable());
  turn(&mut conversation, None);
  assert_eq!(conversation.board_status(), Status::Draft, "merged work is behind it");
}

/// Files changed by a command count like written ones, and talk that is done has nothing to merge.
#[test]
fn files_changed_by_commands_are_work_too() {
  let mut conversation = Conversation::new("/project".into(), "/project".into(), "helper");
  turn(&mut conversation, None);
  assert!(!conversation.used_tools());
  conversation.status = Some(Status::Done);
  assert!(!conversation.mergeable());
  conversation.status = None;
  conversation.touch(Vec::new());
  assert_eq!(conversation.board_status(), Status::Draft);
  turn(&mut conversation, Some("a.rs"));
  assert!(conversation.used_tools());
  conversation.touch(vec!["/project/a.rs".into(), "/project/b.rs".into()]);
  assert_eq!(conversation.board_status(), Status::Approval);
  assert_eq!(conversation.own_files(), [PathBuf::from("/project/a.rs"), PathBuf::from("/project/b.rs")]);
}

/// A conversation goes from draft over working and back, and a new message takes the user's choice back.
#[test]
fn a_new_message_takes_the_chosen_status_back() {
  let mut conversation = Conversation::new(PathBuf::from("project"), PathBuf::from("project"), "assistant");
  assert_eq!(conversation.board_status(), Status::Draft);
  conversation.said("Fix the build");
  assert_eq!(conversation.board_status(), Status::Working);
  conversation.working = false;
  assert_eq!(conversation.board_status(), Status::Draft);
  conversation.status = Some(Status::Done);
  assert_eq!(conversation.board_status(), Status::Done);
  conversation.said("One more thing");
  assert_eq!(conversation.board_status(), Status::Working);
}

/// The branch is kept with the conversation until it is merged, and more talk does not forget it.
#[test]
fn work_on_a_branch_waits_to_be_merged() {
  let folder = tempfile::tempdir().unwrap();
  let mut conversation = Conversation::new(folder.path().into(), folder.path().into(), "helper");
  assert!(conversation.open_branch().is_none());
  // The kept name shows until work is committed, and is no branch that waits to be merged.
  conversation.branch_name = Some("ab-7".into());
  assert_eq!(conversation.own_branch(), Some("ab-7"));
  assert!(conversation.open_branch().is_none());
  conversation.status = Some(Status::Branched);
  conversation.branch = Some(WorkBranch { name: "ab-1".into(), base: "main".into(), merged: false });
  save(folder.path(), &conversation).unwrap();
  let mut loaded = load_all(folder.path()).remove(0);
  assert_eq!(loaded.board_status(), Status::Branched);
  assert_eq!((loaded.own_branch(), loaded.branch_name.as_deref()), (Some("ab-1"), Some("ab-7")));
  assert_eq!(loaded.open_branch().map(|branch| branch.name.as_str()), Some("ab-1"));
  turn(&mut loaded, None);
  assert_eq!(loaded.board_status(), Status::Branched);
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

/// The statuses of earlier versions are read as the ones they became.
#[test]
fn saved_statuses_of_earlier_versions_are_read() {
  for (saved, read) in [("backlog", Status::Draft), ("todo", Status::Draft), ("in-progress", Status::Working), ("in-review", Status::Approval)] {
    let conversation: Conversation = serde_json::from_str(&format!(r#"{{"status":"{saved}"}}"#)).unwrap();
    assert_eq!(conversation.status, Some(read), "{saved}");
  }
}

/// Only a turn that wrote inside the working folder counts as changed code; talking and notes elsewhere do not.
#[test]
fn a_conversation_that_changed_code_says_so() {
  for (path, expected) in [("notes.rs", Status::Approval), ("/elsewhere/memory.md", Status::Draft)] {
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
