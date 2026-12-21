//! Checks the signature, the requests to R2 (against a server on this computer) and when a backup is uploaded.

use std::{
  io::{BufRead, BufReader, Read, Write},
  net::TcpListener,
};
use ws_hosting::r2::{amz_date, download, mirror, upload, R2Config, Signer};
use ws_hosting::MemoryStore;

/// A choice that passes the checks.
fn config() -> R2Config {
  R2Config { account_id: "abc123".into(), bucket: "backups".into(), access_key_id: "KEY".into(), ..R2Config::default() }
}

/// Answers one request with `status` and `body`, and hands back the request's head and body.
fn serve(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let endpoint = format!("http://{}", listener.local_addr().unwrap());
  let served = std::thread::spawn(move || {
    let (stream, _) = listener.accept().unwrap();
    let mut reader = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0);
    loop {
      let mut line = String::new();
      reader.read_line(&mut line).unwrap();
      if line == "\r\n" {
        break;
      }
      if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
        length = value.trim().parse().unwrap();
      }
      head.push_str(&line);
    }
    let mut received = vec![0; length];
    reader.read_exact(&mut received).unwrap();
    write!(reader.get_mut(), "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    (head, received)
  });
  (endpoint, served)
}

/// The "GET Object" example of the AWS Signature Version 4 documentation.
#[test]
fn the_signature_matches_the_published_example() {
  let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
  let headers = [
    ("host", "examplebucket.s3.amazonaws.com".to_owned()),
    ("range", "bytes=0-9".to_owned()),
    ("x-amz-content-sha256", empty.to_owned()),
    ("x-amz-date", "20130524T000000Z".to_owned()),
  ];
  let signer = Signer { access_key_id: "AKIAIOSFODNN7EXAMPLE", secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", region: "us-east-1" };
  let header = signer.authorization("GET", "/test.txt", &headers, empty, "20130524T000000Z");
  assert!(header.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{header}");
  assert_eq!(amz_date(1_369_353_600), "20130524T000000Z");
  assert_eq!(amz_date(951_868_799), "20000229T235959Z");
}

#[test]
fn an_upload_is_a_signed_put_and_a_download_returns_the_bytes() {
  let (endpoint, served) = serve("200 OK", "");
  upload(&config(), "secret", &endpoint, b"archive", 0).unwrap();
  let (head, body) = served.join().unwrap();
  assert!(head.starts_with("PUT /backups/") && head.contains("-latest-backup HTTP/1.1"), "{head}");
  assert!(head.to_lowercase().contains("authorization: aws4-hmac-sha256 credential=key/19700101/auto/s3/aws4_request"), "{head}");
  assert!(!head.contains("secret"), "the secret itself is never sent");
  assert_eq!(body, b"archive");

  let (endpoint, served) = serve("200 OK", "archive");
  assert_eq!(download(&config(), "secret", &endpoint, 0).unwrap(), b"archive");
  served.join().unwrap();

  let (endpoint, served) = serve("403 Forbidden", "");
  assert!(download(&config(), "secret", &endpoint, 0).unwrap_err().contains("refused the key"));
  served.join().unwrap();
}

#[test]
fn values_that_would_change_the_address_are_refused() {
  for wrong in [
    R2Config { account_id: "evil.example/".into(), ..config() },
    R2Config { bucket: "a/b".into(), ..config() },
    R2Config { access_key_id: String::new(), ..config() },
  ] {
    assert!(wrong.check().is_err(), "{wrong:?}");
  }
  assert!(upload(&config(), "secret", "http://example.com", b"", 0).is_err(), "plain http leaves this computer");
}

/// Nothing happens until R2 is set up, a file that is there is not sent again, and a failure is recorded and waits.
#[test]
fn a_backup_is_uploaded_only_when_due() {
  let data = tempfile::tempdir().unwrap();
  let store = MemoryStore::default();
  assert!(mirror(data.path(), &store, Some("backup"), 10, true).is_none(), "not set up");
  R2Config { uploaded: Some("sent".into()), ..config() }.save(data.path()).unwrap();
  assert!(mirror(data.path(), &store, Some("sent"), 10, false).is_none());
  assert!(mirror(data.path(), &store, None, 10, false).is_none());
  // The file does not exist, so this try fails without the network.
  assert!(mirror(data.path(), &store, Some("missing"), 10, false).unwrap().is_err());
  let saved = R2Config::load(data.path()).unwrap();
  assert_eq!((saved.attempted_at, saved.error.is_some(), saved.uploaded.as_deref()), (Some(10), true, Some("sent")));
  assert!(mirror(data.path(), &store, Some("missing"), 20, false).is_none(), "the next try waits");
  assert!(mirror(data.path(), &store, Some("missing"), 20, true).is_some(), "the button does not");
}
