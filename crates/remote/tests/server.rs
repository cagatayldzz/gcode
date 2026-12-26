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
  sync::Arc,
};
use ws_remote::{pairing_link, Identity, Method, Server};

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
    let mut line = String::new();
    self.0.read_line(&mut line).unwrap();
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
