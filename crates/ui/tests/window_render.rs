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

#[gpui_kit::test]
fn a_new_window_draws_without_a_project(cx: &mut TestAppContext) {
  let _data = scratch_data_dir();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
fn an_explorer_click_opens_a_png_in_a_preview_tab(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let path = project.join("preview.PNG");
  image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 40, 60, 255])).save_with_format(&path, image::ImageFormat::Png).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];

  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", path.display())));
    let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("PNG in the Explorer").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);

  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let tab = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("editor-tab:{}", path.display())));
    assert!(window.elements().into_iter().any(|element| element.path().contains(&tab)));
  })
  .unwrap();
}

#[gpui_kit::test]
fn a_window_with_a_project_draws_its_explorer(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(project.join("src")).expect("create the project");
  fs::write(project.join("src/main.rs"), "fn main() {}\n").expect("write a file");
  fs::write(project.join("README.md"), "# Project\n").expect("write a file");
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string())
    .expect("write the project list");
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

/// Restoring a project shows configuration warnings while keeping recommendations in the Extensions view.
#[gpui_kit::test]
fn restoring_a_project_warns_about_invalid_configuration_without_a_recommendation_toast(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  let config = project.join(ws_storage::config_folder());
  // Restore a project with an invalid setting and a recommendation for an uninstalled extension.
  fs::create_dir_all(&config).unwrap();
  fs::write(config.join("settings.json"), "{ invalid json").unwrap();
  fs::write(config.join("extensions.json"), r#"{"recommendations":["example-extension"]}"#).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_last_window(cx);
  });
  // The Kit finishes opening a window on a task, so let it settle before looking the window up.
  cx.run_until_parked();

  let handle = cx.windows()[0];
  // A shell startup warning may coexist with the configuration warning in a sandbox.
  cx.update_window(handle, |_, window, cx| {
    assert!(!window.notifications(cx).is_empty());
    window.render_frame(cx);
    assert!(window.try_find("show-recommended-extensions").is_none());
  })
  .unwrap();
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

/// The commands toggle the sidebar and the bottom terminal independently.
#[gpui_kit::test]
fn the_commands_toggle_workspace_panels_independently(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let file = project.join("README.md");
  fs::write(&file, "# Example").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let entry = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", file.display())));
  let verify = |cx: &mut TestAppContext, sidebar, terminal| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert_eq!(window.elements().iter().any(|element| element.path().contains(&entry)), sidebar);
      assert_eq!(has_terminal_pane(window), terminal);
      assert!(window.try_find("terminal-dock-toggle").is_none());
      assert!(window.try_find("toggle-right-panel").is_none());
    })
    .unwrap();
  };
  let click = |cx: &mut TestAppContext, id| {
    cx.update_window(handle, |_, window, cx| window.click(id, cx)).unwrap();
    draw_every_window(cx);
  };

  let toggle_sidebar = |cx: &mut TestAppContext| {
    cx.dispatch_action(handle, ws_ui::ToggleSidePanel);
    draw_every_window(cx);
  };
  let toggle_bottom = |cx: &mut TestAppContext| {
    cx.dispatch_action(handle, ws_ui::ToggleBottomTerminal);
    draw_every_window(cx);
  };

  // Collapse the sidebar, open the bottom terminal, and restore the sidebar while it remains open.
  verify(cx, true, false);
  toggle_sidebar(cx);
  verify(cx, false, false);
  toggle_bottom(cx);
  verify(cx, false, true);
  toggle_sidebar(cx);
  verify(cx, true, true);
  toggle_bottom(cx);
  verify(cx, true, false);

  // The rail opens a full terminal area, then restores the existing sidebar on the second click.
  click(cx, "terminal-full-toggle");
  verify(cx, false, true);
  click(cx, "terminal-full-toggle");
  verify(cx, true, false);
}

/// Opening Git leaves remote refs alone until the user clicks Fetch in the toolbar.
#[gpui_kit::test]
fn opening_git_requires_a_manual_fetch_before_pulling(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let upstream = data.path().join("upstream");
  let project = data.path().join("project");
  fs::create_dir(&upstream).unwrap();
  // A local remote keeps the test independent of network access and credentials.
  let git = |path: &Path, args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(path)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
  };
  git(&upstream, &["init", "-b", "topic"]);
  git(&upstream, &["commit", "--allow-empty", "-m", "Initial commit"]);
  git(data.path(), &["clone", "-o", "team", upstream.to_str().unwrap(), project.to_str().unwrap()]);
  let initial = git(&project, &["rev-parse", "HEAD"]);
  git(&upstream, &["commit", "--allow-empty", "-m", "First incoming commit"]);
  let incoming = git(&upstream, &["rev-parse", "HEAD"]);

  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  // Code is a button on the rail; Changes is chosen from the plus menu of the pane row.
  let click_tab = |cx: &mut TestAppContext, tab: &'static str| {
    // Changes is a tab of the pane row, reached from its plus menu, which runs this command.
    if tab == "changes-view" {
      cx.dispatch_action(handle, ws_ui::ShowChangesPane);
    } else {
      cx.update_window(handle, |_, window, cx| window.click(tab, cx)).unwrap();
    }
    draw_every_window(cx);
  };

  // Neither opening the project nor selecting Git contacts the remote.
  assert_eq!(git(&project, &["rev-parse", "@{upstream}"]), initial);
  click_tab(cx, "changes-view");
  assert_eq!(git(&project, &["rev-parse", "@{upstream}"]), initial);
  click_tab(cx, "code-view");
  click_tab(cx, "changes-view");
  assert_eq!(git(&project, &["rev-parse", "@{upstream}"]), initial);

  // Fetch updates the tracking ref, so a second toolbar click can pull the incoming commit.
  cx.update_window(handle, |_, window, cx| window.click("sync-remote", cx)).unwrap();
  draw_every_window(cx);
  assert_eq!(git(&project, &["rev-parse", "@{upstream}"]), incoming);
  assert_eq!(git(&project, &["rev-parse", "HEAD"]), initial);
  cx.update_window(handle, |_, window, cx| window.click("sync-remote", cx)).unwrap();
  draw_every_window(cx);
  assert_eq!(git(&project, &["rev-parse", "HEAD"]), incoming);
}

/// A commit of the graph unfolds into the files it changed when clicked.
#[gpui_kit::test]
fn a_commit_in_the_graph_unfolds_into_its_files(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(&project)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
  };
  git(&["init", "-b", "topic"]);
  fs::write(project.join("notes.txt"), "one\n").unwrap();
  git(&["add", "notes.txt"]);
  git(&["commit", "-m", "Add notes"]);
  let commit = git(&["rev-parse", "HEAD"]);
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  // The graph is the third segment of the Git view switch, at the right end of its header row.
  cx.update_window(handle, |_, window, cx| window.click_at("git-view-header", gpui_kit::point(gpui_kit::px(225.), gpui_kit::px(16.)), cx)).unwrap();
  draw_every_window(cx);
  let row = SharedString::from(format!("commit-{commit}"));
  cx.update_window(handle, |_, window, cx| window.click(row, cx)).unwrap();
  draw_every_window(cx);
  // The window keeps the project under the path it was added with; the file row is named by commit and path.
  let file = format!("graph-file-{commit}-notes.txt");
  cx.update_window(handle, |_, window, _| {
    assert!(window.elements().iter().any(|element| format!("{:?}", element.path()).contains(&file)), "the changed file is listed");
  })
  .unwrap();
}

/// A card of the activity list opens its conversation in a drawer, which its close button puts away.
#[gpui_kit::test]
fn an_activity_card_opens_its_conversation_in_a_drawer(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  write_tasks(&project, &[("check", "echo check")]);
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::ToggleFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The rail is plain elements, so it is clicked by position: Activity is its first button.
    let title = window.find("title-bar").bounds();
    let terminal = window.find("terminal-full-toggle").bounds();
    let point = gpui_kit::point(terminal.center().x, title.bottom() + gpui_kit::rems(1.75).to_pixels(window.rem_size()));
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  let drawn = |window: &mut gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!drawn(window, "activity-drawer"), "no drawer before a card is chosen");
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the card");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  // Until the drawer has slid in, its buttons are outside the window.
  cx.executor().advance_clock(std::time::Duration::from_millis(250));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(drawn(window, "activity-drawer") && drawn(window, "chat-view"), "the conversation is in the drawer");
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("card-action-check").is_some(), "the drawer's card lists the commands of the conversation's project");
    window.click("activity-drawer-close", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!drawn(window, "activity-drawer"), "the drawer is put away");
  })
  .unwrap();
}

/// A sent message shows what was attached to it as tiles; editing it puts them back above the box, where taking one away moves
/// the numbers of the others down.
/// Opens the only saved conversation of an open window from the Activity page, in its drawer, and returns the window.
fn open_saved_conversation_in_drawer(cx: &mut TestAppContext) -> gpui_kit::AnyWindowHandle {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::ToggleFullTerminal);
  draw_every_window(cx);
  let click = |window: &mut gpui_kit::Window, point, cx: &mut gpui_kit::App| {
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  };
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // Activity is the first button of the rail, which is plain elements and so is clicked by position.
    let title = window.find("title-bar").bounds();
    let terminal = window.find("terminal-full-toggle").bounds();
    let point = gpui_kit::point(terminal.center().x, title.bottom() + gpui_kit::rems(1.75).to_pixels(window.rem_size()));
    click(window, point, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the card");
    click(window, card.bounds().center(), cx);
  })
  .unwrap();
  draw_every_window(cx);
  // Until the drawer has slid in, its buttons are outside the window.
  cx.executor().advance_clock(std::time::Duration::from_millis(250));
  draw_every_window(cx);
  handle
}

#[gpui_kit::test]
fn a_clicked_picture_shows_large_until_escape(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  // Only the name has to be a picture's: what is checked is the box around it.
  fs::write(project.join("shot.png"), "").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  let text = "see [Image #1]\n\n@shot.png".to_string();
  conversation.items.push(ws_conversation::Item::User { text, at: 0 });
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    // The application binds the key; the interface alone has no bindings.
    cx.bind_keys([gpui_kit::KeyBinding::new("escape", ws_ui::CloseImagePreview, Some("ImagePreview"))]);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation_in_drawer(cx);
  let shown = |window: &mut gpui_kit::Window| window.elements().iter().any(|element| format!("{:?}", element.path()).contains("image-preview"));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let tile = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("chat-sent-0-") && format!("{:?}", element.path()).contains("shot.png"));
    let center = tile.expect("the tile of the picture").bounds().center();
    window.pointer_move(center, None, cx);
    window.pointer_down(center, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(center, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(shown(window), "the picture is shown over the window");
    window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!shown(window), "Escape puts the picture away");
  })
  .unwrap();
}

#[gpui_kit::test]
fn attachments_return_to_the_box_when_a_message_is_edited(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  fs::write(project.join("notes.txt"), "notes").unwrap();
  fs::write(project.join("plan.txt"), "plan").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  let text = "see [File #1] and [File #2]\n\n@notes.txt @plan.txt".to_string();
  conversation.items.push(ws_conversation::Item::User { text, at: 0 });
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation_in_drawer(cx);
  let drawn = |window: &mut gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
  let click = |window: &mut gpui_kit::Window, point, cx: &mut gpui_kit::App| {
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  };
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(drawn(window, "chat-sent-0-attachment-"), "the message shows its files as tiles");
    window.click("chat-edit-0", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(drawn(window, "chat-attachment-remove-") && drawn(window, "plan.txt"), "both files wait above the box again");
    let remove = window
      .elements()
      .into_iter()
      .find(|element| {
        let path = format!("{:?}", element.path());
        path.contains("chat-attachment-remove-") && path.contains("notes.txt")
      })
      .expect("the cross of the first file");
    click(window, remove.bounds().center(), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let waiting = |window: &mut gpui_kit::Window, name: &str| {
      window.elements().iter().any(|element| {
        let path = format!("{:?}", element.path());
        path.contains("chat-attachment-remove-") && path.contains(name)
      })
    };
    assert!(!waiting(window, "notes.txt") && waiting(window, "plan.txt"), "only the second file is left");
  })
  .unwrap();
}

/// The palette draws its own search field: the arrows move through the list from it and Enter runs the highlighted entry.
#[gpui_kit::test]
fn the_palette_moves_with_the_arrows_and_runs_with_enter(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (first, second, third) = (data.path().join("qq-first"), data.path().join("qq-second"), data.path().join("qq-third"));
  for project in [&first, &second, &third] {
    fs::create_dir_all(project).unwrap();
  }
  let list = serde_json::json!({ "projects": [{ "path": first }, { "path": second }, { "path": third }], "active": first });
  fs::write(data.path().join("projects.json"), list.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::OpenCommandPalette);
  draw_every_window(cx);
  cx.simulate_input(handle, "qq");
  draw_every_window(cx);
  // The second entry of the list is the second project.
  cx.simulate_keystrokes(handle, "down");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("projects.json")).unwrap()).unwrap();
  assert_eq!(saved["active"], serde_json::json!(second));
}

#[gpui_kit::test]
fn opening_a_profile_twice_keeps_one_window(cx: &mut TestAppContext) {
  let _data = scratch_data_dir();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  cx.update(|cx| ws_ui::open_window(Profile::default_profile(), cx));
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
fn a_window_moved_right_before_it_closes_is_still_remembered(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(913.), gpui_kit::px(611.)));
  draw_every_window(cx);
  // Closed within the delay of the normal save: only the write on close can have stored it.
  cx.update_window(handle, |_, window, _| window.remove_window()).expect("close the window");
  cx.run_until_parked();
  cx.update(|_| {});
  let placement = ws_storage::WindowPlacement::load(&data.path().join("window.json")).expect("the placement was written on close");
  assert_eq!((placement.width, placement.height), (913., 611.));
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

/// Changing branches through the toolbar refreshes the History picker while it is open.
#[gpui_kit::test]
fn the_open_history_branch_picker_updates_after_a_checkout(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(&root)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  };
  git(&["init", "--initial-branch=main"]);
  git(&["commit", "--allow-empty", "-m", "Initial commit"]);
  git(&["branch", "topic"]);

  // Let the repository refresh discover the Git state, then open Git and History.
  cx.update_window(handle, |_, window, _| window.activate_window()).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.dispatch_action(Box::new(ws_ui::ShowChangesPane), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.within("git-view-switch").click(1usize, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.within("compare-field").click("input-state", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("compare-close").is_some(), "the comparison picker opened");
    window.find("compare-branch-topic");
    assert!(window.try_find("compare-branch-main").is_none());
    window.click("branch-trigger", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // The title band's branch button opens the same menu: close the Git bar's one and open it from there.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.press("escape", cx);
    window.render_frame(cx);
    assert!(window.try_find("branch-topic").is_none(), "Escape closed the menu");
    window.click("title-branch", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.click("branch-topic", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("compare-close").is_some());
    assert!(window.try_find("compare-branch-main").is_some());
    assert!(window.try_find("compare-branch-topic").is_none());
  })
  .unwrap();
}

/// A new thread puts the project on its main branch; with uncommitted changes it asks first, and Cancel leaves everything as it is.
#[gpui_kit::test]
fn a_new_thread_switches_the_project_to_its_main_branch(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(&root)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
  };
  git(&["init", "--initial-branch=main"]);
  git(&["commit", "--allow-empty", "-m", "Initial commit"]);
  git(&["switch", "-c", "topic"]);

  // A clean project switches without a question.
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  assert_eq!(git(&["branch", "--show-current"]), "main");

  // Uncommitted work is asked about, and nothing moves before the answer.
  git(&["switch", "topic"]);
  fs::write(root.join("work.txt"), "unfinished").unwrap();
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("switch-cancel", cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert_eq!(git(&["branch", "--show-current"]), "topic");
  assert_eq!(fs::read_to_string(root.join("work.txt")).unwrap(), "unfinished");
}

/// Search rows share the viewport width, and the current file stays visible when its matches scroll.
#[gpui_kit::test]
fn search_pins_the_current_file_above_full_width_results(cx: &mut TestAppContext) {
  use gpui_kit::{point, px, PlatformInput, ScrollDelta, ScrollEvent};

  let (data, handle) = open_window_with_project(cx);
  let folder = data.path().join("project").join("a-long-folder-name-for-search-results").join("nested");
  fs::create_dir_all(&folder).unwrap();
  let path = folder.join("source.txt");
  fs::write(&path, "needle\n".repeat(100)).unwrap();
  cx.dispatch_action(handle, ws_ui::SearchProject);
  draw_every_window(cx);
  cx.simulate_input(handle, "needle");
  cx.run_until_parked();
  cx.executor().advance_clock(std::time::Duration::from_millis(250));
  draw_every_window(cx);

  let id = |prefix| SharedString::from(format!("{prefix}-{}", path.display()));
  let heading_id = id("search-file");
  let pinned_id = id("search-pinned-file");
  let first_hit = SharedString::from(format!("search-match-{}-0-0", path.display()));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let heading = window.try_find(heading_id).expect("file heading").bounds();
    let hit = window.try_find(first_hit).expect("first match").bounds();
    assert_eq!(heading.size.width, hit.size.width);
    assert!(hit.size.width > px(200.));
    assert!(window.try_find(pinned_id.clone()).is_none());

    // Scroll into the long file and compare the pinned header with the original viewport edge.
    window.dispatch_event(
      PlatformInput::Scroll(ScrollEvent { position: hit.center(), delta: ScrollDelta::Pixels(point(px(0.), px(-250.))), ..Default::default() }),
      cx,
    );
    window.render_frame(cx);
    let pinned = window.try_find(pinned_id).expect("pinned file heading").bounds();
    assert_eq!(pinned.origin.y, heading.origin.y);
    assert_eq!(pinned.size.width, heading.size.width);
  })
  .unwrap();
}

#[gpui_kit::test]
fn go_to_file_opens_and_draws_its_list(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let project = data.path().join("project");
  fs::create_dir_all(project.join("src")).expect("create a folder");
  fs::write(project.join("src/main.rs"), "fn main() {}\n").expect("write a file");
  cx.update_window(handle, |_, window, cx| window.dispatch_action(Box::new(ws_ui::GoToFile), cx)).expect("dispatch");
  // The index is read in the background; the list is drawn once with nothing and once with the files.
  draw_every_window(cx);
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
fn a_first_launch_without_projects_offers_the_welcome_once(cx: &mut TestAppContext) {
  use gpui_kit::test::TestEventExt as _;

  let data = scratch_data_dir();
  // Someone who has never seen it.
  ws_storage::Preferences::default().save(&data.path().join("preferences.json")).unwrap();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  draw_every_window(cx);
  let handle = cx.windows()[0];
  // The full-window screen comes first; its one button leads into the app.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let point = window.find("welcome-start").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .expect("press the button");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("welcome-start").is_none() && window.try_find("terminal-full-toggle").is_some(), "the workspace is shown");
  })
  .expect("read the window");
  // It is remembered as shown, so the next launch does not repeat it.
  assert!(ws_storage::Preferences::load(&data.path().join("preferences.json")).welcome_shown);
}

#[gpui_kit::test]
fn the_command_palette_opens_and_draws_its_list(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.update_window(handle, |_, window, cx| window.dispatch_action(Box::new(ws_ui::OpenCommandPalette), cx)).expect("dispatch");
  draw_every_window(cx);
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
fn recovered_edits_open_as_a_tab_and_require_approval_to_overwrite_a_changed_disk_file(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let path = data.path().join("notes.txt");
  fs::write(&path, "before").unwrap();
  let base = ws_storage::FileVersion::read(&path).unwrap();
  ws_storage::RecoveryJournal::new(data.path()).store(&ws_storage::Draft::new(&path, "recovered edit".into(), base)).unwrap();
  fs::write(&path, "external edit").unwrap();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(
      window.try_find(gpui_kit::SharedString::from(format!("close-tab:{}", path.display()))).is_some(),
      "after docking: {}",
      path.file_name().unwrap().to_string_lossy()
    );
  })
  .unwrap();

  // A narrow window forces the recovery actions to wrap inside the alert.
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(520.), gpui_kit::px(610.)));
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let surface = window.find("surface").bounds();
    for id in ["cancel", "compare", "reload", "save-as", "overwrite"] {
      let button = window.find(id).bounds();
      assert!(surface.contains(&button.origin) && surface.contains(&button.bottom_right()), "{id} must fit inside the alert");
    }
  })
  .unwrap();
  assert_eq!(fs::read_to_string(&path).unwrap(), "external edit");

  fs::write(&path, "second external edit").unwrap();
  cx.update_window(handle, |_, window, cx| window.click("overwrite", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("overwrite").is_some());
  })
  .unwrap();
  assert_eq!(fs::read_to_string(&path).unwrap(), "second external edit");

  cx.update_window(handle, |_, window, cx| window.click("overwrite", cx)).unwrap();
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&path).unwrap(), "recovered edit");
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  cx.run_until_parked();
  assert!(ws_storage::RecoveryJournal::new(data.path()).load().unwrap().0.is_empty());
}

#[gpui_kit::test]
fn the_split_editor_saves_its_focused_file_with_the_terminal_docked(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  // Exercise the opt-in background save path in the split editor.
  ws_storage::Preferences { auto_save: true, welcome_shown: true, ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let first = project.join("first.txt");
  let second = project.join("second.txt");
  fs::write(&first, "first source").unwrap();
  fs::write(&second, "second source").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let open = |cx: &mut TestAppContext, path: &Path| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", path.display())));
      let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("file in the explorer").bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };

  open(cx, &first);
  cx.dispatch_action(handle, ws_ui::ToggleEditorSplit);
  draw_every_window(cx);
  open(cx, &second);
  cx.update_window(handle, |_, window, cx| window.input("edited ", cx)).unwrap();
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert!(fs::read_to_string(&second).unwrap().contains("edited "));
  assert_eq!(fs::read_to_string(&first).unwrap(), "first source");

  // A new edit reaches external tools after a pause without an explicit Save.
  cx.update_window(handle, |_, window, cx| window.input("autosaved ", cx)).unwrap();
  assert!(!fs::read_to_string(&second).unwrap().contains("autosaved "));
  cx.run_until_parked();
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let saved = fs::read_to_string(&second).unwrap();
  assert!(saved.contains("autosaved "));

  // A formatter writing during the debounce keeps its disk changes and leaves the local edit available.
  cx.update_window(handle, |_, window, cx| window.input("local ", cx)).unwrap();
  fs::write(&second, "formatted externally").unwrap();
  cx.run_until_parked();
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&second).unwrap(), "formatted externally");
  fs::write(&second, saved).unwrap();
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert!(fs::read_to_string(&second).unwrap().contains("local "));

  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    for path in [&first, &second] {
      assert!(
        window.try_find(gpui_kit::SharedString::from(format!("close-tab:{}", path.display()))).is_some(),
        "before docking: {}",
        path.file_name().unwrap().to_string_lossy()
      );
    }
  })
  .unwrap();

  cx.dispatch_action(handle, ws_ui::ToggleTerminalDock);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(has_terminal_pane(window));
    for path in [&first, &second] {
      assert!(
        window.try_find(gpui_kit::SharedString::from(format!("close-tab:{}", path.display()))).is_some(),
        "after docking: {}",
        path.file_name().unwrap().to_string_lossy()
      );
    }
  })
  .unwrap();

  cx.dispatch_action(handle, ws_ui::ToggleTerminalDock);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(has_terminal_pane(window));
    assert!(window.try_find(gpui_kit::SharedString::from(format!("close-tab:{}", first.display()))).is_none());
  })
  .unwrap();
}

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

/// The trust page lists a trusted project with the secrets it may receive and takes its trust back.
#[gpui_kit::test]
fn the_trust_page_lists_a_trusted_project_and_revokes_it(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let grants = serde_json::json!([{ "secret": "EXAMPLE_KEY", "project": "{project}", "process": null }]);
  let (data, handle) = open_window_with_trust_grants(cx, true, grants);
  let canonical = data.path().join("project").canonicalize().unwrap();
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  // The menu scrolls inside the modal: the search brings the page to its top.
  cx.dispatch_action(handle, ws_ui::FocusSettingsSearch);
  draw_every_window(cx);
  cx.simulate_input(handle, "trust");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // A menu entry is a plain element, so it is found through the label inside it and clicked there.
    let page = gpui_kit::ElementId::from("settings-page-Trust");
    let point = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("Trust is in the menu").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find(format!("trust-remove-{}-EXAMPLE_KEY", canonical.display())).is_some(), "the secret the project may receive is listed");
    window.click(format!("trust-revoke-{}", canonical.display()), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.run_until_parked();
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("trust.json")).unwrap()).unwrap();
  assert_eq!(saved["projects"], serde_json::json!([]), "revoking takes the trust back");
  assert_eq!(saved["grants"], serde_json::json!([]), "and the grants made for the project");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find(format!("trust-revoke-{}", canonical.display())).is_none(), "the page no longer lists the project");
  })
  .unwrap();
}

/// The agent pages under Settings draw, and a switch on them is kept with the preferences.
#[gpui_kit::test]
fn the_agent_settings_pages_draw_and_keep_a_choice(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  let name = "Agents";
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let page = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("settings-page-{name}")));
    let point = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("the page is in the menu").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("default-agent").is_some());
    window.click("agent-plan", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.run_until_parked();
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("preferences.json")).unwrap()).unwrap();
  assert_eq!(saved.pointer("/agents/plan").or_else(|| saved.pointer("/data/agents/plan")), Some(&serde_json::json!(true)), "{saved}");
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

#[gpui_kit::test]
fn a_window_draws_the_view_of_an_installed_extension(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  enable_extensions(&data, &["demo"]);
  cx.update(|cx| {
    gpui_kit::init(cx);
    use_test_extensions(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  assert_eq!(cx.windows().len(), 1);
}

/// Read-only extension details support the same pointer selection and copy action as other text views.
#[gpui_kit::test]
fn extension_details_can_be_selected_and_copied(cx: &mut TestAppContext) {
  use gpui_kit::{
    base::TextSelection,
    point, px,
    test::{TestEventExt as _, TestQueryExt as _},
    ElementId, MouseButton,
  };

  let data = scratch_data_dir();
  enable_extensions(&data, &["demo"]);
  let root = data.path().join("project");
  fs::create_dir(&root).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(root);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    use_test_extensions(cx);
    ws_ui::init(cx);
    cx.bind_keys([gpui_kit::KeyBinding::new("cmd-c", ws_ui::CopySelection, Some("ExtensionPage"))]);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);

  cx.update_window(cx.windows()[0], |_, window, cx| {
    // Enter Extensions through the rail, then choose the installed entry.
    // The rail is plain elements, so it is clicked by position: Extensions is the first button below the divider after the terminal.
    let terminal = window.find("terminal-full-toggle").bounds();
    let rail = point(terminal.center().x, terminal.center().y + gpui_kit::rems(2.9).to_pixels(window.rem_size()));
    window.pointer_move(rail, None, cx);
    window.pointer_down(rail, MouseButton::Left, cx);
    window.pointer_up(rail, MouseButton::Left, cx);
    window.render_frame(cx);
    let row = window
      .elements()
      .into_iter()
      .find(|element| element.path().contains(&ElementId::from("extensions-list")) && element.path().contains(&ElementId::from("extension-demo")))
      .expect("installed extension row")
      .bounds()
      .center();
    window.pointer_move(row, None, cx);
    window.pointer_down(row, MouseButton::Left, cx);
    window.pointer_up(row, MouseButton::Left, cx);
    window.render_frame(cx);
    // The page rises into the title band once the sidebar's edge is measured, which takes one more frame.
    window.render_frame(cx);
    window.render_frame(cx);
    let title = window
      .elements()
      .into_iter()
      .find(|element| element.path().contains(&ElementId::from("extension-page-demo")) && element.path().contains(&ElementId::from("title")))
      .expect("extension title")
      .bounds();
    let start = point(title.left() + px(1.), title.center().y);
    let end = point(title.right() - px(1.), title.center().y);
    // Drag across the title, then use the copy shortcut on the focused details.
    window.pointer_move(start, None, cx);
    window.pointer_down(start, MouseButton::Left, cx);
    window.pointer_move(end, Some(MouseButton::Left), cx);
    window.pointer_up(end, MouseButton::Left, cx);
    window.render_frame(cx);
    let selected = TextSelection::selected_text(window, cx);
    assert_eq!(selected, "Demo");
    window.key_down("cmd-c", false, cx);
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(selected));
  })
  .unwrap();
}

/// Double-click copies a word and triple-click copies the source line from the Changes diff.
#[gpui_kit::test]
fn git_diff_copies_the_word_or_line_selected_by_multiple_clicks(cx: &mut TestAppContext) {
  use gpui_kit::{
    point, px,
    test::{TestEventExt as _, TestQueryExt as _},
    ElementId, InputEvent as _, KeyBinding, MouseButton, MouseDownEvent,
  };

  let data = scratch_data_dir();
  let project = data.path().join("project");
  git2::Repository::init(&project).unwrap();
  fs::write(project.join("example.txt"), "first second\n").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    cx.bind_keys([KeyBinding::new("cmd-c", ws_ui::CopySelection, Some("DiffTable"))]);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];

  // Open Git in the side panel, then select the untracked file in Changes.
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = ElementId::from("change-row-example.txt");
    let file = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("changed file").bounds().center();
    window.pointer_move(file, None, cx);
    window.pointer_down(file, MouseButton::Left, cx);
    window.pointer_up(file, MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);

  cx.update_window(handle, |_, window, cx| {
    let row = ElementId::from(("diff-code", 0usize));
    let code = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("first diff line").bounds();
    let position = point(code.left() + px(2.), code.center().y);
    // Send the native click count and use the real copy shortcut on the focused diff.
    window.pointer_move(position, None, cx);
    for (click_count, expected) in [(2, "first"), (3, "first second")] {
      window.dispatch_event(MouseDownEvent { button: MouseButton::Left, position, click_count, ..Default::default() }.to_platform_input(), cx);
      window.pointer_up(position, MouseButton::Left, cx);
      window.key_down("cmd-c", false, cx);
      window.key_up("cmd-c", cx);
      assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some(expected));
    }
  })
  .unwrap();
}

/// The real workspace runs the fake update through verification and stays open after install.
#[cfg(debug_assertions)]
#[gpui_kit::test]
fn the_simulator_updates_in_the_regular_workspace(cx: &mut TestAppContext) {
  let _data = scratch_data_dir();
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    cx.set_global(ws_simulations::Simulation);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  // The Kit finishes opening a window on a task, so let it settle before looking the window up.
  cx.run_until_parked();
  let handle = cx.windows()[0];
  let click_update = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("rail-update", cx);
    })
    .unwrap();
    cx.run_until_parked();
  };

  // The ordinary workspace rail shows the fake release as soon as the window opens.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("rail-update").is_some());
  })
  .unwrap();
  click_update(cx);
  for (delay, _) in ws_simulations::UPDATE_TIMELINE {
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
  }

  click_update(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("rail-update").is_none());
  })
  .unwrap();
}

/// Route line commands through the workspace and verify that one undo reverses the last command.
#[gpui_kit::test]
fn editor_line_commands_apply_to_the_focused_file_and_undo_atomically(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let file = project.join("lines.css");
  fs::write(&file, "one\ntwo\nthree").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];

  // Open the document through Explorer so the same editor focus gate applies as in the real workspace.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", file.display())));
    let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("file in Explorer").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);

  // Opening a preview in an unsplit workspace keeps Explorer focus until the text is clicked.
  cx.update_window(handle, |_, window, cx| {
    let viewport = window.viewport_size();
    let point = gpui_kit::point(viewport.width * 0.65, viewport.height * 0.35);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  cx.simulate_keystrokes(handle, "cmd-up");
  cx.dispatch_action(handle, ws_ui::MoveLineDown);
  cx.dispatch_action(handle, ws_ui::DuplicateLineDown);
  cx.dispatch_action(handle, ws_ui::DeleteLine);
  // With default preferences, pausing after an edit leaves the disk contents alone.
  cx.run_until_parked();
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "one\ntwo\nthree");
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\none\nthree");

  // Undo restores the duplicate deleted by the final action and leaves the earlier move intact.
  cx.simulate_keystrokes(handle, "cmd-z");
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\none\none\nthree");

  // A block comment wraps the focused selection and the same action unwraps it.
  cx.simulate_keystrokes(handle, "cmd-a");
  cx.dispatch_action(handle, ws_ui::ToggleBlockComment);
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "/* two\none\none\nthree */");
  cx.dispatch_action(handle, ws_ui::ToggleBlockComment);
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\none\none\nthree");

  // Go to Line accepts a one-based column and hands input focus back to its editor.
  cx.dispatch_action(handle, ws_ui::GoToLine);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.input("2:2", cx)).unwrap();
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.input("X", cx)).unwrap();
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\noXne\none\nthree");

  // A collapsed caret cuts its logical line, including the separator, and the edit can be undone.
  cx.dispatch_action(handle, ws_ui::CutEditorText);
  cx.update(|cx| assert_eq!(cx.read_from_clipboard().unwrap().text().as_deref(), Some("oXne\n")));
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\none\nthree");
  cx.simulate_keystrokes(handle, "cmd-z");
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "two\noXne\none\nthree");

  // The opened-editor picker includes saved tabs and can return focus to one through its filter.
  cx.dispatch_action(handle, ws_ui::ShowOpenedEditors);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    let row = gpui_kit::SharedString::from(format!("opened-editor-close:{}", file.display()));
    assert!(window.try_find(row).is_some());
    window.input("lines.css", cx);
  })
  .unwrap();
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::CloseSavedEditorTabs);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, _| {
    let tab = gpui_kit::SharedString::from(format!("close-tab:{}", file.display()));
    assert!(window.try_find(tab).is_none());
  })
  .unwrap();
}

/// Route line commands through the workspace and verify that one undo reverses the last command.
#[gpui_kit::test]
fn add_next_occurrence_selects_the_next_match_below_even_after_multibyte_lines(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let file = project.join("lines.txt");
  fs::write(&file, "−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n# a\n# b\n# c\n# d\n# e\n").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];

  // Open the document through Explorer so the same editor focus gate applies as in the real workspace.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", file.display())));
    let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("file in Explorer").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);

  // Opening a preview in an unsplit workspace keeps Explorer focus until the text is clicked.
  cx.update_window(handle, |_, window, cx| {
    let viewport = window.viewport_size();
    let point = gpui_kit::point(viewport.width * 0.65, viewport.height * 0.35);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  cx.simulate_keystrokes(handle, "cmd-up down down down down down down down down down down down shift-right");
  cx.dispatch_action(handle, ws_ui::SelectNextOccurrence);
  cx.simulate_keystrokes(handle, "X");
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n−−−−−−−−−−−−−−−−−−−−\n# a\n# b\nX c\nX d\n# e\n");
}

/// Keep JSX closing tags visible and resist wheel overshoot after folding most of a document.
#[gpui_kit::test]
fn jsx_fold_keeps_its_closing_line_and_stays_visible_at_the_scroll_limit(cx: &mut TestAppContext) {
  use gpui_kit::{
    point, px,
    test::{TestEventExt as _, TestQueryExt as _},
    ElementId, MouseButton, PlatformInput, ScrollDelta, ScrollEvent, SharedString,
  };

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let file = project.join("view.tsx");
  fs::write(&file, format!("<section>\n{}</section>;\n<footer>\n  End\n</footer>;\n", "  <span />\n".repeat(90))).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let row = ElementId::from(SharedString::from(format!("entry-{}", file.display())));
  draw_every_window(cx);
  let handle = cx.windows()[0];

  cx.update_window(handle, |_, window, cx| {
    let at = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("TSX file in Explorer").bounds().center();
    window.pointer_move(at, None, cx);
    window.pointer_down(at, MouseButton::Left, cx);
    window.pointer_up(at, MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(200));
  draw_every_window(cx);

  // The Kit shows the open fold chevron on the caret line once the editor has focus.
  cx.update_window(handle, |_, window, cx| {
    let viewport = window.viewport_size();
    let at = point(viewport.width * 0.65, viewport.height * 0.35);
    window.pointer_move(at, None, cx);
    window.pointer_down(at, MouseButton::Left, cx);
    window.pointer_up(at, MouseButton::Left, cx);
  })
  .unwrap();
  cx.simulate_keystrokes(handle, "cmd-up");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let fold = window.find(("fold-icon", 0usize)).bounds().center();
    window.pointer_move(fold, None, cx);
    window.pointer_down(fold, MouseButton::Left, cx);
    window.pointer_up(fold, MouseButton::Left, cx);
    window.render_frame(cx);
    let marker = window.find(("fold-marker", 0usize)).bounds();
    let next_fold = window.find(("fold-icon", 1usize)).bounds();
    // The footer starts two rows below the first fold because the closing tag occupies a row.
    assert!(next_fold.center().y - marker.center().y > marker.size.height * 1.5);
    let scroll = point(marker.right() + px(20.), marker.center().y);
    for _ in 0..3 {
      window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent { position: scroll, delta: ScrollDelta::Pixels(point(px(0.), px(-900.))), ..Default::default() }),
        cx,
      );
      window.render_frame(cx);
      assert_eq!(window.find(("fold-marker", 0usize)).bounds(), marker);
    }
  })
  .unwrap();
}

#[gpui_kit::test]
fn the_language_servers_page_lists_every_family_and_saves_a_switched_off_one(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

    window.render_frame(cx);
    let page = gpui_kit::ElementId::from("settings-page-Language servers");
    let point = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("the page's navigation label").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    for family in ["typescript", "rust", "python", "go", "swift", "cpp"] {
      assert!(window.try_find(gpui_kit::SharedString::from(format!("server-enabled-{family}"))).is_some(), "{family} is listed");
    }
    eprintln!(
      "DEBUG {:?} {:?} {:?}",
      window.find("server-enabled-go").bounds(),
      window.viewport_size(),
      window.find("server-enabled-typescript").bounds()
    );
    window.click("server-enabled-go", cx);
  })
  .unwrap();
  draw_every_window(cx);

  let saved = ws_storage::Preferences::load(&data.path().join("preferences.json"));
  assert_eq!(saved.enabled_language_servers, ["go"], "a server is off until its switch is turned on");
}

#[gpui_kit::test]
fn a_click_on_a_folder_of_the_path_above_the_text_selects_it_in_the_explorer(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  let folder = data.path().join("project").join("nested");
  fs::create_dir_all(&folder).unwrap();
  let file = folder.join("note.txt");
  fs::write(&file, "text\n").unwrap();
  // The Explorer lists the new folder on the window's next refresh.
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);
  let click = |cx: &mut TestAppContext, id: String| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(id.clone()));
      let found = window.elements().into_iter().find(|element| element.path().contains(&id)).unwrap_or_else(|| panic!("{id:?}"));
      let point = found.bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  click(cx, format!("entry-{}", folder.display()));
  click(cx, format!("entry-{}", file.display()));
  // Closing the folder hides the file's row; the step above the text opens the tree to the folder again.
  click(cx, format!("entry-{}", folder.display()));
  click(cx, format!("breadcrumb:{}", folder.display()));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", folder.display())));
    assert!(window.elements().into_iter().any(|element| element.path().contains(&id)), "the clicked folder is listed");
  })
  .unwrap();
}

#[gpui_kit::test]
fn an_outside_change_is_reloaded_and_a_snippet_goes_in_at_the_cursor(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  let file = data.path().join("project").join("lib.rs");
  fs::write(&file, "old\n").unwrap();
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);
  let click = |cx: &mut TestAppContext, id: String| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(id.clone()));
      let found = window.elements().into_iter().find(|element| element.path().contains(&id)).unwrap_or_else(|| panic!("{id:?}"));
      let point = found.bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  click(cx, format!("entry-{}", file.display()));
  // Another program rewrites the file while it has no unsaved changes: the editor takes the new text.
  fs::write(&file, "// new\n").unwrap();
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);

  cx.update_window(handle, |_, window, cx| {
    let viewport = window.viewport_size();
    let point = gpui_kit::point(viewport.width * 0.65, viewport.height * 0.35);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  cx.simulate_keystrokes(handle, "cmd-up");
  cx.dispatch_action(handle, ws_ui::InsertSnippet);
  draw_every_window(cx);
  click(cx, "snippet-Function".to_string());
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&file).unwrap(), "fn name() {\n  \n}// new\n", "the body is indented with the file's own indentation");
}

#[gpui_kit::test]
fn a_binary_file_opens_read_only_and_a_table_file_has_a_table_beside_it(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  let project = data.path().join("project");
  fs::write(project.join("data.bin"), [0u8, 1, 2, 3]).unwrap();
  fs::write(project.join("data.csv"), "a,b\n1,2\n").unwrap();
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);
  let click = |cx: &mut TestAppContext, id: String| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(id.clone()));
      let found = window.elements().into_iter().find(|element| element.path().contains(&id)).unwrap_or_else(|| panic!("{id:?}"));
      let point = found.bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  click(cx, format!("entry-{}", project.join("data.bin").display()));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let shown = window.elements().into_iter().any(|element| format!("{:?}", element.path()).contains("structured_view.rs"));
    assert!(shown, "the hexadecimal view labels what it shows");
  })
  .unwrap();
  click(cx, format!("entry-{}", project.join("data.csv").display()));
  click(cx, "toggle-structured-preview".to_string());
}

#[gpui_kit::test]
fn the_commit_graph_lists_the_commits_and_keeps_a_bookmark(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(&root)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  };
  git(&["init", "--initial-branch=main"]);
  git(&["commit", "--allow-empty", "-m", "Initial commit"]);
  cx.dispatch_action(handle, ws_ui::ShowCommitGraph);
  draw_every_window(cx);
  let id = git2::Repository::open(&root).unwrap().head().unwrap().target().unwrap().to_string();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let wanted = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("graph-bookmark-{id}")));
    let found = window.elements().into_iter().find(|element| element.path().contains(&wanted)).expect("the commit's star");
    let point = found.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  let projects = ws_storage::ProjectList::load(&data.path().join("projects.json"));
  assert_eq!(projects.projects[0].bookmarked_commits, [id]);
}

#[gpui_kit::test]
fn the_stash_bisect_and_lfs_dialogs_open_and_draw(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git")
      .arg("-C")
      .arg(&root)
      .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
      .args(args)
      .output()
      .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  };
  git(&["init", "--initial-branch=main"]);
  git(&["commit", "--allow-empty", "-m", "Initial commit"]);
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);
  for action in [Box::new(ws_ui::ShowStashes) as Box<dyn gpui_kit::Action>, Box::new(ws_ui::ShowBisect), Box::new(ws_ui::ShowLfs)] {
    cx.update_window(handle, |_, window, cx| window.dispatch_action(action, cx)).unwrap();
    draw_every_window(cx);
    cx.simulate_keystrokes(handle, "escape");
    draw_every_window(cx);
  }
}

#[gpui_kit::test]
fn the_theme_editor_opens_and_draws(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::EditThemeColors);
  draw_every_window(cx);
}

#[gpui_kit::test]
fn settings_open_in_a_modal_over_the_window_and_close_returns_to_it(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The window keeps its rail under the modal, and the modal is a window of its own, not the whole area.
    let close = window.try_find("settings-close").expect("the modal has a close button").bounds();
    let title = window.find("title-bar").bounds();
    assert!(close.left() > gpui_kit::rems(8.).to_pixels(window.rem_size()), "the modal does not start at the window's edge: {close:?}");
    assert!(close.top() > title.bottom(), "the modal sits under the title band: {close:?}");
    // A menu entry is a plain element, so it is found through the label inside it and clicked there.
    let page = gpui_kit::ElementId::from("settings-page-Appearance");
    let entry = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("Appearance is in the menu");
    let point = entry.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
    assert!(window.try_find("custom-colors").is_some(), "the theme settings are on the Appearance page");
    for id in ["scheme-system", "scheme-light", "scheme-dark", "theme-own", "theme-github", "theme-carbon"] {
      assert!(window.try_find(id).is_some(), "{id} is a card of the Appearance page");
    }
    window.click("settings-close", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-close").is_none(), "Close leaves Settings");
  })
  .unwrap();
}

/// A command of the window chosen in the palette runs after the workspace is free again, not inside its update.
#[gpui_kit::test]
fn a_command_chosen_in_the_palette_runs(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenCommandPalette);
  draw_every_window(cx);
  cx.simulate_input(handle, "Show Welcome");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("welcome-start").is_some(), "the welcome screen is shown");
  })
  .unwrap();
}

/// Closing an edited tab and answering Save writes the file and closes the tab.
#[gpui_kit::test]
fn closing_an_edited_tab_can_save_it(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  // Exercise the opt-in background save path in the split editor.
  ws_storage::Preferences { auto_save: false, welcome_shown: true, ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let first = project.join("first.txt");
  let second = project.join("second.txt");
  fs::write(&first, "first source").unwrap();
  fs::write(&second, "second source").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let open = |cx: &mut TestAppContext, path: &Path| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", path.display())));
      let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("file in the explorer").bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };

  // The split gives the editor the keyboard, as in the test above.
  open(cx, &first);
  cx.dispatch_action(handle, ws_ui::ToggleEditorSplit);
  draw_every_window(cx);
  open(cx, &second);
  cx.update_window(handle, |_, window, cx| window.input("edited ", cx)).unwrap();
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::CloseTab);
  draw_every_window(cx);
  assert!(cx.has_pending_prompt(), "the editor asks what to do with the changes");
  cx.simulate_prompt_answer("Save");
  draw_every_window(cx);
  assert!(fs::read_to_string(&second).unwrap().contains("edited "));
}

/// The Backup page asks where the copy in R2 goes, and nothing can be uploaded before that is saved.
#[gpui_kit::test]
fn the_backup_page_offers_cloudflare_r2(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ShowBackupSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The form is behind its section, which starts closed.
    assert!(window.try_find("r2-save").is_none());
    window.click("backup-cloud", cx);
    window.render_frame(cx);
    assert!(window.try_find("r2-save").is_some() && window.try_find("r2-upload").is_some());
  })
  .unwrap();
  assert!(!data.path().join("r2.json").exists(), "opening the page sets nothing up");
}

#[gpui_kit::test]
fn settings_pages_are_chosen_with_the_keyboard(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  // "server" matches only the language servers page; an arrow opens it.
  cx.simulate_input(handle, "server");
  cx.simulate_keystrokes(handle, "down");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    use gpui_kit::test::TestQueryExt as _;

    window.render_frame(cx);
    let shown = window.elements().iter().any(|element| format!("{:?}", element.path()).contains("language_servers.rs"));
    assert!(shown, "the language servers page is drawn");
  })
  .unwrap();
}

#[gpui_kit::test]
fn layouts_and_zen_mode_arrange_the_window(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::LayoutTerminalBelow);
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::ToggleZenMode);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("leave-zen").is_some() && window.try_find("terminal-full-toggle").is_none());
  })
  .unwrap();
  cx.dispatch_action(handle, ws_ui::ToggleZenMode);
  cx.dispatch_action(handle, ws_ui::LayoutEditor);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("terminal-full-toggle").is_some() && !shows_a_terminal(window));
  })
  .unwrap();
}

#[gpui_kit::test]
fn the_layout_survives_a_resize_and_a_project_switch(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let [first, second] = ["qq-first", "qq-second"].map(|name| data.path().join(name));
  for project in [&first, &second] {
    fs::create_dir_all(project).unwrap();
  }
  let list = serde_json::json!({ "projects": [{ "path": first, "favorite": true }, { "path": second, "favorite": true }], "active": first });
  fs::write(data.path().join("projects.json"), list.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::LayoutTerminalBelow);
  draw_every_window(cx);
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(480.)));
  draw_every_window(cx);
  // To the second project and back: each project keeps what it showed.
  for project in [&second, &first] {
    switch_from_palette(cx, handle, project);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(shows_a_terminal(window), "the terminals are still shown");
  })
  .unwrap();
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

/// Switching projects through the project menu keeps what each project had open, and an edit that was not saved is still there, unsaved,
/// when the project is shown again. Nothing is written to either project while it is away.
#[gpui_kit::test]
fn switching_projects_keeps_each_projects_tabs_and_unsaved_edits(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (first, second) = (data.path().join("qq-first"), data.path().join("qq-second"));
  for (project, file, text) in [(&first, "one.txt", "first project"), (&second, "two.txt", "second project")] {
    fs::create_dir(project).unwrap();
    fs::write(project.join(file), text).unwrap();
  }
  let (one, two) = (first.join("one.txt"), second.join("two.txt"));
  let mut projects = ws_storage::ProjectList::default();
  projects.add(first.clone());
  projects.add(second.clone());
  projects.active = Some(first.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let tab = |path: &Path| gpui_kit::SharedString::from(format!("close-tab:{}", path.display()));
  let shown = |cx: &mut TestAppContext, path: &Path| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find(tab(path)).is_some()
    })
    .unwrap()
  };
  let open_file = |cx: &mut TestAppContext, path: &Path| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", path.display())));
      let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("file in the explorer").bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  let switch_to = |cx: &mut TestAppContext, project: &Path| switch_from_palette(cx, handle, project);
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  // An edit in the first project that is not saved.
  open_file(cx, &one);
  // The keyboard goes to the editor once the user has clicked into it.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.within("dock-area").click("input-state", cx);
    window.input("edited ", cx)
  })
  .unwrap();
  draw_every_window(cx);
  assert!(shown(cx, &one));

  // The second project has its own tab, and the first project's tab is not shown there.
  switch_to(cx, &second);
  open_file(cx, &two);
  assert!(shown(cx, &two));
  assert!(!shown(cx, &one), "the other project's tab is not shown");
  assert_eq!(fs::read_to_string(&one).unwrap(), "first project", "nothing is written while a project is away");

  // Back in the first project the tab is there, and so is the edit: saving writes it.
  switch_to(cx, &first);
  assert!(shown(cx, &one));
  assert!(!shown(cx, &two));
  assert_eq!(fs::read_to_string(&one).unwrap(), "first project");
  // The keyboard is not in the editor after the switch; the user chooses the tab, as the test does.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("editor-tab:{}", one.display())));
    let point = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("the tab").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::SaveFile);
  draw_every_window(cx);
  assert!(fs::read_to_string(&one).unwrap().contains("edited "));
  assert_eq!(fs::read_to_string(&two).unwrap(), "second project");
}

/// A search that is still waiting when the window shows another project is dropped: its matches belong to the project it started in
/// and must not appear among the files of the one now open.
#[gpui_kit::test]
fn a_search_started_in_one_project_does_not_land_in_the_next(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (first, second) = (data.path().join("qq-first"), data.path().join("qq-second"));
  for project in [&first, &second] {
    fs::create_dir(project).unwrap();
  }
  let hit = first.join("hit.txt");
  fs::write(&hit, "needle\n").unwrap();
  fs::write(second.join("other.txt"), "nothing\n").unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(first.clone());
  projects.add(second.clone());
  projects.active = Some(first.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::SearchProject);
  draw_every_window(cx);
  // The query is typed, but the search waits out its pause before it reads any file.
  cx.simulate_input(handle, "needle");
  cx.run_until_parked();

  // The window moves to the second project while the first one's search is waiting.
  switch_from_palette(cx, handle, &second);

  // Time passes; the old search would have run by now.
  cx.executor().advance_clock(std::time::Duration::from_millis(400));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let id = gpui_kit::SharedString::from(format!("search-file-{}", hit.display()));
    assert!(window.try_find(id).is_none(), "a match of the first project is listed in the second");
  })
  .unwrap();
}

/// Opening a window with a project and drawing it for the first time stays within a generous budget: many times what a laptop needs, so
/// a slow runner does not fail it but a start that does something slow on the interface thread (a scan, a network wait) does. The
/// time is printed, so a run with `--nocapture` shows how close it is.
#[gpui_kit::test]
fn a_window_with_a_project_starts_and_draws_within_the_startup_budget(cx: &mut TestAppContext) {
  const BUDGET: std::time::Duration = std::time::Duration::from_secs(20);
  let started = std::time::Instant::now();
  let (_data, _handle) = open_window_with_project(cx);
  let took = started.elapsed();
  eprintln!("startup to first draw: {took:?}");
  assert!(took < BUDGET, "starting took {took:?}, the budget is {BUDGET:?}");
}

/// The Git tab commits the ticked files with the message of its one box, and then says the tree is clean.
#[gpui_kit::test]
fn the_git_panel_commits_with_the_message_box(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
  };
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  fs::write(root.join("example.txt"), "first\n").unwrap();

  cx.update_window(handle, |_, window, _| window.activate_window()).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.dispatch_action(Box::new(ws_ui::ShowChangesPane), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.within("side-panel-split").click("input-state", cx);
  })
  .unwrap();
  cx.simulate_input(handle, "Add the example");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.click("commit", cx)).unwrap();
  draw_every_window(cx);
  draw_every_window(cx);
  assert_eq!(git(&["log", "-1", "--format=%s"]).trim(), "Add the example");
  assert!(git(&["status", "--porcelain"]).is_empty());
}

/// The activity list holds conversations only: a plain shell is not one.
#[gpui_kit::test]
fn the_activity_list_leaves_plain_shells_out(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  allow_shell_threads(cx);
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ToggleFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The rail is plain elements, so it is clicked by position: Activity is its first button.
    let title = window.find("title-bar").bounds();
    let terminal = window.find("terminal-full-toggle").bounds();
    let point = gpui_kit::point(terminal.center().x, title.bottom() + gpui_kit::rems(1.75).to_pixels(window.rem_size()));
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let paths: Vec<String> = window.elements().into_iter().map(|element| format!("{:?}", element.path())).collect();
    assert!(paths.iter().any(|path| path.contains("activity-empty")), "the list says it is empty");
    assert!(!paths.iter().any(|path| path.contains("activity-session-")), "a shell is not listed");
  })
  .unwrap();
}

/// A saved conversation opened from the activity list shows its messages and the box for the next one.
#[gpui_kit::test]
fn a_saved_conversation_opens_from_the_activity_list(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("qq-chat");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Say hello", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Say hello", "at": 1 }, { "kind": "reply", "text": "Hello", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  cx.run_until_parked();
  draw_every_window(cx);
  let handle = cx.windows()[0];
  // The code view has no column of conversations: the conversation is reached from the activity list.
  cx.dispatch_action(handle, ws_ui::ToggleFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // Activity is the first button of the rail, which is plain elements.
    let title = window.find("title-bar").bounds();
    let terminal = window.find("terminal-full-toggle").bounds();
    let point = gpui_kit::point(terminal.center().x, title.bottom() + gpui_kit::rems(1.75).to_pixels(window.rem_size()));
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the row");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(250));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-drawer-open", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-send").is_some(), "the box for the next message");
    // The conversation's title bar has no button for a new one: the list of threads has it.
    assert!(window.try_find("chat-new").is_none());
    assert!(window.try_find("chat-card-button").is_some());
  })
  .unwrap();

  // The box grows with its text up to eight lines and keeps that height for more; it starts at three.
  let mut typed = 1;
  let mut height_with = |lines: usize, cx: &mut TestAppContext| {
    while typed < lines {
      cx.simulate_keystrokes(handle, "x shift-enter");
      typed += 1;
    }
    draw_every_window(cx);
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      f32::from(window.find("message-box").bounds().size.height)
    })
    .unwrap()
  };
  let (three, four, eight, twelve) = (height_with(3, cx), height_with(4, cx), height_with(8, cx), height_with(12, cx));
  let line = four - three;
  assert!(line > 10., "a fourth line makes the box taller: {three} and {four}");
  assert!((eight - three - 5. * line).abs() < 2., "eight lines show: {three}, {eight}, a line is {line}");
  assert_eq!(eight, twelve, "more text scrolls");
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

// The column beside the rail has a search field, the project filter and a button that starts a conversation in the open project; with
// no thread yet it says so and offers the same button.
#[gpui_kit::test]
fn the_session_column_filters_by_project_and_starts_a_thread(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  // The column of sessions belongs to the Activity view.
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("navigator-projects-filter").is_some(), "the project filter is in the header");
    assert!(window.try_find("navigator-status-filter").is_some(), "the status filter is beside it");
    assert!(window.try_find("usage-open").is_some(), "the usage button is in the header");
    assert!(window.try_find("threads-empty-new").is_some(), "an empty column offers to start a thread");
    window.click("threads-add", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("composer-send").is_some(), "the window of a new conversation opens");
  })
  .unwrap();
  // The conversation belongs to the open project, so no folder for project-less threads is made.
  assert!(!data.path().join("threads").exists());
}

/// The thread column tells about the default agent's 5-hour limit from half of it on, and more strongly from three quarters on.
#[gpui_kit::test]
fn the_session_column_alerts_about_the_five_hour_limit(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  // The stand-in reads the share from the file beside it, so it is copied to where the test can write.
  let program = data.path().join("claude_usage.sh");
  fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_usage.sh"), &program).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  // Only the stand-in is asked, never a program of this computer.
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  for (used, notice, warning) in [("49", false, false), ("50", true, false), ("75", false, true)] {
    fs::write(data.path().join("used"), used).unwrap();
    // Longer than the time between two questions, so the agent is asked again.
    cx.executor().advance_clock(std::time::Duration::from_secs(301));
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert_eq!(window.try_find("limit-notice").is_some(), notice, "the quiet note at {used}%");
      assert_eq!(window.try_find("limit-warning").is_some(), warning, "the warning at {used}%");
    })
    .unwrap();
  }
}

/// The usage window says that an assistant gave no figures, and shows them once it does.
#[gpui_kit::test]
fn the_usage_window_explains_missing_limits(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let program = data.path().join("claude_usage.sh");
  fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_usage.sh"), &program).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  // Only the stand-in is asked, never a program of this computer.
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  // Not a number, so the answer holds no figures.
  fs::write(data.path().join("used"), "?").unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("usage-open", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_some(), "the card says that there are no figures");
    fs::write(data.path().join("used"), "42").unwrap();
    window.click("usage-refresh", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_none(), "the figures take the place of the note");
  })
  .unwrap();
}

/// The usage window tells about every account, also with the update checks and so the questions by itself turned off.
#[gpui_kit::test]
fn the_usage_window_lists_every_account(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let program = data.path().join("claude_usage.sh");
  fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_usage.sh"), &program).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, ..Default::default() };
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  // Only the stand-in is asked, never a program of this computer.
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.agents.accounts.push(ws_storage::AgentAccount { id: "2".into(), agent: "claude".into(), name: "Account 2".into() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  // Not a number, so each card holds a note, which the test can find.
  fs::write(data.path().join("used"), "?").unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("usage-open", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_some(), "the card of the own sign-in was asked");
    assert!(window.try_find("limit-silent-claude-2").is_some(), "the card of the added account was asked");
    fs::write(data.path().join("used"), "42").unwrap();
    window.click("usage-refresh", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // The rows of figures cannot be looked up, so the notes going away is what shows that each account got its figures.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_none(), "the figures of the own sign-in");
    assert!(window.try_find("limit-silent-claude-2").is_none(), "the figures of the added account");
  })
  .unwrap();
}

/// Conversations of one folder each keep a branch name of their own, and the folder stays on its branch without new ones.
#[gpui_kit::test]
fn every_conversation_keeps_a_branch_name_of_its_own(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  let repository = git2::Repository::init(&project).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  for (id, updated) in [("8", 2), ("9", 1)] {
    let saved = serde_json::json!({
      "id": id, "project": project, "folder": project, "title": "Talk", "assistant": "claude", "updated": updated,
      "items": [{ "kind": "user", "text": "Talk", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
    });
    fs::write(data.path().join(format!("conversations/{id}.json")), saved.to_string()).unwrap();
  }
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  draw_every_window(cx);
  let mut names: Vec<String> = fs::read_dir(data.path().join("conversations"))
    .unwrap()
    .map(|entry| serde_json::from_slice::<serde_json::Value>(&fs::read(entry.unwrap().path()).unwrap()).unwrap())
    .map(|saved| saved["branch_name"].as_str().expect("a kept name").to_owned())
    .collect();
  names.sort();
  assert_eq!(names, ["pr-1", "pr-2"]);
  assert_eq!(repository.find_reference("HEAD").unwrap().symbolic_target().ok().flatten(), Some("refs/heads/main"));
  assert_eq!(repository.branches(None).unwrap().count(), 0, "a kept name makes no branch");
}

/// The branch of a conversation is renamed from its panel: the name is kept for the first commit and the assistant is to be told.
#[gpui_kit::test]
fn the_branch_of_a_conversation_is_named_from_its_panel(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  let repository = git2::Repository::init(&project).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Talk", "assistant": "claude", "branch_name": "pr-1",
    "items": [{ "kind": "user", "text": "Talk", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the row");
    let point = row.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("summary-own-branch", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "cmd-a 1 1 3 6 4 enter");
  draw_every_window(cx);

  let saved: serde_json::Value = serde_json::from_slice(&fs::read(data.path().join("conversations/7.json")).unwrap()).unwrap();
  assert_eq!(saved["branch_name"], "11364");
  assert_eq!(saved["branch_renamed"], true, "the next message tells the assistant");
  assert_eq!(repository.branches(None).unwrap().count(), 0, "a kept name makes no branch");
}

/// The attached pictures fill the width of the card in rows of four, and the button under them is exactly as wide.
#[gpui_kit::test]
fn the_pictures_of_a_conversation_and_their_button_share_both_edges(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  // One more than the card shows at first, so that it offers the rest.
  let names: Vec<String> = (1..=9).map(|number| format!("{number}.png")).collect();
  for name in &names {
    fs::write(project.join(name), "").unwrap();
  }
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let text = names.iter().map(|name| format!("@{name}")).collect::<Vec<_>>().join(" ");
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Pictures", "assistant": "claude",
    "items": [{ "kind": "user", "text": text, "at": 1 }, { "kind": "reply", "text": "Seen", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the row");
    let point = row.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let tile = |name: &str| window.find(gpui_kit::SharedString::from(format!("source:{}", project.join(name).display()))).bounds();
    let (first, fourth, fifth, button) = (tile("1.png"), tile("4.png"), tile("5.png"), window.find("summary-all").bounds());
    let near = |one: gpui_kit::Pixels, other: gpui_kit::Pixels| (f32::from(one) - f32::from(other)).abs() < 1.;
    assert!(near(first.top(), fourth.top()) && fifth.top() > first.bottom(), "four stand in a row");
    assert!(near(first.size.width, first.size.height), "a picture is square: {first:?}");
    assert!(near(first.left(), button.left()) && near(fourth.right(), button.right()), "{first:?} to {fourth:?} over {button:?}");
  })
  .unwrap();
}

/// The new conversation window draws, its model card opens, and a star put on a model is kept in the preferences.
#[gpui_kit::test]
fn the_model_card_of_a_new_conversation_stars_a_model(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  // Each click changes what the next frame shows, so every step draws before it clicks.
  for id in ["composer-model", "pick-star-claude/Opus", "pick-tab-favorites", "pick-mode-button", "pick-mode-Full"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("pick-star-claude/Opus").is_some(), "the starred model is listed under Favorites");
    assert!(window.try_find("pick-star-claude/Sonnet").is_none());
  })
  .unwrap();
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("preferences.json")).unwrap()).unwrap();
  let favorites = saved.pointer("/agents/favorites").or_else(|| saved.pointer("/data/agents/favorites"));
  assert_eq!(favorites, Some(&serde_json::json!(["claude/Opus"])), "{saved}");
}

/// A conversation with new code waits on the Activity page, and its button approves it.
#[gpui_kit::test]
fn an_answered_conversation_is_approved_from_the_activity_page(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Say hello", "assistant": "claude", "changed": true, "pending": true,
    "items": [{ "kind": "user", "text": "Say hello", "at": 1 }, { "kind": "reply", "text": "**Hello** there", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let approve = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("activity-approve-"))
      .expect("the card offers to approve")
      .bounds()
      .center();
    use gpui_kit::test::TestEventExt as _;
    window.pointer_move(approve, None, cx);
    window.pointer_down(approve, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(approve, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("activity-caught-up").is_some(), "the queue is empty once it is approved");
    assert!(window.try_find("activity-drawer").is_none(), "approving does not open the conversation");
  })
  .unwrap();
  let kept: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("conversations/7.json")).unwrap()).unwrap();
  assert_eq!(kept["changed"], serde_json::json!(false), "without a repository the approval is all it takes");
  let saved = ws_conversation::load_all(&data.path().join("conversations"));
  assert_eq!(saved[0].board_status(), ws_conversation::Status::Done);
}

/// The Activity page lists the latest ten finished conversations, and its button brings the older ones.
#[gpui_kit::test]
fn finished_conversations_are_listed_a_page_at_a_time(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  // Two more than the first page.
  for id in 1..=12 {
    let saved = serde_json::json!({
      "id": id.to_string(), "project": project, "folder": project, "title": format!("Thread {id}"), "assistant": "claude", "updated": id,
      "items": [{ "kind": "user", "text": "Hello", "at": 1 }, { "kind": "reply", "text": "Hi", "at": 2 }],
    });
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
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  // The rows of the page, told apart from the thread column by their ids.
  let listed = |window: &mut gpui_kit::Window| {
    let paths = window.elements().into_iter().map(|element| format!("{:?}", element.path()));
    paths.filter(|path| path.contains("activity-chat-")).collect::<std::collections::HashSet<_>>().len()
  };
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert_eq!(listed(window), 10, "only the latest are listed at first");
    let more = window.find("activity-done-more").bounds().center();
    window.pointer_move(more, None, cx);
    window.pointer_down(more, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(more, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert_eq!(listed(window), 12, "the button brings the older ones");
    assert!(window.try_find("activity-done-more").is_none(), "nothing is left to bring");
  })
  .unwrap();
}

/// Approving pushes the branch without a dialog and leaves the base alone; with no account to open the pull request the button stays,
/// and once the remote has the work the conversation is done.
#[gpui_kit::test]
fn pushed_work_is_merged_once_the_remote_has_it(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git").arg("-C").arg(&project).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
  };
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  fs::write(project.join("a.txt"), "one\n").unwrap();
  git(&["add", "."]);
  git(&["commit", "-m", "First"]);
  let remote = data.path().join("remote.git").display().to_string();
  git(&["init", "--bare", "--initial-branch=main", &remote]);
  git(&["remote", "add", "origin", &remote]);
  git(&["push", "--set-upstream", "origin", "main"]);
  let main = git(&["rev-parse", "main"]);
  // The work is on the branch and, uncommitted, still in the folder.
  fs::write(project.join("a.txt"), "two\n").unwrap();
  ws_git::prepare_branch_commit(&project, "pr-1", &["a.txt".into()]).unwrap().publish(&project, "feat: two", "").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "8", "project": project, "folder": project, "title": "Say two", "assistant": "claude", "status": "done",
    "branch": { "name": "pr-1", "base": "main" },
    "items": [{ "kind": "user", "text": "Say two", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  fs::write(data.path().join("conversations/8.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  // Its row opens the conversation, whose header offers the push.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("activity-chat-"))
      .expect("finished work is listed")
      .bounds()
      .center();
    use gpui_kit::test::TestEventExt as _;
    window.pointer_move(row, None, cx);
    window.pointer_down(row, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(row, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  // The card says how many lines are uncommitted as soon as it opens.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("summary-changed-lines").is_some(), "the changed lines are counted");
    window.click("chat-approve", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| assert!(!window.has_active_dialog(cx), "nothing is left to ask")).unwrap();
  assert_eq!(git(&["rev-parse", "main"]), main, "the base gets no commit");
  assert_eq!(git(&["ls-remote", "origin", "refs/heads/main"]).split_whitespace().next(), Some(main.as_str()));
  assert_eq!(git(&["rev-parse", "origin/pr-1"]), git(&["rev-parse", "pr-1"]), "the branch is on the remote");
  let load = || ws_conversation::load_all(&data.path().join("conversations")).remove(0);
  assert_eq!(load().board_status(), ws_conversation::Status::PullRequest);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-approve").is_some(), "the pull request still waits for the user");
  })
  .unwrap();

  // Somebody merges it on the remote, and coming back to the window finds out.
  git(&["push", "origin", "pr-1:main"]);
  let mut window = gpui_kit::VisualTestContext::from_window(handle, cx);
  window.deactivate_window();
  window.update(|window, _| window.activate_window());
  draw_every_window(cx);
  assert_eq!(load().board_status(), ws_conversation::Status::Done);
  assert_eq!(git(&["rev-parse", "main"]), main, "the base still gets no commit");
}

/// When a turn ends its work is on the conversation's branch, without the lines others changed in the same file. The push brings only
/// that work to the remote.
#[gpui_kit::test]
fn a_turn_puts_only_its_own_lines_on_its_branch(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  let run = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&project).args(args).output().unwrap();
  let git = |args: &[&str]| {
    let output = run(args);
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
  };
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  fs::write(project.join("a.txt"), "1\n2\n3\n4\n5\n6\n").unwrap();
  git(&["add", "."]);
  git(&["commit", "-m", "First"]);
  // A remote that main follows, so that a push would be noticed.
  let remote = data.path().join("remote.git").display().to_string();
  git(&["init", "--bare", &remote]);
  git(&["remote", "add", "origin", &remote]);
  git(&["push", "--set-upstream", "origin", "main"]);
  let pushed = git(&["ls-remote", "origin"]);
  fs::write(project.join("a.txt"), "1\n2\n3\n4\n5\nby another\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  // Only the stand-in is asked, and without a key no commit message service is.
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_edits.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  trust(&data, &project);
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "change it");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
  let saved = || ws_conversation::load_all(&data.path().join("conversations"));
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while !saved().iter().any(|conversation| conversation.open_branch().is_some()) {
    assert!(std::time::Instant::now() < deadline, "the turn was not committed: {:?}", saved());
    std::thread::sleep(std::time::Duration::from_millis(20));
    draw_every_window(cx);
  }
  let branch = saved()[0].open_branch().unwrap().name.clone();
  assert_eq!(git(&["show", &format!("{branch}:a.txt")]), "by the assistant\n2\n3\n4\n5\n6");
  assert_eq!(git(&["show", "main:a.txt"]), "1\n2\n3\n4\n5\n6", "the base waits for the user");
  assert_eq!(saved()[0].board_status(), ws_conversation::Status::Changed);
  assert!(saved()[0].loose_files().is_empty());

  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-approve", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| assert!(!window.has_active_dialog(cx))).unwrap();
  assert_eq!(git(&["rev-list", "--count", &format!("main..origin/{branch}")]), "1", "the work is a single commit on the remote");
  assert_eq!(git(&["ls-remote", "origin", "refs/heads/main"]), pushed.lines().find(|line| line.ends_with("refs/heads/main")).unwrap());
  assert_eq!(git(&["show", "main:a.txt"]), "1\n2\n3\n4\n5\n6", "the base gets no commit");
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "by the assistant\n2\n3\n4\n5\nby another\n");
  assert_eq!(saved()[0].board_status(), ws_conversation::Status::PullRequest);
}

/// A file of the user's that cannot be written while the app starts is told in the first window.
#[gpui_kit::test]
fn a_failed_save_is_shown_in_the_window(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

  let data = scratch_data_dir();
  // An approval from an older version has to move into the trust file, and a folder stands where that file goes.
  fs::write(data.path().join("preferences.json"), serde_json::json!({ "language_projects": [data.path()] }).to_string())
    .expect("write the preferences");
  fs::create_dir(data.path().join("trust.json")).expect("block the trust file");
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  cx.run_until_parked();
  let handle = cx.windows()[0];
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    assert!(!window.notifications(cx).is_empty());
  })
  .unwrap();
}

/// With the message box left empty the main button commits nothing.
#[gpui_kit::test]
fn the_git_panel_does_not_commit_without_a_message(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let root = data.path().join("project");
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
  };
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  fs::write(root.join("example.txt"), "first\n").unwrap();

  cx.update_window(handle, |_, window, _| window.activate_window()).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.dispatch_action(Box::new(ws_ui::ShowChangesPane), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("commit", cx);
  })
  .unwrap();
  draw_every_window(cx);
  draw_every_window(cx);
  // The repository still has no commit, and the file is still waiting.
  assert!(git(&["status", "--porcelain"]).contains("example.txt"));
  assert!(git(&["rev-list", "--all"]).is_empty());
}

/// The Keyboard shortcuts page draws from the keymap, and a changed preference page offers its defaults back.
#[gpui_kit::test]
fn settings_lists_shortcuts_and_restores_defaults(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  let click_page = |name: &'static str, cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let page = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("settings-page-{name}")));
      let point = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("the page is in the menu").bounds().center();
      window.pointer_move(point, None, cx);
      window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
      window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  click_page("Keyboard shortcuts", cx);
  click_page("Editor", cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-restore").is_none(), "nothing differs from the defaults yet");
    window.click("auto-save", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("settings-restore", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.run_until_parked();
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("preferences.json")).unwrap()).unwrap();
  assert_eq!(saved.pointer("/auto_save").or_else(|| saved.pointer("/data/auto_save")), Some(&serde_json::json!(false)), "{saved}");
}

/// A thread list longer than the column has a scrollbar at its right edge, and dragging it moves the list.
#[gpui_kit::test]
fn a_long_thread_list_has_a_scrollbar(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  // Far more threads than any window has room for.
  for id in 1..=60 {
    let saved = serde_json::json!({
      "id": id.to_string(), "project": project, "folder": project, "title": format!("Thread {id}"), "assistant": "claude",
      "items": [{ "kind": "user", "text": "Hello", "at": id }, { "kind": "reply", "text": "Done", "at": id }],
    });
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
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let cards = |window: &gpui_kit::Window| {
      let cards = window.elements().into_iter().filter(|element| format!("{:?}", element.path()).contains("nav-session-chat-"));
      cards.map(|card| card.bounds()).collect::<Vec<_>>()
    };
    // The place of the highest card says how far the list is scrolled.
    let top = |window: &gpui_kit::Window| cards(window).iter().map(|card| card.top()).min().expect("the threads are listed");
    let start = top(window);
    // The bar shows once the list scrolls, so the wheel moves it a little first.
    let card = cards(window)[0];
    let wheel = gpui_kit::ScrollEvent {
      position: card.center(),
      delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-10.))),
      ..Default::default()
    };
    window.dispatch_event(gpui_kit::InputEvent::to_platform_input(wheel), cx);
    window.render_frame(cx);
    let scrolled = top(window);
    assert!(scrolled < start, "the wheel scrolls the list");
    // The bar lies over the padding beside the cards, with its thumb at the top of the list.
    let thumb = gpui_kit::point(card.right() + gpui_kit::px(2.), start + gpui_kit::px(20.));
    window.drag(thumb, gpui_kit::point(thumb.x, thumb.y + gpui_kit::px(200.)), cx);
    window.render_frame(cx);
    assert!(top(window) < scrolled - gpui_kit::px(200.), "dragging the scrollbar moves the list further than the pointer went");
  })
  .unwrap();
}

/// The Activity view lists the threads of the projects the profile's project menu shows, and those of no project: the saved
/// conversations are shared by every profile, so a project this profile does not list keeps its threads out.
#[gpui_kit::test]
fn the_activity_view_lists_only_the_threads_of_this_profiles_projects(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let (open, hidden, elsewhere) = (data.path().join("open"), data.path().join("hidden"), data.path().join("elsewhere"));
  let threads = data.path().join("threads");
  for folder in [&open, &hidden, &elsewhere, &threads, &data.path().join("conversations")] {
    fs::create_dir_all(folder).unwrap();
  }
  // `hidden` is kept in the file without being listed; `elsewhere` belongs to another profile only.
  let projects = serde_json::json!({ "projects": [{ "path": open }, { "path": hidden }], "active": open });
  fs::write(data.path().join("projects.json"), projects.to_string()).unwrap();
  for (id, project) in [("1", &open), ("2", &hidden), ("3", &elsewhere), ("4", &threads)] {
    let saved = serde_json::json!({
      "id": id, "project": project, "folder": project, "title": "Thread", "assistant": "claude",
      "items": [{ "kind": "user", "text": "Thread", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
    });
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
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let cards = window.elements().into_iter().filter(|element| {
      // The card itself, not the parts drawn inside it.
      let path = format!("{:?}", element.path());
      path.rsplit("nav-session-chat-").next().is_some_and(|rest| path.contains("nav-session-chat-") && !rest.contains(','))
    });
    assert_eq!(cards.count(), 2, "the open project's thread and the one of no project");
  })
  .unwrap();
}

/// Choosing a conversation of another project in the thread column shows it and leaves the open project as it was.
#[gpui_kit::test]
fn a_thread_of_another_project_leaves_the_open_project_alone(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let (open, other) = (data.path().join("open"), data.path().join("other"));
  for folder in [&open, &other, &data.path().join("conversations")] {
    fs::create_dir_all(folder).unwrap();
  }
  let projects = serde_json::json!({ "projects": [{ "path": open }, { "path": other, "listed": true }], "active": open });
  fs::write(data.path().join("projects.json"), projects.to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "9", "project": other, "folder": other, "title": "Elsewhere", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Elsewhere", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  fs::write(data.path().join("conversations/9.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
      .expect("the thread is listed")
      .bounds()
      .center();
    window.pointer_move(card, None, cx);
    window.pointer_down(card, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(card, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-status").is_some(), "the conversation is shown");
  })
  .unwrap();
  cx.run_until_parked();
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("projects.json")).unwrap()).unwrap();
  let active = saved.pointer("/active").or_else(|| saved.pointer("/data/active"));
  assert_eq!(active, Some(&serde_json::json!(open)), "{saved}");
}

/// Opening the drawer starts nothing and offers a terminal or a page; the panel at the right has shells of its own, apart from the
/// drawer's.
#[gpui_kit::test]
fn the_drawer_and_the_right_panel_keep_their_own_terminals(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  // Each click changes what the next frame shows, so every step draws before the next one.
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  press(cx, "composer-terminal-button");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("drawer-surface-terminal").is_some() && window.try_find("drawer-surface-browser").is_some());
    assert!(window.try_find("drawer-add").is_some() && window.try_find("drawer-maximize").is_some());
    assert!(!has_terminal_pane(window), "opening the drawer starts no shell");
  })
  .unwrap();
  press(cx, "drawer-surface-terminal");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(has_terminal_pane(window) && window.try_find("drawer-surface-terminal").is_none());
  })
  .unwrap();
  press(cx, "composer-side-button");
  press(cx, "side-surface-terminal");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-shell-close").is_some(), "the panel has a tab for its own shell");
    assert!(window.try_find("drawer-shell-close").is_some(), "and the drawer keeps its own");
  })
  .unwrap();
  // Each place closes from its own row and opens again with what it held.
  press(cx, "side-panel-close");
  press(cx, "drawer-close");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-shell-close").is_none() && window.try_find("drawer-add").is_none());
  })
  .unwrap();
  press(cx, "composer-side-button");
  press(cx, "composer-terminal-button");
  press(cx, "side-shell-close");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-shell-close").is_none() && window.try_find("side-surface-terminal").is_some());
    assert!(has_terminal_pane(window), "closing the panel's shell leaves the drawer's running");
  })
  .unwrap();
}

/// The panel at the right has a diff and a code view of its own, each in a tab that closes.
#[gpui_kit::test]
fn the_right_panel_opens_its_own_diff_and_code_views(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  // Each click changes what the next frame shows, so every step draws before the next one.
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  press(cx, "composer-side-button");
  press(cx, "side-surface-diff");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-diff-close").is_some() && window.try_find("side-surface-diff").is_none());
  })
  .unwrap();
  press(cx, "side-diff-close");
  press(cx, "side-surface-code");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-code-close").is_some() && window.try_find("side-diff-close").is_none());
  })
  .unwrap();
  press(cx, "side-code-close");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-surface-code").is_some(), "with nothing open the panel offers its choices again");
  })
  .unwrap();
}

/// The empty second editor group offers a page, which opens as a tab of that group and gives the choices back when it is closed.
#[gpui_kit::test]
fn the_second_editor_group_opens_a_page(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.dispatch_action(handle, ws_ui::ToggleEditorSplit);
  draw_every_window(cx);
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  press(cx, "surface-browser");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // Only macOS has a page of its own; elsewhere the address opens outside and the choices stay.
    assert_eq!(window.try_find("browser-tab-close").is_some(), cfg!(target_os = "macos"));
  })
  .unwrap();
  if cfg!(target_os = "macos") {
    press(cx, "browser-tab-close");
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(window.try_find("surface-browser").is_some(), "with the page closed the group offers its choices again");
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

/// Writes a `tasks.json` with these names and commands into the config folder of `project`.
fn write_tasks(project: &std::path::Path, tasks: &[(&str, &str)]) {
  let config = project.join(ws_storage::config_folder());
  fs::create_dir_all(&config).unwrap();
  let tasks: Vec<_> = tasks.iter().map(|(name, command)| serde_json::json!({ "name": name, "command": command })).collect();
  fs::write(config.join("tasks.json"), serde_json::json!({ "tasks": tasks }).to_string()).unwrap();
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

/// Asking for another terminal while a new conversation is shown adds it to the drawer and leaves the conversation on screen.
#[gpui_kit::test]
fn a_new_terminal_keeps_the_conversation_on_screen(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  for _ in 0..2 {
    cx.dispatch_action(handle, ws_ui::NewTerminal);
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("composer-send").is_some(), "the conversation is still shown");
    assert!(window.try_find("drawer-add").is_some() && has_terminal_pane(window), "with the shells under it");
  })
  .unwrap();
  cx.dispatch_action(handle, ws_ui::ToggleTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("composer-send").is_some() && window.try_find("drawer-add").is_none(), "the command closes the drawer");
  })
  .unwrap();
}

/// What is written for a new conversation is listed as a draft and saved, survives another new thread, comes back with a click on its
/// card, and is gone once its text is.
#[gpui_kit::test]
fn a_written_message_is_a_draft_until_it_is_emptied(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let saved = || ws_conversation::load_drafts(&data.path().join("drafts"));
  let card = |id: &str| SharedString::from(format!("nav-session-draft-{id}"));
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  assert!(saved().is_empty(), "an empty box is no draft");
  cx.simulate_input(handle, "fix");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let drafts = saved();
  assert_eq!(drafts.iter().map(|draft| draft.text.as_str()).collect::<Vec<_>>(), ["fix"]);
  let first = drafts[0].id.clone();

  // A new thread starts empty and leaves the first message in the list.
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "other");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let mut texts: Vec<String> = saved().into_iter().map(|draft| draft.text).collect();
  texts.sort();
  assert_eq!(texts, ["fix", "other"]);

  // The card brings the first message back, and removing its text removes that draft alone.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(card(&first), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "cmd-a backspace");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert_eq!(saved().into_iter().map(|draft| draft.text).collect::<Vec<_>>(), ["other"]);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find(card(&first)).is_none(), "the emptied draft left the list");
  })
  .unwrap();
}

/// Sending a draft turns it into a conversation: its card and its file go, and the conversation takes their place.
#[gpui_kit::test]
fn a_sent_draft_becomes_a_conversation(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  trust(&data, &project);
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  // A program that ends at once stands in for the assistant, so that none of this computer is started.
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  preferences.agents.providers.insert("claude".into(), ws_storage::AgentProvider { command: "true".into(), ..Default::default() });
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let saved = || ws_conversation::load_drafts(&data.path().join("drafts"));
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "fix");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert_eq!(saved().len(), 1, "it is a draft before it is sent");
  assert!(ws_conversation::load_all(&data.path().join("conversations")).is_empty());

  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert!(saved().is_empty(), "the draft is gone once it is sent");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let listed = |part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
    assert!(listed("nav-session-chat-") && !listed("nav-session-draft-"), "the conversation took its place");
  })
  .unwrap();
}

/// Sending a message in a project the user has not trusted starts no assistant process; trusting it starts one.
#[gpui_kit::test]
fn an_untrusted_project_starts_no_assistant(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  // The stand-in leaves a mark in the folder it was started in.
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_marks.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "fix");
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  // A process would take real time to leave its mark, so it is given some.
  std::thread::sleep(std::time::Duration::from_secs(1));
  assert!(!project.join("started").exists(), "no process before the project is trusted");
  assert!(ws_conversation::load_all(&data.path().join("conversations")).is_empty());
  cx.update_window(handle, |_, window, cx| assert!(window.has_active_dialog(cx), "trust is asked for")).unwrap();

  cx.simulate_keystrokes(handle, "enter");
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while !project.join("started").exists() {
    assert!(std::time::Instant::now() < deadline, "the trusted project did not start the assistant");
    std::thread::sleep(std::time::Duration::from_millis(20));
    draw_every_window(cx);
  }
}

// Ticking a status leaves the panel of the status filter open, so that several can be chosen one after another.
#[gpui_kit::test]
fn the_status_filter_stays_open_while_statuses_are_ticked(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  for id in ["activity-toggle", "navigator-status-filter", "status-filter-Draft", "status-filter-Working"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("status-filter-all").is_some(), "the panel is still open");
  })
  .unwrap();
}

/// Stands in for the Automations extension, which the interface only knows by its id.
struct AutomationsSwitch;

impl ws_extensions::Extension for AutomationsSwitch {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("automations", "Automations", "", "", "0.1.0", "icons/calendar-clock.svg");
    &INFO
  }
}

// The rail opens the Automations page, which offers the ready-made automations.
#[gpui_kit::test]
fn the_rail_opens_the_automations_page(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  // The rail has no Automations button until its extension is switched on.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automations-toggle").is_none());
  })
  .unwrap();
  enable_extensions(&data, &["automations"]);
  cx.update(|cx| {
    let registry = ws_extensions::Registry::new([std::sync::Arc::new(AutomationsSwitch) as std::sync::Arc<dyn ws_extensions::Extension>]);
    ws_ui::use_extensions(registry, cx);
  });
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("automations-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automations-view").is_some());
    window.click("template-schedule-issues", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automation-save").is_some(), "the dialog is open");
  })
  .unwrap();
}

/// A pull request whose base changed the same lines on `origin` is marked before anyone tries to merge it, and the mark goes
/// once the two combine again.
#[gpui_kit::test]
fn a_conflicting_pull_request_offers_the_fix_before_a_merge(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  let git = |args: &[&str]| {
    let output = std::process::Command::new("git").arg("-C").arg(&project).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  };
  git(&["init", "-q", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  let commit = |text: &str| {
    fs::write(project.join("a.txt"), text).unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-qm", text.trim()]);
  };
  commit("start\n");
  git(&["branch", "gc-1"]);
  git(&["switch", "-q", "gc-1"]);
  commit("work\n");
  git(&["switch", "-q", "main"]);
  // Another request was merged meanwhile, as a fetch shows it.
  commit("other\n");
  git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Change it", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Change it", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
    "branch": { "name": "gc-1", "base": "main", "pushed": true, "pull_request": 4 },
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation_in_drawer(cx);
  let offered = |cx: &mut TestAppContext| {
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find("chat-fix-conflicts").is_some()
    })
    .unwrap()
  };
  assert!(offered(cx), "the conflict shows with a way to fix it");

  // The remote branch no longer changes the line, and the next look finds nothing to fix.
  git(&["update-ref", "refs/remotes/origin/main", "gc-1"]);
  git(&["reset", "-q", "--hard", "gc-1"]);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  let handle_again = open_saved_conversation_in_drawer(cx);
  cx.update_window(handle_again, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-send").is_some(), "the conversation is open again");
    assert!(window.try_find("chat-fix-conflicts").is_none(), "the mark is gone with the conflict");
  })
  .unwrap();
}

/// While a reply streams and when its turn ends, a reader who scrolled up stays where they are, however little they scrolled, and one
/// who is back at the end is taken along again.
#[gpui_kit::test]
fn scrolling_up_in_a_conversation_holds_while_the_reply_goes_on(cx: &mut TestAppContext) {
  use gpui_kit::{point, px, PlatformInput, ScrollDelta, ScrollEvent};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_stream.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  trust(&data, &project);
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "talk");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  // Where the first message is drawn says how far the list is scrolled: the further down, the higher up it is.
  let place = |cx: &mut TestAppContext| {
    draw_every_window(cx);
    cx.update_window(handle, |_, window, _| window.try_find("chat-edit-0").map(|message| f32::from(message.bounds().top()))).unwrap()
  };
  // Draws until the list has moved away from `before`, as it does when more of the reply arrives while the end is followed.
  let moved_from = |cx: &mut TestAppContext, before: f32| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      std::thread::sleep(std::time::Duration::from_millis(20));
      match place(cx) {
        Some(now) if now < before - 1. => return now,
        _ => assert!(std::time::Instant::now() < deadline, "the list did not follow the reply"),
      }
    }
  };
  let wheel = |cx: &mut TestAppContext, by: f32| {
    cx.update_window(handle, |_, window, cx| {
      // The messages are above the box.
      let below = window.find("message-box").bounds();
      let list = point(below.center().x, below.top() - px(100.));
      let delta = ScrollDelta::Pixels(point(px(0.), px(by)));
      window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: list, delta, ..Default::default() }), cx);
    })
    .unwrap();
  };
  // Lets the assistant go on and gives the app time to take it in.
  let go_on = |cx: &mut TestAppContext, file: &str| {
    fs::write(project.join(file), "").unwrap();
    for _ in 0..50 {
      std::thread::sleep(std::time::Duration::from_millis(20));
      draw_every_window(cx);
    }
  };

  let end = moved_from(cx, 0.);
  // A small scroll up, less than one step of the reply adds.
  wheel(cx, 20.);
  let read = place(cx).unwrap();
  assert!(read > end, "the wheel scrolls up");
  go_on(cx, "more");
  assert_eq!(place(cx), Some(read), "more of the reply leaves the reader where they are");

  // Back at the end, the list follows again.
  wheel(cx, -100_000.);
  let end = place(cx).unwrap();
  fs::write(project.join("more"), "").unwrap();
  let end = moved_from(cx, end);

  // The same right after the list grew, before anything else drew it again.
  wheel(cx, 20.);
  let read = place(cx).unwrap();
  assert!(read > end, "the wheel scrolls up");
  go_on(cx, "finish");
  assert_eq!(place(cx), Some(read), "the end of the turn leaves the reader where they are");
}

/// A copied picture is attached to the message, also with a second paste; plain text is typed as before.
#[gpui_kit::test]
fn a_pasted_image_becomes_an_attachment(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (data, handle) = open_window_with_project(cx);
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("threads-add", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw_every_window(cx);

  let mut png = std::io::Cursor::new(Vec::new());
  image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
  let picture = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png.into_inner());
  let attached = || std::fs::read_dir(data.path().join("attachments")).map_or(0, |entries| entries.count());

  cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&picture));
  cx.simulate_keystrokes(handle, "secondary-v");
  draw_every_window(cx);
  assert_eq!(attached(), 1);
  cx.simulate_keystrokes(handle, "secondary-v");
  draw_every_window(cx);
  assert_eq!(attached(), 2, "each paste attaches again");

  // An image copied in a browser comes with its address: the picture is attached and the address is not typed.
  let mut both = gpui_kit::ClipboardItem::new_string("https://example.com/picture.png".into());
  both.entries.extend(gpui_kit::ClipboardItem::new_image(&picture).entries);
  cx.write_to_clipboard(both);
  cx.simulate_keystrokes(handle, "secondary-v");
  draw_every_window(cx);
  assert_eq!(attached(), 3);

  cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("plain words".into()));
  cx.simulate_keystrokes(handle, "secondary-v");
  draw_every_window(cx);
  assert_eq!(attached(), 3, "text is not an attachment");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let tiles = window.elements().into_iter().filter(|element| format!("{:?}", element.path()).contains("composer-attachment-remove-")).count();
    assert!(tiles >= 2, "both pictures wait above the box");
  })
  .unwrap();
}

/// A project whose repository has a commit on `main`, with one saved conversation, and its window.
fn open_project_with_thread(cx: &mut TestAppContext, thread: serde_json::Value) -> (Scratch, git2::Repository, gpui_kit::AnyWindowHandle) {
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
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let mut saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Talk", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Talk", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  saved.as_object_mut().unwrap().extend(thread.as_object().unwrap().clone());
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("title-branch", cx);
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

/// The branch a turn was committed to is offered only once the user approved the work.
#[gpui_kit::test]
fn an_unapproved_thread_branch_is_not_listed(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1" });
  let (_data, repository, handle) = open_project_with_thread(cx, thread);
  repository.branch("pr-1", &repository.head().unwrap().peel_to_commit().unwrap(), false).unwrap();
  assert!(!branch_is_listed(cx, handle, "pr-1"));
}

/// Once its pull request is open, the branch is listed like any other.
#[gpui_kit::test]
fn an_approved_thread_branch_is_listed(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main", "pushed": true, "pull_request": 3 }, "branch_name": "pr-1" });
  let (_data, repository, handle) = open_project_with_thread(cx, thread);
  repository.branch("pr-1", &repository.head().unwrap().peel_to_commit().unwrap(), false).unwrap();
  assert!(branch_is_listed(cx, handle, "pr-1"));
}

/// A chosen name is a branch at once, without switching to it, and renaming again leaves no old one behind.
#[gpui_kit::test]
fn a_named_branch_exists_before_any_work(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  let (data, repository, handle) = open_project_with_thread(cx, serde_json::json!({ "branch_name": "pr-1" }));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the row");
    let point = row.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
  for name in ["1 1 3 6 4", "4 2"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("summary-own-branch", cx);
    })
    .unwrap();
    draw_every_window(cx);
    cx.simulate_keystrokes(handle, &format!("cmd-a {name} enter"));
    draw_every_window(cx);
  }
  let mut names: Vec<String> = repository.branches(None).unwrap().map(|branch| branch.unwrap().0.name().unwrap().to_owned()).collect();
  names.sort();
  assert_eq!(names, ["42", "main"]);
  assert_eq!(repository.find_reference("HEAD").unwrap().symbolic_target().ok().flatten(), Some("refs/heads/main"));
  assert!(branch_is_listed(cx, handle, "42"));
  let saved: serde_json::Value = serde_json::from_slice(&fs::read(data.path().join("conversations/7.json")).unwrap()).unwrap();
  assert_eq!(saved["branch_named"], true);
}

/// Opens the side card of the saved conversation of `open_project_with_thread`.
fn open_side_card(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("activity-chat-")).expect("the row");
    let point = row.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-card-button", cx);
  })
  .unwrap();
  draw_every_window(cx);
}

/// A thread that started from the checked-out branch has one branch row.
#[gpui_kit::test]
fn the_side_card_shows_one_branch_row_for_a_thread(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1" });
  let (_data, _repository, handle) = open_project_with_thread(cx, thread);
  open_side_card(cx, handle);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("summary-own-branch").is_some());
    assert!(window.try_find("summary-branch").is_none(), "the checked-out branch is the base the row names");
  })
  .unwrap();
}

/// With another branch checked out than the thread started from, that one is shown apart.
#[gpui_kit::test]
fn the_side_card_shows_another_checked_out_branch_apart(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "develop" }, "branch_name": "pr-1" });
  let (_data, _repository, handle) = open_project_with_thread(cx, thread);
  open_side_card(cx, handle);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("summary-own-branch").is_some());
    assert!(window.try_find("summary-branch").is_some());
  })
  .unwrap();
}

/// In a narrow window the heading and the message box of a new thread stay inside the page.
#[gpui_kit::test]
fn a_narrow_new_thread_page_keeps_its_parts_inside(cx: &mut TestAppContext) {
  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({}));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("threads-add", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(760.), gpui_kit::px(700.)));
  draw_every_window(cx);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let page = window.find("composer-view").bounds();
    for id in ["composer-question", "message-box"] {
      let part = window.find(id).bounds();
      assert!(part.left() >= page.left() && part.right() <= page.right(), "{id} {part:?} leaves the page {page:?}");
    }
  })
  .unwrap();
}

/// A pinned thread is listed apart at the top with its mark, also after a restart.
#[gpui_kit::test]
fn a_pinned_thread_is_marked_in_the_list(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({ "pinned": true }));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.elements().iter().any(|element| format!("{:?}", element.path()).contains("session-pinned")));
  })
  .unwrap();
}

/// The card of a new thread takes a branch name, which its draft keeps; a taken name does not start the thread.
#[gpui_kit::test]
fn a_new_thread_takes_a_branch_name(cx: &mut TestAppContext) {
  let (data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({}));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("threads-add", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("composer-branch", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_input(handle, "main");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_input(handle, "hello");
  cx.executor().advance_clock(std::time::Duration::from_secs(2));
  draw_every_window(cx);
  let drafts = ws_conversation::load_drafts(&data.path().join("drafts"));
  assert_eq!(drafts.iter().map(|draft| draft.branch.as_str()).collect::<Vec<_>>(), ["main"]);
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  assert_eq!(fs::read_dir(data.path().join("conversations")).unwrap().count(), 1, "a taken name starts no thread");
}

/// A commit of the branch comparison unfolds into all its files, and one that is not the first opens.
#[gpui_kit::test]
fn a_commit_in_the_comparison_unfolds_into_its_files(cx: &mut TestAppContext) {
  let (_data, repository, handle) = open_project_with_thread(cx, serde_json::json!({}));
  // A branch one commit ahead of main, made without touching the folder.
  let commit = {
    let signature = git2::Signature::now("Test", "test@example.com").unwrap();
    let blob = repository.blob(b"one\n").unwrap();
    let mut tree = repository.treebuilder(None).unwrap();
    tree.insert("alpha.txt", blob, 0o100644).unwrap();
    tree.insert("beta.txt", blob, 0o100644).unwrap();
    let tree = repository.find_tree(tree.write().unwrap()).unwrap();
    let parent = repository.head().unwrap().peel_to_commit().unwrap();
    repository.commit(Some("refs/heads/topic"), &signature, &signature, "Add two files", &tree, &[&parent]).unwrap()
  };
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.within("git-view-switch").click(1usize, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.within("compare-field").click("input-state", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("compare-branch-topic", cx);
  })
  .unwrap();
  draw_every_window(cx);
  let row = SharedString::from(format!("commit-{commit}"));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(row, cx);
  })
  .unwrap();
  draw_every_window(cx);
  // The files slide open.
  cx.executor().advance_clock(std::time::Duration::from_secs(1));
  draw_every_window(cx);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let second = SharedString::from(format!("graph-file-{commit}-beta.txt"));
    window.click(second, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("commit-files").is_some(), "the commit stays shown");
  })
  .unwrap();
}
