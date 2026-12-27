//! A paired phone reaches a shared server through a tunnel and nothing else.

// The connected client of the server's tests.
#[path = "support/client.rs"]
mod client;

use client::Client;
use serde_json::{json, Value};
use std::{
  io::{Read as _, Write as _},
  net::{Ipv4Addr, TcpListener},
  thread,
};
use ws_remote::{save_picture, Identity, Server, PICTURE_LIMIT};

/// A development server that greets each connection and then repeats what it is told.
fn echo() -> u16 {
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
  let port = listener.local_addr().unwrap().port();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      thread::spawn(move || {
        let _ = stream.write_all(b"hello\n");
        let mut chunk = [0; 4096];
        while let Ok(read @ 1..) = stream.read(&mut chunk) {
          if stream.write_all(&chunk[..read]).is_err() {
            break;
          }
        }
      });
    }
  });
  port
}

/// A server with nothing for the application to answer.
fn server(identity: &Identity) -> Server {
  Server::start(identity, "Test".into(), |call| {
    let _ = call.reply.send(Err("No.".to_string()));
  })
  .unwrap()
}

/// A paired connection.
fn paired(server: &Server, identity: &Identity) -> Client {
  let mut client = Client::connect(server.port());
  client.ask(json!({ "id": 1, "method": "hello", "token": identity.token }));
  client
}

/// A port that was not shared is neither listed nor reachable.
#[test]
fn refuses_an_unshared_port() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let port = echo();
  let mut client = paired(&server, &identity);
  assert_eq!(client.ask(json!({ "id": 2, "method": "previews" }))["ok"]["previews"], json!([]));
  assert!(client.ask(json!({ "id": 3, "method": "tunnel", "port": port }))["error"].is_string());
  assert_eq!(client.read(), Value::Null);
}

/// A shared server is listed, and bytes go both ways, also more of them than one read holds.
#[test]
fn pipes_to_a_shared_server() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let port = echo();
  server.previews().share(port, "Fixture".into());
  let mut client = paired(&server, &identity);
  assert_eq!(client.ask(json!({ "id": 2, "method": "previews" }))["ok"]["previews"], json!([{ "port": port, "name": "Fixture" }]));
  assert_eq!(client.ask(json!({ "id": 3, "method": "tunnel", "port": port }))["ok"], json!({}));
  assert_eq!(client.line(), "hello\n");
  let long = format!("{}\n", "x".repeat(100_000));
  client.write(long.as_bytes());
  assert_eq!(client.line(), long);
}

/// Ending a share closes what is open to it and admits no new pipe.
#[test]
fn closes_tunnels_on_revocation() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let port = echo();
  server.previews().share(port, "Fixture".into());
  let mut client = paired(&server, &identity);
  client.ask(json!({ "id": 2, "method": "tunnel", "port": port }));
  assert_eq!(client.line(), "hello\n");
  server.previews().revoke(port);
  assert_eq!(client.line(), "");
  assert!(paired(&server, &identity).ask(json!({ "id": 2, "method": "tunnel", "port": port }))["error"].is_string());
}

/// Pipes do not take the places of the connections that ask.
#[test]
fn keeps_room_for_requests_beside_tunnels() {
  let identity = Identity::generate(0).unwrap();
  let server = server(&identity);
  let port = echo();
  server.previews().share(port, "Fixture".into());
  let mut tunnels: Vec<Client> = (0..12)
    .map(|_| {
      let mut client = paired(&server, &identity);
      client.ask(json!({ "id": 2, "method": "tunnel", "port": port }));
      assert_eq!(client.line(), "hello\n");
      client
    })
    .collect();
  assert!(paired(&server, &identity).ask(json!({ "id": 2, "method": "previews" }))["ok"].is_object());
  tunnels.clear();
}

/// Only a JPEG or PNG of a reasonable size is written, under a name of the computer's choosing.
#[test]
fn keeps_only_pictures() {
  let folder = tempfile::tempdir().unwrap();
  // The first bytes of a JPEG, in base64.
  let file = save_picture(folder.path(), "/9j/4AAQ").unwrap();
  assert_eq!(file.parent(), Some(folder.path()));
  assert_eq!(file.extension().unwrap(), "jpg");
  assert!(save_picture(folder.path(), "aGVsbG8=").is_err());
  assert!(save_picture(folder.path(), "not base64").is_err());
  assert!(save_picture(folder.path(), &"AAAA".repeat(PICTURE_LIMIT / 3 + 1)).is_err());
}
