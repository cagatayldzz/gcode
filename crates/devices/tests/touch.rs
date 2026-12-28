//! Checks what is sent to the touch program, with a stand-in for it, and how its raw pictures are read.

#![cfg(unix)]

use std::{
  path::{Path, PathBuf},
  sync::{Arc, OnceLock},
  time::{Duration, Instant},
};
use ws_devices::{Axe, Device, Finger, Geometry, Shown, Simctl, Stroke};

/// Puts the stand-in for AXe into a folder, where it keeps its commands. It is a link and not a copy, because Linux refuses to
/// run a file that another test, starting a program at that moment, may still hold open for writing.
fn stand_in(folder: &Path) -> PathBuf {
  let program = folder.join("axe.sh");
  std::os::unix::fs::symlink(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/axe.sh"), &program).expect("link the stand-in");
  program
}

#[test]
fn touches_share_one_session_and_an_error_is_told() {
  let folder = tempfile::tempdir().expect("temporary folder");
  let program = stand_in(folder.path());
  let axe = Axe::with_program(&program);
  let id = "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE";
  axe.down(id, 1, 2).expect("press");
  axe.clone().up(id, 3, 4).expect("lift");
  let refused = axe.down(id, 13, 2).expect_err("refused");
  assert!(refused.ends_with("refused"), "{refused}");
  let sent = std::fs::read_to_string(folder.path().join("commands")).expect("commands");
  assert_eq!(sent, "touch -x 1 -y 2 --down\ntouch -x 3 -y 4 --up\ntouch -x 13 -y 2 --down\n");
}

#[test]
fn a_finger_follows_in_order_and_is_lifted_when_it_goes_away() {
  let folder = tempfile::tempdir().expect("temporary folder");
  let program = stand_in(folder.path());
  let device = Device::Ios {
    tool: Simctl::default(),
    id: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(),
    touch: Some(Axe::with_program(&program)),
    shown: Arc::new(OnceLock::from(Shown::new((100, 200)))),
  };
  let finger = Finger::new(device, |message| panic!("{message}"));
  finger.touch(Stroke::Down, (0.1, 0.1), (100, 200));
  for step in 2..=9 {
    finger.touch(Stroke::Move, (step as f32 / 10., 0.1), (100, 200));
  }
  // The finger is dropped while still down.
  drop(finger);
  let deadline = Instant::now() + Duration::from_secs(20);
  let lines = loop {
    let sent = std::fs::read_to_string(folder.path().join("commands")).unwrap_or_default();
    if sent.ends_with("--up\n") {
      break sent.lines().map(str::to_owned).collect::<Vec<_>>();
    }
    assert!(Instant::now() < deadline, "the finger was not lifted: {sent}");
    std::thread::sleep(Duration::from_millis(10));
  };
  assert_eq!(lines.first().map(String::as_str), Some("touch -x 10 -y 20 --down"));
  assert_eq!(lines[lines.len() - 2..], ["touch -x 90 -y 20 --down", "touch -x 90 -y 20 --up"]);
}

#[test]
fn a_raw_picture_loses_the_padding_of_its_rows() {
  // An iPhone 15: 393 by 852 points at three pixels a point.
  let geometry = Geometry::of(393, 852, 3.);
  assert_eq!((geometry.width, geometry.height, geometry.stride()), (589, 1278, 2368));
  let small = Geometry { width: 1, height: 2 };
  let mut picture = vec![0; small.bytes()];
  picture[..4].copy_from_slice(&[1; 4]);
  picture[64..68].copy_from_slice(&[2; 4]);
  assert_eq!(small.unpad(&picture), [1, 1, 1, 1, 2, 2, 2, 2]);
}

#[test]
fn a_large_android_screen_is_made_smaller_in_the_same_shape() {
  let config = "hw.lcd.density=420\nhw.lcd.height=2400\nhw.lcd.width = 1080\n";
  assert_eq!(ws_devices::smaller_screen(config), Some((720, 1600, 280)));
  assert_eq!(ws_devices::smaller_screen("hw.lcd.width=720\nhw.lcd.height=1280\nhw.lcd.density=320\n"), None);
}

#[test]
fn the_emulator_console_is_admitted_once_and_says_why_it_refuses() {
  use std::io::{BufRead as _, BufReader, Write as _};
  let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listen");
  let port = listener.local_addr().expect("address").port();
  let emulator = std::thread::spawn(move || {
    let (stream, _) = listener.accept().expect("a caller");
    let mut out = stream.try_clone().expect("a second handle");
    write!(out, "Android Console: type 'help'\r\nOK\r\n").expect("greet");
    let mut heard = Vec::new();
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
      let answer = if line.starts_with("bad") { "KO: unknown command\r\n" } else { "OK\r\n" };
      heard.push(line);
      out.write_all(answer.as_bytes()).expect("answer");
    }
    heard
  });
  let mut console = ws_devices::Console::connect(port, "word").expect("connect");
  console.run("event mouse 1 2 0 1").expect("a touch");
  assert_eq!(console.run("bad"), Err("unknown command".to_owned()));
  drop(console);
  assert_eq!(emulator.join().expect("the stand-in"), ["auth word", "event mouse 1 2 0 1", "bad"]);
}
