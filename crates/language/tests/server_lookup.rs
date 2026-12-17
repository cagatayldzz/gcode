//! Checks language identification, trusted server discovery, URI conversion, and definition locations.

use std::fs;
use ws_language::{file_path, file_uri, find_server, language_id};

#[test]
fn language_ids_cover_the_supported_languages_only() {
  assert_eq!(language_id("a/b.ts".as_ref()), Some("typescript"));
  assert_eq!(language_id("a/b.tsx".as_ref()), Some("typescriptreact"));
  assert_eq!(language_id("a/b.mjs".as_ref()), Some("javascript"));
  assert_eq!(language_id("a/b.jsx".as_ref()), Some("javascriptreact"));
  assert_eq!(language_id("a/b.rs".as_ref()), Some("rust"));
  assert_eq!(language_id("a/b.py".as_ref()), Some("python"));
  assert_eq!(language_id("a/b.go".as_ref()), Some("go"));
  assert_eq!(language_id("a/b.swift".as_ref()), Some("swift"));
  assert_eq!(language_id("a/b.h".as_ref()), Some("c"));
  assert_eq!(language_id("a/b.hpp".as_ref()), Some("cpp"));
  assert_eq!(language_id("a/b.rb".as_ref()), None);
  assert_eq!(language_id("a/Makefile".as_ref()), None);
}

#[test]
fn uris_round_trip_paths_with_special_characters() {
  let path = std::path::Path::new("/Users/some one/proje ct/ünï/a#b.ts");
  let uri = file_uri(path);
  assert!(uri.starts_with("file:///Users/some%20one/"));
  assert!(!uri.contains(' ') && !uri.contains('#'));
  assert_eq!(file_path(&uri).as_deref(), Some(path));
  assert_eq!(file_path("https://example.com/a.ts"), None);
}

#[test]
fn the_project_local_language_server_is_found_above_the_file() {
  let dir = tempfile::tempdir().unwrap();
  let bin = dir.path().join("node_modules/.bin");
  fs::create_dir_all(&bin).unwrap();
  fs::write(bin.join("typescript-language-server"), "").unwrap();
  let file = dir.path().join("src/deep/file.ts");
  fs::create_dir_all(file.parent().unwrap()).unwrap();
  fs::write(&file, "").unwrap();
  let root = dir.path().canonicalize().unwrap();
  assert_eq!(find_server(&file, None), None);
  let server = find_server(&file, Some(&root)).expect("the local server");
  assert_eq!(server.program, root.join("node_modules/.bin/typescript-language-server"));
  assert_eq!(server.args, ["--stdio"]);
  assert_eq!(server.root, root);
}

#[test]
fn trust_does_not_include_parent_folders_or_files_linked_outside_the_project() {
  let dir = tempfile::tempdir().unwrap();
  let parent = dir.path().canonicalize().unwrap();
  let root = parent.join("project");
  let bin = parent.join("node_modules/.bin");
  fs::create_dir_all(&root).unwrap();
  fs::create_dir_all(&bin).unwrap();
  let parent_server = bin.join("typescript-language-server");
  fs::write(&parent_server, "").unwrap();
  let file = root.join("local.ts");
  fs::write(&file, "").unwrap();
  if let Some(server) = find_server(&file, Some(&root)) {
    assert_ne!(server.program, parent_server);
    assert!(server.root.starts_with(&root));
  }

  let outside = parent.join("outside.ts");
  fs::write(&outside, "").unwrap();
  let link = root.join("linked.ts");
  std::os::unix::fs::symlink(outside, &link).unwrap();
  assert_eq!(find_server(&link, Some(&root)), None);
}

#[test]
fn files_of_other_languages_have_no_server() {
  assert_eq!(find_server("/tmp/a.rs".as_ref(), Some("/tmp".as_ref())), None);
}

#[test]
fn definition_answers_of_every_shape_become_locations() {
  use serde_json::json;
  use ws_language::parse_locations;
  let location = json!({ "uri": "file:///a/b%20c.ts", "range": { "start": { "line": 1, "character": 2 }, "end": { "line": 1, "character": 5 } } });
  let found = parse_locations(&location);
  assert_eq!(found.len(), 1);
  assert_eq!(found[0].path, std::path::Path::new("/a/b c.ts"));
  assert_eq!((found[0].line, found[0].column, found[0].end_column), (1, 2, 5));
  assert_eq!(found[0].origin, None);

  let link = json!([{
    "originSelectionRange": { "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 21 } },
    "targetUri": "file:///x.d.ts",
    "targetRange": { "start": { "line": 5, "character": 0 }, "end": { "line": 9, "character": 0 } },
    "targetSelectionRange": { "start": { "line": 7, "character": 14 }, "end": { "line": 7, "character": 26 } },
  }]);
  let found = parse_locations(&link);
  assert_eq!((found[0].line, found[0].column, found[0].end_column), (7, 14, 26));
  assert_eq!(found[0].origin, Some((0, 9, 0, 21)));

  assert!(parse_locations(&json!(null)).is_empty());
  assert!(parse_locations(&json!([])).is_empty());
}

#[test]
fn a_python_server_in_the_project_environment_is_found_and_outside_trust_it_is_not() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::write(root.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
  fs::create_dir_all(root.join(".venv/bin")).unwrap();
  fs::write(root.join(".venv/bin/pylsp"), "").unwrap();
  fs::create_dir_all(root.join("pkg")).unwrap();
  let file = root.join("pkg/app.py");
  fs::write(&file, "").unwrap();
  assert_eq!(find_server(&file, None), None);
  let server = find_server(&file, Some(&root)).expect("the project's pylsp");
  assert_eq!((server.family, server.root.as_path()), ("python", root.as_path()));
  assert!(server.program.ends_with(".venv/bin/pylsp") || server.program.ends_with("pylsp"));
  assert_eq!(server.key(), (root.clone(), "python"));
}

#[test]
fn a_rust_file_outside_a_cargo_project_has_no_server() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  let file = root.join("main.rs");
  fs::write(&file, "").unwrap();
  assert_eq!(find_server(&file, Some(&root)), None);
}

#[test]
fn restarts_back_off_then_stop_and_a_stable_server_starts_over() {
  use std::time::{Duration, Instant};
  use ws_language::{Backoff, BACKOFF_WINDOW, MAX_RESTARTS};
  let start = Instant::now();
  let mut backoff = Backoff::default();
  let waits: Vec<_> = (0..MAX_RESTARTS).map(|n| backoff.next(start + Duration::from_secs(n as u64)).unwrap()).collect();
  assert_eq!(waits[0], Duration::from_millis(750));
  assert!(waits.windows(2).all(|pair| pair[1] == pair[0] * 2));
  assert_eq!(backoff.next(start + Duration::from_secs(10)), None);
  // After a long quiet time the allowance is whole again.
  assert_eq!(backoff.next(start + BACKOFF_WINDOW + Duration::from_secs(60)), Some(Duration::from_millis(750)));
}

/// A trusted project with one empty program that a test can choose as a family's server.
fn project_with_program(name: &str) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  let program = root.join("tools").join(name);
  fs::create_dir_all(program.parent().unwrap()).unwrap();
  fs::write(&program, "").unwrap();
  (dir, root, program)
}

#[test]
fn each_added_family_uses_the_root_its_server_expects_and_only_inside_trust() {
  use ws_language::{find_server_with, ServerSettings};
  for (family, program_name, marker, file_name) in
    [("go", "gopls", "go.mod", "main.go"), ("swift", "sourcekit-lsp", "Package.swift", "App.swift"), ("cpp", "clangd", "CMakeLists.txt", "main.cpp")]
  {
    let (_dir, root, program) = project_with_program(program_name);
    let package = root.join("package");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join(marker), "").unwrap();
    let file = package.join("src").join(file_name);
    fs::write(&file, "").unwrap();
    let settings = ServerSettings { programs: [(family.to_owned(), program.clone())].into(), ..Default::default() };
    assert_eq!(find_server_with(&file, None, &settings), None, "{family} starts only in a trusted folder");
    let server = find_server_with(&file, Some(&root), &settings).expect(family);
    assert_eq!((server.family, &server.program, &server.root), (family, &program, &package));
  }
}

#[test]
fn a_disabled_family_has_no_server_and_a_missing_chosen_program_is_not_started() {
  use ws_language::{find_server_with, installed_program, ServerSettings};
  let (_dir, root, program) = project_with_program("basedpyright-langserver");
  let file = root.join("app.py");
  fs::write(&file, "").unwrap();
  let mut settings = ServerSettings { programs: [("python".to_owned(), program.clone())].into(), ..Default::default() };
  // The arguments are those of the program with the chosen name.
  assert_eq!(find_server_with(&file, Some(&root), &settings).unwrap().args, ["--stdio"]);
  settings.disabled.insert("python".to_owned());
  assert_eq!(find_server_with(&file, Some(&root), &settings), None);
  let relative = ServerSettings { programs: [("python".to_owned(), "tools/basedpyright-langserver".into())].into(), ..Default::default() };
  assert_ne!(installed_program("python", &relative), Some("tools/basedpyright-langserver".into()));
}

#[test]
fn nested_roots_get_their_own_server_depending_on_the_root_that_is_trusted() {
  let directory = tempfile::tempdir().unwrap();
  let outer = directory.path().canonicalize().unwrap();
  let inner = outer.join("vendor/app");
  std::fs::create_dir_all(inner.join("src")).unwrap();
  std::fs::write(outer.join("Cargo.toml"), "[workspace]\n").unwrap();
  std::fs::write(inner.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
  let file = inner.join("src/main.rs");
  std::fs::write(&file, "fn main() {}\n").unwrap();
  let mut settings = ws_language::ServerSettings::default();
  settings.programs.insert("rust".into(), "/bin/true".into());
  let root = |trusted: &std::path::Path| ws_language::find_server_with(&file, Some(trusted), &settings).unwrap().key();
  assert_ne!(root(&outer), root(&inner));
  assert_eq!(root(&inner).0, inner);
}

#[test]
fn windows_paths_become_standard_file_uris_and_come_back() {
  use ws_language::{path_text_from_uri, uri_from_text, PathStyle::Windows};

  // A drive path has an empty host, a slash before the drive and forward slashes.
  assert_eq!(uri_from_text(r"C:\work\main.rs", Windows), "file:///C:/work/main.rs");
  assert_eq!(path_text_from_uri("file:///C:/work/main.rs", Windows).as_deref(), Some(r"C:\work\main.rs"));
  // Spaces, non-ASCII text and a percent sign are escaped in the path but never in the drive's colon.
  let path = r"D:\proje ct\ünï\100%\a#b.rs";
  let uri = uri_from_text(path, Windows);
  assert!(uri.starts_with("file:///D:/proje%20ct/"), "{uri}");
  assert!(!uri.contains('\\') && !uri.contains(' ') && !uri.contains('#'), "{uri}");
  assert_eq!(path_text_from_uri(&uri, Windows).as_deref(), Some(path));
  // Servers write the colon escaped and the drive in lower case; the path comes back with the upper case of this program's paths.
  assert_eq!(path_text_from_uri("file:///c%3A/work/main.rs", Windows).as_deref(), Some(r"C:\work\main.rs"));
  // Forward slashes and the long path prefix name the same file.
  assert_eq!(uri_from_text("C:/work/main.rs", Windows), "file:///C:/work/main.rs");
  assert_eq!(uri_from_text(r"\\?\C:\work\main.rs", Windows), "file:///C:/work/main.rs");
  // A drive on its own is a root.
  assert_eq!(uri_from_text(r"C:\", Windows), "file:///C:/");
  assert_eq!(path_text_from_uri("file:///C:/", Windows).as_deref(), Some(r"C:\"));
  assert_eq!(path_text_from_uri("file:///C:", Windows).as_deref(), Some("C:"));
  // `localhost` is this machine.
  assert_eq!(path_text_from_uri("file://localhost/C:/a.rs", Windows).as_deref(), Some(r"C:\a.rs"));
}

#[test]
fn network_paths_use_the_server_as_the_host() {
  use ws_language::{path_text_from_uri, uri_from_text, PathStyle::Windows};

  assert_eq!(uri_from_text(r"\\server\share\dir\a b.rs", Windows), "file://server/share/dir/a%20b.rs");
  assert_eq!(uri_from_text(r"\\?\UNC\server\share\a.rs", Windows), "file://server/share/a.rs");
  assert_eq!(path_text_from_uri("file://server/share/dir/a%20b.rs", Windows).as_deref(), Some(r"\\server\share\dir\a b.rs"));
}

#[test]
fn posix_addresses_keep_their_form_and_refuse_a_remote_host() {
  use ws_language::{path_text_from_uri, uri_from_text, PathStyle::Posix};

  assert_eq!(uri_from_text("/Users/ada/a b.ts", Posix), "file:///Users/ada/a%20b.ts");
  // A backslash is part of a name here, not a separator, and a path that looks like a drive is not one.
  assert_eq!(uri_from_text(r"/tmp/a\b", Posix), "file:///tmp/a%5Cb");
  assert_eq!(path_text_from_uri("file:///tmp/a%5Cb", Posix).as_deref(), Some(r"/tmp/a\b"));
  assert_eq!(path_text_from_uri("file:///C:/work", Posix).as_deref(), Some("/C:/work"));
  assert_eq!(path_text_from_uri("file://localhost/tmp/a", Posix).as_deref(), Some("/tmp/a"));
  // Another machine's files cannot be opened as local ones, and a bad escape names nothing.
  assert_eq!(path_text_from_uri("file://server/share/a", Posix), None);
  assert_eq!(path_text_from_uri("file:///tmp/%zz", Posix), None);
  assert_eq!(path_text_from_uri("file:///tmp/%4", Posix), None);
}

/// The conversion for the platform this runs on reads a path as the platform writes it.
#[cfg(windows)]
#[test]
fn the_native_conversion_uses_standard_windows_uris() {
  let path = std::path::Path::new(r"C:\work\proje ct\main.rs");
  assert_eq!(file_uri(path), "file:///C:/work/proje%20ct/main.rs");
  assert_eq!(file_path("file:///C:/work/proje%20ct/main.rs").as_deref(), Some(path));
}
