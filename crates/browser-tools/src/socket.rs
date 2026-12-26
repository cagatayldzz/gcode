//! The socket between the tool server and the application: one connection per call, a line of JSON each way.

use serde_json::{json, Value};
use std::{
  io::{self, BufRead as _, BufReader, Read as _, Write as _},
  os::unix::{
    fs::PermissionsExt as _,
    net::{UnixListener, UnixStream},
  },
  path::Path,
  sync::{mpsc, Arc},
  time::Duration,
};

/// How long a call may take before it is given up, on both ends.
const LIMIT: Duration = Duration::from_secs(60);

/// The most a request may hold; a script or a typed text is far smaller.
const REQUEST_LIMIT: u64 = 1_000_000;

/// One tool call as the application receives it.
pub struct Call {
  /// The conversation whose assistant asks.
  pub conversation: String,
  pub tool: String,
  pub input: Value,
  /// Where the text for the assistant, or why there is none, goes.
  pub reply: mpsc::Sender<Result<String, String>>,
}

/// Listens on `path` and hands every call to `handle`, on threads of its own. Fails with `AddrInUse` while another application
/// listens there, which keeps its socket.
pub fn serve(path: &Path, handle: impl Fn(Call) + Send + Sync + 'static) -> io::Result<()> {
  if UnixStream::connect(path).is_ok() {
    return Err(io::Error::new(io::ErrorKind::AddrInUse, "another application listens there"));
  }
  // Nobody listens, so a file that is still there is left over from an application that ended.
  let _ = std::fs::remove_file(path);
  let listener = UnixListener::bind(path)?;
  std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
  let handle = Arc::new(handle);
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let handle = handle.clone();
      // A client that breaks off only loses its own call.
      std::thread::spawn(move || answer_client(stream, handle.as_ref()));
    }
  });
  Ok(())
}

/// Reads one request, has it handled and writes the outcome back.
fn answer_client(stream: UnixStream, handle: &dyn Fn(Call)) -> Option<()> {
  let mut line = String::new();
  BufReader::new((&stream).take(REQUEST_LIMIT)).read_line(&mut line).ok()?;
  let request: Value = serde_json::from_str(&line).ok()?;
  let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_owned);
  let (reply, outcome) = mpsc::channel();
  handle(Call { conversation: text("conversation")?, tool: text("tool")?, input: request.get("input")?.clone(), reply });
  let reply = match outcome.recv_timeout(LIMIT) {
    Ok(Ok(text)) => json!({ "ok": text }),
    Ok(Err(error)) => json!({ "error": error }),
    Err(_) => json!({ "error": "The app did not answer in time." }),
  };
  writeln!(&stream, "{reply}").ok()
}

/// Asks the application at `path` to run a tool for `conversation`.
pub fn call(path: &Path, conversation: &str, tool: &str, input: &Value) -> Result<String, String> {
  let closed = |error: io::Error| format!("The app cannot be reached; is it running? ({error})");
  let stream = UnixStream::connect(path).map_err(closed)?;
  stream.set_read_timeout(Some(LIMIT + Duration::from_secs(5))).map_err(closed)?;
  writeln!(&stream, "{}", json!({ "conversation": conversation, "tool": tool, "input": input })).map_err(closed)?;
  let mut line = String::new();
  BufReader::new(&stream).read_line(&mut line).map_err(closed)?;
  let reply: Value = serde_json::from_str(&line).map_err(|error| format!("The app's answer could not be read: {error}"))?;
  match (reply.get("ok").and_then(Value::as_str), reply.get("error").and_then(Value::as_str)) {
    (Some(text), _) => Ok(text.to_owned()),
    (None, error) => Err(error.unwrap_or("The app gave no answer.").to_owned()),
  }
}
