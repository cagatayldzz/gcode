//! The setup of R2 from one token, against a server on this computer.

use std::{
  io::{BufRead, BufReader, Read, Write},
  net::TcpListener,
};
use ws_hosting::cloudflare::{looks_like_token, r2_secret, token_page, Cloudflare};

/// Answers one request per entry and hands back the request lines.
fn serve(answers: &'static [(&'static str, &'static str)]) -> (String, std::thread::JoinHandle<Vec<String>>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let served = std::thread::spawn(move || {
    answers
      .iter()
      .map(|(status, body)| {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let (mut first, mut length) = (String::new(), 0);
        loop {
          let mut line = String::new();
          reader.read_line(&mut line).unwrap();
          if line == "\r\n" {
            break;
          }
          if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
          }
          if first.is_empty() {
            first = line.trim().to_owned();
          }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        write!(reader.get_mut(), "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        first
      })
      .collect()
  });
  (base, served)
}

#[test]
fn a_token_is_verified_and_a_missing_bucket_is_made() {
  let (base, served) = serve(&[
    ("200 OK", r#"{"result":{"id":"tok","status":"active"}}"#),
    ("200 OK", r#"{"result":[{"id":"acc","name":"Mine"}]}"#),
    ("404 Not Found", "{}"),
    ("200 OK", "{}"),
  ]);
  let cloudflare = Cloudflare { base: &base, token: "secret" };
  assert_eq!(cloudflare.verify().unwrap(), "tok");
  assert_eq!(cloudflare.accounts().unwrap()[0].id, "acc");
  assert!(cloudflare.ensure_bucket("acc", "backups").unwrap(), "made");
  let requests = served.join().unwrap();
  assert!(requests[3].starts_with("POST /accounts/acc/r2/buckets "), "{requests:?}");
}

#[test]
fn a_refused_token_says_which_permissions_it_needs() {
  let (base, served) = serve(&[("403 Forbidden", "{}")]);
  let error = Cloudflare { base: &base, token: "secret" }.ensure_bucket("acc", "backups").unwrap_err();
  assert!(error.contains("Workers R2 Storage"), "{error}");
  served.join().unwrap();
}

#[test]
fn the_token_page_and_the_keys_follow_from_their_inputs() {
  let page = token_page("App backups");
  assert!(page.contains("permissionGroupKeys=%5B%7B%22key%22%3A%22workers_r2%22") && page.ends_with("name=App%20backups"), "{page}");
  assert_eq!(r2_secret("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  assert!(looks_like_token("Ab1_-Ab1_-Ab1_-Ab1_-Ab1_-Ab1_-Ab1_-Ab1_-"));
  assert!(!looks_like_token("a sentence that happens to be on the clipboard"));
}
