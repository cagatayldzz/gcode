//! Terminals, project scripts and their panels.

use super::*;

#[gpui_kit::test]
fn project_scripts_run_only_on_request_and_keep_the_terminal_output(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  let project = data.path().join("project");
  let marker = project.join("script-ran");
  fs::write(project.join("Makefile"), "smoke:\n\tprintf ran > script-ran\n").unwrap();

  cx.dispatch_action(handle, ws_ui::ShowProjectScripts);
  draw_every_window(cx);
  assert!(!marker.exists());
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("script-Makefile-smoke-Run", cx);
  })
  .unwrap();
  allow_shell_threads(cx);
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
  while !marker.exists() && std::time::Instant::now() < deadline {
    std::thread::sleep(std::time::Duration::from_millis(10));
    cx.run_until_parked();
  }
  assert_eq!(fs::read_to_string(marker).unwrap(), "ran");
  draw_every_window(cx);

  cx.dispatch_action(handle, ws_ui::ShowProjectScripts);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("script-Makefile-smoke-Show Output").is_some());
  })
  .unwrap();
}

/// A project the user has not trusted does not run its scripts: Run asks for trust first and starts nothing.
#[gpui_kit::test]
fn an_untrusted_project_does_not_run_its_scripts(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let project = data.path().join("project");
  let marker = project.join("script-ran");
  fs::write(project.join("Makefile"), "smoke:\n\tprintf ran > script-ran\n").unwrap();

  cx.dispatch_action(handle, ws_ui::ShowProjectScripts);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("script-Makefile-smoke-Run", cx);
  })
  .unwrap();
  allow_shell_threads(cx);
  std::thread::sleep(std::time::Duration::from_millis(500));
  cx.run_until_parked();
  assert!(!marker.exists(), "the script must wait for the user's trust");
  assert!(!data.path().join("trust.json").exists(), "asking must not trust the project by itself");
}

// The rail's terminal belongs to no project: it opens beside the project's own terminals, and asking for it again keeps it.
#[gpui_kit::test]
fn the_computer_terminal_leaves_the_project_terminals_alone(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  // The second request must not close what the first one opened: the rail's button leads to a page and does not toggle it.
  for _ in 0..2 {
    cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
    allow_shell_threads(cx);
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(has_terminal_pane(window));
    })
    .unwrap();
  }
}

/// An action that asks for the right opens its terminal in the panel there, and the drawer stays closed.
#[gpui_kit::test]
fn an_action_can_open_its_terminal_at_the_right(cx: &mut TestAppContext) {
  let actions = serde_json::json!([{ "name": "hello", "command": "echo hello", "right": true }]);
  let (_data, handle) = open_window_with_actions(cx, true, serde_json::json!([]), actions);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("card-action-hello", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-shell-close").is_some(), "the panel has the action's terminal");
    assert!(window.try_find("drawer-add").is_none(), "the drawer is not opened");
  })
  .unwrap();
}

/// The card lists the commands of the project's `tasks.json` after the user's own, and one saved under the same name replaces the
/// file's.
#[gpui_kit::test]
fn the_card_lists_the_commands_of_the_project_file(cx: &mut TestAppContext) {
  let actions = serde_json::json!([{ "name": "hello", "command": "echo hello" }]);
  let (data, handle) = open_window_with_actions(cx, true, serde_json::json!([]), actions);
  write_tasks(&data.path().join("project"), &[("hello", "echo other"), ("check", "echo check")]);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let left = |id: &'static str| window.find(id).bounds().left();
    assert!(left("card-action-hello") < left("card-action-check"), "the saved action is first");
    window.click("card-action-check", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("drawer-add").is_some(), "the file's command runs in the drawer");
  })
  .unwrap();
}

/// A refused SSH sign-in keeps the pane with the reason, and Reconnect runs the same connection again.
#[cfg(unix)]
#[gpui_kit::test]
fn a_failed_ssh_connection_stays_and_can_be_tried_again(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  let log = data.path().join("ssh.log");
  let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
  // Restored below; the scratch directory's turn keeps other window tests from starting programs meanwhile.
  let path = std::env::var_os("PATH").unwrap_or_default();
  std::env::set_var("PATH", std::env::join_paths(std::iter::once(fixtures).chain(std::env::split_paths(&path))).unwrap());
  std::env::set_var("SSH_STAND_IN_LOG", &log);

  cx.dispatch_action(handle, ws_ui::NewSshTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.input("git@example.test", cx)).unwrap();
  cx.simulate_keystrokes(handle, "enter");
  let attempts = |log: &Path| fs::read_to_string(log).map_or(0, |text| text.lines().count());
  let wait_for_notice = |cx: &mut TestAppContext, count: usize| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut shown = false;
    while !shown && std::time::Instant::now() < deadline {
      std::thread::sleep(std::time::Duration::from_millis(20));
      draw_every_window(cx);
      shown = attempts(&log) == count
        && cx
          .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("ssh-reconnect").is_some()
          })
          .unwrap();
    }
    assert!(shown, "no notice after attempt {count}: {:?}", fs::read_to_string(&log));
  };
  wait_for_notice(cx, 1);
  cx.update_window(handle, |_, window, cx| window.click("ssh-reconnect", cx)).unwrap();
  wait_for_notice(cx, 2);
  std::env::set_var("PATH", path);
  std::env::remove_var("SSH_STAND_IN_LOG");
  assert_eq!(fs::read_to_string(&log).unwrap(), "-- git@example.test\n".repeat(2));
}

/// Restarting into an update while a script still runs says what would be ended and goes on only when confirmed. The simulated
/// update is used: nothing is downloaded or installed.
#[cfg(unix)]
#[gpui_kit::test]
fn restarting_for_an_update_asks_before_ending_running_commands(cx: &mut TestAppContext) {
  cx.update(|cx| cx.set_global(ws_simulations::Simulation));
  let (data, handle) = open_window_with_project_trust(cx, true);
  let project = data.path().join("project");
  fs::write(project.join("Makefile"), "wait:\n\tsleep 30\n").unwrap();
  let has = |cx: &mut TestAppContext, id: &'static str| {
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find(id).is_some()
    })
    .unwrap()
  };
  let click = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };

  assert!(has(cx, "rail-update"));
  click(cx, "rail-update");
  for (delay, _) in ws_simulations::UPDATE_TIMELINE {
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
  }
  cx.dispatch_action(handle, ws_ui::ShowProjectScripts);
  draw_every_window(cx);
  click(cx, "script-Makefile-wait-Run");
  allow_shell_threads(cx);
  click(cx, "rail-update");
  assert!(has(cx, "rail-update"), "the update must wait for an answer");
  cx.simulate_keystrokes(handle, "enter");
  assert!(!has(cx, "rail-update"), "confirmed: the simulated restart ran");
}

/// The dashboard lists every project.
#[gpui_kit::test]
fn the_projects_dashboard_lists_the_open_project(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let project = data.path().join("project");
  cx.dispatch_action(handle, ws_ui::ShowProjectsDashboard);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find(SharedString::from(format!("overview-project-{}", project.display()))).is_some());
  })
  .unwrap();
}
