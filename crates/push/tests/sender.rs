//! The sender: who may use it, what it delivers once and what it no longer delivers. Apple is stood in for.

use ring::{
  rand::SystemRandom,
  signature::{EcdsaKeyPair, KeyPair as _, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use std::{
  net::TcpListener,
  sync::{Arc, Mutex},
  thread,
};
use ws_push::{
  apns::{failure, Signer},
  sender::Delivery,
  server::Service,
  Config, Environment, Failure, Job, Kind, LeaseRequest, Link, Message,
};

/// A lease id as a computer makes them.
const LEASE: &str = "0123456789abcdef0123456789abcdef";

/// A lease request for a token.
fn lease(token: &str) -> LeaseRequest {
  LeaseRequest { token: token.into(), environment: Environment::Production, tag: "tag".into(), activity: false, ttl: 100 }
}

/// An alert that is good until the given time.
fn alert(event: &str, expires: u64) -> Message {
  Message::Alert { event: event.into(), kind: Kind::Waiting, expires }
}

/// What was delivered.
type Sent = Arc<Mutex<Vec<Delivery>>>;

/// What the next deliveries fail with, if anything.
type Failing = Arc<Mutex<Option<Failure>>>;

/// A service whose deliveries are collected, or fail with what is set.
fn service() -> (Arc<Service>, Sent, Failing) {
  let (sent, fails) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(None)));
  let (seen, failing) = (sent.clone(), fails.clone());
  let service = Service::new("key".into(), move |delivery: &Delivery, _| {
    if let Some(failure) = Clone::clone(&*failing.lock().unwrap()) {
      return Err(failure);
    }
    seen.lock().unwrap().push(delivery.clone());
    Ok(())
  });
  (Arc::new(service), sent, fails)
}

/// Asks with the right key.
fn ask(service: &Service, method: &str, suffix: &str, body: impl serde::Serialize, now: u64) -> u16 {
  let body = serde_json::to_vec(&body).unwrap();
  service.answer(method, &format!("/v1/leases/{LEASE}{suffix}"), "Bearer key", &body, now)
}

/// Each event is delivered once with nothing but its opaque id, and not after it expired or the lease lapsed.
#[test]
fn delivers_each_event_once() {
  let (service, sent, fails) = service();
  assert_eq!(service.answer("PUT", &format!("/v1/leases/{LEASE}"), "Bearer wrong", b"{}", 1), 401);
  assert_eq!(ask(&service, "POST", "/messages", alert("ab", 50), 1), 404);
  assert_eq!(ask(&service, "PUT", "", lease("aa"), 1), 200);
  *fails.lock().unwrap() = Some(Failure::Temporary("away".into()));
  assert_eq!(ask(&service, "POST", "/messages", alert("ab", 50), 2), 503);
  *fails.lock().unwrap() = None;
  assert_eq!(ask(&service, "POST", "/messages", alert("ab", 50), 3), 200);
  assert_eq!(ask(&service, "POST", "/messages", alert("ab", 50), 4), 200);
  assert_eq!(ask(&service, "POST", "/messages", alert("cd", 4), 5), 200);
  let sent = sent.lock().unwrap();
  assert_eq!(sent.len(), 1);
  let payload = serde_json::json!({
    "aps": { "alert": { "title": "Waiting for your answer", "body": "Open the app to see the conversation." }, "sound": "default" },
    "event": "ab",
    "host": "tag",
  });
  assert_eq!(sent[0].payload, payload);
  assert_eq!(sent[0].collapse.as_deref(), Some("ab"));
  assert_eq!(ask(&service, "POST", "/messages", alert("ef", 500), 200), 404);
}

/// A revoked lease receives nothing and cannot be brought back, and Apple's refusal of a token ends the lease.
#[test]
fn revocation_is_final() {
  let (service, sent, fails) = service();
  assert_eq!(ask(&service, "PUT", "", lease("aa"), 1), 200);
  assert_eq!(ask(&service, "DELETE", "", (), 2), 200);
  assert_eq!(ask(&service, "POST", "/messages", alert("ab", 50), 3), 410);
  assert_eq!(ask(&service, "PUT", "", lease("aa"), 4), 410);
  assert!(sent.lock().unwrap().is_empty());
  let other = "f".repeat(32);
  let put = serde_json::to_vec(&lease("aa")).unwrap();
  assert_eq!(service.answer("PUT", &format!("/v1/leases/{other}"), "Bearer key", &put, 5), 200);
  *fails.lock().unwrap() = Some(Failure::Gone);
  let message = serde_json::to_vec(&alert("ab", 50)).unwrap();
  assert_eq!(service.answer("POST", &format!("/v1/leases/{other}/messages"), "Bearer key", &message, 6), 410);
  assert_eq!(service.answer("PUT", &format!("/v1/leases/{other}"), "Bearer key", &put, 7), 410);
}

/// Activity updates that arrive late are dropped.
#[test]
fn orders_activity_updates() {
  let (service, sent, _) = service();
  let request = LeaseRequest { activity: true, ..lease("cc") };
  assert_eq!(ask(&service, "PUT", "", request, 1), 200);
  let state = |at, end| Message::Activity { working: 1, waiting: 0, at, end, urgent: true };
  assert_eq!(ask(&service, "POST", "/messages", state(10, false), 10), 200);
  assert_eq!(ask(&service, "POST", "/messages", state(9, false), 11), 200);
  assert_eq!(ask(&service, "POST", "/messages", state(12, true), 12), 200);
  let sent = sent.lock().unwrap();
  let events: Vec<_> = sent.iter().map(|delivery| delivery.payload["aps"]["event"].clone()).collect();
  assert_eq!(events, ["update", "end"]);
  assert_eq!(sent[0].payload["aps"]["stale-date"], 610);
}

/// The computer's client and the sender understand each other over HTTP.
#[test]
fn serves_the_computers_link() {
  let (service, sent, _) = service();
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let sender = format!("http://{}", listener.local_addr().unwrap());
  thread::spawn(move || service.serve(listener));
  let link = Link::new(Config { sender: sender.clone(), key: "key".into() });
  assert_eq!(link.run(&Job::Put { lease: LEASE.into(), request: lease("aa") }), Ok(()));
  assert_eq!(link.run(&Job::Send { lease: LEASE.into(), message: alert("ab", u64::MAX) }), Ok(()));
  assert_eq!(link.run(&Job::Delete { lease: LEASE.into() }), Ok(()));
  assert_eq!(link.run(&Job::Send { lease: LEASE.into(), message: alert("cd", u64::MAX) }), Err(Failure::Gone));
  assert_eq!(sent.lock().unwrap().len(), 1);
  let stranger = Link::new(Config { sender, key: "other".into() });
  assert!(matches!(stranger.run(&Job::Delete { lease: LEASE.into() }), Err(Failure::Refused(_))));
}

/// Apple's token is signed with the team's key, and its answers are read.
#[test]
fn signs_for_apple() {
  use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
  let random = SystemRandom::new();
  let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
  let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, document.as_ref(), &random).unwrap();
  let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", base64::engine::general_purpose::STANDARD.encode(document));
  let signer = Signer::new(&pem, "KEY".into(), "TEAM".into()).unwrap();
  let token = signer.token(1_000).unwrap();
  assert_eq!(signer.token(1_100).unwrap(), token);
  assert_ne!(signer.token(5_000).unwrap(), token);
  let (signed, signature) = token.rsplit_once('.').unwrap();
  let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, pair.public_key().as_ref());
  key.verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
  assert_eq!(failure(200, ""), Ok(()));
  assert_eq!(failure(400, r#"{"reason":"BadDeviceToken"}"#), Err(Failure::Gone));
  assert!(matches!(failure(403, ""), Err(Failure::Refused(_))));
}
