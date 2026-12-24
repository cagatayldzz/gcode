//! A deterministic stdio debug adapter for the client's tests. It answers like a real one: the program stops at the first
//! breakpoint it was given, stepping stops one line further, and continuing ends it. The argument picks a failure instead.

use serde_json::{json, Value};
use std::io::{self, Write};
use ws_debugger::{read_message, write_message};

/// Sends messages to the client, numbering them.
struct Adapter {
  output: io::Stdout,
  seq: u64,
}

impl Adapter {
  /// Writes one message with the next number.
  fn send(&mut self, mut message: Value) {
    self.seq += 1;
    message["seq"] = json!(self.seq);
    write_message(&mut self.output, &message).unwrap();
  }

  /// Answers a request.
  fn answer(&mut self, request: &Value, body: Value) {
    self.send(json!({ "type": "response", "request_seq": request["seq"], "command": request["command"], "success": true, "body": body }));
  }

  /// Reports an event.
  fn event(&mut self, event: &str, body: Value) {
    self.send(json!({ "type": "event", "event": event, "body": body }));
  }
}

/// Serves requests until the client disconnects or closes the input.
fn main() {
  let scenario = std::env::args().nth(1).unwrap_or_default();
  if scenario == "crash" {
    let _ = writeln!(io::stderr(), "adapter could not load");
    return;
  }
  let mut input = io::stdin().lock();
  let mut adapter = Adapter { output: io::stdout(), seq: 0 };
  let (mut file, mut line) = (Value::Null, 0);
  while let Some(request) = read_message(&mut input) {
    let arguments = &request["arguments"];
    match request["command"].as_str().unwrap_or_default() {
      "initialize" => adapter.answer(&request, json!({ "supportsConfigurationDoneRequest": true })),
      "launch" if scenario == "refuse" => adapter
        .send(json!({ "type": "response", "request_seq": request["seq"], "command": "launch", "success": false, "message": "no such program" })),
      "launch" => {
        adapter.answer(&request, json!({}));
        adapter.event("initialized", json!({}));
      }
      "setBreakpoints" => {
        // The lines the client sent are echoed as output, so a test can see them.
        let lines: Vec<u64> = arguments["breakpoints"].as_array().unwrap().iter().filter_map(|item| item["line"].as_u64()).collect();
        adapter.event("output", json!({ "category": "console", "output": format!("breakpoints {lines:?}\n") }));
        if let Some(first) = lines.first() {
          (file, line) = (arguments["source"]["path"].clone(), *first);
        }
        adapter.answer(&request, json!({ "breakpoints": [] }));
      }
      "configurationDone" => {
        adapter.answer(&request, json!({}));
        adapter.event("stopped", json!({ "reason": "breakpoint", "threadId": 7 }));
      }
      "stackTrace" => adapter.answer(
        &request,
        json!({ "stackFrames": [
          { "id": 1, "name": "tests::adds", "line": line, "column": 1, "source": { "path": file } },
          { "id": 2, "name": "main", "line": 1, "column": 1 },
        ] }),
      ),
      "scopes" => {
        let reference = arguments["frameId"].as_i64().unwrap() * 10;
        adapter.answer(&request, json!({ "scopes": [{ "name": "Locals", "variablesReference": reference, "expensive": false }] }));
      }
      "variables" => {
        let variables = if arguments["variablesReference"] == 10 {
          json!([{ "name": "sum", "value": "3", "variablesReference": 0 }, { "name": "pair", "value": "(1, 2)", "variablesReference": 11 }])
        } else {
          json!([{ "name": "0", "value": "1", "variablesReference": 0 }])
        };
        adapter.answer(&request, json!({ "variables": variables }));
      }
      "next" | "stepIn" | "stepOut" => {
        line += 1;
        adapter.answer(&request, json!({}));
        adapter.event("stopped", json!({ "reason": "step", "threadId": 7 }));
      }
      "continue" => {
        adapter.answer(&request, json!({}));
        adapter.event("exited", json!({ "exitCode": 0 }));
        adapter.event("terminated", json!({}));
      }
      "disconnect" => {
        adapter.answer(&request, json!({}));
        return;
      }
      _ => adapter.answer(&request, json!({})),
    }
  }
}
