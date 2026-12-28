//! What a phone asks a language server, against a stand-in server: a Unicode symbol resolves to the same place as for the
//! computer's editor, a report about older text is ignored, and an edit of several files is written only while all of them are
//! as they were previewed.

use futures::{executor::block_on, StreamExt as _};
use serde_json::{json, Value};
use std::{
  fs,
  path::{Path, PathBuf},
  time::{Duration, Instant},
};
use ws_language::{Server, ServerSettings, Session};
use ws_remote::{file, Cancel, LanguageAction, LanguageContext, LanguageError, Languages, Method};

/// The program that stands in for the language server.
const SERVER: &str = env!("CARGO_BIN_EXE_remote-language-fixture");

/// The data both apps test against.
fn fixture() -> Value {
  serde_json::from_str(include_str!("fixtures/language.json")).unwrap()
}

/// A project with the fixture's two files, its real folder, and what the computer approves for it.
fn project() -> (tempfile::TempDir, LanguageContext) {
  let dir = tempfile::tempdir().unwrap();
  let folder = dir.path().canonicalize().unwrap();
  fs::write(folder.join("a.ts"), fixture()["source"].as_str().unwrap()).unwrap();
  fs::write(folder.join("b.ts"), fixture()["other"].as_str().unwrap()).unwrap();
  let mut settings = ServerSettings::default();
  settings.programs.insert("typescript".into(), PathBuf::from(SERVER));
  (dir, LanguageContext { folder, settings })
}

/// The version the phone was sent with a file.
fn version(folder: &Path, path: &str) -> String {
  file(folder, path).unwrap()["version"].as_str().unwrap().to_string()
}

/// Asks about a file as it is now.
fn ask(languages: &Languages, context: &LanguageContext, path: &str, action: LanguageAction) -> Result<Value, LanguageError> {
  languages.ask(context, path, &version(&context.folder, path), &action, &Cancel::default())
}

/// The name in the source, after a character that takes two UTF-16 units.
fn symbol() -> (u32, u32) {
  let symbol = &fixture()["symbol"];
  (symbol["line"].as_u64().unwrap() as u32, symbol["column"].as_u64().unwrap() as u32)
}

/// The requests the phone's tests write are the ones the computer reads.
#[test]
fn reads_the_requests_of_the_phone() {
  for request in fixture()["requests"].as_array().unwrap() {
    let method: Method = serde_json::from_value(request.clone()).unwrap_or_else(|error| panic!("{request}: {error}"));
    assert!(matches!(method, Method::Language { .. } | Method::ApplyEdit { .. }));
  }
}

#[test]
fn a_unicode_symbol_resolves_as_it_does_on_the_computer() {
  let (_dir, context) = project();
  let (line, column) = symbol();
  let path = context.folder.join("a.ts");
  // As the computer's editor asks.
  let server = Server { program: SERVER.into(), args: Vec::new(), root: context.folder.clone(), family: "typescript" };
  let (session, mut updates) = Session::start(&server).unwrap();
  session.sync(&path, &fs::read_to_string(&path).unwrap());
  assert!(block_on(updates.next()).is_some());
  let params = json!({ "textDocument": { "uri": ws_language::file_uri(&path) }, "position": { "line": line, "character": column } });
  let desktop = ws_language::parse_locations(&block_on(session.request("textDocument/definition", params)).unwrap().unwrap());

  let phone = ask(&Languages::new(), &context, "a.ts", LanguageAction::Definition { line, column }).unwrap();
  let place = &phone["places"][0];
  assert_eq!(desktop.len(), 1);
  assert_eq!(
    (place["path"].as_str(), place["line"].as_u64(), place["column"].as_u64()),
    (Some("a.ts"), Some(desktop[0].line.into()), Some(desktop[0].column.into()))
  );
  assert_eq!(place["line"], fixture()["definition"]["line"]);
  assert_eq!(place["column"], fixture()["definition"]["column"]);
  assert_eq!(place["text"], "const größe = 2;");
}

/// Every list the server answers reaches the phone, with places relative to the project.
#[test]
fn reads_problems_symbols_completions_and_references() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let (line, column) = symbol();
  let problems = ask(&languages, &context, "b.ts", LanguageAction::Diagnostics).unwrap();
  assert_eq!(problems["reported"], true);
  assert_eq!((problems["problems"][0]["line"].as_u64(), problems["problems"][0]["severity"].as_str()), (Some(1), Some("error")));
  let symbols = ask(&languages, &context, "a.ts", LanguageAction::Symbols { query: "gr".into() }).unwrap();
  assert_eq!(symbols["symbols"], json!([{ "name": "größe", "container": null, "path": "a.ts", "line": 1, "column": 6 }]));
  let completions = ask(&languages, &context, "a.ts", LanguageAction::Completion { line, column }).unwrap();
  assert_eq!(completions["items"][0]["label"], "größe");
  let references = ask(&languages, &context, "a.ts", LanguageAction::References { line, column }).unwrap();
  let files: Vec<&str> = references["places"].as_array().unwrap().iter().filter_map(|place| place["path"].as_str()).collect();
  assert_eq!(files, ["a.ts", "a.ts", "b.ts"]);
  assert_eq!(references["version"], version(&context.folder, "a.ts"));
}

/// The report about the text a file had is not an answer about the text it has.
#[test]
fn late_problems_and_requests_about_old_text_are_ignored() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let old = version(&context.folder, "b.ts");
  assert_eq!(ask(&languages, &context, "b.ts", LanguageAction::Diagnostics).unwrap()["problems"].as_array().unwrap().len(), 1);
  fs::write(context.folder.join("b.ts"), "use(größe);\n").unwrap();
  let stale = languages.ask(&context, "b.ts", &old, &LanguageAction::Diagnostics, &Cancel::default());
  assert_eq!(stale, Err(LanguageError::Stale));
  let now = ask(&languages, &context, "b.ts", LanguageAction::Diagnostics).unwrap();
  assert_eq!(now["problems"], json!([]));
}

/// Looking writes nothing; applying writes every file and uses the preview up.
#[test]
fn a_rename_across_files_is_previewed_and_applied_once() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let (line, column) = symbol();
  let preview = ask(&languages, &context, "a.ts", LanguageAction::Rename { line, column, name: "size".into() }).unwrap();
  let files = preview["files"].as_array().unwrap();
  assert_eq!(files.len(), 2);
  assert_eq!(
    files[0]["hunks"],
    json!([
      { "line": 2, "before": "const größe = 2;", "after": "const size = 2;" },
      { "line": 3, "before": "const e = \"🦀\" + größe;", "after": "const e = \"🦀\" + size;" },
    ])
  );
  // Nothing is written by looking.
  assert_eq!(fs::read_to_string(context.folder.join("b.ts")).unwrap(), fixture()["other"].as_str().unwrap());

  let plan = preview["plan"].as_str().unwrap();
  assert_eq!(languages.planned(plan).unwrap().files.len(), 2);
  assert_eq!(languages.apply(plan, &context.settings).unwrap()["files"], 2);
  assert_eq!(fs::read_to_string(context.folder.join("b.ts")).unwrap(), "use(size);\noops;\n");
  assert!(fs::read_to_string(context.folder.join("a.ts")).unwrap().contains("\"🦀\" + size;"));
  assert_eq!(languages.apply(plan, &context.settings), Err(LanguageError::Expired));
}

/// One changed file refuses the whole edit.
#[test]
fn a_stale_edit_of_several_files_writes_none_of_them() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let (line, column) = symbol();
  let preview = ask(&languages, &context, "a.ts", LanguageAction::Rename { line, column, name: "size".into() }).unwrap();
  // Only the file that was not asked about changes.
  fs::write(context.folder.join("b.ts"), "use(größe); // changed\n").unwrap();
  assert_eq!(languages.apply(preview["plan"].as_str().unwrap(), &context.settings), Err(LanguageError::Stale));
  assert_eq!(fs::read_to_string(context.folder.join("a.ts")).unwrap(), fixture()["source"].as_str().unwrap());
}

/// Only fixes that are plain edits are offered, and they are applied like a rename.
#[test]
fn a_quick_fix_is_previewed_and_applied() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let fixes = ask(&languages, &context, "b.ts", LanguageAction::Fixes { line: 1, column: 0 }).unwrap();
  assert_eq!(fixes["fixes"].as_array().unwrap().len(), 1);
  assert_eq!(fixes["fixes"][0]["title"], "Replace oops");
  languages.apply(fixes["fixes"][0]["plan"].as_str().unwrap(), &context.settings).unwrap();
  assert_eq!(fs::read_to_string(context.folder.join("b.ts")).unwrap(), "use(größe);\nfixed;\n");
}

/// Switching a server off or taking trust back stops servers and drops previews.
#[test]
fn a_switched_off_server_and_a_revoked_folder_stop_everything() {
  let (_dir, mut context) = project();
  let languages = Languages::new();
  let (line, column) = symbol();
  let preview = ask(&languages, &context, "a.ts", LanguageAction::Rename { line, column, name: "size".into() }).unwrap();
  let plan = preview["plan"].as_str().unwrap();
  assert_eq!(languages.running(), 1);

  context.settings.disabled.insert("typescript".into());
  assert_eq!(ask(&languages, &context, "a.ts", LanguageAction::Diagnostics), Err(LanguageError::Disabled));
  assert_eq!(languages.running(), 0);
  assert_eq!(languages.apply(plan, &context.settings), Err(LanguageError::Disabled));

  context.settings.disabled.clear();
  let preview = ask(&languages, &context, "a.ts", LanguageAction::Rename { line, column, name: "size".into() }).unwrap();
  languages.stop_under(&context.folder);
  assert_eq!(languages.running(), 0);
  assert_eq!(languages.apply(preview["plan"].as_str().unwrap(), &context.settings), Err(LanguageError::Expired));
}

/// The server hears that a request nobody waits for is canceled.
#[test]
fn a_phone_that_gives_up_cancels_the_request_at_the_server() {
  let (_dir, context) = project();
  fs::write(context.folder.join("c.ts"), "slow;\n").unwrap();
  let languages = Languages::new();
  // The server is started first, so that the wait below is for the answer alone.
  ask(&languages, &context, "c.ts", LanguageAction::Diagnostics).unwrap();
  let cancel = Cancel::default();
  let given_up = cancel.clone();
  let phone = std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(200));
    given_up.set();
  });
  let started = Instant::now();
  let action = LanguageAction::Hover { line: 0, column: 0 };
  assert_eq!(languages.ask(&context, "c.ts", &version(&context.folder, "c.ts"), &action, &cancel), Err(LanguageError::Canceled));
  assert!(started.elapsed() < Duration::from_secs(2));
  phone.join().unwrap();
  // The session's watchdog tells the server within a moment.
  std::thread::sleep(Duration::from_millis(300));
  let (line, column) = symbol();
  let hover = ask(&languages, &context, "a.ts", LanguageAction::Hover { line, column }).unwrap();
  assert_eq!(hover["text"], "größe, canceled: 1");
}

/// A path that leaves the folder or a file without a language starts nothing.
#[test]
fn nothing_outside_the_folder_or_without_a_server_is_answered() {
  let (_dir, context) = project();
  let languages = Languages::new();
  let ask_path = |path: &str| languages.ask(&context, path, "v", &LanguageAction::Diagnostics, &Cancel::default());
  assert!(matches!(ask_path("../a.ts"), Err(LanguageError::Unreadable(_))));
  fs::write(context.folder.join("notes.txt"), "text").unwrap();
  assert_eq!(ask(&languages, &context, "notes.txt", LanguageAction::Diagnostics), Err(LanguageError::Unsupported));
  assert_eq!(languages.running(), 0);
}
