//! Checks which snippets a language gets and how a body turns into text.

use std::fs;
use ws_index::snippets::{expand, snippets_for};

#[test]
fn the_users_snippets_come_first_and_replace_built_in_ones_of_the_same_name() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("snippets.json");
  assert!(snippets_for("rust", &file).unwrap().iter().any(|snippet| snippet.name == "Function"));
  fs::write(&file, r#"{"snippets":[{"language":"rust","name":"Function","body":"mine"},{"language":"go","name":"Other","body":"x"}]}"#).unwrap();
  let found = snippets_for("rust", &file).unwrap();
  assert_eq!(found[0].body, "mine");
  assert_eq!(found.iter().filter(|snippet| snippet.name == "Function").count(), 1);
  assert!(found.iter().all(|snippet| snippet.language == "rust"));
  fs::write(&file, "not json").unwrap();
  assert!(snippets_for("rust", &file).unwrap_err().contains("not valid"));
  assert!(snippets_for("cobol", &dir.path().join("missing")).unwrap().is_empty());
}

#[test]
fn a_body_is_indented_and_its_first_placeholder_is_selected() {
  let (text, selection) = expand("fn ${1:name}() {\n\t$0\n}", "  ", "    ");
  assert_eq!(text, "fn name() {\n      \n  }");
  assert_eq!(&text[selection], "name");
  // Without a placeholder the cursor goes to `$0`, else to the end; other dollars stay.
  let (text, selection) = expand("echo $HOME $0 ${", "", "\t");
  assert_eq!((text.as_str(), selection), ("echo $HOME  ${", 11..11));
  assert_eq!(expand("é", "", "").1, 2..2);
}
