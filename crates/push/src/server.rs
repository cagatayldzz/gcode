//! The sender's HTTP interface: three requests with a key, one per connection. It listens without encryption, so it belongs on
//! the loopback address behind a proxy that adds TLS.
//!
//! - `PUT /v1/leases/<id>` with a [`LeaseRequest`]
//! - `DELETE /v1/leases/<id>`
//! - `POST /v1/leases/<id>/messages` with a [`Message`]

use crate::{
  sender::{Delivery, Leases},
  Failure, LeaseRequest, Message,
};
use ring::digest;
use std::{
  io::{self, BufRead as _, BufReader, Read, Write as _},
  net::TcpListener,
  sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex, PoisonError,
  },
  thread,
  time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The most bytes of the request line and headers, and of the body.
const HEAD_LIMIT: u64 = 8 * 1024;
const BODY_LIMIT: usize = 4 * 1024;
/// The most requests worked on at once.
const AT_ONCE: usize = 64;
/// How long a slow client is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

/// What passes a delivery to Apple.
type Forward = Box<dyn Fn(&Delivery, u64) -> Result<(), Failure> + Send + Sync>;

/// The sender's state.
pub struct Service {
  key: String,
  leases: Mutex<Leases>,
  forward: Forward,
}

// Answering.
impl Service {
  /// A service that admits computers presenting `key`.
  pub fn new(key: String, forward: impl Fn(&Delivery, u64) -> Result<(), Failure> + Send + Sync + 'static) -> Self {
    Self { key, leases: Mutex::default(), forward: Box::new(forward) }
  }

  /// The status for one request.
  pub fn answer(&self, method: &str, path: &str, authorization: &str, body: &[u8], now: u64) -> u16 {
    let offered = authorization.strip_prefix("Bearer ").unwrap_or_default();
    // Hashes are compared, so that the time taken tells nothing about the key.
    let hash = |text: &str| digest::digest(&digest::SHA256, text.as_bytes());
    if self.key.is_empty() || hash(offered).as_ref() != hash(&self.key).as_ref() {
      return 401;
    }
    let Some(rest) = path.strip_prefix("/v1/leases/") else { return 404 };
    let leases = || self.leases.lock().unwrap_or_else(PoisonError::into_inner);
    match (method, rest.strip_suffix("/messages")) {
      ("PUT", None) => match serde_json::from_slice::<LeaseRequest>(body) {
        Ok(request) => leases().put(rest, request, now).map_or_else(|status| status, |()| 200),
        Err(_) => 400,
      },
      ("DELETE", None) => {
        leases().revoke(rest, now);
        200
      }
      ("POST", Some(id)) => {
        let Ok(message) = serde_json::from_slice::<Message>(body) else { return 400 };
        // Apart, so that the lock is not held while Apple is asked.
        let delivery = leases().deliver(id, &message, now);
        match delivery {
          Err(status) => status,
          Ok(None) => 200,
          Ok(Some(delivery)) => match (self.forward)(&delivery, now) {
            Ok(()) => 200,
            Err(Failure::Gone) => {
              leases().revoke(id, now);
              410
            }
            Err(Failure::Temporary(_) | Failure::Unknown) => {
              leases().undelivered(id, &message);
              503
            }
            Err(Failure::Refused(_)) => 502,
          },
        }
      }
      _ => 404,
    }
  }

  /// Serves requests until the listener fails.
  pub fn serve(self: Arc<Self>, listener: TcpListener) -> io::Result<()> {
    let busy = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { continue };
      // Refused by closing: the stream is dropped here.
      if busy.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
        busy.fetch_sub(1, Ordering::SeqCst);
        continue;
      }
      let (service, done) = (self.clone(), busy.clone());
      let spawned = thread::Builder::new().name("push-request".into()).spawn(move || {
        let timed = stream.set_read_timeout(Some(PATIENCE)).and_then(|()| stream.set_write_timeout(Some(PATIENCE)));
        if timed.is_ok() {
          let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
          let status = read(&mut BufReader::new(&stream))
            .map_or(400, |(method, path, authorization, body)| service.answer(&method, &path, &authorization, &body, now));
          // A client that left needs no answer.
          let _ = write!(stream, "HTTP/1.1 {status} Status\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        done.fetch_sub(1, Ordering::SeqCst);
      });
      if spawned.is_err() {
        busy.fetch_sub(1, Ordering::SeqCst);
      }
    }
    Ok(())
  }
}

/// The method, path, authorization and body of one request; nothing for one that is malformed or too large.
fn read(stream: &mut impl io::BufRead) -> Option<(String, String, String, Vec<u8>)> {
  let mut head = stream.take(HEAD_LIMIT);
  let mut line = String::new();
  head.read_line(&mut line).ok()?;
  let mut words = line.split_whitespace();
  let (method, path) = (words.next()?.to_string(), words.next()?.to_string());
  let (mut authorization, mut length) = (String::new(), 0);
  loop {
    let mut header = String::new();
    if head.read_line(&mut header).ok()? == 0 {
      return None;
    }
    if header.trim().is_empty() {
      break;
    }
    let (name, value) = header.split_once(':')?;
    if name.eq_ignore_ascii_case("authorization") {
      authorization = value.trim().to_string();
    } else if name.eq_ignore_ascii_case("content-length") {
      length = value.trim().parse::<usize>().ok()?;
    }
  }
  if length > BODY_LIMIT {
    return None;
  }
  let mut body = vec![0; length];
  head.into_inner().read_exact(&mut body).ok()?;
  Some((method, path, authorization, body))
}
