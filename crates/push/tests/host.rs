//! What the computer registers, decides to tell and asks of its sender.

use ws_push::{event_id, Environment, Failure, Hub, Job, Kind, Message, Registration, Work};

/// A phone's registration.
fn phone(device: &str, token: &str, activity: Option<&str>) -> Registration {
  Registration {
    device: device.into(),
    token: token.into(),
    environment: Environment::Sandbox,
    tag: format!("tag-{device}"),
    activity: activity.map(Into::into),
  }
}

/// A conversation that runs, or waits for the named requests.
fn work(waiting: &[&str], working: bool, unseen: bool) -> Work {
  Work { thread: "thread-1".into(), waiting: waiting.iter().map(|id| id.to_string()).collect(), unseen, working, updated: 7 }
}

/// Runs every job successfully and returns them.
fn settle(hub: &mut Hub, now: u64) -> Vec<Job> {
  let mut done = Vec::new();
  loop {
    let jobs = hub.jobs(now);
    if jobs.is_empty() {
      return done;
    }
    for job in jobs {
      hub.done(&job, Ok(()), now).unwrap();
      done.push(job);
    }
  }
}

/// The alerts among the jobs.
fn alerts(jobs: &[Job]) -> Vec<(Kind, String)> {
  let alert = |job: &Job| match job {
    Job::Send { message: Message::Alert { kind, event, .. }, .. } => Some((*kind, event.clone())),
    _ => None,
  };
  jobs.iter().filter_map(alert).collect()
}

/// A request and the end of work are told once each, after a first look that tells nothing.
#[test]
fn tells_each_event_once_and_remembers_where_it_leads() {
  let folder = tempfile::tempdir().unwrap();
  let mut hub = Hub::load(&folder.path().join("devices.json"));
  hub.register(phone("a", "aa", None), 100).unwrap();
  hub.observe(&[work(&["old"], false, false)], 100);
  assert!(alerts(&settle(&mut hub, 100)).is_empty());
  hub.observe(&[work(&["old", "new"], false, false)], 101);
  let told = alerts(&settle(&mut hub, 101));
  assert_eq!(told, [(Kind::Waiting, event_id("tag-a", "thread-1", "new"))]);
  hub.observe(&[work(&["old", "new"], false, false)], 102);
  assert!(settle(&mut hub, 102).is_empty());
  hub.observe(&[work(&[], false, true)], 103);
  assert_eq!(alerts(&settle(&mut hub, 103)), [(Kind::Finished, event_id("tag-a", "thread-1", "finished:7"))]);
  // A restart keeps where the events lead.
  let hub = Hub::load(&folder.path().join("devices.json"));
  let target = hub.target(&told[0].1).unwrap();
  assert_eq!((target.thread.as_str(), target.request.as_deref(), target.waits), ("thread-1", Some("new"), true));
  assert!(hub.target("unknown").is_none());
}

/// The phone computes the same name of an event.
#[test]
fn names_events_as_the_phone_does() {
  assert_eq!(event_id("tag", "thread-1", "permission-1"), "c4fee26fc66437d3ebab01514fe2b194");
}

/// A new token takes the place of the old, and what was revoked is told nothing.
#[test]
fn rotates_and_revokes_tokens() {
  let folder = tempfile::tempdir().unwrap();
  let mut hub = Hub::load(&folder.path().join("devices.json"));
  hub.register(phone("a", "aa", None), 100).unwrap();
  hub.observe(&[], 100);
  let first = settle(&mut hub, 100);
  let Job::Put { lease: old, .. } = &first[0] else { panic!("{first:?}") };
  // The same registration again asks nothing of the sender.
  hub.register(phone("a", "aa", None), 101).unwrap();
  assert!(settle(&mut hub, 101).is_empty());
  hub.register(phone("a", "bb", None), 102).unwrap();
  let rotated = settle(&mut hub, 102);
  assert_eq!(rotated[0], Job::Delete { lease: old.clone() });
  assert!(matches!(&rotated[1], Job::Put { request, .. } if request.token == "bb"));
  hub.observe(&[work(&["new"], false, false)], 103);
  hub.revoke("a").unwrap();
  let after = settle(&mut hub, 103);
  assert!(alerts(&after).is_empty() && matches!(after[..], [Job::Delete { .. }]), "{after:?}");
  assert!(hub.is_idle());
}

/// A computer that never had a phone registered writes nothing.
#[test]
fn leaves_no_file_without_a_phone() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("devices.json");
  Hub::load(&path).revoke_all().unwrap();
  assert!(!path.exists());
}

/// While the sender is away alerts wait and then expire; a lease it lost is put again; a dead token is dropped.
#[test]
fn retries_until_stale() {
  let folder = tempfile::tempdir().unwrap();
  let mut hub = Hub::load(&folder.path().join("devices.json"));
  hub.register(phone("a", "aa", None), 100).unwrap();
  hub.observe(&[], 100);
  settle(&mut hub, 100);
  hub.observe(&[work(&["new"], false, false)], 101);
  let send = hub.jobs(101).remove(0);
  hub.done(&send, Err(Failure::Temporary("offline".into())), 101).unwrap();
  assert!(hub.jobs(102).is_empty(), "not asked again at once");
  assert_eq!(hub.problem(), Some("offline"));
  assert_eq!(hub.jobs(140), std::slice::from_ref(&send));
  hub.done(&send, Err(Failure::Unknown), 140).unwrap();
  assert!(matches!(hub.jobs(140)[..], [Job::Put { .. }]));
  assert!(alerts(&settle(&mut hub, 4000)).is_empty(), "an hour later it is stale");
  hub.observe(&[work(&["new", "newer"], false, false)], 4001);
  let send = hub.jobs(4001).remove(0);
  hub.done(&send, Err(Failure::Gone), 4001).unwrap();
  assert!(hub.is_idle());
}

/// A Live Activity is told the counts when they change and now and then, and ends with the work.
#[test]
fn keeps_an_activity_current_and_ends_it() {
  let folder = tempfile::tempdir().unwrap();
  let mut hub = Hub::load(&folder.path().join("devices.json"));
  hub.register(phone("a", "aa", Some("cc")), 100).unwrap();
  let states = |jobs: Vec<Job>| {
    let state = |job| match job {
      Job::Send { message: Message::Activity { working, waiting, end, urgent, .. }, .. } => Some((working, waiting, end, urgent)),
      _ => None,
    };
    jobs.into_iter().filter_map(state).collect::<Vec<_>>()
  };
  hub.observe(&[work(&[], true, false)], 100);
  assert_eq!(states(settle(&mut hub, 100)), [(1, 0, false, true)]);
  hub.observe(&[work(&[], true, false)], 110);
  assert!(states(settle(&mut hub, 110)).is_empty());
  hub.observe(&[work(&[], true, false)], 400);
  assert_eq!(states(settle(&mut hub, 400)), [(1, 0, false, false)]);
  hub.observe(&[work(&[], false, false)], 401);
  assert_eq!(states(settle(&mut hub, 401)), [(0, 0, true, true)]);
  hub.observe(&[work(&[], true, false)], 402);
  assert!(states(settle(&mut hub, 402)).is_empty());
}

/// A phone that stays away is dropped, and what is not a token is refused.
#[test]
fn bounds_what_it_keeps() {
  let folder = tempfile::tempdir().unwrap();
  let mut hub = Hub::load(&folder.path().join("devices.json"));
  assert!(hub.register(phone("a", "not hex", None), 100).is_err());
  hub.register(phone("a", "aa", None), 100).unwrap();
  let jobs = settle(&mut hub, 100 + 15 * 24 * 3600);
  assert!(matches!(jobs[..], [Job::Delete { .. }]), "{jobs:?}");
  assert!(hub.is_idle());
}
