//! Checks the live link to an emulator against a stand-in for its gRPC service, and how its address is found.

use bytes::Bytes;
use std::sync::mpsc;
use ws_devices::{screen_size, Endpoint, Live};

/// A stand-in for the service: it sends one picture of one pixel and keeps the touches it is given.
fn stand_in(touches: mpsc::Sender<(Option<String>, Vec<u8>)>) -> u16 {
  let (port, listening) = mpsc::channel();
  std::thread::spawn(move || {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    runtime.block_on(async move {
      let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("listen");
      port.send(listener.local_addr().expect("address").port()).expect("tell the port");
      let (socket, _) = listener.accept().await.expect("a caller");
      let mut connection = h2::server::handshake(socket).await.expect("handshake");
      // The stream of pictures stays open for as long as the link does.
      let mut open = Vec::new();
      while let Some(Ok((request, mut respond))) = connection.accept().await {
        let path = request.uri().path().to_owned();
        let token = request.headers().get("authorization").and_then(|value| value.to_str().ok()).map(str::to_owned);
        let mut body = request.into_body();
        let response = http::Response::builder().header("content-type", "application/grpc").body(()).expect("response");
        let mut answer = respond.send_response(response, false).expect("answer");
        if path.ends_with("/streamScreenshot") {
          // An `Image`: its format with a width and height of one, then one red pixel.
          let picture = [0, 0, 0, 0, 12, 0x0a, 4, 0x18, 1, 0x20, 1, 0x22, 4, 255, 0, 0, 255];
          answer.send_data(Bytes::copy_from_slice(&picture), false).expect("picture");
          open.push(answer);
        } else {
          let touches = touches.clone();
          tokio::spawn(async move {
            let mut sent = Vec::new();
            while let Some(Ok(piece)) = body.data().await {
              sent.extend_from_slice(&piece);
            }
            touches.send((token, sent)).expect("keep the touch");
            let mut trailers = http::HeaderMap::new();
            trailers.insert("grpc-status", http::HeaderValue::from_static("0"));
            answer.send_trailers(trailers).expect("done");
          });
        }
      }
    });
  });
  listening.recv().expect("the port")
}

#[test]
fn pictures_arrive_in_the_order_of_the_window_and_touches_are_admitted() {
  let (touches, sent) = mpsc::channel();
  let port = stand_in(touches);
  let live = Live::start(Endpoint { port, token: Some("word".into()) }, 1).expect("a link");
  let shot = live.latest().expect("a picture");
  assert_eq!((shot.number, shot.width, shot.height), (1, 1, 1));
  assert_eq!(*shot.pixels, [0, 0, 255, 255]);
  live.touch((300, 2), true).expect("press");
  let (token, message) = sent.recv().expect("the touch");
  assert_eq!(token.as_deref(), Some("Bearer word"));
  // A `TouchEvent` with one touch: x 300, y 2, finger 1, pressure 512.
  assert_eq!(message, [0, 0, 0, 0, 12, 0x0a, 10, 0x08, 0xac, 0x02, 0x10, 2, 0x18, 1, 0x20, 0x80, 0x04]);
}

#[test]
fn a_running_emulator_says_where_its_service_is() {
  let text = "port.serial=5556\ngrpc.port=8601\ngrpc.token=word\n";
  assert_eq!(Endpoint::parse(text, 5556), Some(Endpoint { port: 8601, token: Some("word".into()) }));
  assert_eq!(Endpoint::parse(text, 5554), None);
  assert_eq!(Endpoint::parse("port.serial=5556\n", 5556), None);
}

#[test]
fn the_size_set_over_a_screen_counts() {
  assert_eq!(screen_size("Physical size: 1080x2400"), Some((1080, 2400)));
  assert_eq!(screen_size("Physical size: 1080x2400\nOverride size: 720x1600"), Some((720, 1600)));
  assert_eq!(screen_size(""), None);
}
