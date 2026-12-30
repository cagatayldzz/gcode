//! The part of the Model Context Protocol a tool server needs: the greeting, the list of tools and their calls.

use serde_json::{json, Value};

/// What the server says about itself when the assistant connects.
const INSTRUCTIONS: &str = "These tools drive the browser built into the app, beside this conversation. The user sees the same tabs and \
  is signed in there once they have signed in. Use them when asked to open, look at or act on a web page. Read a page with `snapshot` \
  before acting on it; refs are renumbered by every snapshot. Never type passwords: ask the user to sign in in the tab themselves.";

/// The protocol version answered when the client names none.
const VERSION: &str = "2025-06-18";

/// What tells one tool server of the application from another.
pub(crate) struct Server {
  pub name: &'static str,
  pub instructions: &'static str,
  pub tools: fn() -> Vec<Value>,
  // What a tool's text becomes in the reply: most are the text itself.
  pub content: fn(tool: &str, text: String) -> Value,
}

/// The server of the built-in browser.
pub(crate) const BUILT_IN: Server = Server { name: crate::SERVER_NAME, instructions: INSTRUCTIONS, tools: definitions, content: text_content };

/// A result that is read as it is.
pub(crate) fn text_content(_: &str, text: String) -> Value {
  json!({ "type": "text", "text": text })
}

/// One tool: its name, what it does, its inputs and which of them must be given.
pub(crate) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
  json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

/// Every tool of the server.
pub fn definitions() -> Vec<Value> {
  let text = |description: &str| json!({ "type": "string", "description": description });
  let reference = || json!({ "type": "integer", "description": "The number of an element, from the latest snapshot" });
  vec![
    tool(
      "open",
      "Open an address in the current tab, or in a new one, and wait for it to load.",
      json!({ "url": text("An address; a bare port means localhost"), "new_tab": { "type": "boolean" } }),
      &["url"],
    ),
    tool(
      "tabs",
      "List the tabs, make one the current tab, or close one.",
      json!({ "action": { "type": "string", "enum": ["list", "select", "close"] }, "tab": { "type": "integer" } }),
      &[],
    ),
    tool("snapshot", "The current page: address, headings and the elements that can be acted on, each with a ref.", json!({}), &[]),
    tool("read", "The text of the current page.", json!({ "offset": { "type": "integer", "description": "Characters to skip" } }), &[]),
    tool("click", "Click an element.", json!({ "ref": reference() }), &["ref"]),
    tool(
      "type",
      "Replace the value of a field or choose an option; `submit` presses Enter afterwards.",
      json!({ "ref": reference(), "text": text("The new value"), "submit": { "type": "boolean" } }),
      &["ref", "text"],
    ),
    tool(
      "press",
      "Press a key, such as Enter or Escape, on an element or the focused one.",
      json!({ "key": text("The key"), "ref": reference() }),
      &["key"],
    ),
    tool(
      "scroll",
      "Scroll the page, or bring an element into view.",
      json!({ "direction": { "type": "string", "enum": ["up", "down", "top", "bottom"] }, "ref": reference() }),
      &[],
    ),
    tool(
      "history",
      "Go back or forward, or load the page again.",
      json!({ "action": { "type": "string", "enum": ["back", "forward", "reload"] } }),
      &["action"],
    ),
    tool(
      "wait",
      "Wait until a text is on the page, or for some seconds (30 at most).",
      json!({ "text": text("The text to wait for"), "seconds": { "type": "number" } }),
      &[],
    ),
    tool("evaluate", "Run JavaScript in the page and return the value of its last expression.", json!({ "script": text("The script") }), &["script"]),
    tool("screenshot", "Save a picture of the current tab and return its path. The app must be in front with the tab on screen.", json!({}), &[]),
    tool("window", "Move the current tab into a window of its own.", json!({}), &[]),
  ]
}

/// The reply to one message of the assistant; `None` for a notification, which gets none. `send` runs a tool.
pub fn answer(message: &Value, send: impl FnOnce(&str, &Value) -> Result<String, String>) -> Option<Value> {
  answer_as(&BUILT_IN, message, send)
}

/// [`answer`] for any of the application's tool servers.
fn answer_as(server: &Server, message: &Value, send: impl FnOnce(&str, &Value) -> Result<String, String>) -> Option<Value> {
  let id = message.get("id")?.clone();
  let method = message.get("method").and_then(Value::as_str)?;
  let params = message.get("params").cloned().unwrap_or(Value::Null);
  let result = match method {
    "initialize" => json!({
      "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(VERSION),
      "capabilities": { "tools": {} },
      "serverInfo": { "name": server.name, "version": env!("CARGO_PKG_VERSION") },
      "instructions": server.instructions,
    }),
    "ping" => json!({}),
    "tools/list" => json!({ "tools": (server.tools)() }),
    "tools/call" => {
      let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
      let input = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
      // A tool that fails is a result the assistant reads, not an error of the protocol.
      let (content, failed) = match send(name, &input) {
        Ok(text) => ((server.content)(name, text), false),
        Err(error) => (text_content(name, error), true),
      };
      json!({ "content": [content], "isError": failed })
    }
    _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Unknown method" } })),
  };
  Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Answers the messages of `input`, one per line, until it ends.
#[cfg(unix)]
pub(crate) fn serve_lines(
  server: &Server,
  input: impl std::io::BufRead,
  mut output: impl std::io::Write,
  send: impl Fn(&str, &Value) -> Result<String, String>,
) -> std::io::Result<()> {
  for line in input.lines() {
    // A line that is no message is passed over.
    let Ok(message) = serde_json::from_str::<Value>(&line?) else { continue };
    if let Some(reply) = answer_as(server, &message, &send) {
      writeln!(output, "{reply}")?;
      output.flush()?;
    }
  }
  Ok(())
}
