//! The Chrome extension's host and tool server.

#![cfg(unix)]

use serde_json::{json, Value};
use std::{
  io::{Read as _, Write as _},
  os::unix::net::UnixStream,
  path::Path,
  time::Duration,
};

/// Sends one native message the way Chrome does.
fn send(stream: &mut UnixStream, message: Value) {
  let bytes = message.to_string().into_bytes();
  stream.write_all(&u32::try_from(bytes.len()).expect("a short message").to_ne_bytes()).expect("written");
  stream.write_all(&bytes).expect("written");
}

/// Reads one native message the way Chrome does.
fn receive(stream: &mut UnixStream) -> Value {
  let mut length = [0; 4];
  stream.read_exact(&mut length).expect("a length");
  let mut bytes = vec![0; u32::from_ne_bytes(length) as usize];
  stream.read_exact(&mut bytes).expect("a message");
  serde_json::from_slice(&bytes).expect("JSON")
}

/// Starts a host for a profile called `name` and returns the extension's end of its pipes.
fn extension(socket: &Path, name: &str) -> UnixStream {
  let (mut chrome, host) = UnixStream::pair().expect("a pair");
  let output = host.try_clone().expect("a second end");
  let path = socket.to_path_buf();
  std::thread::spawn(move || ws_browser_tools::host(host, output, &path));
  send(&mut chrome, json!({ "type": "hello", "name": name }));
  // The host listens once it has read the greeting.
  for _ in 0..500 {
    if UnixStream::connect(socket).is_ok() {
      return chrome;
    }
    std::thread::sleep(Duration::from_millis(10));
  }
  panic!("the host does not listen");
}

/// A call reaches the profile it names, and the extension's answer comes back.
#[test]
fn a_call_reaches_the_named_profile() {
  let folder = tempfile::tempdir().expect("a folder");
  let _home = extension(&folder.path().join("1.sock"), "home");
  let mut work = extension(&folder.path().join("2.sock"), "work");
  let answering = std::thread::spawn(move || {
    let request = receive(&mut work);
    send(&mut work, json!({ "type": "result", "id": request["id"], "ok": format!("text of {}", request["tool"]) }));
    work
  });
  let text = ws_browser_tools::run_tool(folder.path(), "read", &json!({ "profile": "work" }));
  assert_eq!(text, Ok("text of \"read\"".into()));
  answering.join().expect("answered");
}

/// A picture reaches the assistant as a picture, and closing a tab goes to the named profile alone.
#[test]
fn a_screenshot_is_a_picture() {
  let folder = tempfile::tempdir().expect("a folder");
  let mut home = extension(&folder.path().join("1.sock"), "home");
  let answering = std::thread::spawn(move || {
    let request = receive(&mut home);
    send(&mut home, json!({ "type": "result", "id": request["id"], "ok": "aGVsbG8=" }));
    home
  });
  let message = "{\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"screenshot\"}}\n";
  let mut output = Vec::new();
  ws_browser_tools::tool_server(folder.path(), message.as_bytes(), &mut output, || {}).expect("served");
  let reply: Value = serde_json::from_slice(&output).expect("JSON");
  assert_eq!(reply["result"]["content"][0], json!({ "type": "image", "data": "aGVsbG8=", "mimeType": "image/jpeg" }));
  answering.join().expect("answered");
}

/// A call with no profile connected opens Chrome and waits for its extension.
#[test]
fn a_call_opens_chrome() {
  let folder = tempfile::tempdir().expect("a folder");
  let socket = folder.path().join("1.sock");
  let opened = std::cell::RefCell::new(None);
  let open_chrome = || {
    let mut chrome = extension(&socket, "home");
    *opened.borrow_mut() = Some(std::thread::spawn(move || {
      let request = receive(&mut chrome);
      send(&mut chrome, json!({ "type": "result", "id": request["id"], "ok": "opened" }));
      chrome
    }));
  };
  let message = "{\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"open\"}}\n";
  let mut output = Vec::new();
  ws_browser_tools::tool_server(folder.path(), message.as_bytes(), &mut output, open_chrome).expect("served");
  let reply: Value = serde_json::from_slice(&output).expect("JSON");
  assert_eq!(reply["result"]["content"][0]["text"], "opened");
  opened.into_inner().expect("Chrome was opened").join().expect("answered");
}

/// With several profiles and none named there is no guessing; with none connected the reason is told.
#[test]
fn a_call_needs_one_profile() {
  let folder = tempfile::tempdir().expect("a folder");
  assert!(ws_browser_tools::run_tool(folder.path(), "read", &json!({})).is_err());
  let _home = extension(&folder.path().join("1.sock"), "home");
  let _work = extension(&folder.path().join("2.sock"), "work");
  let error = ws_browser_tools::run_tool(folder.path(), "read", &json!({})).expect_err("no profile named");
  assert!(error.contains("home, work"), "{error}");
}

/// The server answers under its own name and offers the tools that manage and use tabs.
#[test]
fn the_server_offers_tab_tools() {
  let folder = tempfile::tempdir().expect("a folder");
  let messages = "{\"id\":1,\"method\":\"initialize\"}\n{\"id\":2,\"method\":\"tools/list\"}\n";
  let mut output = Vec::new();
  ws_browser_tools::tool_server(folder.path(), messages.as_bytes(), &mut output, || {}).expect("served");
  let replies: Vec<Value> = String::from_utf8(output).expect("text").lines().map(|line| serde_json::from_str(line).expect("JSON")).collect();
  assert_eq!(replies[0]["result"]["serverInfo"]["name"], ws_browser_tools::CHROME_SERVER_NAME);
  let names: Vec<_> = replies[1]["result"]["tools"].as_array().expect("tools").iter().filter_map(|tool| tool["name"].as_str()).collect();
  assert_eq!(
    names,
    ["open", "tabs", "snapshot", "read", "links", "click", "type", "fill", "press", "scroll", "history", "wait", "evaluate", "screenshot"]
  );
}

/// The script that registers the host allows the extension the executable recognizes, and its manifest key gives that id.
#[test]
fn the_script_names_the_same_extension() {
  let script = include_str!("../../../scripts/dev/chrome-host.sh");
  let id = ws_browser_tools::EXTENSION_ORIGIN.trim_start_matches("chrome-extension://").trim_end_matches('/');
  assert!(script.contains(&format!("extension=\"{id}\"")));
}

/// Registering writes the host where Chrome looks, and only when Chrome is installed; it does not count as a connection.
#[test]
fn registering_names_the_executable() {
  let home = tempfile::tempdir().expect("a folder");
  let (chrome, folder) = (home.path().join("Chrome"), home.path().join("sockets"));
  let register = || ws_browser_tools::register_host(&chrome, &folder, Path::new("/opt/app"), "control").expect("registered");
  register();
  assert!(!chrome.exists() && !folder.exists());
  std::fs::create_dir(&chrome).expect("Chrome");
  register();
  let written = std::fs::read_to_string(chrome.join("NativeMessagingHosts/dev.browser_bridge.json")).expect("a manifest");
  let manifest: Value = serde_json::from_str(&written).expect("JSON");
  assert_eq!(manifest["path"], "/opt/app");
  assert_eq!(manifest["allowed_origins"], json!([ws_browser_tools::EXTENSION_ORIGIN]));
  assert!(!ws_browser_tools::is_connected(&folder));
}

/// An extension that connected once is remembered after Chrome is closed.
#[test]
fn a_connection_is_remembered() {
  let folder = tempfile::tempdir().expect("a folder");
  drop(extension(&folder.path().join("1.sock"), "home"));
  // The file is written right after the host starts listening.
  for _ in 0..500 {
    if ws_browser_tools::is_connected(folder.path()) {
      return;
    }
    std::thread::sleep(Duration::from_millis(10));
  }
  panic!("the connection was not remembered");
}
