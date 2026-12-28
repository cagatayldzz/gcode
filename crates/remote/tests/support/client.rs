//! A client of the server's tests: TLS that accepts the test certificate, and one JSON object per line.

#![allow(dead_code)]

use rustls::{
  client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
  crypto::{aws_lc_rs::default_provider, verify_tls13_signature},
  pki_types::{CertificateDer, ServerName, UnixTime},
  ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned,
};
use serde_json::Value;
use std::{
  io::{BufRead as _, BufReader, Write as _},
  net::TcpStream,
  sync::Arc,
};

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
pub struct Client(BufReader<StreamOwned<ClientConnection, TcpStream>>);

// Talking to the server.
impl Client {
  /// Connects to the server on this machine.
  pub fn connect(port: u16) -> Self {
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

  /// Sends one request without waiting for its answer.
  pub fn send(&mut self, request: Value) {
    writeln!(self.0.get_mut(), "{request}").unwrap();
    self.0.get_mut().flush().unwrap();
  }

  /// Sends one request and reads its answer.
  pub fn ask(&mut self, request: Value) -> Value {
    self.send(request);
    self.read()
  }

  /// Reads the next line, which is null once the server has closed.
  pub fn read(&mut self) -> Value {
    let mut line = String::new();
    let _ = self.0.read_line(&mut line);
    serde_json::from_str(&line).unwrap_or(Value::Null)
  }

  /// Reads the next line of a tunnel as it is, empty once it is closed.
  pub fn line(&mut self) -> String {
    let mut line = String::new();
    let _ = self.0.read_line(&mut line);
    line
  }

  /// Sends bytes through a tunnel.
  pub fn write(&mut self, bytes: &[u8]) {
    self.0.get_mut().write_all(bytes).unwrap();
    self.0.get_mut().flush().unwrap();
  }
}
