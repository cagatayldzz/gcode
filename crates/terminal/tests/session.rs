//! Exercises real PTY sessions, including output, viewport scrolling, process activity, and terminal events.

use std::{
  sync::mpsc,
  time::{Duration, Instant},
};
use ws_terminal::{Palette, Session, SessionEvent, SessionOptions};

fn run(script: &str) -> (Session, mpsc::Receiver<SessionEvent>) {
  let (sender, receiver) = mpsc::channel();
  let options = SessionOptions {
    program: Some(("/bin/sh".into(), vec!["-c".into(), script.into()])),
    working_directory: None,
    palette: None,
    ..Default::default()
  };
  let session = Session::spawn(options, 40, 5, move |event| {
    let _ = sender.send(event);
  })
  .unwrap();
  (session, receiver)
}

fn wait_for_exit(receiver: &mpsc::Receiver<SessionEvent>) {
  let deadline = Instant::now() + Duration::from_secs(10);
  while Instant::now() < deadline {
    if let Ok(SessionEvent::Exit(_)) = receiver.recv_timeout(Duration::from_millis(100)) {
      return;
    }
  }
  panic!("the shell did not exit");
}

/// Waits until the screen satisfies `ready`; the output and the exit notice race each other.
fn wait_for_screen(session: &Session, ready: impl Fn(&ws_terminal::Snapshot) -> bool) {
  let deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < deadline {
    if ready(&session.snapshot(&Palette::light())) {
      return;
    }
    std::thread::sleep(Duration::from_millis(20));
  }
}

#[test]
fn scrolling_tracks_history_and_reports_viewport_changes() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo line$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.history_size > 0);
  let history = session.snapshot(&Palette::light()).history_size;
  assert!(session.scroll_to(usize::MAX));
  assert_eq!(session.snapshot(&Palette::light()).scrolled, history);
  assert!(!session.scroll(1));
  assert!(session.scroll_to(0));
  assert!(!session.scroll_to(0));
  assert_eq!(session.snapshot(&Palette::light()).scrolled, 0);
}

#[test]
/// Select across more rows than the screen can show, then copy from both history and the live screen.
fn a_selection_keeps_its_anchor_when_the_viewport_scrolls() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo line$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("line29"));

  let (top, _, _) = session.selection_viewport();
  let end = (top + 3, "line29".len());
  assert!(session.scroll(8));
  let (top, _, rows) = session.selection_viewport();
  let start = (top, 2);
  assert!(end.0 >= top + rows);

  let copied = session.selection_text(start, end);
  assert_eq!(copied.lines().next(), Some("ne18"));
  assert_eq!(copied.lines().last(), Some("line29"));
  assert!(copied.contains("\nline24\n"));

  // Selecting everything reaches both ends, wherever the viewport is.
  let (start, end) = session.whole_selection();
  let everything = session.selection_text(start, end);
  assert_eq!(everything.lines().next(), Some("line0"));
  assert_eq!(everything.lines().last(), Some("line29"));
}

#[test]
fn program_output_reaches_the_snapshot() {
  let (session, receiver) = run("printf 'hello\\n\\033[31mred\\033[0m'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.line_text(1).starts_with("red"));
  let snapshot = session.snapshot(&Palette::light());
  assert_eq!(snapshot.line_text(0), "hello");
  assert!(snapshot.line_text(1).starts_with("red"));
  let red = snapshot.lines[1].iter().find(|span| span.text.starts_with("red")).unwrap();
  assert_ne!(red.foreground, Palette::light().foreground);
}

#[test]
fn faint_text_blends_with_its_cell_background() {
  let (session, receiver) = run("printf '\\033[2m59\\033[22m 60 \\033[41;2m61\\033[0m'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("61"));
  for palette in [Palette::light(), Palette::dark()] {
    let snapshot = session.snapshot(&palette);
    let row = &snapshot.lines[0];
    let faint = row.iter().find(|span| span.text.contains("59")).unwrap();
    let normal = row.iter().find(|span| span.text.contains("60")).unwrap();
    let colored = row.iter().find(|span| span.text.contains("61")).unwrap();
    let blend = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    assert_eq!(faint.foreground.r, blend(palette.foreground.r, palette.background.r));
    assert_eq!(normal.foreground, palette.foreground);
    assert_eq!(colored.foreground.r, blend(palette.foreground.r, palette.ansi[1].r));
  }
}

#[test]
fn ansi_colors_follow_the_theme_and_true_colors_remain_unchanged() {
  let (session, receiver) = run("printf '\\033[31mred\\033[0m \\033[38;2;12;34;56;48;2;23;45;67mcustom\\033[0m'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("custom"));
  for palette in [Palette::light(), Palette::dark()] {
    let snapshot = session.snapshot(&palette);
    let red = snapshot.lines[0].iter().find(|span| span.text.contains("red")).unwrap();
    let custom = snapshot.lines[0].iter().find(|span| span.text.contains("custom")).unwrap();
    assert_eq!(red.foreground, palette.ansi[1]);
    assert_eq!(custom.foreground, ws_terminal::Rgb::new(12, 34, 56));
    assert_eq!(custom.background, Some(ws_terminal::Rgb::new(23, 45, 67)));
  }
}

#[test]
fn child_program_identifies_the_app_as_its_terminal() {
  let (session, receiver) = run("printf '%s:%s' \"$TERM_PROGRAM\" \"$TERM_PROGRAM_VERSION\"");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains(&format!("{}:", ws_product::NAME)));
  assert!(session.snapshot(&Palette::light()).text().contains(&format!("{}:", ws_product::NAME)));
}

#[cfg(unix)]
#[test]
fn foreground_activity_returns_to_idle_when_the_shell_regains_control() {
  let (sender, receiver) = mpsc::channel();
  let options = SessionOptions { program: Some(("/bin/sh".into(), vec!["-i".into()])), ..SessionOptions::default() };
  let session = Session::spawn(options, 80, 8, move |event| {
    let _ = sender.send(event);
  })
  .unwrap();
  let probe = session.foreground_job_probe().unwrap();
  session.write(&b"set -m; printf 'shell-%s\\n' ready\n"[..]);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("shell-ready"));
  assert!(session.snapshot(&Palette::light()).text().contains("shell-ready"));
  assert!(!probe(), "the shell should be idle at its prompt");

  check_foreground_activity(&session, probe);
  session.write(&b"exit\n"[..]);
  wait_for_exit(&receiver);
}

#[cfg(unix)]
fn check_foreground_activity(session: &Session, probe: impl Fn() -> bool) {
  session.write(&b"sleep 30\n"[..]);
  let deadline = Instant::now() + Duration::from_secs(5);
  while !probe() && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(20));
  }
  assert!(probe(), "the foreground job should be visible even when it is silent");

  session.write(&b"\x03"[..]);
  let deadline = Instant::now() + Duration::from_secs(5);
  while probe() && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(20));
  }
  assert!(!probe(), "interrupting the job should return control to the shell");
}

#[cfg(unix)]
#[test]
fn a_title_can_report_task_completion_without_releasing_the_foreground() {
  let (session, receiver) = run(
    r#"set -m
/bin/sh -c 'printf "\033]0;⠋ Example | project\007"; read -r line; printf "\033]0;Example | project\007"; read -r line; printf "\033]0;⠙ Example | project\007"; read -r line; printf "\033]0;Example | project\007"; read -r line'
/bin/sh -c 'printf "\033]0;Next command\007"; read -r line'
printf done"#,
  );
  let probe = session.foreground_job_probe().unwrap();
  for (title, busy) in
    [("⠋ Example | project", true), ("Example | project", false), ("⠙ Example | project", true), ("Example | project", false), ("Next command", true)]
  {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
      let event = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("the program should update its title");
      if event == SessionEvent::Title(title.into()) {
        break;
      }
    }
    assert_eq!(probe(), busy, "wrong activity for {title}");
    session.write(&b"next\n"[..]);
  }
  wait_for_exit(&receiver);
}

#[cfg(unix)]
#[test]
fn a_claude_code_title_reports_idle_and_working_states() {
  let (session, receiver) = run(
    r#"set -m
/bin/sh -c 'printf "\033]0;✳ Claude Code\007"; read -r line; printf "\033]0;⠂ Claude Code\007"; read -r line; printf "\033]0;✳ Claude Code\007"; read -r line'
printf done"#,
  );
  let probe = session.foreground_job_probe().unwrap();
  let (group, conversation) = (session.foreground_group_probe().unwrap(), session.conversation_probe().unwrap());
  for (title, busy) in [("✳ Claude Code", false), ("⠂ Claude Code", true), ("✳ Claude Code", false)] {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
      let event = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("the program should update its title");
      if event == SessionEvent::Title(title.into()) {
        break;
      }
    }
    assert_eq!(probe(), busy, "wrong activity for {title}");
    // Working or waiting, the program holds a conversation.
    assert!(group().is_some_and(&conversation), "no conversation for {title}");
    session.write(&b"next\n"[..]);
  }
  wait_for_exit(&receiver);
}

#[test]
fn links_are_resolved_from_terminal_cells() {
  let (session, receiver) =
    run("printf '界 https://example.com/path).\\n\\033]8;;https://example.org/target\\007label\\033]8;;\\007\\n(/tmp/example)'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("label"));
  let snapshot = session.snapshot(&Palette::light());
  assert_eq!(snapshot.link_at(0, 3).as_deref(), Some("https://example.com/path"));
  assert_eq!(snapshot.link_at(0, 0), None);
  assert_eq!(snapshot.link_at(1, 1).as_deref(), Some("https://example.org/target"));
  assert_eq!(snapshot.link_at(2, 2).as_deref(), Some("/tmp/example"));
}

#[test]
fn wrapped_file_paths_resolve_from_each_row() {
  let (session, receiver) = run("printf 'Open /private/tmp/claude-501/example/scratchpad/icon-a.png now'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("icon-a.png"));
  let snapshot = session.snapshot(&Palette::light());
  let expected = Some("/private/tmp/claude-501/example/scratchpad/icon-a.png");
  assert_eq!(snapshot.link_at(0, 6).as_deref(), expected);
  assert_eq!(snapshot.link_at(1, 2).as_deref(), expected);
  assert_eq!(snapshot.link_range_at(0, 6).map(|(_, start, end)| (start, end)), Some((5, 40)));
  assert_eq!(snapshot.link_at(1, 19), None);
}

#[test]
fn input_is_echoed_by_the_program() {
  let (session, receiver) = run("read line; printf \"got:%s\" \"$line\"");
  session.write(b"abc\r".to_vec());
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("got:abc"));
  assert!(session.snapshot(&Palette::light()).text().contains("got:abc"));
}

#[test]
fn resize_changes_the_snapshot_size() {
  let (session, receiver) = run("sleep 0.2");
  session.resize(60, 8);
  let snapshot = session.snapshot(&Palette::dark());
  assert_eq!((snapshot.columns, snapshot.lines.len()), (60, 8));
  wait_for_exit(&receiver);
}

#[test]
fn background_color_queries_use_the_session_palette() {
  for palette in [Palette::light(), Palette::dark()] {
    let expected = format!(
      "{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}",
      palette.background.r, palette.background.r, palette.background.g, palette.background.g, palette.background.b, palette.background.b
    );
    let script = format!(
      "import os,select,termios,tty; tty.setraw(0); os.write(1, b'\\x1b]11;?\\x07'); r,_,_=select.select([0],[],[],3); data=os.read(0,128) if r else b''; os.write(1, b'MATCH' if b'{expected}' in data else b'MISMATCH')"
    );
    let (sender, receiver) = mpsc::channel();
    let options = SessionOptions {
      program: Some(("python3".into(), vec!["-c".into(), script])),
      working_directory: None,
      palette: Some(palette.clone()),
      ..Default::default()
    };
    let session = Session::spawn(options, 40, 5, move |event| {
      let _ = sender.send(event);
    })
    .unwrap();
    wait_for_exit(&receiver);
    wait_for_screen(&session, |snapshot| snapshot.text().contains("MATCH"));
    assert!(session.snapshot(&palette).text().contains("MATCH"));
    assert!(!session.snapshot(&palette).text().contains("MISMATCH"));
  }
}

#[cfg(unix)]
#[test]
fn reports_the_shell_working_directory() {
  let (session, receiver) = run("cd /tmp; printf ready; sleep 3");
  wait_for_screen(&session, |snapshot| snapshot.text().contains("ready"));
  for _ in 0..50 {
    session.refresh_directory();
  }
  let deadline = Instant::now() + Duration::from_secs(5);
  let mut directory = None;
  while Instant::now() < deadline {
    if let Ok(SessionEvent::Directory(path)) = receiver.recv_timeout(Duration::from_millis(100)) {
      directory = Some(path);
      break;
    }
  }
  assert_eq!(directory.unwrap().canonicalize().unwrap(), std::path::Path::new("/tmp").canonicalize().unwrap());
  let deadline = Instant::now() + Duration::from_millis(700);
  while Instant::now() < deadline {
    assert!(!matches!(receiver.recv_timeout(Duration::from_millis(50)), Ok(SessionEvent::Directory(_))));
  }
}

/// Requests that never pause for as long as a read takes still get an answer.
#[cfg(unix)]
#[test]
fn reports_the_working_directory_while_requests_keep_arriving() {
  let (session, receiver) = run("cd /tmp; printf ready; sleep 5");
  wait_for_screen(&session, |snapshot| snapshot.text().contains("ready"));
  let deadline = Instant::now() + Duration::from_secs(3);
  let mut reported = false;
  while !reported && Instant::now() < deadline {
    session.refresh_directory();
    reported = matches!(receiver.recv_timeout(Duration::from_millis(20)), Ok(SessionEvent::Directory(_)));
  }
  assert!(reported);
}

#[cfg(unix)]
#[test]
fn reads_the_shell_working_directory_on_demand() {
  let (session, _receiver) = run("cd /tmp; printf ready; sleep 3");
  wait_for_screen(&session, |snapshot| snapshot.text().contains("ready"));
  let directory = session.current_directory().expect("the shell directory");
  assert_eq!(directory.canonicalize().unwrap(), std::path::Path::new("/tmp").canonicalize().unwrap());
}

/// The default shell starts through `login` on macOS; its directory must still be found.
#[cfg(unix)]
#[test]
fn reads_the_directory_of_the_default_login_shell() {
  let (sender, _receiver) = mpsc::channel();
  let options = SessionOptions { program: None, working_directory: None, palette: None, ..Default::default() };
  let session = Session::spawn(options, 40, 5, move |event| {
    let _ = sender.send(event);
  })
  .unwrap();
  std::thread::sleep(Duration::from_millis(1500));
  session.write(&b"cd /tmp\n"[..]);
  let expected = std::path::Path::new("/tmp").canonicalize().unwrap();
  let deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < deadline {
    if session.current_directory().and_then(|directory| directory.canonicalize().ok()) == Some(expected.clone()) {
      let probe = session.foreground_job_probe().unwrap();
      assert!(!probe(), "the default login shell should be idle at its prompt");
      check_foreground_activity(&session, probe);
      return;
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  panic!("the shell directory was not found, got {:?}", session.current_directory());
}

#[test]
fn programs_are_told_the_terminal_type_and_a_locale() {
  let (session, receiver) = run("printf '%s|%s' \"$TERM\" \"${LANG:-none}\"");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains('|'));
  let text = session.snapshot(&Palette::light()).text();
  assert!(text.starts_with("xterm-256color|"), "{text}");
  assert!(!text.ends_with("|none"), "{text}");
}

#[test]
fn mouse_and_screen_modes_follow_the_program() {
  let (session, _receiver) = run("printf '\\033[?1002h\\033[?1006h\\033[?1049h'; sleep 2");
  let deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < deadline && !session.modes().alt_screen {
    std::thread::sleep(Duration::from_millis(20));
  }
  let modes = session.modes();
  assert!(modes.mouse_drag && modes.sgr_mouse && modes.alt_screen && modes.mouse_reporting());
  assert!(!modes.mouse_motion && !modes.focus_reporting);
}

#[test]
fn clearing_the_history_keeps_the_screen() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo line$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.history_size > 0);
  session.clear_history();
  let snapshot = session.snapshot(&Palette::light());
  assert_eq!((snapshot.history_size, snapshot.scrolled), (0, 0));
  assert!(snapshot.text().contains("line29"));
}

#[test]
fn text_that_wraps_is_marked_and_separate_lines_are_not() {
  let (session, receiver) = run("printf '%050d\\nshort' 7");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("short"));
  let snapshot = session.snapshot(&Palette::light());
  assert_eq!(snapshot.wrapped[..3], [true, false, false]);
}

#[test]
fn hyperlinks_report_the_cells_they_cover() {
  let (session, receiver) = run("printf 'go \\033]8;;https://example.org/\\007here\\033]8;;\\007 now'");
  wait_for_exit(&receiver);
  let snapshot = session.snapshot(&Palette::light());
  assert!(snapshot.text().contains("now"));
  assert_eq!(snapshot.link_range_at(0, 5), Some(("https://example.org/".to_owned(), 3, 7)));
  assert_eq!(snapshot.link_range_at(0, 8), None);
}

#[test]
fn clipboard_requests_from_programs_reach_the_interface() {
  let (_session, receiver) = run("printf '\\033]52;c;aGVsbG8=\\007'; sleep 1");
  let deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < deadline {
    if let Ok(SessionEvent::ClipboardStore(text)) = receiver.recv_timeout(Duration::from_millis(100)) {
      assert_eq!(text, "hello");
      return;
    }
  }
  panic!("no clipboard request arrived");
}

#[test]
fn search_covers_history_and_ignores_case_unless_asked() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo Needle$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.history_size > 0 && snapshot.text().contains("Needle29"));
  let hits = session.find("needle1", false);
  assert_eq!(hits.len(), 11);
  assert!(hits[0].line < 0, "the oldest hit lives in the history");
  assert_eq!((hits[0].start, hits[0].end), (0, 7));
  assert_eq!(session.find("needle1", true).len(), 0);
  assert_eq!(session.find("", false).len(), 0);
}

#[test]
fn revealing_a_hit_scrolls_to_it_and_highlights_mark_the_current_one() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo Needle$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.history_size > 0 && snapshot.text().contains("Needle29"));
  let hits = session.find("needle", false);
  let oldest = hits[0];
  assert!(session.highlights("needle", false, None).iter().all(|highlight| !highlight.current));
  assert!(session.reveal(oldest));
  assert!(!session.reveal(oldest));
  let current: Vec<_> = session.highlights("needle", false, Some(oldest)).into_iter().filter(|highlight| highlight.current).collect();
  assert_eq!(current.len(), 1);
  assert_eq!((current[0].start, current[0].end), (0, 6));
}

#[test]
fn search_measures_wide_characters_in_cells() {
  let (session, receiver) = run("printf 'a界b 界b'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("界b"));
  let hits = session.find("界b", true);
  assert_eq!(hits.iter().map(|hit| (hit.start, hit.end)).collect::<Vec<_>>(), [(1, 4), (5, 8)]);
}

/// Regex search includes scrollback, reports wide-cell positions, and surfaces invalid patterns.
#[test]
fn regex_search_handles_history_unicode_and_invalid_patterns() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo 界Needle$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.history_size > 0 && snapshot.text().contains("Needle29"));
  let hits = session.find_regex("界needle(1[0-2])", false).unwrap();
  assert_eq!(hits.len(), 3);
  assert!(hits[0].line < 0);
  assert_eq!((hits[0].start, hits[0].end), (0, 10));
  assert!(session.find_regex("[", true).is_err());
  assert!(session.find_regex("^", true).unwrap().is_empty());
}

#[test]
fn growing_keeps_a_prompt_that_followed_padded_row_on_its_own_line() {
  // The shell shows an inverse prompt marker and fills the rest of the row with spaces.
  let (session, receiver) = run("printf '^C\\033[7m%%\\033[27m%40s\\r%39s\\rPROMPT' '' ''");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.line_text(1).starts_with("PROMPT"));
  assert!(session.resize(80, 5));
  let snapshot = session.snapshot(&Palette::light());
  assert!(!snapshot.line_text(0).contains("PROMPT"), "{:?}", snapshot.line_text(0));
  assert!(snapshot.line_text(1).starts_with("PROMPT"), "{:?}", snapshot.line_text(1));
}

#[test]
fn repeated_resizes_reflow_padded_terminal_output_as_one_line() {
  let (session, receiver) = run("printf '%-40s%s\\nPROMPT' 'left column' 'right column'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.line_text(1).starts_with("right column"));
  let expected = format!("{:<40}right column", "left column");
  for width in [72, 40, 80, 32, 72] {
    assert!(session.resize(width, 5));
    let snapshot = session.snapshot(&Palette::light());
    if width >= expected.len() {
      assert_eq!(session.find(&expected, true).len(), 1, "width {width}: {:?}", snapshot.text());
    }
  }
}

#[test]
fn terminal_bell_is_reported_to_the_interface() {
  let (_session, receiver) = run("printf '\\a'; sleep 1");
  let deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < deadline {
    if let Ok(SessionEvent::Bell) = receiver.recv_timeout(Duration::from_millis(100)) {
      return;
    }
  }
  panic!("the terminal bell was not reported");
}

#[test]
fn a_finished_program_reports_its_exit_code() {
  let (sender, receiver) = std::sync::mpsc::channel();
  let _session = Session::spawn(
    SessionOptions { program: Some(("/bin/sh".into(), vec!["-c".into(), "exit 7".into()])), ..SessionOptions::default() },
    80,
    24,
    move |event| {
      let _ = sender.send(event);
    },
  )
  .unwrap();
  let deadline = std::time::Instant::now() + Duration::from_secs(5);
  loop {
    let event = receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).expect("the program exits");
    if let SessionEvent::Exit(code) = event {
      assert_eq!(code, Some(7));
      break;
    }
  }
}

#[cfg(unix)]
#[test]
fn terminating_a_program_reports_a_signal_exit() {
  let (session, receiver) = run("while :; do sleep 1; done");
  session.terminate().unwrap();
  let deadline = Instant::now() + Duration::from_secs(5);
  loop {
    let event = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("the program exits");
    if let SessionEvent::Exit(code) = event {
      assert_eq!(code, Some(137));
      break;
    }
  }
}

#[cfg(unix)]
#[test]
fn history_is_bounded_by_the_requested_scrollback() {
  let program = ("/bin/sh".to_string(), vec!["-c".to_string(), "i=0; while [ $i -lt 2000 ]; do echo line$i; i=$((i+1)); done".to_string()]);
  let options = SessionOptions { program: Some(program), scrollback: Some(100), ..SessionOptions::default() };
  let (sender, receiver) = std::sync::mpsc::channel();
  let sender = std::sync::Mutex::new(sender);
  let session = Session::spawn(options, 80, 10, move |event| {
    if let SessionEvent::Exit(_) = event {
      let _ = sender.lock().unwrap().send(());
    }
  })
  .unwrap();
  receiver.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
  // The last line is found; the first has been dropped from a history of a hundred lines.
  assert!(!session.find("line1999", true).is_empty());
  assert!(session.find("line500", true).is_empty());
}

#[test]
fn a_flood_of_output_stays_within_the_scrollback() {
  let (sender, receiver) = mpsc::channel();
  let options = SessionOptions {
    program: Some(("/bin/sh".into(), vec!["-c".into(), "seq 1 200000".into()])),
    working_directory: None,
    palette: None,
    scrollback: Some(500),
    ..Default::default()
  };
  let session = Session::spawn(options, 40, 5, move |event| {
    let _ = sender.send(event);
  })
  .unwrap();
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("200000"));
  let snapshot = session.snapshot(&Palette::light());
  assert!(snapshot.text().contains("200000"));
  assert_eq!(snapshot.history_size, 500);
}

#[cfg(unix)]
#[test]
fn dropping_a_session_ends_its_shell() {
  let dir = tempfile::tempdir().unwrap();
  let marker = dir.path().join("hung-up");
  let (session, _receiver) = run(&format!("trap 'echo bye > {}; exit 0' HUP; echo ready; while :; do sleep 0.05; done", marker.display()));
  wait_for_screen(&session, |snapshot| snapshot.text().contains("ready"));
  drop(session);
  let deadline = Instant::now() + Duration::from_secs(5);
  while !marker.exists() && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(20));
  }
  assert!(marker.exists(), "the shell was not told to stop");
}

#[cfg(unix)]
#[test]
fn sustained_output_is_read_quickly_and_the_screen_is_intact() {
  let started = Instant::now();
  let (session, receiver) = run("seq 1 999999; echo end-of-output");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("end-of-output"));
  println!("999,999 lines of output: {:?}", started.elapsed());
  // Nothing was lost or torn: the last numbers are still in order above the marker.
  let text = session.snapshot(&Palette::light()).text();
  assert!(text.contains("999998") && text.contains("999999"), "{text}");
}

/// What a phone is sent: a bounded part of the history with the screen, colors kept, blank ends left out and secrets removed
/// even where a line wrapped in the middle of one.
#[test]
fn styled_tail_is_bounded_and_redacted() {
  let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD";
  let (session, receiver) =
    run(&format!("i=0; while [ $i -lt 30 ]; do echo line$i; i=$((i + 1)); done; printf '\\033[31mred\\033[0m   \\n'; echo {token}; printf done"));
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("done"));
  let tail = session.styled_tail(3, &Palette::dark());
  let text: Vec<String> = tail.rows.iter().map(|row| row.iter().map(|span| span.text.as_str()).collect()).collect();
  // Five rows of screen and three of history at most.
  assert!(tail.rows.len() <= 8, "{text:?}");
  assert!(tail.history_size > 3);
  assert!(!text.join("").contains("ghp_"), "{text:?}");
  assert!(text.iter().any(|row| row == "red"), "{text:?}");
  let red = tail.rows.iter().flatten().find(|span| span.text == "red").unwrap();
  assert_ne!(red.foreground, Palette::dark().foreground);
  let (row, column) = tail.cursor.unwrap();
  assert_eq!(column, 4);
  assert_eq!(text[row], "done");
}

/// A redraw shares the rows that did not change with the snapshot before, and builds the others anew.
#[test]
fn only_changed_rows_are_built_again() {
  let (session, receiver) = run("printf 'first\\nsecond'");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.line_text(1) == "second");
  let palette = Palette::light();
  let (before, after) = (session.snapshot(&palette), session.snapshot(&palette));
  assert!(before.lines.iter().zip(&after.lines).all(|(before, after)| std::sync::Arc::ptr_eq(before, after)));

  // Another palette colors every row differently, so none of them may be reused.
  let dark = session.snapshot(&Palette::dark());
  assert_eq!(dark.line_text(0), "first");
  assert_ne!(dark.lines[0][0].foreground, after.lines[0][0].foreground);
}

/// Scrolling moves the text to other rows, which must then show what is there now.
#[test]
fn rows_follow_the_viewport_when_it_scrolls() {
  let (session, receiver) = run("i=0; while [ $i -lt 30 ]; do echo line$i; i=$((i + 1)); done");
  wait_for_exit(&receiver);
  wait_for_screen(&session, |snapshot| snapshot.text().contains("line29"));
  let live = session.snapshot(&Palette::light()).text();
  assert!(session.scroll(3));
  let scrolled = session.snapshot(&Palette::light());
  assert_eq!(scrolled.line_text(3), live.lines().next().unwrap());
  assert!(session.scroll_to(0));
  assert_eq!(session.snapshot(&Palette::light()).text(), live);
}
