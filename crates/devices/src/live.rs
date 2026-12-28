//! The live link to an Android emulator: its own gRPC service pushes each picture of the screen as raw pixels and takes touches,
//! which is how Android Studio mirrors a device. A screenshot written by the console takes a PNG encode, a file and a decode for
//! each picture and holds up the touches behind it. Only the three messages used here are written and read, so no code is generated.

use bytes::{Bytes, BytesMut};
use std::{
  net::{Ipv4Addr, SocketAddr},
  path::Path,
  sync::{mpsc, Arc, Mutex, PoisonError},
  time::Duration,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// The service of the emulator that holds the calls used here.
const SERVICE: &str = "/android.emulation.control.EmulatorController";

/// How long the first picture may take; without it the emulator's console is used instead.
const START: Duration = Duration::from_secs(5);

/// How long a touch may take to be answered.
const TOUCH: Duration = Duration::from_secs(5);

/// The room the emulator may fill before it has to wait for it to be read, more than the largest picture.
const WINDOW: u32 = 32 * 1024 * 1024;

/// The largest piece of a message asked for; the usual 16 KiB would cut a picture into hundreds.
const PIECE: u32 = 4 * 1024 * 1024;

/// Where the gRPC service of one emulator listens, and the word that admits the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
  pub port: u16,
  pub token: Option<String>,
}

impl Endpoint {
  /// The service of the emulator with this console port, from the files running emulators leave in `folder`; `None` where the
  /// emulator says nothing about one.
  pub fn find(folder: &Path, console: u16) -> Option<Endpoint> {
    // An emulator that crashed leaves its file behind, so the newest one of this console counts.
    std::fs::read_dir(folder)
      .ok()?
      .flatten()
      .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "ini"))
      .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, Endpoint::parse(&std::fs::read_to_string(entry.path()).ok()?, console)?)))
      .max_by_key(|(written, _)| *written)
      .map(|(_, endpoint)| endpoint)
  }

  /// Reads one of those files; `None` when it is of another emulator or names no service.
  pub fn parse(text: &str, console: u16) -> Option<Endpoint> {
    let value = |key: &str| text.lines().filter_map(|line| line.split_once('=')).find(|(name, _)| name.trim() == key).map(|(_, value)| value.trim());
    if value("port.serial")?.parse::<u16>().ok()? != console {
      return None;
    }
    let token = value("grpc.token").filter(|token| !token.is_empty()).map(str::to_owned);
    Some(Endpoint { port: value("grpc.port")?.parse().ok()?, token })
  }
}

/// One picture: its number among those that arrived, its size and its pixels, four bytes each, blue first.
#[derive(Clone, Debug)]
pub struct Shot {
  pub number: u64,
  pub width: u32,
  pub height: u32,
  pub pixels: Arc<Vec<u8>>,
}

/// The newest picture; empty once the link has ended.
type Latest = Arc<Mutex<Option<Shot>>>;

/// A touch on its way, and where to say how it went.
struct Touch {
  x: u32,
  y: u32,
  down: bool,
  done: mpsc::Sender<Result<(), String>>,
}

/// A running link. It has a thread of its own, which ends when the link is dropped.
#[derive(Debug)]
pub struct Live {
  latest: Latest,
  touches: UnboundedSender<Touch>,
}

impl Live {
  /// Connects and asks for pictures at most `width` wide. It returns once the first picture is there, and `None` when the service
  /// does not give one.
  pub fn start(endpoint: Endpoint, width: u32) -> Option<Live> {
    let latest: Latest = Arc::default();
    let (touches, asked) = unbounded_channel();
    let (ready, first) = mpsc::channel();
    let kept = latest.clone();
    std::thread::spawn(move || {
      let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
      // Why the link failed is not told: the screen goes back to screenshots, which report their own failures.
      let _ = runtime.block_on(run(endpoint, width, kept, asked, ready));
    });
    first.recv_timeout(START).ok()?;
    Some(Live { latest, touches })
  }

  /// The newest picture, while the link lives.
  pub fn latest(&self) -> Option<Shot> {
    lock(&self.latest).clone()
  }

  /// Puts the finger down on a point of the upright screen, in its pixels, moves it there, or lifts it.
  pub fn touch(&self, (x, y): (u32, u32), down: bool) -> Result<(), String> {
    let (done, answer) = mpsc::channel();
    self.touches.send(Touch { x, y, down, done }).map_err(|_| "The emulator connection ended.".to_owned())?;
    answer.recv_timeout(TOUCH).map_err(|_| "The emulator did not answer the touch.".to_owned())?
  }
}

/// Connects, reads pictures on one task and sends touches until the link is dropped, which ends the reading with it.
async fn run(endpoint: Endpoint, width: u32, latest: Latest, asked: UnboundedReceiver<Touch>, ready: mpsc::Sender<()>) -> Result<(), String> {
  let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
  let socket = tokio::net::TcpStream::connect(address).await.map_err(text)?;
  socket.set_nodelay(true).map_err(text)?;
  let (sender, connection) = h2::client::Builder::new()
    .initial_window_size(WINDOW)
    .initial_connection_window_size(WINDOW)
    .max_frame_size(PIECE)
    .handshake(socket)
    .await
    .map_err(text)?;
  tokio::spawn(connection);

  // Format 1 is four bytes a pixel, red first. A height as large as can be leaves the width to decide the size.
  let mut format = Vec::new();
  field(&mut format, 1, 1);
  field(&mut format, 3, u64::from(width));
  field(&mut format, 4, u64::from(width) * 8);
  let pictures = call(sender.clone(), &endpoint, "streamScreenshot", &format).await?;
  // Pictures have a task of their own, so that one being read never holds up a touch.
  tokio::spawn(async move {
    let _ = read(pictures, &latest, ready).await;
    *lock(&latest) = None;
  });
  press(sender, endpoint, asked).await;
  Ok(())
}

/// Keeps the newest of the pictures that arrive until the emulator ends the stream.
async fn read(mut pictures: h2::RecvStream, latest: &Latest, ready: mpsc::Sender<()>) -> Result<(), String> {
  let mut held = BytesMut::new();
  let mut number = 0;
  while let Some(piece) = pictures.data().await {
    let piece = piece.map_err(text)?;
    pictures.flow_control().release_capacity(piece.len()).map_err(text)?;
    held.extend_from_slice(&piece);
    while let Some(message) = message(&mut held)? {
      let Some(mut shot) = picture(&message) else { continue };
      number += 1;
      shot.number = number;
      *lock(latest) = Some(shot);
      // Only the first is waited for; the later sends go nowhere.
      let _ = ready.send(());
    }
  }
  Ok(())
}

/// Sends the touches one after the other, in the order they were made, until nobody holds the link.
async fn press(sender: h2::client::SendRequest<Bytes>, endpoint: Endpoint, mut asked: UnboundedReceiver<Touch>) {
  while let Some(touch) = asked.recv().await {
    let mut finger = Vec::new();
    field(&mut finger, 1, u64::from(touch.x));
    field(&mut finger, 2, u64::from(touch.y));
    field(&mut finger, 3, 1);
    // A pressure of nothing lifts the finger.
    field(&mut finger, 4, if touch.down { 512 } else { 0 });
    let mut event = Vec::new();
    nested(&mut event, 1, &finger);
    let sent = unary(sender.clone(), &endpoint, "sendTouch", &event).await;
    let _ = touch.done.send(sent);
  }
}

/// Starts one call and answers the body of its answer.
async fn call(sender: h2::client::SendRequest<Bytes>, endpoint: &Endpoint, method: &str, message: &[u8]) -> Result<h2::RecvStream, String> {
  let mut sender = sender.ready().await.map_err(text)?;
  let mut request = http::Request::post(format!("http://127.0.0.1:{}{SERVICE}/{method}", endpoint.port))
    .header("content-type", "application/grpc")
    .header("te", "trailers");
  if let Some(token) = &endpoint.token {
    request = request.header("authorization", format!("Bearer {token}"));
  }
  let request = request.body(()).map_err(text)?;
  let (response, mut body) = sender.send_request(request, false).map_err(text)?;
  body.send_data(framed(message), true).map_err(text)?;
  let response = response.await.map_err(text)?;
  // A call that is refused answers with its status among the first headers.
  match response.headers().get("grpc-status").and_then(|status| status.to_str().ok()) {
    Some(status) if status != "0" => Err(format!("The emulator refused {method} ({status}).")),
    _ => Ok(response.into_body()),
  }
}

/// Makes a call with one answer and waits for it to say that it was done.
async fn unary(sender: h2::client::SendRequest<Bytes>, endpoint: &Endpoint, method: &str, message: &[u8]) -> Result<(), String> {
  let mut body = call(sender, endpoint, method, message).await?;
  while let Some(piece) = body.data().await {
    let piece = piece.map_err(text)?;
    body.flow_control().release_capacity(piece.len()).map_err(text)?;
  }
  let trailers = body.trailers().await.map_err(text)?;
  match trailers.as_ref().and_then(|trailers| trailers.get("grpc-status")).and_then(|status| status.to_str().ok()) {
    Some(status) if status != "0" => Err(format!("The emulator refused {method} ({status}).")),
    _ => Ok(()),
  }
}

/// A message as gRPC carries it: not compressed, its length, then itself.
fn framed(message: &[u8]) -> Bytes {
  let mut framed = Vec::with_capacity(message.len() + 5);
  framed.push(0);
  framed.extend_from_slice(&(message.len() as u32).to_be_bytes());
  framed.extend_from_slice(message);
  framed.into()
}

/// Takes the first whole message off what has arrived.
fn message(held: &mut BytesMut) -> Result<Option<Bytes>, String> {
  let Some(head) = held.get(..5) else { return Ok(None) };
  let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
  if head[0] != 0 || length > WINDOW as usize {
    return Err("The emulator sent a message that cannot be read.".into());
  }
  if held.len() < length + 5 {
    // Room for all of it at once, so that a picture is not copied as it grows.
    held.reserve(length + 5 - held.len());
    return Ok(None);
  }
  let mut whole = held.split_to(length + 5);
  Ok(Some(whole.split_off(5).freeze()))
}

/// Writes a number as protocol buffers do.
fn number(into: &mut Vec<u8>, mut value: u64) {
  while value >= 0x80 {
    into.push(value as u8 | 0x80);
    value >>= 7;
  }
  into.push(value as u8);
}

/// Writes a field that holds a number.
fn field(into: &mut Vec<u8>, id: u64, value: u64) {
  number(into, id << 3);
  number(into, value);
}

/// Writes a field that holds a message.
fn nested(into: &mut Vec<u8>, id: u64, message: &[u8]) {
  number(into, id << 3 | 2);
  number(into, message.len() as u64);
  into.extend_from_slice(message);
}

/// The value of one field of a message.
enum Value<'a> {
  Number(u64),
  Bytes(&'a [u8]),
}

/// Reads the next field of a message and moves past it; `None` at its end or where it cannot be read.
fn next<'a>(message: &mut &'a [u8]) -> Option<(u64, Value<'a>)> {
  let read = |message: &mut &[u8]| {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
      let (&byte, rest) = message.split_first()?;
      *message = rest;
      value |= u64::from(byte & 0x7f) << shift;
      if byte < 0x80 {
        return Some(value);
      }
    }
    None
  };
  let key = read(message)?;
  let value = match key & 7 {
    0 => Value::Number(read(message)?),
    kind @ (1 | 2 | 5) => {
      let length = match kind {
        1 => 8,
        5 => 4,
        _ => usize::try_from(read(message)?).ok()?,
      };
      let (taken, rest) = message.split_at_checked(length)?;
      *message = rest;
      Value::Bytes(taken)
    }
    _ => return None,
  };
  Some((key >> 3, value))
}

/// The picture in an `Image` message, turned to the order the window draws. Its number is given by the reader.
fn picture(mut message: &[u8]) -> Option<Shot> {
  let (mut width, mut height, mut pixels) = (0, 0, None);
  while let Some((id, value)) = next(&mut message) {
    match (id, value) {
      (1, Value::Bytes(mut format)) => {
        while let Some((id, value)) = next(&mut format) {
          match (id, value) {
            (3, Value::Number(value)) => width = u32::try_from(value).ok()?,
            (4, Value::Number(value)) => height = u32::try_from(value).ok()?,
            _ => {}
          }
        }
      }
      (4, Value::Bytes(value)) => pixels = Some(value),
      _ => {}
    }
  }
  let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
  let mut pixels = pixels.filter(|pixels| expected > 0 && pixels.len() == expected)?.to_vec();
  // Red and blue change places.
  pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
  Some(Shot { number: 0, width, height, pixels: Arc::new(pixels) })
}

/// Any failure as the text that is passed on.
fn text(error: impl std::fmt::Display) -> String {
  error.to_string()
}

/// The value behind a lock, whatever happened to another holder of it.
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  value.lock().unwrap_or_else(PoisonError::into_inner)
}
