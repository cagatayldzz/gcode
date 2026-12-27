//! A paired client is answered over TLS; one without the secret is not.

use rustls::{
  client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
  crypto::{aws_lc_rs::default_provider, verify_tls13_signature},
  pki_types::{CertificateDer, ServerName, UnixTime},
  ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned,
};
use serde_json::{json, Value};
use std::{
  io::{BufRead as _, BufReader, Write as _},
  net::TcpStream,
  sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
  },
};
use ws_remote::{pairing_link, Identity, Method, Server, Signal, CAPABILITIES};

/// The handshakes of old and new peers, which the mobile app's tests read too.
const HANDSHAKES: &str = include_str!("fixtures/handshake.json");

/// Conversations and the change between them, which the mobile app's tests read too.
const WIRE: &str = include_str!("fixtures/wire.json");

/// Accepts the test server's self-signed certificate. The phone compares its fingerprint instead.
#[derive(Debug)]
struct AnyCertificate;

// The checks a TLS client asks for.
impl ServerCertVerifier for AnyCertificate {
  /// Accepts the certificate.
  fn verify_server_cert(
    &self,
    _: &CertificateDer<'_>,
    _: &[CertificateDer<'_>],
    _: &ServerName<'_>,
    _: &[u8],
    _: UnixTime,
  ) -> Result<ServerCertVerified, rustls::Error> {
    Ok(ServerCertVerified::assertion())
  }

  /// TLS 1.2 is not used by the test.
  fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
    Err(rustls::Error::General("TLS 1.3 expected".into()))
  }

  /// Checks that the server holds the certificate's key.
  fn verify_tls13_signature(
    &self,
    message: &[u8],
    certificate: &CertificateDer<'_>,
    signature: &DigitallySignedStruct,
  ) -> Result<HandshakeSignatureValid, rustls::Error> {
    verify_tls13_signature(message, certificate, signature, &default_provider().signature_verification_algorithms)
  }

  /// The schemes the provider knows.
  fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
    default_provider().signature_verification_algorithms.supported_schemes()
  }
}

/// A connected client.
struct Client(BufReader<StreamOwned<ClientConnection, TcpStream>>);

// Talking to the server.
impl Client {
  /// Connects to the server on this machine.
  fn connect(port: u16) -> Self {
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
      .with_safe_default_protocol_versions()
      .unwrap()
      .dangerous()
      .with_custom_certificate_verifier(Arc::new(AnyCertificate))
      .with_no_client_auth();
    let session = ClientConnection::new(Arc::new(config), ServerName::try_from("localhost").unwrap()).unwrap();
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    Self(BufReader::new(StreamOwned::new(session, stream)))
  }

  /// Sends one request and reads its answer.
  fn ask(&mut self, request: Value) -> Value {
    writeln!(self.0.get_mut(), "{request}").unwrap();
    self.0.get_mut().flush().unwrap();
    self.read()
  }

  /// Reads the next line, which is null once the server has closed.
  fn read(&mut self) -> Value {
    let mut line = String::new();
    let _ = self.0.read_line(&mut line);
    serde_json::from_str(&line).unwrap_or(Value::Null)
  }
}

/// Starts a server on a free port that answers an overview with one value and refuses everything else.
fn server(identity: &Identity) -> Server {
  Server::start(identity, "Test".into(), |call| {
    let answer = match call.method {
      Method::Overview => Ok(json!({ "threads": [] })),
      _ => Err("No.".to_string()),
    };
    let _ = call.reply.send(answer);
  })
  .unwrap()
}

/// The paired client is served, and an answer it already has is not sent again.
#[test]
fn serves_a_paired_client() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let mut client = Client::connect(server.port());
  let hello = client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  assert_eq!(hello["ok"]["name"], "Test");
  let first = client.ask(json!({ "id": 2, "method": "overview" }));
  assert_eq!(first["ok"]["threads"], json!([]));
  let again = client.ask(json!({ "id": 3, "method": "overview", "known": first["revision"] }));
  assert_eq!(again, json!({ "id": 3, "unchanged": true }));
  assert_eq!(client.ask(json!({ "id": 4, "method": "stop", "thread": "a" }))["error"], "No.");
  assert!(client.ask(json!({ "id": 5, "method": "shell" }))["error"].is_string());
}

/// Every phone of the shared fixtures is served or turned away as written there, and one turned away reaches nothing.
#[test]
fn answers_old_and_new_phones() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let fixtures: Value = serde_json::from_str(HANDSHAKES).unwrap();
  let current = &fixtures["hosts"][0]["answer"];
  for phone in fixtures["phones"].as_array().unwrap() {
    let case = &phone["case"];
    let mut hello = phone["hello"].clone();
    hello["token"] = json!(identity.token);
    let mut client = Client::connect(server.port());
    let answer = client.ask(hello);
    if phone["accepted"] == true {
      // The answer is the one the mobile app is tested to read.
      assert_eq!(&answer, current, "{case}");
    } else {
      assert_eq!(answer["code"], "incompatible", "{case}");
      let mut rest = String::new();
      assert!(matches!(client.0.read_line(&mut rest), Ok(0) | Err(_)), "{case}");
    }
  }
}

/// Every listed capability is a method the computer reads, so that nothing is offered that would not be understood.
#[test]
fn lists_only_known_methods() {
  let fields =
    json!({ "thread": "a", "text": "b", "project": "c", "request": "d", "decision": "allow", "answers": [], "path": "e", "terminal": "f" });
  for capability in CAPABILITIES {
    let mut request = fields.clone();
    request["method"] = json!(capability);
    assert!(serde_json::from_value::<Method>(request).is_ok(), "{capability}");
  }
}

/// A wrong secret is refused and the connection ends.
#[test]
fn refuses_a_wrong_secret() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let mut client = Client::connect(server.port());
  assert_eq!(client.ask(json!({ "id": 1, "method": "hello", "token": "guess" }))["code"], "unpaired");
  let mut rest = String::new();
  assert!(matches!(client.0.read_line(&mut rest), Ok(0) | Err(_)));
}

/// The saved identity is read back, is private, and a new secret changes the link but not the pinned certificate.
#[test]
fn keeps_the_identity() {
  let folder = tempfile::tempdir().unwrap();
  let path = folder.path().join("remote.json");
  let mut identity = Identity::load_or_create(&path, 7).unwrap();
  assert_eq!(Identity::load_or_create(&path, 9).unwrap().token, identity.token);
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
  }
  let (pin, link) = (identity.fingerprint(), pairing_link(&identity, &["host".into()]));
  identity.renew_token().unwrap();
  assert_eq!(identity.fingerprint(), pin);
  assert_ne!(pairing_link(&identity, &["host".into()]), link);
}

/// A computer with one conversation that the test changes.
#[derive(Clone)]
struct Conversation {
  detail: Arc<Mutex<Value>>,
  /// The signal of the latest watch.
  signal: Arc<Mutex<Option<Signal>>>,
  /// How often the conversation was read.
  reads: Arc<AtomicUsize>,
}

// Serving and changing it.
impl Conversation {
  /// A conversation with one message and the start of a reply.
  fn new() -> Self {
    let detail = json!({ "items": [{ "position": 0, "text": "hi" }], "earlier": 0, "writing": "Hel", "queued": [], "working": true });
    Self { detail: Arc::new(Mutex::new(detail)), signal: Arc::default(), reads: Arc::default() }
  }

  /// Starts a server that answers with the conversation.
  fn serve(&self, identity: &Identity) -> Server {
    let conversation = self.clone();
    Server::start(identity, "Test".into(), move |call| {
      conversation.reads.fetch_add(1, Ordering::SeqCst);
      if let Some(signal) = call.changes {
        *conversation.signal.lock().unwrap() = Some(signal);
      }
      let _ = call.reply.send(Ok(conversation.detail.lock().unwrap().clone()));
    })
    .unwrap()
  }

  /// Edits the conversation and tells the watching connection.
  fn change(&self, edit: impl FnOnce(&mut Value)) {
    edit(&mut self.detail.lock().unwrap());
    self.signal.lock().unwrap().as_ref().unwrap().raise();
  }
}

/// A paired client that watches the conversation, with the first answer.
fn watching(server: &Server, identity: &Identity, known: Value) -> (Client, Value) {
  let mut client = Client::connect(server.port());
  let hello = client.ask(json!({ "id": 1, "method": "hello", "token": identity.token, "version": 1 }));
  assert!(hello["ok"]["capabilities"].as_array().unwrap().contains(&json!("watch")));
  let first = client.ask(json!({ "id": 2, "method": "watch", "thread": "a", "known": known }));
  (client, first)
}

/// Only what differs is sent, in order, each change starting where the one before ended, and nothing is read while nothing is
/// signalled.
#[test]
fn sends_changes_to_a_watching_phone() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (mut client, first) = watching(&server, &identity, Value::Null);
  assert_eq!(first["ok"]["writing"], "Hel");

  conversation.change(|detail| detail["writing"] = json!("Hello"));
  let grown = client.read()["change"].clone();
  assert_eq!(grown["from"], first["revision"]);
  assert_eq!(grown["writing"], json!({ "append": "lo" }));
  assert!(grown.get("items").is_none() && grown.get("queued").is_none());

  // The reply is finished: it becomes an entry, and a message waits for the next turn.
  conversation.change(|detail| {
    detail["writing"] = json!("");
    detail["items"].as_array_mut().unwrap().push(json!({ "position": 1, "text": "Hello" }));
    detail["queued"] = json!(["next"]);
  });
  let finished = client.read()["change"].clone();
  assert_eq!(finished["from"], grown["cursor"]);
  assert_eq!(finished["writing"], json!({ "set": "" }));
  assert_eq!(finished["items"], json!([{ "position": 1, "text": "Hello" }]));
  assert_eq!((&finished["earlier"], &finished["total"]), (&json!(0), &json!(2)));
  assert_eq!(finished["queued"], json!(["next"]));

  // An entry taken back is told by the number that remain.
  conversation.change(|detail| {
    detail["items"].as_array_mut().unwrap().pop();
  });
  let shorter = client.read()["change"].clone();
  assert_eq!((&shorter["items"], &shorter["total"]), (&json!([]), &json!(1)));

  // A signal without a difference sends nothing: the next line is that of the next difference.
  conversation.change(|_| {});
  std::thread::sleep(std::time::Duration::from_millis(300));
  conversation.change(|detail| detail["working"] = json!(false));
  assert_eq!(client.read()["change"]["from"], shorter["cursor"]);

  let reads = conversation.reads.load(Ordering::SeqCst);
  std::thread::sleep(std::time::Duration::from_millis(500));
  assert_eq!(conversation.reads.load(Ordering::SeqCst), reads);
}

/// The change between the two conversations of the shared fixtures is the one the mobile app is tested to apply.
#[test]
fn sends_the_change_the_phone_reads() {
  let identity = Identity::generate(0).unwrap();
  let fixtures: Value = serde_json::from_str(WIRE).unwrap();
  let conversation = Conversation::new();
  *conversation.detail.lock().unwrap() = fixtures["thread"].clone();
  let server = conversation.serve(&identity);
  let (mut client, _) = watching(&server, &identity, Value::Null);
  conversation.change(|detail| *detail = fixtures["later"].clone());
  let mut change = client.read()["change"].clone();
  let fields = change.as_object_mut().unwrap();
  assert!(fields.remove("from").is_some() && fields.remove("cursor").is_some());
  assert_eq!(change, fixtures["change"]);
}

/// A phone that comes back with its cursor is sent the conversation only when it changed while it was away.
#[test]
fn resumes_from_a_cursor() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (client, first) = watching(&server, &identity, Value::Null);
  drop(client);

  let (client, again) = watching(&server, &identity, first["revision"].clone());
  assert_eq!(again, json!({ "id": 2, "unchanged": true }));
  drop(client);

  conversation.detail.lock().unwrap()["writing"] = json!("Hello, world");
  let (mut client, fresh) = watching(&server, &identity, first["revision"].clone());
  assert_eq!(fresh["ok"]["writing"], "Hello, world");
  conversation.change(|detail| detail["writing"] = json!("Hello, world!"));
  let change = client.read()["change"].clone();
  assert_eq!((&change["from"], &change["writing"]), (&fresh["revision"], &json!({ "append": "!" })));
}

/// The connection ends when the application stops observing, so that the phone subscribes again.
#[test]
fn ends_a_watch_that_is_no_longer_observed() {
  let identity = Identity::generate(0).unwrap();
  let conversation = Conversation::new();
  let server = conversation.serve(&identity);
  let (mut client, _) = watching(&server, &identity, Value::Null);
  let signal = conversation.signal.lock().unwrap().take().unwrap();
  let connection = signal.watching();
  drop(signal);
  assert_eq!(client.read(), Value::Null);
  // Told to the application too, which then drops what it observed with.
  for _ in 0..100 {
    if connection.strong_count() == 0 {
      break;
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
  }
  assert_eq!(connection.strong_count(), 0);
}
