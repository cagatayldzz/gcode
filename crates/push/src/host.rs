//! What the computer keeps of the phones that asked for push, and what it decides to tell them. Nothing here touches the
//! network: it hands out jobs and is told how they went, with the time passed in.

use crate::{event_id, Environment, Failure, Kind, LeaseRequest, Message};
use ring::rand::{SecureRandom as _, SystemRandom};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet, VecDeque},
  io,
  path::{Path, PathBuf},
};

/// The file of the data directory that keeps the registrations.
pub const PUSH_DEVICES_FILE: &str = "push-devices.json";

/// The most phones kept; the one not heard of for longest gives way.
const DEVICES: usize = 8;
/// The most events remembered for the taps that follow them.
const EVENTS: usize = 200;
/// A phone that has not registered again for this long is dropped.
const DEVICE_TTL: u64 = 14 * 24 * 3600;
/// How long the sender keeps a lease, and after how long it is renewed.
const LEASE_TTL: u64 = 24 * 3600;
const LEASE_RENEWAL: u64 = 6 * 3600;
/// An alert not delivered within this time is stale and dropped.
const ALERT_TTL: u64 = 3600;
/// An activity that shows work is told again this often, so that it goes stale only when the computer stops.
const HEARTBEAT: u64 = 240;
/// The pause after the sender could not be reached.
const RETRY_PAUSE: u64 = 30;

/// What a phone registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
  /// The phone's own id, so that several phones of one pairing are told apart and a new token replaces the old.
  pub device: String,
  pub token: String,
  pub environment: Environment,
  pub tag: String,
  /// The token of a running Live Activity.
  pub activity: Option<String>,
}

/// What of one conversation decides whether there is something to tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
  pub thread: String,
  /// The ids of the requests that wait for the user.
  pub waiting: Vec<String>,
  pub unseen: bool,
  pub working: bool,
  pub updated: u64,
}

/// Where an event leads, and whether what it told of still holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
  pub thread: String,
  pub request: Option<String>,
  pub waits: bool,
}

/// One request to make of the sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
  Put { lease: String, request: LeaseRequest },
  Delete { lease: String },
  Send { lease: String, message: Message },
}

/// A token and the lease it is registered under.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Lease {
  id: String,
  token: String,
  /// When the sender last took the lease; 0 while it has not.
  #[serde(default)]
  put: u64,
}

/// A registered phone.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Device {
  device: String,
  environment: Environment,
  tag: String,
  seen: u64,
  alerts: Lease,
  #[serde(default)]
  activity: Option<Lease>,
  /// The counts the activity was last told, and when.
  #[serde(skip)]
  told: Option<(u32, u32, u64)>,
}

/// An event that was told, kept so that a tap can be followed.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Event {
  id: String,
  thread: String,
  request: Option<String>,
  waits: bool,
}

/// What is saved.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
  #[serde(default)]
  devices: Vec<Device>,
  /// Leases the sender still has to forget.
  #[serde(default)]
  revoking: Vec<String>,
  #[serde(default)]
  events: VecDeque<Event>,
}

/// What was known of a conversation at the last look.
#[derive(Default)]
struct Record {
  waiting: BTreeSet<String>,
  finished: bool,
}

/// The computer's side of push.
pub struct Hub {
  path: PathBuf,
  saved: Saved,
  /// Nil until the conversations were looked at once, which tells nothing.
  records: Option<BTreeMap<String, Record>>,
  /// What waits to be delivered, by lease.
  outbox: Vec<(String, Message)>,
  retry_at: u64,
  problem: Option<String>,
}

// Registering and revoking.
impl Hub {
  /// Reads the registrations; a missing or unreadable file means there are none.
  pub fn load(path: &Path) -> Self {
    let saved = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    Self { path: path.to_path_buf(), saved, records: None, outbox: Vec::new(), retry_at: 0, problem: None }
  }

  /// Keeps a phone's tokens. Registering the same again only says that the phone is still there; a new token takes the place of
  /// the old, whose lease the sender is told to forget.
  pub fn register(&mut self, registration: Registration, now: u64) -> io::Result<()> {
    let Registration { device, token, environment, tag, activity } = registration;
    let valid_token = |token: &str| !token.is_empty() && token.len() <= 400 && token.bytes().all(|byte| byte.is_ascii_hexdigit());
    let valid_name = |name: &str| !name.is_empty() && name.len() <= 64 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !valid_token(&token) || activity.as_deref().is_some_and(|token| !valid_token(token)) || !valid_name(&device) || !valid_name(&tag) {
      return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a registration"));
    }
    let old = self.saved.devices.iter().position(|known| known.device == device || known.alerts.token == token);
    let old = old.map(|at| self.saved.devices.remove(at));
    // A lease is kept only while everything it was put with is the same.
    let same = old.as_ref().is_some_and(|old| old.environment == environment && old.tag == tag);
    let alerts = old.as_ref().filter(|old| same && old.alerts.token == token).map(|old| old.alerts.clone());
    let watched = old.as_ref().and_then(|old| old.activity.clone()).filter(|old| same && Some(&old.token) == activity.as_ref());
    let told = old.as_ref().filter(|_| watched.is_some()).and_then(|old| old.told);
    if let Some(old) = old {
      let kept = [alerts.as_ref().map(|lease| &lease.id), watched.as_ref().map(|lease| &lease.id)];
      for lease in [Some(old.alerts), old.activity].into_iter().flatten() {
        if !kept.contains(&Some(&lease.id)) {
          self.forget_lease(lease.id);
        }
      }
    }
    let alerts = match alerts {
      Some(lease) => lease,
      None => Lease { id: random()?, token, put: 0 },
    };
    let activity = match (watched, activity) {
      (Some(lease), _) => Some(lease),
      (None, Some(token)) => Some(Lease { id: random()?, token, put: 0 }),
      (None, None) => None,
    };
    self.saved.devices.push(Device { device, environment, tag, seen: now, alerts, activity, told });
    while self.saved.devices.len() > DEVICES {
      let oldest = self.saved.devices.iter().enumerate().min_by_key(|(_, device)| device.seen).map(|(at, _)| at);
      let Some(oldest) = oldest else { break };
      self.remove(oldest);
    }
    self.save()
  }

  /// Drops a phone's registration.
  pub fn revoke(&mut self, device: &str) -> io::Result<()> {
    if let Some(at) = self.saved.devices.iter().position(|known| known.device == device) {
      self.remove(at);
    }
    self.save()
  }

  /// Drops every registration, when the pairing secret is replaced.
  pub fn revoke_all(&mut self) -> io::Result<()> {
    // Without a registration there is nothing to write: a computer that never used push gets no file.
    if self.saved.devices.is_empty() && self.saved.events.is_empty() {
      return Ok(());
    }
    while !self.saved.devices.is_empty() {
      self.remove(0);
    }
    self.saved.events.clear();
    self.save()
  }

  /// Where the event of a tapped notification leads.
  pub fn target(&self, event: &str) -> Option<Target> {
    let found = self.saved.events.iter().find(|known| known.id == event)?;
    Some(Target { thread: found.thread.clone(), request: found.request.clone(), waits: found.waits })
  }

  /// Whether there is nobody to tell and nothing left to do.
  pub fn is_idle(&self) -> bool {
    self.saved.devices.is_empty() && self.saved.revoking.is_empty()
  }

  /// Forgets how the conversations stood, so that the next look only records: nobody was to be told meanwhile.
  pub fn pause(&mut self) {
    self.records = None;
  }

  /// Why the last delivery failed, if the latest one did.
  pub fn problem(&self) -> Option<&str> {
    self.problem.as_deref()
  }

  /// Removes a phone with everything that waits for it.
  fn remove(&mut self, at: usize) {
    let device = self.saved.devices.remove(at);
    for lease in [Some(device.alerts), device.activity].into_iter().flatten() {
      self.forget_lease(lease.id);
    }
  }

  /// Has the sender forget a lease, and drops what waited under it.
  fn forget_lease(&mut self, lease: String) {
    self.outbox.retain(|(waiting, _)| *waiting != lease);
    if !self.saved.revoking.contains(&lease) {
      self.saved.revoking.push(lease);
    }
  }

  /// Writes the file, readable by the user alone since it holds delivery tokens.
  fn save(&self) -> io::Result<()> {
    let value = serde_json::to_value(&self.saved).map_err(io::Error::other)?;
    ws_storage::write_json(&self.path, &value)?;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
  }
}

// Deciding what to tell.
impl Hub {
  /// Takes in how the conversations stand. The first look only records; later ones queue an alert for every request that newly
  /// waits and every piece of work that ended unseen, and keep the Live Activities current.
  pub fn observe(&mut self, work: &[Work], now: u64) {
    let primed = self.records.is_some();
    let before = self.records.take().unwrap_or_default();
    let mut next = BTreeMap::new();
    let mut happened = Vec::new();
    let (mut working, mut waiting_count) = (0u32, 0u32);
    for conversation in work {
      let old = before.get(&conversation.thread);
      let waiting: BTreeSet<String> = conversation.waiting.iter().cloned().collect();
      let finished = conversation.unseen && !conversation.working && waiting.is_empty();
      for request in waiting.iter().filter(|request| old.is_none_or(|old| !old.waiting.contains(*request))) {
        happened.push((conversation.thread.clone(), Some(request.clone()), request.clone()));
      }
      if finished && !old.is_some_and(|old| old.finished) {
        happened.push((conversation.thread.clone(), None, format!("finished:{}", conversation.updated)));
      }
      waiting_count += waiting.len() as u32;
      working += u32::from(conversation.working && waiting.is_empty());
      next.insert(conversation.thread.clone(), Record { waiting, finished });
    }
    self.records = Some(next);
    if primed && !happened.is_empty() {
      for (thread, request, what) in happened {
        self.alert(thread, request, &what, now);
      }
      // A tap after a restart still has to find its conversation; failing to write it is reported by the next registration.
      if let Err(error) = self.save() {
        self.problem = Some(error.to_string());
      }
    }
    self.update_activities(working, waiting_count, now);
  }

  /// Queues one event for every phone and remembers where it leads.
  fn alert(&mut self, thread: String, request: Option<String>, what: &str, now: u64) {
    let kind = if request.is_some() { Kind::Waiting } else { Kind::Finished };
    for device in &self.saved.devices {
      let event = event_id(&device.tag, &thread, what);
      self.saved.events.retain(|known| known.id != event);
      self.saved.events.push_back(Event { id: event.clone(), thread: thread.clone(), request: request.clone(), waits: request.is_some() });
      self.outbox.push((device.alerts.id.clone(), Message::Alert { event, kind, expires: now + ALERT_TTL }));
    }
    while self.saved.events.len() > EVENTS {
      self.saved.events.pop_front();
    }
  }

  /// Queues the newest state for every Live Activity that shows another one or is due to be told it is still right.
  fn update_activities(&mut self, working: u32, waiting: u32, now: u64) {
    let active = working + waiting > 0;
    for device in &mut self.saved.devices {
      let Some(lease) = &device.activity else { continue };
      let changed = device.told.is_none_or(|(a, b, _)| (a, b) != (working, waiting));
      let due = active && device.told.is_some_and(|(.., at)| now.saturating_sub(at) >= HEARTBEAT);
      if !changed && !due {
        continue;
      }
      // Only the newest state is of use.
      self.outbox.retain(|(waiting, _)| *waiting != lease.id);
      let message = Message::Activity { working, waiting, at: now, end: !active, urgent: changed };
      self.outbox.push((lease.id.clone(), message));
      device.told = Some((working, waiting, now));
    }
  }
}

// Talking to the sender.
impl Hub {
  /// What to ask of the sender now: leases to forget, leases to put or renew, then what can be delivered under current ones.
  pub fn jobs(&mut self, now: u64) -> Vec<Job> {
    // Phones not heard of for long and alerts that are old news are dropped even while the sender is away.
    while let Some(at) = self.saved.devices.iter().position(|device| now.saturating_sub(device.seen) > DEVICE_TTL) {
      self.remove(at);
    }
    self.outbox.retain(|(_, message)| !matches!(message, Message::Alert { expires, .. } if *expires <= now));
    if now < self.retry_at {
      return Vec::new();
    }
    let mut jobs: Vec<Job> = self.saved.revoking.iter().map(|lease| Job::Delete { lease: lease.clone() }).collect();
    let mut current = BTreeSet::new();
    for device in &self.saved.devices {
      let leases = [(Some(&device.alerts), false), (device.activity.as_ref(), true)];
      for (lease, activity) in leases.into_iter().filter_map(|(lease, activity)| Some((lease?, activity))) {
        if lease.put > 0 {
          current.insert(lease.id.clone());
        }
        if lease.put == 0 || now.saturating_sub(lease.put) >= LEASE_RENEWAL {
          let request =
            LeaseRequest { token: lease.token.clone(), environment: device.environment, tag: device.tag.clone(), activity, ttl: LEASE_TTL };
          jobs.push(Job::Put { lease: lease.id.clone(), request });
        }
      }
    }
    let sends = self.outbox.iter().filter(|(lease, _)| current.contains(lease));
    jobs.extend(sends.map(|(lease, message)| Job::Send { lease: lease.clone(), message: message.clone() }));
    jobs
  }

  /// Takes in how a job went.
  pub fn done(&mut self, job: &Job, result: Result<(), Failure>, now: u64) -> io::Result<()> {
    let mut changed = false;
    match result {
      Ok(()) => {
        self.problem = None;
        match job {
          Job::Delete { lease } => {
            self.saved.revoking.retain(|known| known != lease);
            changed = true;
          }
          Job::Put { lease, .. } => changed = self.with_lease(lease, |known| known.put = now),
          Job::Send { lease, message } => {
            self.outbox.retain(|(known, waiting)| known != lease || waiting != message);
            // An ended activity takes no more updates.
            if matches!(message, Message::Activity { end: true, .. }) {
              let ended = self.saved.devices.iter_mut().find(|device| device.activity.as_ref().is_some_and(|known| known.id == *lease));
              if let Some(device) = ended {
                device.activity = None;
                self.forget_lease(lease.clone());
                changed = true;
              }
            }
          }
        }
      }
      Err(Failure::Gone) => {
        let (Job::Put { lease, .. } | Job::Delete { lease } | Job::Send { lease, .. }) = job;
        if let Some(at) = self.saved.devices.iter().position(|device| device.alerts.id == *lease) {
          self.remove(at);
        } else if let Some(device) = self.saved.devices.iter_mut().find(|device| device.activity.as_ref().is_some_and(|known| known.id == *lease)) {
          device.activity = None;
          self.forget_lease(lease.clone());
        }
        self.saved.revoking.retain(|known| known != lease);
        changed = true;
      }
      Err(Failure::Unknown) => match job {
        // Put again, after which what waits is sent.
        Job::Put { lease, .. } | Job::Send { lease, .. } => changed = self.with_lease(lease, |known| known.put = 0),
        Job::Delete { lease } => {
          self.saved.revoking.retain(|known| known != lease);
          changed = true;
        }
      },
      Err(Failure::Refused(reason)) => {
        self.problem = Some(reason);
        self.retry_at = now + RETRY_PAUSE;
        // Asking again changes nothing; leases are kept to be tried again later.
        if let Job::Send { lease, message } = job {
          self.outbox.retain(|(known, waiting)| known != lease || waiting != message);
        }
      }
      Err(Failure::Temporary(reason)) => {
        self.problem = Some(reason);
        self.retry_at = now + RETRY_PAUSE;
      }
    }
    if changed {
      self.save()?;
    }
    Ok(())
  }

  /// Changes the lease of this id; false when there is none any more.
  fn with_lease(&mut self, id: &str, change: impl FnOnce(&mut Lease)) -> bool {
    let found = self.saved.devices.iter_mut().flat_map(|device| [Some(&mut device.alerts), device.activity.as_mut()]).flatten();
    match found.into_iter().find(|lease| lease.id == id) {
      Some(lease) => {
        change(lease);
        true
      }
      None => false,
    }
  }
}

/// A name nobody can guess, which makes a lease usable only by who made it.
fn random() -> io::Result<String> {
  let mut bytes = [0; 16];
  SystemRandom::new().fill(&mut bytes).map_err(|_| io::Error::other("no random numbers"))?;
  Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
