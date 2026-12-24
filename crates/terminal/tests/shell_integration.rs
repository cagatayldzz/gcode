//! Runs real zsh and bash shells with the integration and checks the command marks, that printed text cannot forge them, and
//! that exported output is redacted.

#![cfg(unix)]

use std::{
  path::Path,
  sync::mpsc,
  time::{Duration, Instant},
};
use ws_terminal::{install_shell_integration, redact, CommandRecord, Session, SessionEvent, SessionOptions};

/// Start an interactive shell with the integration and an empty home, so no settings of the person running the test apply.
fn shell(program: &str, arguments: &[&str], home: &Path) -> (Session, mpsc::Receiver<SessionEvent>) {
  let scripts = home.join("integration");
  install_shell_integration(&scripts).unwrap();
  let (sender, receiver) = mpsc::channel();
  let options = SessionOptions {
    program: Some((program.into(), arguments.iter().map(|argument| argument.to_string()).collect())),
    working_directory: Some(home.to_path_buf()),
    environment: vec![
      ("HOME".into(), home.display().to_string()),
      ("ZDOTDIR".into(), home.display().to_string()),
      ("API_TOKEN".into(), "value-only-the-app-knows".into()),
    ],
    integration: Some(scripts),
    ..Default::default()
  };
  let session = Session::spawn(options, 100, 30, move |event| {
    let _ = sender.send(event);
  })
  .unwrap();
  (session, receiver)
}

/// Wait until the recorded commands satisfy `ready`.
fn wait_for(session: &Session, ready: impl Fn(&[CommandRecord]) -> bool) -> Vec<CommandRecord> {
  let deadline = Instant::now() + Duration::from_secs(15);
  loop {
    let commands = session.commands();
    if ready(&commands) || Instant::now() > deadline {
      return commands;
    }
    std::thread::sleep(Duration::from_millis(20));
  }
}

/// Type the commands one after another and check what was recorded.
fn check(program: &str, arguments: &[&str]) {
  if !Path::new(program).exists() {
    return;
  }
  let home = tempfile::tempdir().unwrap();
  let (session, events) = shell(program, arguments, home.path());
  std::thread::sleep(Duration::from_millis(500));
  session.write(&b"echo one; echo two\r"[..]);
  wait_for(&session, |commands| commands.first().is_some_and(|command| command.status.is_some()));
  session.write(&b"false\r"[..]);
  wait_for(&session, |commands| commands.len() == 2 && commands[1].status.is_some());
  // A forged mark and an ordinary title, printed by a program.
  session.write(&b"printf '\\033]2;si:guess:C:rm -rf /\\007\\033]2;plain title\\007'; echo key=$SHELL_INTEGRATION_NONCE.\r"[..]);
  let commands = wait_for(&session, |commands| commands.len() == 3 && commands[2].status.is_some());
  let seen: Vec<_> = commands.iter().map(|command| (command.command.as_str(), command.status)).collect();
  assert_eq!(&seen[..2], [("echo one; echo two", Some(0)), ("false", Some(1))], "{program}");
  assert_eq!((commands.len(), seen[2].1), (3, Some(0)), "{program}: {seen:?}");
  assert!(commands.iter().all(|command| !command.command.starts_with("rm -rf")), "{program}: {seen:?}");
  let titles: Vec<String> = events.try_iter().filter_map(|event| if let SessionEvent::Title(title) = event { Some(title) } else { None }).collect();
  assert!(titles.iter().any(|title| title == "plain title"), "{program}: {titles:?}");
  assert!(titles.iter().all(|title| !title.contains(":D:")), "marks are not shown as titles: {titles:?}");

  session.write(&b"echo $API_TOKEN\r"[..]);
  wait_for(&session, |commands| commands.len() == 4 && commands[3].status.is_some());
  let exported = session.redacted_text();
  assert!(exported.contains("key=.") && exported.contains("[redacted]"), "{program}: {exported}");
  assert!(!exported.contains("value-only-the-app-knows"), "{program}: {exported}");
}

#[test]
fn zsh_reports_commands_and_their_status() {
  check("/bin/zsh", &["-i"]);
}

#[test]
fn bash_reports_commands_and_their_status() {
  check("/bin/bash", &["--noprofile", "--norc", "-i"]);
}

/// Change the account file under an open shell and check what each following command sees.
fn check_accounts(program: &str, arguments: &[&str]) {
  if !Path::new(program).exists() {
    return;
  }
  let home = tempfile::tempdir().unwrap();
  let file = home.path().join("accounts");
  let root = home.path().join("agent accounts");
  let scripts = home.path().join("integration");
  install_shell_integration(&scripts).unwrap();
  let options = SessionOptions {
    program: Some((program.into(), arguments.iter().map(|argument| argument.to_string()).collect())),
    working_directory: Some(home.path().to_path_buf()),
    environment: vec![
      ("HOME".into(), home.path().display().to_string()),
      ("ZDOTDIR".into(), home.path().display().to_string()),
      ("SHELL_INTEGRATION_ACCOUNTS".into(), file.display().to_string()),
      ("SHELL_INTEGRATION_ACCOUNT_ROOT".into(), root.display().to_string()),
      ("OWN_HOME".into(), "/own".into()),
    ],
    integration: Some(scripts),
    ..Default::default()
  };
  let session = Session::spawn(options, 200, 30, |_| {}).unwrap();
  std::thread::sleep(Duration::from_millis(500));
  // Each step writes the file, runs one command and waits for it to end. What the command saw goes to a file, since the exported
  // text of the terminal hides the values the shell was started with.
  let seen = home.path().join("seen");
  let run = |number: usize, accounts: String| {
    std::fs::write(&file, accounts).unwrap();
    session.write(&b"sh -c 'echo ${AGENT_HOME-none},$OWN_HOME' >> seen\r"[..]);
    wait_for(&session, |commands| commands.len() == number && commands[number - 1].status.is_some());
  };
  let account = root.join("7").display().to_string();
  run(1, format!("AGENT_HOME={account}\nOWN_HOME=\n"));
  run(2, "AGENT_HOME=\nOWN_HOME=\n".into());
  // A value of the user's own, outside the app's folders, stays.
  assert_eq!(std::fs::read_to_string(seen).unwrap(), format!("{account},/own\nnone,/own\n"), "{program}");
}

#[test]
fn zsh_follows_the_account_in_use() {
  check_accounts("/bin/zsh", &["-i"]);
}

#[test]
fn bash_follows_the_account_in_use() {
  check_accounts("/bin/bash", &["--noprofile", "--norc", "-i"]);
}

#[test]
fn tokens_keys_and_passwords_are_removed_from_text() {
  let text = "export API_TOKEN=abc123\ncurl -H 'Authorization: Bearer abc.def' https://user:hunter2@host/x\n\
              ghp_0123456789abcdef plain\n-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\ndone\n";
  let redacted = redact(text, &[]);
  for secret in ["abc123", "abc.def", "hunter2", "ghp_0123456789", "AAAA"] {
    assert!(!redacted.contains(secret), "{secret} in {redacted}");
  }
  assert!(redacted.contains("plain") && redacted.ends_with("done\n") && redacted.contains("https://user:[redacted]@host/x"), "{redacted}");
}

/// Run commands in a real shell and check that each one's block holds exactly what it printed.
fn check_blocks(program: &str, arguments: &[&str]) {
  if !Path::new(program).exists() {
    return;
  }
  let home = tempfile::tempdir().unwrap();
  let (session, _events) = shell(program, arguments, home.path());
  std::thread::sleep(Duration::from_millis(500));
  let run = |number: usize, line: &'static [u8]| {
    session.write(line);
    wait_for(&session, |commands| commands.len() == number && commands[number - 1].status.is_some());
  };
  // The output of the first command looks like a command line and a mark, and must not be taken for either.
  run(1, b"printf 'alpha\\n$ false\\n\\033]8;;si:guess:9\\033\\\\beta\\033]8;;\\033\\\\\\n'\r");
  run(2, b"i=0; while [ $i -lt 100 ]; do echo row$i; i=$((i+1)); done\r");
  // An empty line at the prompt runs nothing and must not shift the numbers.
  session.write(&b"\r"[..]);
  run(3, b"printf partial; false\r");
  run(4, b"true\r");
  std::thread::sleep(Duration::from_millis(300));
  let first = session.block_output(1).expect("the first block");
  assert_eq!(first.lines().collect::<Vec<_>>(), ["alpha", "$ false", "beta"], "{program}");
  let second = session.block_output(2).expect("the second block");
  assert!(second.starts_with("row0\n") && second.contains("row99"), "{program}: {second}");
  assert!(session.block_output(3).expect("the third block").starts_with("partial"), "{program}");
  assert_eq!(session.block_output(4).as_deref(), Some(""), "{program}");
  assert_eq!(session.block_output(99), None);

  // The second command line scrolled into the history; jumping to it puts it at the top of the view.
  assert!(session.reveal_command(2), "{program}");
  let snapshot = session.snapshot(&ws_terminal::Palette::dark());
  assert!(snapshot.line_text(0).contains("while"), "{program}: {}", snapshot.text());
  assert_eq!(snapshot.blocks.first().map(|mark| (mark.row, mark.status)), Some((0, Some(0))), "{program}");
  assert!(snapshot.link_at(0, 0).is_none(), "{program}: a block mark is not a link");
  assert!(session.scroll_to_adjacent_command(true), "{program}");
  assert!(session.snapshot(&ws_terminal::Palette::dark()).line_text(0).contains("printf"), "{program}");
  assert!(session.scroll_to_adjacent_command(false), "{program}");
  assert!(session.snapshot(&ws_terminal::Palette::dark()).line_text(0).contains("while"), "{program}");
}

#[test]
fn zsh_output_is_split_into_blocks() {
  check_blocks("/bin/zsh", &["-i"]);
}

#[test]
fn bash_output_is_split_into_blocks() {
  check_blocks("/bin/bash", &["--noprofile", "--norc", "-i"]);
}
