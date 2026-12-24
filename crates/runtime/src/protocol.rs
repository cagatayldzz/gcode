//! The wire format between the session host and its clients. Every message is one frame: the length of a JSON header, the
//! length of a byte body, the header, the body. Terminal bytes travel in the body, so they are never escaped.

use serde_json::Value;
use std::io::{self, Read, Write};

/// The newest protocol this build speaks.
pub const VERSION: u32 = 1;

/// The oldest protocol this build still speaks. A newer app keeps this low for as long as it can talk to an older host.
pub const OLDEST_VERSION: u32 = 1;

/// The largest header of one frame.
pub const MAX_HEADER: usize = 1 << 20;

/// The largest body of one frame: a full history of a wide terminal fits.
pub const MAX_BODY: usize = 32 << 20;

/// The `refusal` field of an answer to a request only the client in control may make, when this one is not it.
pub const REFUSAL_CONTROL: &str = "control";

/// The `refusal` field of an answer to input the program is not reading fast enough to take. Nothing of it was accepted, so the
/// same bytes may be sent again.
pub const REFUSAL_BUSY: &str = "busy";

/// One message.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
  pub header: Value,
  pub body: Vec<u8>,
}

impl Frame {
  /// A message without bytes.
  pub fn new(header: Value) -> Self {
    Self { header, body: Vec::new() }
  }

  /// A text field of the header, empty when missing.
  pub fn text(&self, key: &str) -> &str {
    self.header.get(key).and_then(Value::as_str).unwrap_or_default()
  }

  /// A number field of the header.
  pub fn number(&self, key: &str) -> Option<u64> {
    self.header.get(key).and_then(Value::as_u64)
  }

  /// A yes-or-no field of the header; missing means no.
  pub fn flag(&self, key: &str) -> bool {
    self.header.get(key).and_then(Value::as_bool).unwrap_or(false)
  }

  /// Sends the frame.
  pub fn write_to(&self, writer: &mut impl Write) -> io::Result<()> {
    let header = self.header.to_string().into_bytes();
    if header.len() > MAX_HEADER || self.body.len() > MAX_BODY {
      return Err(io::Error::new(io::ErrorKind::InvalidInput, "the message is too large"));
    }
    let mut bytes = Vec::with_capacity(8 + header.len() + self.body.len());
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(self.body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&self.body);
    writer.write_all(&bytes)
  }

  /// Receives one frame. The lengths are checked before anything is allocated for them.
  pub fn read_from(reader: &mut impl Read) -> io::Result<Self> {
    let mut lengths = [0; 8];
    reader.read_exact(&mut lengths)?;
    let header = u32::from_le_bytes([lengths[0], lengths[1], lengths[2], lengths[3]]) as usize;
    let body = u32::from_le_bytes([lengths[4], lengths[5], lengths[6], lengths[7]]) as usize;
    if header > MAX_HEADER || body > MAX_BODY {
      return Err(io::Error::new(io::ErrorKind::InvalidData, "the message is too large"));
    }
    let mut header_bytes = vec![0; header];
    reader.read_exact(&mut header_bytes)?;
    let mut body_bytes = vec![0; body];
    reader.read_exact(&mut body_bytes)?;
    let header = serde_json::from_slice(&header_bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Self { header, body: body_bytes })
  }
}

/// The newest version both sides speak, from each side's oldest and newest; `None` when the ranges do not meet.
pub fn negotiate(ours: (u32, u32), theirs: (u32, u32)) -> Option<u32> {
  let version = ours.1.min(theirs.1);
  (version >= ours.0.max(theirs.0)).then_some(version)
}
