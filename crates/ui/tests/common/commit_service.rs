//! A stand-in for the service that writes commit messages, so that a test which commits neither reads the user's own settings nor
//! asks a real service.

use std::{
  fs,
  io::{BufRead, BufReader, Read, Write},
  net::{TcpListener, TcpStream},
};

/// The message every commit written through the stand-in gets.
const ANSWER: &str = r#"{"choices":[{"message":{"content":"chore: test message"}}]}"#;

/// Reads one request to its end and answers it with the message.
fn answer(mut stream: TcpStream) -> std::io::Result<()> {
  let mut reader = BufReader::new(stream.try_clone()?);
  // The headers end with an empty line; only the length of the body matters here.
  let mut length = 0;
  loop {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 || line == "\r\n" {
      break;
    }
    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
      length = value.trim().parse().unwrap_or(0);
    }
  }
  // The body is taken in first, so that closing the connection does not cut off the sender.
  reader.read_exact(&mut vec![0; length])?;
  write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ANSWER}", ANSWER.len())
}

/// Starts the stand-in and names it in the commit settings of the data directory the test has set.
pub fn use_stand_in() {
  let listener = TcpListener::bind("127.0.0.1:0").expect("listen for commit message requests");
  let url = format!("http://{}/v1", listener.local_addr().expect("the address of the stand-in"));
  // It serves until the test process ends.
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let _ = answer(stream);
    }
  });
  let path = ws_commitgen::config_path();
  fs::create_dir_all(path.parent().expect("the folder of the commit settings")).expect("create the settings folder");
  fs::write(path, serde_json::json!({ "api_url": url }).to_string()).expect("write the commit settings");
}
