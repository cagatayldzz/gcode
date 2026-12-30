//! The native messaging host: it passes the calls that arrive on its socket to the extension and the extension's answers back.
//! A message to or from Chrome is its length, four bytes in the machine's order, followed by JSON.

use super::register::CONNECTED_FILE;
use crate::{serve, Call};
use serde_json::{json, Value};
use std::{
  collections::HashMap,
  io::{self, Read, Write},
  path::Path,
  sync::{mpsc, Arc, Mutex},
};

/// The largest message taken from the extension; a page's text is far smaller.
const MESSAGE_LIMIT: u32 = 16_000_000;

// What the thread reading Chrome and the threads answering the socket share.
struct Shared<W> {
  // The name of the Chrome profile, as the extension last said it.
  name: String,
  // Where messages to the extension go.
  output: W,
  // The calls waiting for the extension, by the number they were sent with.
  pending: HashMap<u64, mpsc::Sender<Result<String, String>>>,
  // The number of the last call sent.
  last: u64,
}

/// The next message of `input`; `None` when Chrome closed it.
fn read_message(input: &mut impl Read) -> io::Result<Option<Value>> {
  let mut length = [0; 4];
  match input.read_exact(&mut length) {
    Ok(()) => {}
    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
    Err(error) => return Err(error),
  }
  let length = u32::from_ne_bytes(length);
  if length > MESSAGE_LIMIT {
    return Err(io::Error::new(io::ErrorKind::InvalidData, "the message is too large"));
  }
  let mut bytes = vec![0; length as usize];
  input.read_exact(&mut bytes)?;
  serde_json::from_slice(&bytes).map(Some).map_err(io::Error::from)
}

/// Writes one message to Chrome.
fn write_message(output: &mut impl Write, message: &Value) -> io::Result<()> {
  let bytes = serde_json::to_vec(message)?;
  let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
  output.write_all(&length.to_ne_bytes())?;
  output.write_all(&bytes)?;
  output.flush()
}

// Hands one call of the socket to the extension. The host knows the profile's name itself.
fn forward<W: Write>(shared: &Mutex<Shared<W>>, call: Call) {
  let Ok(mut shared) = shared.lock() else { return };
  if call.tool == "profile" {
    let _ = call.reply.send(Ok(shared.name.clone()));
    return;
  }
  shared.last += 1;
  let id = shared.last;
  let message = json!({ "id": id, "tool": call.tool, "input": call.input });
  match write_message(&mut shared.output, &message) {
    Ok(()) => {
      shared.pending.insert(id, call.reply);
    }
    Err(error) => {
      let _ = call.reply.send(Err(format!("Chrome cannot be reached: {error}")));
    }
  }
}

/// Serves the extension at `input` and `output` until Chrome closes `input`, listening on `socket` from the first greeting on.
pub fn host<W: Write + Send + 'static>(mut input: impl Read, output: W, socket: &Path) -> io::Result<()> {
  let shared = Arc::new(Mutex::new(Shared { name: String::new(), output, pending: HashMap::new(), last: 0 }));
  let mut listening = false;
  while let Some(message) = read_message(&mut input)? {
    let text = |key: &str| message.get(key).and_then(Value::as_str).map(str::to_owned);
    match message.get("type").and_then(Value::as_str) {
      // The greeting, repeated when the user renames the profile.
      Some("hello") => {
        if let Ok(mut shared) = shared.lock() {
          shared.name = text("name").unwrap_or_default();
        }
        // Listening only now means that whoever connects can be told the name.
        if !listening {
          let calls = shared.clone();
          serve(socket, move |call| forward(&calls, call))?;
          listening = true;
          // From now on assistants are given these tools, also while Chrome is closed. Without the file they keep the built-in
          // browser, so failing to write it breaks nothing.
          if let Some(folder) = socket.parent() {
            let _ = std::fs::write(folder.join(CONNECTED_FILE), []);
          }
        }
      }
      // The answer to a call that was sent.
      Some("result") => {
        let waiting = shared.lock().ok().and_then(|mut shared| shared.pending.remove(&message.get("id")?.as_u64()?));
        if let Some(reply) = waiting {
          let _ = reply.send(match text("ok") {
            Some(ok) => Ok(ok),
            None => Err(text("error").unwrap_or_else(|| "The extension gave no answer.".into())),
          });
        }
      }
      _ => {}
    }
  }
  if listening {
    let _ = std::fs::remove_file(socket);
  }
  Ok(())
}
