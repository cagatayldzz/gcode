//! Opens the real window headlessly and draws it, so a panic while building or drawing it (for example a style that is set
//! twice) fails here and not only when the app is launched.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext, SharedString, TestAppContext};
use std::{
  fs,
  path::Path,
  sync::{Mutex, MutexGuard},
};
use ws_storage::Profile;

mod build_profile;
#[path = "../common/commit_service.rs"]
mod commit_service;
mod editor;
mod git;
mod idle_profile;
#[cfg(unix)]
mod kept_terminals;
mod settings;
mod spotify;
mod terminal;
mod threads;
mod window;

/// A fresh temporary data directory that the test owns until it is dropped. `<prefix>_DATA_DIR` is shared by the whole process, so
/// the tests take turns.
struct Scratch {
  dir: tempfile::TempDir,
  _turn: MutexGuard<'static, ()>,
}

impl Scratch {
  fn path(&self) -> &Path {
    self.dir.path()
  }
}

/// Points the data directory at a fresh temporary folder, so that the test never reads or writes the user's own data.
fn scratch_data_dir() -> Scratch {
  static TURN: Mutex<()> = Mutex::new(());
  let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let dir = tempfile::tempdir().expect("create a data directory");
  std::env::set_var(ws_product::env_name("DATA_DIR"), dir.path());
  // The welcome dialog is for a first launch; the tests that are about something else start as someone who has seen it.
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&dir.path().join("preferences.json")).unwrap();
  // Tests that commit need a message, which must not come from whatever the machine has set up.
  commit_service::use_stand_in();
  Scratch { dir, _turn: turn }
}

/// Records that the profile trusts `project`, as after the user approved it.
fn trust(data: &Scratch, project: &Path) {
  // Trust is recorded under the canonical folder, which differs from the temporary path on macOS.
  let canonical = project.canonicalize().expect("canonical project folder");
  let mut trust = ws_storage::Trust::default();
  trust.trust(&canonical);
  trust.save(&data.path().join("trust.json")).expect("write trust");
}

/// A window with a project starts a real shell, and its PTY thread wakes the foreground executor from outside the test thread.
/// The test scheduler reports that as non-determinism unless it is told that other threads are expected.
fn allow_shell_threads(cx: &TestAppContext) {
  cx.executor().allow_parking();
}

fn draw_every_window(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Detects a visible terminal by its pane controls, whatever else the window shows.
// A shell shows its header's close button, or its card in the list of the computer's terminal, which has no header.
fn has_terminal_pane(window: &gpui_kit::Window) -> bool {
  use gpui_kit::test::TestQueryExt as _;

  window.elements().iter().any(|element| {
    element
      .path()
      .iter()
      .any(|id| matches!(id, gpui_kit::ElementId::Name(name) if name.starts_with("terminal-close-") || name.starts_with("terminal-card-")))
  })
}

/// Opens the only saved conversation of an open window from the thread column, and returns the window.
fn open_saved_conversation(cx: &mut TestAppContext) -> gpui_kit::AnyWindowHandle {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
  draw_every_window(cx);
  let click = |window: &mut gpui_kit::Window, point, cx: &mut gpui_kit::App| {
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  };
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the card");
    click(window, card.bounds().center(), cx);
  })
  .unwrap();
  draw_every_window(cx);
  handle
}

/// Opens a window whose profile has one project, and returns it with the data directory that holds the project.
fn open_window_with_project(cx: &mut TestAppContext) -> (Scratch, gpui_kit::AnyWindowHandle) {
  open_window_with_project_trust(cx, false)
}

/// Like [`open_window_with_project`]; with `trusted` the profile already trusts the project, as after the user approved it.
fn open_window_with_project_trust(cx: &mut TestAppContext, trusted: bool) -> (Scratch, gpui_kit::AnyWindowHandle) {
  open_window_with_trust_grants(cx, trusted, serde_json::json!([]))
}

/// Like [`open_window_with_project_trust`], with these grants in the profile's trust file (the project is `{project}` in them).
fn open_window_with_trust_grants(cx: &mut TestAppContext, trusted: bool, grants: serde_json::Value) -> (Scratch, gpui_kit::AnyWindowHandle) {
  open_window_with_actions(cx, trusted, grants, serde_json::json!([]))
}

/// Like [`open_window_with_trust_grants`], with these saved actions on the project.
fn open_window_with_actions(
  cx: &mut TestAppContext,
  trusted: bool,
  grants: serde_json::Value,
  actions: serde_json::Value,
) -> (Scratch, gpui_kit::AnyWindowHandle) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).expect("create the project");
  if trusted {
    // Trust is recorded under the canonical folder, which differs from the temporary path on macOS.
    let canonical = project.canonicalize().expect("canonical project folder");
    let grants = grants.to_string().replace("{project}", &canonical.to_string_lossy());
    let grants: serde_json::Value = serde_json::from_str(&grants).expect("grants");
    fs::write(data.path().join("trust.json"), serde_json::json!({ "projects": [canonical], "grants": grants }).to_string()).expect("write trust");
  }
  fs::write(
    data.path().join("projects.json"),
    serde_json::json!({ "projects": [{ "path": project, "actions": actions }], "active": project }).to_string(),
  )
  .expect("write the project list");
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  (data, handle)
}

/// An extension with a panel, which the tests register in place of the extensions of the app.
struct Demo;

/// The panel of [`Demo`]: a line in the sidebar and another on its page.
struct DemoPanel;

impl ws_extensions::Extension for Demo {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("demo", "Demo", "", "", "0.1.0", "icons/package.svg");
    &INFO
  }

  fn panel(&self) -> Option<ws_extensions::PanelSpec> {
    Some(ws_extensions::PanelSpec { id: "demo", title: "Demo", icon: "icons/package.svg", create: || Box::new(DemoPanel) })
  }
}

impl ws_extensions::Panel for DemoPanel {
  fn update(&mut self, _: &ws_extensions::Event, _: &ws_extensions::Fields, _: &dyn ws_extensions::Host) -> Vec<ws_extensions::Effect> {
    Vec::new()
  }

  fn view(&self) -> ws_extensions::View {
    ws_extensions::View::sidebar(ws_extensions::Node::text("Hello")).page(Some(ws_extensions::Node::text("A page")))
  }
}

/// Switches the extensions with these ids on in the scratch data directory, as the Extensions view would.
fn enable_extensions(data: &Scratch, ids: &[&str]) {
  fs::write(data.path().join("extensions.json"), serde_json::json!({ "enabled": ids }).to_string()).unwrap();
}

/// Makes the extensions of the tests the extensions of the app; call it before `ws_ui::init`.
fn use_test_extensions(cx: &mut gpui_kit::App) {
  let registry = ws_extensions::Registry::new([std::sync::Arc::new(Demo) as std::sync::Arc<dyn ws_extensions::Extension>]);
  ws_ui::use_extensions(registry, cx);
}

/// Switches the window to `project` as the user does without the keys of a list: its name in the command palette.
fn switch_from_palette(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, project: &Path) {
  cx.dispatch_action(handle, ws_ui::OpenCommandPalette);
  draw_every_window(cx);
  cx.simulate_input(handle, project.file_name().and_then(|name| name.to_str()).expect("a folder name"));
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
}

/// Whether a terminal pane is drawn, told by the menu button of its header.
fn shows_a_terminal(window: &mut gpui_kit::Window) -> bool {
  use gpui_kit::test::TestQueryExt as _;

  window.elements().iter().any(|element| format!("{:?}", element.path().last()).contains("terminal-hide-"))
}

/// Writes a `tasks.json` with these names and commands into the config folder of `project`.
fn write_tasks(project: &std::path::Path, tasks: &[(&str, &str)]) {
  let config = project.join(ws_storage::config_folder());
  fs::create_dir_all(&config).unwrap();
  let tasks: Vec<_> = tasks.iter().map(|(name, command)| serde_json::json!({ "name": name, "command": command })).collect();
  fs::write(config.join("tasks.json"), serde_json::json!({ "tasks": tasks }).to_string()).unwrap();
}

/// Stands in for the Automations extension, which the interface only knows by its id.
struct AutomationsSwitch;

impl ws_extensions::Extension for AutomationsSwitch {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("automations", "Automations", "", "", "0.1.0", "icons/calendar-clock.svg");
    &INFO
  }
}

/// A project whose repository has a commit on `main`, with one saved conversation, and its window.
fn open_project_with_thread(cx: &mut TestAppContext, thread: serde_json::Value) -> (Scratch, git2::Repository, gpui_kit::AnyWindowHandle) {
  open_project_with_threads(cx, thread, &[])
}

/// Like [`open_project_with_thread`], with further threads saved beside the first one; each needs an `id` of its own.
fn open_project_with_threads(
  cx: &mut TestAppContext,
  thread: serde_json::Value,
  others: &[serde_json::Value],
) -> (Scratch, git2::Repository, gpui_kit::AnyWindowHandle) {
  open_project_beside(cx, thread, others, &[])
}

/// Like [`open_project_with_threads`], with further projects listed after the open one, as folders of these names.
fn open_project_beside(
  cx: &mut TestAppContext,
  thread: serde_json::Value,
  others: &[serde_json::Value],
  beside: &[&str],
) -> (Scratch, git2::Repository, gpui_kit::AnyWindowHandle) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  let repository = git2::Repository::init(&project).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  {
    let signature = git2::Signature::now("Test", "test@example.com").unwrap();
    let tree = repository.find_tree(repository.index().unwrap().write_tree().unwrap()).unwrap();
    repository.commit(Some("HEAD"), &signature, &signature, "start", &tree, &[]).unwrap();
  }
  trust(&data, &project);
  let mut listed = vec![serde_json::json!({ "path": project })];
  for name in beside {
    fs::create_dir_all(data.path().join(name)).unwrap();
    listed.push(serde_json::json!({ "path": data.path().join(name), "listed": true }));
  }
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": listed, "active": project }).to_string()).unwrap();
  let mut saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Talk", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Talk", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  saved.as_object_mut().unwrap().extend(thread.as_object().unwrap().clone());
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  for other in others {
    let mut saved = serde_json::json!({ "project": project, "folder": project, "assistant": "claude" });
    saved.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
    let id = saved["id"].as_str().expect("an id").to_string();
    fs::write(data.path().join(format!("conversations/{id}.json")), saved.to_string()).unwrap();
  }
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  (data, repository, handle)
}

/// Whether the branch menu offers `name`.
fn branch_is_listed(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, name: &str) -> bool {
  // The menu opens from the Git tab's branch button. A thread on screen covers the tab, so the window goes to the code first.
  for button in ["code-view", "git-view"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      if window.try_find("branch-trigger").is_none() {
        window.click(button, cx);
      }
    })
    .unwrap();
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("branch-trigger", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("branch-main").is_some(), "the menu is open");
    window.try_find(SharedString::from(format!("branch-{name}"))).is_some()
  })
  .unwrap()
}

/// Opens the thread of the column, so that its conversation and the footer under it are drawn.
fn open_thread(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the row");
    let point = row.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
}
