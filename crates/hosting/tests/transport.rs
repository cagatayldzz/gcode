//! Checks the transport policy for credentialed requests: https only (loopback http excepted), no credentials in the address, and
//! redirects that never carry a credential to another address.

use std::{
  io::{Read, Write},
  net::TcpListener,
  sync::mpsc,
  thread,
  time::Duration,
};
use ws_hosting::transport::{agent, check_endpoint, is_loopback_host, redirect_target, send};

#[test]
fn https_is_accepted_and_remote_http_is_refused() {
  assert!(check_endpoint("https://api.github.com/user").is_ok());
  assert!(check_endpoint("https://gitlab.example.com:8443/api/v4").is_ok());
  let error = check_endpoint("http://api.example.com/v1").unwrap_err();
  assert!(error.contains("plain http") && error.contains("api.example.com"), "{error}");
  // A private network address is not this computer.
  assert!(check_endpoint("http://192.168.1.20:11434/v1").is_err());
  assert!(check_endpoint("http://10.0.0.5/v1").is_err());
}

#[test]
fn loopback_http_is_the_explicit_exception() {
  for url in [
    "http://localhost:8080/v1",
    "http://127.0.0.1:1234/v1",
    "http://127.1.2.3/v1",
    "http://[::1]:8080/v1",
    "http://app.localhost/v1",
    "http://LOCALHOST/v1",
  ] {
    assert!(check_endpoint(url).is_ok(), "{url}");
  }
  assert!(is_loopback_host("[::1]") && is_loopback_host("localhost"));
  // Names that merely start like a loopback address are not one.
  for host in ["localhost.example.com", "127.0.0.1.example.com", "128.0.0.1", "127.0.0", "evil-localhost"] {
    assert!(!is_loopback_host(host), "{host}");
    assert!(check_endpoint(&format!("http://{host}/v1")).is_err(), "{host}");
  }
}

#[test]
fn invalid_schemes_and_addresses_are_refused() {
  for url in [
    "ftp://example.com/v1",
    "file:///etc/passwd",
    "javascript:alert(1)",
    "example.com/v1",
    "",
    "ws://example.com",
    "https://",
    "https://host:notaport/x",
    "https://[::1/x",
  ] {
    assert!(check_endpoint(url).is_err(), "{url:?}");
  }
}

#[test]
fn a_user_name_or_password_in_the_address_is_refused_without_echoing_it() {
  let error = check_endpoint("https://user:s3cretPassw0rd@example.com/v1").unwrap_err();
  assert!(error.contains("user name or password") && !error.contains("s3cretPassw0rd"), "{error}");
}

#[test]
fn a_bad_address_in_a_message_never_shows_its_query() {
  let error = check_endpoint("ftp-ish?token=abc123secret").unwrap_err();
  assert!(!error.contains("abc123secret"), "{error}");
}

#[test]
fn redirects_stay_on_the_same_origin() {
  assert_eq!(redirect_target("https://api.example.com/a/b", "/c").unwrap(), "https://api.example.com/c");
  assert_eq!(redirect_target("https://api.example.com/a/b", "c").unwrap(), "https://api.example.com/a/c");
  assert_eq!(redirect_target("https://api.example.com/a", "https://api.example.com/z").unwrap(), "https://api.example.com/z");
  assert_eq!(redirect_target("http://api.example.com/a", "https://api.example.com/a").unwrap(), "https://api.example.com/a");
  assert_eq!(redirect_target("http://localhost:3000/a", "/b").unwrap(), "http://localhost:3000/b");
  for location in
    ["https://evil.example.net/a", "//evil.example.net/a", "https://api.example.com:8443/a", "http://api.example.com/a", "ftp://api.example.com/a"]
  {
    assert!(redirect_target("https://api.example.com/a", location).is_err(), "{location}");
  }
  let error = redirect_target("https://api.example.com/a", "https://evil.example.net/a").unwrap_err();
  assert!(error.contains("evil.example.net") && error.contains("not sent"), "{error}");
}

/// A server on the loopback that answers each connection with `(status, extra headers)` and reports the request it got.
fn serve(answers: Vec<(u16, String)>) -> (String, mpsc::Receiver<String>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let url = format!("http://{}", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for (status, headers) in answers {
      let Ok((mut stream, _)) = listener.accept() else { return };
      let mut request = Vec::new();
      let mut buffer = [0u8; 4096];
      loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        request.extend_from_slice(&buffer[..read]);
        if read == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
          break;
        }
      }
      let _ = sender.send(String::from_utf8_lossy(&request).to_string());
      let body = "{}";
      let response = format!(
        "HTTP/1.1 {status} X\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
      );
      let _ = stream.write_all(response.as_bytes());
    }
  });
  (url, receiver)
}

#[test]
fn a_redirect_to_another_host_never_receives_the_credential() {
  let (other, other_requests) = serve(vec![(200, String::new())]);
  // A different port is a different origin, like a different host.
  let (first, first_requests) = serve(vec![(302, format!("Location: {other}/stolen\r\n"))]);
  let headers = [("PRIVATE-TOKEN", "glpat-test".to_owned())];
  let error = send(&agent(Duration::from_secs(5)), "GET", &format!("{first}/api"), &headers, None).unwrap_err();
  assert!(error.contains("different address") && error.contains("not sent"), "{error}");
  assert!(first_requests.recv().unwrap().to_ascii_lowercase().contains("private-token"), "the first server is the one the user chose");
  assert!(other_requests.recv_timeout(Duration::from_millis(300)).is_err(), "the other server must never be contacted");
}

#[test]
fn a_redirect_on_the_same_origin_keeps_the_headers_and_is_followed() {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let origin = format!("http://{}", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for index in 0..2 {
      let (mut stream, _) = listener.accept().unwrap();
      let mut buffer = [0u8; 4096];
      let read = stream.read(&mut buffer).unwrap();
      let _ = sender.send(String::from_utf8_lossy(&buffer[..read]).to_string());
      let response = if index == 0 {
        "HTTP/1.1 301 X\r\nLocation: /moved\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
      } else {
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_owned()
      };
      stream.write_all(response.as_bytes()).unwrap();
    }
  });
  let headers = [("PRIVATE-TOKEN", "glpat-test".to_owned())];
  let response = send(&agent(Duration::from_secs(5)), "GET", &format!("{origin}/old"), &headers, None).unwrap();
  assert_eq!(response.status().as_u16(), 200);
  let (first, second) = (receiver.recv().unwrap(), receiver.recv().unwrap());
  assert!(first.starts_with("GET /old") && second.starts_with("GET /moved"), "{first} / {second}");
  assert!(second.to_ascii_lowercase().contains("private-token: glpat-test"), "the same origin keeps the header");
}

#[test]
fn a_remote_http_request_is_refused_before_anything_is_sent() {
  let error = send(&agent(Duration::from_secs(1)), "GET", "http://api.example.com/v1", &[("Authorization", "Bearer x".into())], None).unwrap_err();
  assert!(error.contains("plain http"), "{error}");
}

#[test]
fn a_loop_of_redirects_ends_with_an_error() {
  let (url, _requests) = serve((0..8).map(|_| (302, "Location: /again\r\n".to_owned())).collect());
  let error = send(&agent(Duration::from_secs(5)), "GET", &format!("{url}/start"), &[], None).unwrap_err();
  assert!(error.contains("too many times"), "{error}");
}

// A DELETE reaches the service as a DELETE; it must never be turned into a read that looks like it worked.
#[test]
fn a_delete_is_sent_as_a_delete() {
  let (url, requests) = serve(vec![(200, String::new())]);
  let agent = agent(Duration::from_secs(5));
  send(&agent, "DELETE", &format!("{url}/milestones/3"), &[], None).unwrap();
  let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
  assert!(request.starts_with("DELETE /milestones/3 "), "{request}");
}
