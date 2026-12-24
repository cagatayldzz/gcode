//! The framing of protocol messages: a `Content-Length` header, an empty line and a JSON body.

use serde_json::Value;
use std::io::{self, BufRead, Read as _, Write};

/// The most bytes the headers of one message may take.
const MAX_HEADER: u64 = 8 * 1024;

/// The largest body that is read, so a broken adapter cannot make the app hold more than this.
const MAX_BODY: usize = 16 * 1024 * 1024;

/// Reads one message. `None` at the end of the input and for anything malformed or over the limits.
pub fn read_message(input: &mut impl BufRead) -> Option<Value> {
  let mut length = None;
  let mut budget = MAX_HEADER;
  loop {
    let mut line = String::new();
    let read = (&mut *input).take(budget).read_line(&mut line).ok()?;
    if read == 0 || !line.ends_with('\n') {
      return None;
    }
    budget -= read as u64;
    if line.trim().is_empty() {
      break;
    }
    if let Some((name, value)) = line.split_once(':') {
      if name.trim().eq_ignore_ascii_case("content-length") {
        length = Some(value.trim().parse::<usize>().ok().filter(|length| *length > 0 && *length <= MAX_BODY)?);
      }
    }
  }
  let mut body = vec![0; length?];
  input.read_exact(&mut body).ok()?;
  serde_json::from_slice(&body).ok()
}

/// Writes one message and flushes it.
pub fn write_message(output: &mut impl Write, message: &Value) -> io::Result<()> {
  let body = message.to_string();
  write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;
  output.flush()
}
