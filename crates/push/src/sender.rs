//! The sender's memory: which token a lease stands for, until when, and what was already delivered under it. It is kept in
//! memory only; after a restart the computers put their leases again.

use crate::{Environment, Kind, LeaseRequest, Message};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// The longest a lease lasts without being put again.
const LONGEST_TTL: u64 = 7 * 24 * 3600;
/// The most leases held.
const LEASES: usize = 10_000;
/// The event ids remembered per lease, against sending one twice.
const SEEN: usize = 64;
/// The most deliveries of one lease in a minute.
const PER_MINUTE: usize = 30;
/// After this long without an update a Live Activity says that it may be out of date.
pub const STALE_AFTER: u64 = 600;

/// Why a request is turned down, as the status that is answered.
pub type Status = u16;

/// One request to Apple's push service.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
  pub token: String,
  pub environment: Environment,
  /// `alert` or `liveactivity`.
  pub push_type: &'static str,
  pub priority: u8,
  pub expiration: u64,
  /// Replaces an earlier notification of the same event on the phone.
  pub collapse: Option<String>,
  pub payload: Value,
}

/// A lease and its history.
struct Lease {
  request: LeaseRequest,
  expires: u64,
  seen: VecDeque<String>,
  recent: VecDeque<u64>,
  /// The time of the newest activity update, against ones that arrive out of order.
  updated: u64,
}

/// The leases of all computers that use this sender.
#[derive(Default)]
pub struct Leases {
  held: HashMap<String, Lease>,
  /// Revoked ids with when they may be forgotten, so that a late request cannot bring one back.
  revoked: HashMap<String, u64>,
}

// Taking requests.
impl Leases {
  /// Makes or renews a lease. A token belongs to the newest lease only: one a computer could not revoke, because it was away
  /// when the phone paired anew, ends here.
  pub fn put(&mut self, id: &str, request: LeaseRequest, now: u64) -> Result<(), Status> {
    self.expire(now);
    let token = &request.token;
    if !is_hex(id, 32, 64) || !is_hex(token, 1, 400) || request.tag.len() > 64 || request.ttl == 0 {
      return Err(400);
    }
    if self.revoked.contains_key(id) {
      return Err(410);
    }
    let expires = now + request.ttl.min(LONGEST_TTL);
    if let Some(lease) = self.held.get_mut(id) {
      if lease.request.token != *token {
        return Err(409);
      }
      (lease.request, lease.expires) = (request, expires);
      return Ok(());
    }
    let replaced: Vec<String> = self.held.iter().filter(|(_, lease)| lease.request.token == *token).map(|(id, _)| id.clone()).collect();
    for old in replaced {
      self.revoke(&old, now);
    }
    if self.held.len() >= LEASES {
      return Err(503);
    }
    self.held.insert(id.to_string(), Lease { request, expires, seen: VecDeque::new(), recent: VecDeque::new(), updated: 0 });
    Ok(())
  }

  /// Ends a lease. Nothing is delivered under it afterwards.
  pub fn revoke(&mut self, id: &str, now: u64) {
    if is_hex(id, 32, 64) && (self.held.remove(id).is_some() || self.revoked.len() < LEASES) {
      self.revoked.insert(id.to_string(), now + LONGEST_TTL);
    }
  }

  /// What to hand to Apple for a message; nothing for one that was delivered before, has expired or is older than what was
  /// delivered already.
  pub fn deliver(&mut self, id: &str, message: &Message, now: u64) -> Result<Option<Delivery>, Status> {
    self.expire(now);
    if self.revoked.contains_key(id) {
      return Err(410);
    }
    let lease = self.held.get_mut(id).ok_or(404u16)?;
    match message {
      Message::Alert { event, expires, .. } => {
        if lease.request.activity || !is_hex(event, 1, 64) {
          return Err(400);
        }
        if *expires <= now || lease.seen.contains(event) {
          return Ok(None);
        }
      }
      Message::Activity { at, .. } => {
        if !lease.request.activity {
          return Err(400);
        }
        if *at <= lease.updated {
          return Ok(None);
        }
      }
    }
    lease.recent.retain(|sent| now.saturating_sub(*sent) < 60);
    if lease.recent.len() >= PER_MINUTE {
      return Err(429);
    }
    lease.recent.push_back(now);
    let (token, environment) = (lease.request.token.clone(), lease.request.environment);
    Ok(Some(match message {
      Message::Alert { event, kind, expires } => {
        lease.seen.push_back(event.clone());
        if lease.seen.len() > SEEN {
          lease.seen.pop_front();
        }
        let title = match kind {
          Kind::Waiting => "Waiting for your answer",
          Kind::Finished => "Work finished",
        };
        let alert = json!({ "title": title, "body": "Open the app to see the conversation." });
        let payload = json!({ "aps": { "alert": alert, "sound": "default" }, "event": event, "host": lease.request.tag });
        Delivery { token, environment, push_type: "alert", priority: 10, expiration: *expires, collapse: Some(event.clone()), payload }
      }
      Message::Activity { working, waiting, at, end, urgent } => {
        lease.updated = *at;
        let mut aps = json!({
          "timestamp": at,
          "event": if *end { "end" } else { "update" },
          "content-state": { "working": working, "waiting": waiting },
          "stale-date": at + STALE_AFTER,
        });
        if *end {
          aps["dismissal-date"] = json!(at);
        }
        let priority = if *urgent { 10 } else { 5 };
        let payload = json!({ "aps": aps });
        Delivery { token, environment, push_type: "liveactivity", priority, expiration: at + STALE_AFTER, collapse: None, payload }
      }
    }))
  }

  /// Takes back that a message counts as delivered, after Apple could not be reached, so that sending it again works.
  pub fn undelivered(&mut self, id: &str, message: &Message) {
    let Some(lease) = self.held.get_mut(id) else { return };
    match message {
      Message::Alert { event, .. } => lease.seen.retain(|seen| seen != event),
      Message::Activity { at, .. } => lease.updated = at.saturating_sub(1),
    }
  }

  /// Forgets what has lapsed.
  fn expire(&mut self, now: u64) {
    self.held.retain(|_, lease| lease.expires > now);
    self.revoked.retain(|_, until| *until > now);
  }
}

/// Whether the text is hex of a length in the range.
fn is_hex(text: &str, shortest: usize, longest: usize) -> bool {
  (shortest..=longest).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}
