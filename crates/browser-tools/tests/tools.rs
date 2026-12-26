//! The tool server's messages and the socket to the application.

use serde_json::{json, Value};

/// The greeting and the list name the server and its tools; a notification gets no reply.
#[test]
fn answers_the_greeting_and_lists_the_tools() {
  let send = |_: &str, _: &Value| Ok(String::new());
  let greeting = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } });
  let reply = ws_browser_tools::answer(&greeting, send).expect("a reply");
  assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
  let list = ws_browser_tools::answer(&json!({ "id": 2, "method": "tools/list" }), send).expect("a reply");
  assert_eq!(list["result"]["tools"].as_array().map(Vec::len), Some(ws_browser_tools::definitions().len()));
  assert!(ws_browser_tools::answer(&json!({ "method": "notifications/initialized" }), send).is_none());
}

/// A failing tool is a result marked as an error, so that the assistant reads why.
#[test]
fn a_failed_call_is_a_result() {
  let call = json!({ "id": 3, "method": "tools/call", "params": { "name": "open", "arguments": { "url": "x" } } });
  let reply = ws_browser_tools::answer(&call, |name, input| Err(format!("{name} {}", input["url"]))).expect("a reply");
  assert_eq!(reply["result"]["isError"], true);
  assert_eq!(reply["result"]["content"][0]["text"], "open \"x\"");
}

/// A call crosses the socket with its conversation and comes back; a second listener leaves the first its socket.
#[cfg(unix)]
#[test]
fn a_call_reaches_the_listener() {
  let folder = tempfile::tempdir().expect("a folder");
  let path = folder.path().join("tools.sock");
  ws_browser_tools::serve(&path, |call| {
    let _ = call.reply.send(Ok(format!("{} {} {}", call.conversation, call.tool, call.input)));
  })
  .expect("listening");
  assert!(ws_browser_tools::serve(&path, |_| {}).is_err());
  assert_eq!(ws_browser_tools::call(&path, "one", "read", &json!({})), Ok("one read {}".into()));
}
