//! The terminal behaviour every supported system has to show, through its own pseudo-terminal (ConPTY on Windows): output and exit
//! code, typed input, working folders with spaces and non-ASCII names, added variables, and stopping a program.

use std::{
  path::Path,
  sync::mpsc,
  time::{Duration, Instant},
};
use ws_terminal::{Palette, Session, SessionEvent, SessionOptions};

/// The system's own shell running one line.
fn shell(script: &str) -> (String, Vec<String>) {
  if cfg!(windows) {
    ("cmd.exe".into(), vec!["/d".into(), "/v:on".into(), "/c".into(), script.into()])
  } else {
    ("/bin/sh".into(), vec!["-c".into(), script.into()])
  }
}

/// `script`, followed by a wait that keeps the program alive. What is printed immediately before a program exits can be lost on Linux
/// and Windows (see the platform guide), so a test of what reaches the screen must not race the exit. Dropping the session ends the wait.
fn lingering(script: &str) -> String {
  if cfg!(windows) {
    format!("{script} & ping -n 30 127.0.0.1 >nul")
  } else {
    format!("{script}; sleep 30")
  }
}

/// A session running `script`, with the events it reports.
fn start(script: &str, directory: Option<&Path>, environment: Vec<(String, String)>) -> (Session, mpsc::Receiver<SessionEvent>) {
  let (sender, receiver) = mpsc::channel();
  let options =
    SessionOptions { program: Some(shell(script)), working_directory: directory.map(Path::to_path_buf), environment, ..SessionOptions::default() };
  let session = Session::spawn(options, 200, 20, move |event| {
    let _ = sender.send(event);
  })
  .expect("a pseudo-terminal");
  (session, receiver)
}

/// Waits until the screen shows `text`; fails with what it shows instead.
fn wait_for(session: &Session, text: &str) {
  let deadline = Instant::now() + Duration::from_secs(20);
  loop {
    let screen = session.snapshot(&Palette::dark()).text();
    if screen.contains(text) {
      return;
    }
    assert!(Instant::now() < deadline, "the screen never showed {text:?}:\n{screen}");
    std::thread::sleep(Duration::from_millis(20));
  }
}

/// The code of the exit the session reports.
fn exit_code(receiver: &mpsc::Receiver<SessionEvent>) -> Option<i32> {
  let deadline = Instant::now() + Duration::from_secs(20);
  while Instant::now() < deadline {
    if let Ok(SessionEvent::Exit(code)) = receiver.recv_timeout(Duration::from_millis(100)) {
      return code;
    }
  }
  panic!("the program did not exit");
}

/// What a program prints reaches the screen, and its exit code reaches the owner.
#[test]
fn output_and_the_exit_code_arrive() {
  let (session, receiver) =
    start(if cfg!(windows) { "echo ready & ping -n 3 127.0.0.1 >nul & exit 3" } else { "echo ready; sleep 2; exit 3" }, None, Vec::new());
  wait_for(&session, "ready");
  assert_eq!(exit_code(&receiver), Some(3));
}

/// What is typed, ending with the Enter key, reaches the program.
#[test]
fn typed_input_reaches_the_program() {
  let script = if cfg!(windows) { "set /p line= & echo got:!line!" } else { "read line; echo got:$line" };
  let (session, _receiver) = start(&lingering(script), None, Vec::new());
  session.write(b"hello\r".as_slice());
  wait_for(&session, "got:hello");
}

/// A program starts in a folder whose name has spaces and non-ASCII letters, with the variables given to it.
#[test]
fn folders_and_variables_are_passed_on() {
  let temp = tempfile::tempdir().unwrap();
  let folder = temp.path().join("smoke dir ü");
  std::fs::create_dir(&folder).unwrap();
  let script = if cfg!(windows) { "cd & echo value:%SMOKE_VALUE%" } else { "pwd; echo value:$SMOKE_VALUE" };
  let (session, _receiver) = start(&lingering(script), Some(&folder), vec![("SMOKE_VALUE".into(), "kept".into())]);
  wait_for(&session, "smoke dir ü");
  wait_for(&session, "value:kept");
}

/// Terminating stops the program before it gets to what it would do later.
#[test]
fn terminate_stops_the_program() {
  let temp = tempfile::tempdir().unwrap();
  let script =
    if cfg!(windows) { "echo started & ping -n 4 127.0.0.1 >nul & echo late>late.txt" } else { "echo started; sleep 3; echo late>late.txt" };
  let (session, _receiver) = start(script, Some(temp.path()), Vec::new());
  wait_for(&session, "started");
  session.terminate().unwrap();
  std::thread::sleep(Duration::from_secs(5));
  assert!(!temp.path().join("late.txt").exists());
}

/// A dropped file's path, quoted for the system's default shell, reaches that shell as one literal argument.
#[test]
fn a_dropped_path_is_read_by_the_default_shell() {
  let temp = tempfile::tempdir().unwrap();
  let folder = temp.path().join("drop dir ü");
  std::fs::create_dir(&folder).unwrap();
  let file = folder.join("it's $(a) file.txt");
  std::fs::write(&file, "dropped-ok").unwrap();
  let argument = ws_terminal::dropped_paths([file.as_path()]);
  let program = if cfg!(windows) {
    ("powershell.exe".to_string(), vec!["-NoProfile".into(), "-Command".into(), format!("Get-Content {argument}; Start-Sleep 30")])
  } else {
    ("/bin/sh".to_string(), vec!["-c".into(), format!("cat {argument}; sleep 30")])
  };
  let session = Session::spawn(SessionOptions { program: Some(program), ..SessionOptions::default() }, 200, 20, |_| {}).unwrap();
  wait_for(&session, "dropped-ok");
}

/// Control+C from the keyboard interrupts the running program.
#[test]
fn control_c_interrupts_the_running_program() {
  // The key is pressed only once the program that waits has shown that it runs.
  let (program, running) = if cfg!(windows) {
    let script = format!("\"{}\\tests\\fixtures\\interruptible.ps1\"", env!("CARGO_MANIFEST_DIR"));
    let arguments = vec!["-NoProfile".into(), "-ExecutionPolicy".into(), "Bypass".into(), "-File".into(), script];
    (("powershell.exe".to_string(), arguments), "127.0.0.1")
  } else {
    (shell("echo waiting; sleep 60"), "waiting")
  };
  let (sender, receiver) = mpsc::channel();
  let session = Session::spawn(SessionOptions { program: Some(program), ..SessionOptions::default() }, 200, 20, move |event| {
    let _ = sender.send(event);
  })
  .expect("a pseudo-terminal");
  wait_for(&session, running);
  let control = ws_terminal::Modifiers { control: true, ..Default::default() };
  session.write(ws_terminal::encode_key("c", None, control, false).unwrap());
  // The program ends well before its own minute is over.
  exit_code(&receiver);
}
