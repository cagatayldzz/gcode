//! Serves the player page on a loopback address. Spotify's player needs protected media playback, which the web view only offers to a
//! page from a secure origin, and a loopback address is one.

use std::{
  io::{Read as _, Write as _},
  net::TcpListener,
  time::Duration,
};

/// The page and its script, carried in the program.
const HTML: &str = include_str!("player.html");
const SCRIPT: &str = include_str!("player.js");

/// The answer to a request line: the two files of the player and nothing else. Neither holds a secret.
pub fn answer(request_line: &str) -> String {
  let (status, kind, body) = match request_line.split(' ').nth(1) {
    Some("/player.html") => ("200 OK", "text/html; charset=utf-8", HTML),
    Some("/player.js") => ("200 OK", "text/javascript; charset=utf-8", SCRIPT),
    _ => ("404 Not Found", "text/plain", ""),
  };
  format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// Starts serving on a free port and returns the address of the page. The thread lasts as long as the app.
pub fn serve() -> std::io::Result<String> {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let address = format!("http://{}/player.html", listener.local_addr()?);
  std::thread::spawn(move || {
    for mut stream in listener.incoming().flatten() {
      // A connection that says nothing must not hold up the next one for long.
      let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
      let mut request = [0; 4096];
      let read = stream.read(&mut request).unwrap_or(0);
      let request = String::from_utf8_lossy(&request[..read]);
      let _ = stream.write_all(answer(request.lines().next().unwrap_or_default()).as_bytes());
    }
  });
  Ok(address)
}
