//! Copies of attached files go with what named them.

use std::{fs, time::Duration};
use ws_storage::{attachments_named_in, remove_old_attachments, remove_unreferenced_attachments};

/// Deleting a conversation removes what only it named.
#[test]
fn a_deleted_conversation_takes_only_its_own_attachments() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("attachments");
  fs::create_dir_all(&folder).unwrap();
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  let (own, shared) = (folder.join("1-own shot.png"), folder.join("2-shared.png"));
  fs::write(&own, "a").unwrap();
  fs::write(&shared, "b").unwrap();
  fs::write(data.path().join("conversations/2.json"), format!("{{\"text\": \"@{}\"}}", shared.display())).unwrap();
  let deleted = format!("@\"{}\" @{}", own.display(), shared.display());
  let named = attachments_named_in(data.path(), &deleted);
  assert_eq!(named.len(), 2);
  assert_eq!(remove_unreferenced_attachments(data.path(), named, |_| Ok(())).unwrap(), 1);
  assert!(!own.exists() && shared.exists());
}

/// What nothing names goes only once it is old, and a draft still counts.
#[test]
fn unused_attachments_go_after_a_while() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("attachments");
  fs::create_dir_all(&folder).unwrap();
  fs::create_dir_all(data.path().join("drafts")).unwrap();
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
  let (old, drafted, fresh) = (folder.join("5-old.png"), folder.join("6-drafted.png"), folder.join(format!("{now}-new.png")));
  for file in [&old, &drafted, &fresh] {
    fs::write(file, "a").unwrap();
  }
  fs::write(data.path().join("drafts/a.json"), "6-drafted.png").unwrap();
  assert_eq!(remove_old_attachments(data.path(), Duration::from_secs(3600), |_| Ok(())).unwrap(), 1);
  assert!(!old.exists() && drafted.exists() && fresh.exists());
}

/// All names are searched for at once, so one that is part of another still counts, as does one written escaped.
#[test]
fn overlapping_and_escaped_names_are_all_found() {
  let data = tempfile::tempdir().unwrap();
  let folder = data.path().join("attachments");
  fs::create_dir_all(&folder).unwrap();
  let (long, short, quoted) = (folder.join("11-shot.png"), folder.join("1-shot.png"), folder.join("2-a \"b\".png"));
  for file in [&long, &short, &quoted] {
    fs::write(file, "a").unwrap();
  }
  let text = serde_json::json!({ "text": "11-shot.png 2-a \"b\".png" }).to_string();
  assert_eq!(attachments_named_in(data.path(), &text).len(), 3);
}
