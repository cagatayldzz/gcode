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

// The rail's terminal belongs to no project: it opens beside the project's own terminals and gives way to them again.
#[gpui_kit::test]
fn the_computer_terminal_leaves_the_project_terminals_alone(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  for shown in [true, false] {
    cx.dispatch_action(handle, ws_ui::ToggleFullTerminal);
    allow_shell_threads(cx);
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert_eq!(has_terminal_pane(window), shown);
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
    let top = |id: &'static str| window.find(id).bounds().top();
    assert!(top("card-action-hello") < top("card-action-check"), "the saved action is first");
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
