//! The Git tab, branches of conversations, commits and pull requests.

use super::*;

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
  // The graph is the third segment of the Git view switch; its place in pixels depends on the label widths.
  cx.update_window(handle, |_, window, cx| window.within("git-view-switch").click(2usize, cx)).unwrap();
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The branches are listed at once, without a click in the field, and there is no comparison to go back to.
    assert!(window.try_find("compare-close").is_none());
    window.find("compare-branch-topic");
    assert!(window.try_find("compare-branch-main").is_none());
    window.click("branch-trigger", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // Escape closes the menu, and the button opens it again.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.press("escape", cx);
    window.render_frame(cx);
    assert!(window.try_find("branch-topic").is_none(), "Escape closed the menu");
    window.click("branch-trigger", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| window.click("branch-topic", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("compare-branch-main").is_some());
    assert!(window.try_find("compare-branch-topic").is_none());
  })
  .unwrap();
}

/// The branch under a new thread's message box opens the branch menu, and picking a branch there switches to it.
#[gpui_kit::test]
fn the_branch_under_a_new_thread_switches_branches(cx: &mut TestAppContext) {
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
  git(&["branch", "topic"]);

  // Let the repository refresh discover the Git state the menu lists from.
  cx.update_window(handle, |_, window, _| window.activate_window()).unwrap();
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("composer-branch", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("branch-topic", cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert_eq!(git(&["branch", "--show-current"]), "topic");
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

/// No conversation is given a branch or a branch name by itself, whether it changed code or only talked.
#[gpui_kit::test]
fn no_conversation_is_given_a_branch_by_itself(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  let repository = git2::Repository::init(&project).unwrap();
  repository.set_head("refs/heads/main").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  for (id, updated, changed) in [("7", 3, false), ("8", 2, true), ("9", 1, true)] {
    let loose: Vec<_> = changed.then(|| project.join(format!("{id}.txt"))).into_iter().collect();
    let saved = serde_json::json!({
      "id": id, "project": project, "folder": project, "title": "Talk", "assistant": "claude", "updated": updated,
      "changed": changed, "loose": loose,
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
  let saved = ws_conversation::load_all(&data.path().join("conversations"));
  assert_eq!(saved.len(), 3);
  assert!(saved.iter().all(|saved| saved.branch_name.is_none() && saved.own_branch().is_none()));
  assert_eq!(repository.find_reference("HEAD").unwrap().symbolic_target().ok().flatten(), Some("refs/heads/main"));
  assert_eq!(repository.branches(None).unwrap().count(), 0, "nothing makes a branch");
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
    "id": "7", "project": project, "folder": project, "title": "Talk", "assistant": "claude", "branch_name": "pr-1", "branch_named": true,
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("footer-own-branch", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "cmd-a 1 1 3 6 4 enter");
  draw_every_window(cx);

  let saved: serde_json::Value = saved_document(data.path(), "7");
  assert_eq!(saved["branch_name"], "11364");
  assert_eq!(saved["branch_renamed"], true, "the next message tells the assistant");
  assert_eq!(repository.branches(None).unwrap().count(), 0, "a kept name makes no branch");
}

/// Approving asks once, then pushes the branch and leaves the base alone; with no account to open the pull request the button stays,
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
    "branch": { "name": "pr-1", "base": "main" }, "touched": [project.join("a.txt")], "loose": [],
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
      .find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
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
    assert!(window.try_find("chat-changed-lines").is_some(), "the changed lines are counted");
    window.click("footer-git", cx);
  })
  .unwrap();
  draw_every_window(cx);
  press(cx, handle, &["up", "up", "enter"]);
  cx.update_window(handle, |_, window, cx| assert!(window.has_active_dialog(cx), "the push is confirmed first")).unwrap();
  assert!(git(&["ls-remote", "origin", "refs/heads/pr-1"]).is_empty(), "nothing is sent before the answer");
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  assert_eq!(git(&["rev-parse", "main"]), main, "the base gets no commit");
  assert_eq!(git(&["ls-remote", "origin", "refs/heads/main"]).split_whitespace().next(), Some(main.as_str()));
  assert_eq!(git(&["rev-parse", "origin/pr-1"]), git(&["rev-parse", "pr-1"]), "the branch is on the remote");
  let load = || ws_conversation::load_all(&data.path().join("conversations")).remove(0);
  assert_eq!(load().board_status(), ws_conversation::Status::PullRequest);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-git").is_some(), "the menu of the steps stays for the pull request");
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

  // A merge found on the remote leaves the base to the user, with a button that brings it forward.
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("chat-update-base", cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert_eq!(git(&["rev-parse", "main"]), git(&["rev-parse", "origin/main"]));
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "two\n");
}

/// Commit and push of a conversation without a branch asks once, then commits to the checked-out branch and pushes it; no branch is
/// made or remembered for the conversation.
#[gpui_kit::test]
fn commit_and_push_without_a_branch_goes_to_the_checked_out_one(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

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
  let first = git(&["rev-parse", "main"]);
  fs::write(project.join("a.txt"), "two\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "8", "project": project, "folder": project, "title": "Say two", "assistant": "claude", "changed": true,
    "touched": [project.join("a.txt")], "loose": [project.join("a.txt")],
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
  click(cx, handle, "activity-toggle");
  open_thread(cx, handle);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  click(cx, handle, "footer-git");
  // Third from the bottom: the disabled push to a branch is skipped.
  press(cx, handle, &["up", "up", "up", "enter"]);
  draw_until(cx, "the push was not confirmed first", |cx| cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx)).unwrap());
  assert_eq!(git(&["rev-parse", "main"]), first, "nothing is committed before the answer");
  cx.simulate_keystrokes(handle, "enter");
  draw_until(cx, "main was not pushed", |_| {
    let pushed = git(&["ls-remote", "origin", "refs/heads/main"]);
    pushed.split_whitespace().next().is_some_and(|id| id != first)
  });
  let load = || ws_conversation::load_all(&data.path().join("conversations")).remove(0);
  draw_until(cx, "the conversation is not done", |_| load().board_status() == ws_conversation::Status::Done);
  assert_eq!(git(&["rev-parse", "main"]), git(&["rev-parse", "origin/main"]));
  assert_eq!(git(&["branch", "--format=%(refname:short)"]), "main", "no branch is made");
  assert!(load().branch.is_none(), "the checked-out branch does not become the conversation's own");
  assert!(git(&["status", "--porcelain"]).is_empty());
}

/// A stand-in for the hosting service: it serves the repository over HTTP through `git http-backend` and answers a merge by moving
/// `main` of the bare repository to the branch of the request.
#[cfg(target_os = "macos")]
fn serve_hosting(root: std::path::PathBuf) -> String {
  let repository = root.join("app.git");
  serve_hosting_with(root, move |method, path, _| match (method, path) {
    ("PUT", "/api/v3/repos/octo/app/pulls/4/merge") => {
      let merged = std::process::Command::new("git").arg("-C").arg(&repository).args(["update-ref", "refs/heads/main", "refs/heads/pr-1"]).status();
      assert!(merged.unwrap().success());
      (200, r#"{"merged":true}"#.to_string())
    }
    _ => (404, "{}".to_string()),
  })
}

/// Serves the repositories under `root` over HTTP, and hands every other request to `api`, which answers with a status and a body.
#[cfg(target_os = "macos")]
fn serve_hosting_with(root: std::path::PathBuf, api: impl Fn(&str, &str, &[u8]) -> (u16, String) + Send + 'static) -> String {
  use std::io::{BufRead as _, BufReader, Read as _, Write as _};

  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  std::thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let mut reader = BufReader::new(stream.try_clone().unwrap());
      let mut first = String::new();
      reader.read_line(&mut first).unwrap_or(0);
      let mut headers = std::collections::HashMap::new();
      loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
          break;
        }
        if let Some((name, value)) = line.split_once(':') {
          headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
        }
      }
      let mut body = vec![0; headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0)];
      let _ = reader.read_exact(&mut body);
      let mut words = first.split(' ');
      let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
      let (path, query) = target.split_once('?').unwrap_or((target, ""));
      if let Some(file) = path.strip_prefix("/octo/") {
        let mut command = std::process::Command::new("git");
        command
          .arg("http-backend")
          .env("GIT_PROJECT_ROOT", &root)
          .env("GIT_HTTP_EXPORT_ALL", "1")
          .env("PATH_INFO", format!("/{file}"))
          .env("QUERY_STRING", query)
          .env("REQUEST_METHOD", method)
          .env("CONTENT_TYPE", headers.get("content-type").cloned().unwrap_or_default())
          .env("CONTENT_LENGTH", body.len().to_string())
          .env("HTTP_GIT_PROTOCOL", headers.get("git-protocol").cloned().unwrap_or_default())
          .env("HTTP_CONTENT_ENCODING", headers.get("content-encoding").cloned().unwrap_or_default())
          .stdin(std::process::Stdio::piped())
          .stdout(std::process::Stdio::piped());
        let mut child = command.spawn().unwrap();
        child.stdin.take().unwrap().write_all(&body).unwrap();
        let answer = child.wait_with_output().unwrap().stdout;
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n");
        let _ = stream.write_all(&answer);
        continue;
      }
      let (status, answer) = api(method, path, &body);
      let response =
        format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
      let _ = stream.write_all(response.as_bytes());
    }
  });
  base
}

/// Puts the folder of the test doubles first on the search path until it is dropped.
#[cfg(target_os = "macos")]
struct FixturePath(std::ffi::OsString);

#[cfg(target_os = "macos")]
impl FixturePath {
  fn new() -> Self {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/keychain")];
    paths.extend(std::env::split_paths(&old));
    std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
    Self(old)
  }
}

#[cfg(target_os = "macos")]
impl Drop for FixturePath {
  fn drop(&mut self) {
    std::env::set_var("PATH", &self.0);
  }
}

/// Approving the merge in the app brings the checked-out base forward, although merging by itself is off.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_merge_approved_in_the_app_moves_the_base_forward(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  let remote = data.path().join("app.git");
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
  git(&["init", "--bare", "--initial-branch=main", &remote.display().to_string()]);
  // The branch of the request is already pushed, and its work is out of the folder.
  git(&["push", &remote.display().to_string(), "main"]);
  git(&["switch", "-c", "pr-1"]);
  fs::write(project.join("a.txt"), "two\n").unwrap();
  git(&["commit", "-am", "feat: two"]);
  git(&["push", &remote.display().to_string(), "pr-1"]);
  git(&["switch", "main"]);
  let base = serve_hosting(data.path().to_path_buf());
  git(&["remote", "add", "origin", &format!("{base}/octo/app.git")]);
  git(&["fetch", "origin"]);
  git(&["branch", "--set-upstream-to=origin/main", "main"]);

  let mut accounts = ws_hosting::Accounts::default();
  accounts.add(ws_hosting::Account { provider: ws_hosting::Provider::GitHub, host: base, organization: None, username: "me".into(), issue: None });
  accounts.save(&data.path().join("accounts.json")).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "9", "project": project, "folder": project, "title": "Say two", "assistant": "claude", "status": "done",
    "branch": { "name": "pr-1", "base": "main", "pushed": true, "pull_request": 4 },
    "items": [{ "kind": "user", "text": "Say two", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  fs::write(data.path().join("conversations/9.json"), saved.to_string()).unwrap();
  let _path = FixturePath::new();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation(cx);
  assert_eq!(git(&["show", "main:a.txt"]), "one");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("footer-git", cx);
  })
  .unwrap();
  draw_every_window(cx);
  press(cx, handle, &["up", "enter"]);
  assert_eq!(ws_conversation::load_all(&data.path().join("conversations"))[0].board_status(), ws_conversation::Status::Done);
  assert_eq!(git(&["rev-parse", "main"]), git(&["rev-parse", "origin/main"]));
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "two\n");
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
  let mut preferences = ws_storage::Preferences { welcome_shown: true, branch_after_turn: true, ..Default::default() };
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_input(handle, "change it");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
  let saved = || ws_conversation::load_all(&data.path().join("conversations"));
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  // A turn is committed only to a branch the user asked for, which is made from the header once the first turn has ended.
  while !saved().iter().any(|conversation| !conversation.working && !conversation.loose_files().is_empty()) {
    assert!(std::time::Instant::now() < deadline, "the first turn did not end: {:?}", saved());
    std::thread::sleep(std::time::Duration::from_millis(20));
    draw_every_window(cx);
  }
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("footer-git", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // Create Branch is the last step of the menu.
  press(cx, handle, &["up", "enter"]);
  cx.simulate_input(handle, "work");
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("message-box", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.simulate_input(handle, "again");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");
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
    window.click("footer-git", cx);
  })
  .unwrap();
  draw_every_window(cx);
  press(cx, handle, &["up", "up", "enter"]);
  cx.update_window(handle, |_, window, cx| assert!(window.has_active_dialog(cx))).unwrap();
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
  assert_eq!(git(&["rev-list", "--count", &format!("main..origin/{branch}")]), "1", "the work is a single commit on the remote");
  assert_eq!(git(&["ls-remote", "origin", "refs/heads/main"]), pushed.lines().find(|line| line.ends_with("refs/heads/main")).unwrap());
  assert_eq!(git(&["show", "main:a.txt"]), "1\n2\n3\n4\n5\n6", "the base gets no commit");
  // The committed line left the folder for the branch; what another one changed stays.
  assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "1\n2\n3\n4\n5\nby another\n");
  assert_eq!(saved()[0].board_status(), ws_conversation::Status::PullRequest);

  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  // What the thread's push reported stays with the thread: the window of a new one is not covered by it. It closes by itself, so
  // it was seen and does not start over when the thread is opened again.
  let count = |cx: &mut TestAppContext| {
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| window.notifications(cx).len()).unwrap()
  };
  let with_thread = count(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  let elsewhere = count(cx);
  assert!(elsewhere < with_thread, "{elsewhere} of {with_thread} notifications are left");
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
  assert_eq!(count(cx), elsewhere);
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
  let handle = open_saved_conversation(cx);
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
  let handle_again = open_saved_conversation(cx);
  cx.update_window(handle_again, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-send").is_some(), "the conversation is open again");
    assert!(window.try_find("chat-fix-conflicts").is_none(), "the mark is gone with the conflict");
  })
  .unwrap();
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
  // The user named the branch; none of the work is committed yet.
  let (data, repository, handle) = open_project_with_thread(cx, serde_json::json!({ "branch_name": "pr-1", "branch_named": true }));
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
  for name in ["1 1 3 6 4", "4 2"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("footer-own-branch", cx);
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
  let saved: serde_json::Value = saved_document(data.path(), "7");
  assert_eq!(saved["branch_named"], true);
}

/// The footer names the branch the thread's work goes to.
#[gpui_kit::test]
fn the_footer_names_the_branch_of_a_thread(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1" });
  let (_data, _repository, handle) = open_project_with_thread(cx, thread);
  open_thread(cx, handle);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-own-branch").is_some());
  })
  .unwrap();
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

/// History offers to narrow to the commits the remote does not have, only while there are such commits.
#[gpui_kit::test]
fn commits_that_are_not_pushed_can_be_listed_alone(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let upstream = data.path().join("upstream");
  let project = data.path().join("project");
  fs::create_dir(&upstream).unwrap();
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
  git(data.path(), &["clone", upstream.to_str().unwrap(), project.to_str().unwrap()]);
  let published = git(&project, &["rev-parse", "HEAD"]);
  git(&project, &["commit", "--allow-empty", "-m", "Local work"]);
  let local = git(&project, &["rev-parse", "HEAD"]);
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
  // The graph is the third segment of the Git view switch; its place in pixels depends on the label widths.
  cx.update_window(handle, |_, window, cx| window.within("git-view-switch").click(2usize, cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = |id: &str| SharedString::from(format!("commit-{id}"));
    assert!(window.try_find(row(&local)).is_some() && window.try_find(row(&published)).is_some());
    window.click("history-unpushed", cx);
    window.render_frame(cx);
    assert!(window.try_find(row(&local)).is_some() && window.try_find(row(&published)).is_none(), "only the local commit is left");
    window.click("history-all", cx);
    window.render_frame(cx);
    assert!(window.try_find(row(&published)).is_some());
  })
  .unwrap();
}

/// Opens the context menu of the only thread in the sessions column.
fn open_thread_menu(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the card");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Right, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Right, cx);
  })
  .unwrap();
  draw_every_window(cx);
}

/// Sends keys to the window one frame at a time.
fn press(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, keys: &[&'static str]) {
  for keys in keys {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.dispatch_keystroke(gpui_kit::Keystroke::parse(keys).unwrap(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
}

/// The dialog of *Discard work…* changes nothing when it is cancelled; confirmed, the thread's file and branch go and the thread is
/// marked as discarded.
#[gpui_kit::test]
fn discarding_the_work_of_a_thread_is_confirmed_first(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1", "loose": [] });
  let (data, repository, handle) = open_project_with_thread(cx, thread);
  // The work is on its branch and, as the folder shows the base, still in the folder.
  let made = data.path().join("project/made.txt");
  fs::write(&made, "work\n").unwrap();
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let parent = repository.head().unwrap().peel_to_commit().unwrap();
  let mut builder = repository.treebuilder(Some(&parent.tree().unwrap())).unwrap();
  builder.insert("made.txt", repository.blob(b"work\n").unwrap(), 0o100644).unwrap();
  let tree = repository.find_tree(builder.write().unwrap()).unwrap();
  repository.commit(Some("refs/heads/pr-1"), &signature, &signature, "Add made.txt", &tree, &[&parent]).unwrap();
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  let saved = || -> serde_json::Value { saved_document(data.path(), "7") };

  // "Discard work…" stands above "Delete conversation", the last row.
  open_thread_menu(cx, handle);
  press(cx, handle, &["up", "up", "enter"]);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("discard-confirm").is_some(), "the dialog lists what goes");
    window.click("discard-cancel", cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert!(made.exists() && repository.find_branch("pr-1", git2::BranchType::Local).is_ok(), "cancel changes nothing");
  assert_ne!(saved()["discarded"], true);

  open_thread_menu(cx, handle);
  press(cx, handle, &["up", "up", "enter"]);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("discard-confirm", cx);
  })
  .unwrap();
  draw_every_window(cx);
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while saved()["discarded"] != true {
    assert!(std::time::Instant::now() < deadline, "the work was not discarded: {}", saved());
    std::thread::sleep(std::time::Duration::from_millis(20));
    draw_every_window(cx);
  }
  assert!(!made.exists());
  assert!(repository.find_branch("pr-1", git2::BranchType::Local).is_err());
  assert!(saved()["branch"].is_null());
}

/// *Move to project* in the menu of a thread lists the other projects; choosing one takes the thread there.
#[gpui_kit::test]
fn a_thread_is_moved_to_another_project(cx: &mut TestAppContext) {
  let (data, _repository, handle) = open_project_beside(cx, serde_json::json!({ "loose": [] }), &[], &["right"]);
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);

  // Below "Pin thread", "Detail" and "Copy".
  open_thread_menu(cx, handle);
  press(cx, handle, &["down", "down", "down", "down", "right", "enter"]);

  let saved = saved_document(data.path(), "7");
  let right = serde_json::json!(data.path().join("right"));
  assert_eq!((&saved["project"], &saved["folder"]), (&right, &right), "{saved}");
}

/// Commits `text` as the file `made.txt` to a branch that is not checked out, on top of the checked-out commit.
fn branch_with_file(repository: &git2::Repository, branch: &str, file: &str, text: &str) {
  let signature = git2::Signature::now("Test", "test@example.com").unwrap();
  let parent = repository.head().unwrap().peel_to_commit().unwrap();
  let mut builder = repository.treebuilder(Some(&parent.tree().unwrap())).unwrap();
  builder.insert(file, repository.blob(text.as_bytes()).unwrap(), 0o100644).unwrap();
  let tree = repository.find_tree(builder.write().unwrap()).unwrap();
  repository.commit(Some(&format!("refs/heads/{branch}")), &signature, &signature, "Add the work", &tree, &[&parent]).unwrap();
}

/// The content of a file at the tip of a branch.
fn on_branch(repository: &git2::Repository, branch: &str, file: &str) -> Option<String> {
  let tree = repository.find_branch(branch, git2::BranchType::Local).ok()?.get().peel_to_tree().ok()?;
  let blob = repository.find_blob(tree.get_path(Path::new(file)).ok()?.id()).ok()?;
  Some(String::from_utf8_lossy(blob.content()).into_owned())
}

/// The conversation `id` as it is saved under the data directory `data`.
fn saved_document(data: &Path, id: &str) -> serde_json::Value {
  serde_json::from_str(&ws_conversation::saved_text(&data.join("conversations"), id).unwrap()).unwrap()
}

/// Draws until `done` says so, for work that runs on other threads.
fn draw_until(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while !done(cx) {
    assert!(std::time::Instant::now() < deadline, "{what}");
    std::thread::sleep(std::time::Duration::from_millis(20));
    draw_every_window(cx);
  }
}

/// Whether the window shows an element of this id.
fn found(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) -> bool {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.try_find(id).is_some()
  })
  .unwrap()
}

/// Clicks the element of this id.
fn click(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, id: &'static str) {
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click(id, cx);
  })
  .unwrap();
  draw_every_window(cx);
}

/// Names the branch of the thread on screen "ticket" from the footer.
fn name_the_branch_ticket(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
  click(cx, handle, "footer-own-branch");
  cx.simulate_keystrokes(handle, "cmd-a t i c k e t enter");
  draw_every_window(cx);
  draw_until(cx, "the move was not offered", |cx| found(cx, handle, "move-confirm"));
}

/// Naming the branch of a thread after one another thread works on offers to move the work there: cancelled, nothing changes;
/// agreed, the branch has the work and the two threads are one.
#[gpui_kit::test]
fn work_moves_to_the_branch_of_another_thread_and_the_threads_are_joined(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1", "loose": [], "updated": 20 });
  let other = serde_json::json!({
    "id": "8", "title": "Ticket", "updated": 10, "branch": { "name": "ticket", "base": "main" }, "branch_name": "ticket",
    "items": [{ "kind": "user", "text": "Ticket", "at": 1 }],
  });
  let (data, repository, handle) = open_project_with_threads(cx, thread, &[other]);
  branch_with_file(&repository, "pr-1", "made.txt", "work\n");
  branch_with_file(&repository, "ticket", "there.txt", "ticket\n");
  open_thread(cx, handle);
  let saved = |id: &str| -> serde_json::Value { saved_document(data.path(), id) };

  name_the_branch_ticket(cx, handle);
  click(cx, handle, "move-cancel");
  assert!(on_branch(&repository, "ticket", "made.txt").is_none() && on_branch(&repository, "pr-1", "made.txt").is_some());
  assert_eq!(saved("7")["branch_name"], "pr-1");

  name_the_branch_ticket(cx, handle);
  click(cx, handle, "move-confirm");
  draw_until(cx, "the threads were not joined", |_| saved("7")["archived"] == true);
  assert_eq!(on_branch(&repository, "ticket", "made.txt").as_deref(), Some("work\n"));
  assert_eq!(on_branch(&repository, "ticket", "there.txt").as_deref(), Some("ticket\n"));
  assert!(repository.find_branch("pr-1", git2::BranchType::Local).is_err());
  let kept = saved("8");
  assert_eq!(kept["branch"]["name"], "ticket");
  assert_ne!(kept["archived"], true);
  assert!(kept["items"].as_array().unwrap().iter().any(|item| item["text"] == "Talk"), "both histories: {kept}");
}

/// A conflict waits until it is resolved: finishing with markers left changes nothing, cancelling neither, and once resolved the
/// thread works on the branch.
#[gpui_kit::test]
fn a_move_with_conflicts_waits_until_they_are_resolved(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1", "loose": [] });
  let (data, repository, handle) = open_project_with_thread(cx, thread);
  let project = data.path().join("project");
  branch_with_file(&repository, "pr-1", "made.txt", "work\n");
  branch_with_file(&repository, "ticket", "made.txt", "ticket\n");
  open_thread(cx, handle);
  let saved = || -> serde_json::Value { saved_document(data.path(), "7") };
  let copy = project.join(".merge-conflicts/move-ticket/made.txt");

  name_the_branch_ticket(cx, handle);
  click(cx, handle, "move-confirm");
  draw_until(cx, "the conflicts were not shown", |cx| found(cx, handle, "move-finish"));
  assert!(fs::read_to_string(&copy).unwrap().contains("<<<<<<< ticket"));
  click(cx, handle, "move-finish");
  assert_eq!(on_branch(&repository, "ticket", "made.txt").as_deref(), Some("ticket\n"));
  assert!(repository.find_branch("pr-1", git2::BranchType::Local).is_ok() && copy.exists());

  click(cx, handle, "chat-review-move");
  click(cx, handle, "move-abort");
  assert!(!copy.exists() && saved()["branch_name"] == "pr-1");

  // The side card is still open.
  name_the_branch_ticket(cx, handle);
  click(cx, handle, "move-confirm");
  draw_until(cx, "the conflicts were not shown", |cx| found(cx, handle, "move-finish"));
  fs::write(&copy, "both\n").unwrap();
  click(cx, handle, "move-finish");
  draw_until(cx, "the move was not finished", |_| saved()["branch_name"] == "ticket");
  assert_eq!(on_branch(&repository, "ticket", "made.txt").as_deref(), Some("both\n"));
  assert!(repository.find_branch("pr-1", git2::BranchType::Local).is_err());
}

/// ⌘ clicks pick threads and Escape lets go of them; merged, the other thread's work is on the remaining branch and it is archived.
#[gpui_kit::test]
fn picked_threads_are_merged_into_one(cx: &mut TestAppContext) {
  let thread = serde_json::json!({ "branch": { "name": "pr-1", "base": "main" }, "branch_name": "pr-1", "loose": [], "updated": 20 });
  let other = serde_json::json!({
    "id": "8", "title": "Second", "updated": 10, "branch": { "name": "pr-2", "base": "main" }, "branch_name": "pr-2",
    "items": [{ "kind": "user", "text": "Second", "at": 1 }],
  });
  let (data, repository, handle) = open_project_with_threads(cx, thread, &[other]);
  cx.update(|cx| cx.bind_keys([gpui_kit::KeyBinding::new("escape", ws_ui::ClearThreadSelection, Some("ThreadSelection"))]));
  branch_with_file(&repository, "pr-1", "made.txt", "work\n");
  branch_with_file(&repository, "pr-2", "there.txt", "second\n");
  click(cx, handle, "activity-toggle");
  let saved = |id: &str| -> serde_json::Value { saved_document(data.path(), id) };
  // Clicks both cards with ⌘ held, then opens the menu of the first one.
  let pick_both = |cx: &mut TestAppContext| {
    use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let cards: Vec<_> = window
        .elements()
        .into_iter()
        .filter(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
        .map(|element| element.bounds().center())
        .collect();
      window.change_modifiers(gpui_kit::Modifiers::command(), cx);
      for point in [cards[0], *cards.last().unwrap()] {
        window.pointer_move(point, None, cx);
        window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
      }
      window.change_modifiers(gpui_kit::Modifiers::default(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  };

  pick_both(cx);
  press(cx, handle, &["escape"]);
  pick_both(cx);
  // "Merge threads…" is the first row of the menu of several threads.
  open_thread_menu(cx, handle);
  press(cx, handle, &["down", "enter"]);
  click(cx, handle, "merge-continue");
  draw_until(cx, "the plan was not shown", |cx| found(cx, handle, "move-confirm"));
  click(cx, handle, "move-confirm");
  draw_until(cx, "the threads were not merged", |_| saved("8")["archived"] == true);
  assert_eq!(on_branch(&repository, "pr-1", "there.txt").as_deref(), Some("second\n"));
  assert!(repository.find_branch("pr-2", git2::BranchType::Local).is_err());
}

/// The card of a conversation counts its own files only, so one that changed nothing shows no lines in a folder others worked in.
#[gpui_kit::test]
fn card_of_an_untouched_conversation_counts_no_lines_of_others(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  git2::Repository::init(&project).unwrap();
  // Somebody else's work waits in the folder.
  fs::write(project.join("other.txt"), "one\ntwo\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "8", "project": project, "folder": project, "title": "Only talk", "assistant": "claude", "status": "done",
    "items": [{ "kind": "user", "text": "Only talk", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
      .expect("the conversation is listed")
      .bounds()
      .center();
    use gpui_kit::test::TestEventExt as _;
    window.pointer_move(row, None, cx);
    window.pointer_down(row, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(row, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
  })
  .unwrap();
  cx.executor().advance_clock(std::time::Duration::from_secs(4));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-git").is_some(), "the repository was read");
    assert!(window.try_find("chat-changed-lines").is_none(), "the other work is not counted");
  })
  .unwrap();
}

/// A row of the sessions list says how many lines its conversation left uncommitted, without the conversation being opened.
#[gpui_kit::test]
fn a_session_row_shows_the_changed_lines(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  git2::Repository::init(&project).unwrap();
  fs::write(project.join("a.txt"), "one\ntwo\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "version": 1, "id": "8", "project": project, "folder": project, "title": "Write two", "assistant": "claude",
    "changed": true, "touched": [project.join("a.txt")], "loose": [project.join("a.txt")],
    "items": [{ "kind": "user", "text": "Write two", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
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
  cx.executor().advance_clock(std::time::Duration::from_secs(4));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.elements().iter().any(|element| format!("{:?}", element.path()).contains("session-changed-lines")));
  })
  .unwrap();
}

/// A branch menu with more branches than it has room for shows a scrollbar beside them, and dragging it moves the list.
#[gpui_kit::test]
fn a_long_branch_menu_has_a_scrollbar(cx: &mut TestAppContext) {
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
  // Far more branches than the menu's height has room for.
  for id in 1..=60 {
    git(&["branch", &format!("topic-{id}")]);
  }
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
    window.click("branch-trigger", cx);
  })
  .unwrap();
  // The first frame measures the overflow, and the next one adds the strip.
  draw_every_window(cx);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.find("branch-main").bounds();
    // The strip is right of the rows, with its thumb at the top of the list.
    let thumb = gpui_kit::point(row.right() + gpui_kit::px(6.), row.top());
    window.drag(thumb, gpui_kit::point(thumb.x, thumb.y + gpui_kit::px(100.)), cx);
    window.render_frame(cx);
    assert!(window.find("branch-main").bounds().top() < row.top(), "dragging the scrollbar moves the list");
  })
  .unwrap();
}

/// The issues of the stand-in service: what was asked of them, which are closed and what was written under each.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct StandInIssues {
  asked: Vec<String>,
  closed: std::collections::BTreeSet<u64>,
  comments: std::collections::BTreeMap<u64, Vec<String>>,
  /// The issue whose next comment is refused.
  refuses: Option<u64>,
}

/// Answers the requests about issues of `octo/app`.
#[cfg(target_os = "macos")]
fn serve_issues(root: std::path::PathBuf) -> (String, std::sync::Arc<std::sync::Mutex<StandInIssues>>) {
  let issues = std::sync::Arc::new(std::sync::Mutex::new(StandInIssues::default()));
  let held = issues.clone();
  let base = serve_hosting_with(root, move |method, path, body| {
    let Some(rest) = path.strip_prefix("/api/v3/repos/octo/app/issues/") else { return (404, "{}".to_string()) };
    let mut issues = held.lock().unwrap();
    issues.asked.push(format!("{method} {rest}"));
    let (number, comments) = match rest.split_once('/') {
      Some((number, _)) => (number.parse::<u64>().unwrap(), true),
      None => (rest.parse::<u64>().unwrap(), false),
    };
    let sent: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    if comments && method == "POST" {
      if issues.refuses.take_if(|refused| *refused == number).is_some() {
        return (422, r#"{"message":"Refused by the test"}"#.to_string());
      }
      issues.comments.entry(number).or_default().push(sent["body"].as_str().unwrap().to_string());
      return (201, r#"{"id":1}"#.to_string());
    }
    if comments {
      let written = issues.comments.get(&number).into_iter().flatten();
      return (200, serde_json::Value::from(written.map(|body| serde_json::json!({"body": body})).collect::<Vec<_>>()).to_string());
    }
    if method == "PATCH" && sent["state"] == "closed" {
      issues.closed.insert(number);
    }
    let state = if issues.closed.contains(&number) { "closed" } else { "open" };
    (200, serde_json::json!({"number": number, "state": state}).to_string())
  });
  (base, issues)
}

/// A repository on `main` whose remote is the stand-in service, with one commit there.
#[cfg(target_os = "macos")]
fn issue_project(data: &Scratch) -> (std::path::PathBuf, std::sync::Arc<std::sync::Mutex<StandInIssues>>) {
  let project = data.path().join("project");
  let remote = data.path().join("app.git");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  let git = |args: &[&str]| run_git(&project, args);
  git(&["init", "--initial-branch=main"]);
  for (key, value) in [("user.name", "Test User"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")] {
    git(&["config", key, value]);
  }
  fs::write(project.join("a.txt"), "one\n").unwrap();
  git(&["add", "."]);
  git(&["commit", "-m", "feat: first"]);
  git(&["init", "--bare", "--initial-branch=main", &remote.display().to_string()]);
  run_git(&remote, &["config", "http.receivepack", "true"]);
  git(&["push", &remote.display().to_string(), "main"]);
  let (base, issues) = serve_issues(data.path().to_path_buf());
  git(&["remote", "add", "origin", &format!("{base}/octo/app.git")]);
  git(&["fetch", "origin"]);
  git(&["branch", "--set-upstream-to=origin/main", "main"]);
  let mut accounts = ws_hosting::Accounts::default();
  accounts.add(ws_hosting::Account { provider: ws_hosting::Provider::GitHub, host: base, organization: None, username: "me".into(), issue: None });
  accounts.save(&data.path().join("accounts.json")).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  (project, issues)
}

/// Runs `git` in `folder` and returns what it printed.
#[cfg(target_os = "macos")]
fn run_git(folder: &Path, args: &[&str]) -> String {
  let output = std::process::Command::new("git").arg("-C").arg(folder).args(args).output().unwrap();
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
  String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

/// Commit and push closes the issues the replies name as solved, and no claimed one. A refusal is kept and can be tried again,
/// without a second comment anywhere.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn solved_issues_are_closed_after_commit_and_push(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;
  use ws_conversation::IssueReport;

  let data = scratch_data_dir();
  let (project, issues) = issue_project(&data);
  issues.lock().unwrap().refuses = Some(3);
  fs::write(project.join("a.txt"), "two\n").unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Fix two", "assistant": "claude", "changed": true,
    "touched": [project.join("a.txt")], "loose": [project.join("a.txt")],
    "items": [{ "kind": "user", "text": "Fix them", "at": 1 },
      { "kind": "reply", "text": "Claimed issues: #2, #3, #4\n\n**Solved issues:** #2, #3", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  let _path = FixturePath::new();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  click(cx, handle, "activity-toggle");
  open_thread(cx, handle);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  assert!(issues.lock().unwrap().asked.is_empty(), "nothing is asked before the push");
  click(cx, handle, "footer-git");
  press(cx, handle, &["up", "up", "up", "enter"]);
  draw_until(cx, "the push was not confirmed first", |cx| cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx)).unwrap());
  cx.simulate_keystrokes(handle, "enter");
  let load = || ws_conversation::load_all(&data.path().join("conversations")).remove(0);
  draw_until(cx, "the issues were not reported", |_| {
    let reports = load().solved.reports;
    reports.len() == 2 && !reports.values().any(|report| matches!(report, IssueReport::Due { .. }))
  });
  let commit = run_git(&project, &["rev-parse", "origin/main"]);
  let subject = run_git(&project, &["log", "-1", "--format=%s", "origin/main"]);
  let expected = format!("Verified as resolved in commit {commit}.\n\n> {subject}");
  {
    let issues = issues.lock().unwrap();
    assert_eq!(issues.closed, std::collections::BTreeSet::from([2]));
    assert_eq!(issues.comments[&2], std::slice::from_ref(&expected));
    assert!(!issues.asked.iter().any(|asked| asked.contains(" 4")), "a claimed issue is left alone: {:?}", issues.asked);
  }
  assert!(matches!(load().solved.reports.get(&3), Some(IssueReport::Failed { error, .. }) if error.contains("Refused by the test")));

  click(cx, handle, "solved-issues-close");
  draw_until(cx, "the refused issue was not tried again", |_| matches!(load().solved.reports.get(&3), Some(IssueReport::Closed { .. })));
  let issues = issues.lock().unwrap();
  assert_eq!(issues.closed, std::collections::BTreeSet::from([2, 3]));
  assert_eq!(issues.comments[&2], std::slice::from_ref(&expected));
  assert_eq!(issues.comments[&3], std::slice::from_ref(&expected));
}

/// A conversation whose work was pushed before closes nothing when the app opens; its button does, also for issues that needed no
/// commit of their own.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn solved_issues_of_an_earlier_push_wait_for_the_button(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (project, issues) = issue_project(&data);
  let commit = run_git(&project, &["rev-parse", "HEAD"]);
  let saved = serde_json::json!({
    "id": "6", "project": project, "folder": project, "title": "Solve similar issues", "assistant": "claude", "coded": true,
    "loose": [], "delivered": commit,
    "items": [{ "kind": "user", "text": "Solve them", "at": 1 }, { "kind": "reply", "text": "Solved issues: #22, #82", "at": 2 }],
  });
  fs::write(data.path().join("conversations/6.json"), saved.to_string()).unwrap();
  let _path = FixturePath::new();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  click(cx, handle, "activity-toggle");
  open_thread(cx, handle);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let load = || ws_conversation::load_all(&data.path().join("conversations")).remove(0);
  draw_until(cx, "the default branch was not looked at", |_| load().solved.seen.is_some());
  assert!(issues.lock().unwrap().asked.is_empty(), "opening the app closes nothing");
  click(cx, handle, "solved-issues-close");
  draw_until(cx, "the issues were not closed", |_| issues.lock().unwrap().closed.len() == 2);
  let issues = issues.lock().unwrap();
  assert_eq!(issues.comments[&22], [format!("Verified as resolved in commit {commit}.\n\n> feat: first")]);
}

/// With nothing to commit, Commit in the Git menu closes the solved issues and leaves the repository as it is.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn commit_with_nothing_to_commit_closes_the_solved_issues(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (project, issues) = issue_project(&data);
  let commit = run_git(&project, &["rev-parse", "HEAD"]);
  let saved = serde_json::json!({
    "id": "5", "project": project, "folder": project, "title": "Solve similar issues", "assistant": "claude", "coded": true,
    "loose": [],
    "items": [{ "kind": "user", "text": "Solve them", "at": 1 }, { "kind": "reply", "text": "Solved issues: #22, #82", "at": 2 }],
  });
  fs::write(data.path().join("conversations/5.json"), saved.to_string()).unwrap();
  let _path = FixturePath::new();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  click(cx, handle, "activity-toggle");
  open_thread(cx, handle);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  click(cx, handle, "footer-git");
  press(cx, handle, &["down", "enter"]);
  draw_until(cx, "the issues were not closed", |_| issues.lock().unwrap().closed.len() == 2);
  assert_eq!(run_git(&project, &["rev-parse", "HEAD"]), commit);
}

/// Commit in the Git menu closes the solved issues at once, although nothing was pushed.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn commit_closes_the_solved_issues_without_a_push(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (project, issues) = issue_project(&data);
  let pushed = run_git(&project, &["rev-parse", "origin/main"]);
  fs::write(project.join("a.txt"), "two\n").unwrap();
  let saved = serde_json::json!({
    "id": "4", "project": project, "folder": project, "title": "Fix two", "assistant": "claude", "changed": true, "branch_name": "work", "branch_named": true,
    "touched": [project.join("a.txt")], "loose": [project.join("a.txt")],
    "items": [{ "kind": "user", "text": "Fix them", "at": 1 }, { "kind": "reply", "text": "Solved issues: #2", "at": 2 }],
  });
  fs::write(data.path().join("conversations/4.json"), saved.to_string()).unwrap();
  let _path = FixturePath::new();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  click(cx, handle, "activity-toggle");
  open_thread(cx, handle);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  click(cx, handle, "footer-git");
  press(cx, handle, &["down", "enter"]);
  draw_until(cx, "the issue was not closed", |_| issues.lock().unwrap().closed.contains(&2));
  assert_eq!(run_git(&project, &["rev-parse", "origin/main"]), pushed);
}

/// A push is done once the remote confirms it, without a fetch; one whose answer is lost leaves the remote information marked as
/// possibly out of date.
#[cfg(unix)]
#[gpui_kit::test]
fn a_toolbar_push_needs_no_fetch_and_an_unknown_result_marks_the_remote_stale(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (origin, project) = (data.path().join("origin.git"), data.path().join("project"));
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
  git(data.path(), &["init", "--bare", "-b", "topic", "origin.git"]);
  git(&origin, &["config", "core.hooksPath", origin.join("hooks").to_str().unwrap()]);
  git(data.path(), &["clone", origin.to_str().unwrap(), "project"]);
  git(&project, &["checkout", "-b", "topic"]);
  git(&project, &["commit", "--allow-empty", "-m", "First"]);
  git(&project, &["push", "-u", "origin", "topic"]);
  git(&project, &["commit", "--allow-empty", "-m", "Second"]);
  // Any fetch from here on fails, as when the network drops right after the push.
  let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../git/tests/fixtures");
  let offline = data.path().join("offline.sh");
  fs::copy(fixtures.join("offline.sh"), &offline).unwrap();
  git(&project, &["config", "remote.origin.uploadpack", offline.to_str().unwrap()]);

  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  trust(&data, &project);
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
  let push = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| window.click("sync-remote", cx)).unwrap();
    draw_every_window(cx);
  };
  let stale = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find("git-remote-stale").is_some()
    })
    .unwrap()
  };

  push(cx);
  assert_eq!(git(&origin, &["rev-parse", "topic"]), git(&project, &["rev-parse", "HEAD"]));
  assert!(!Path::new(&format!("{}.ran", offline.display())).exists(), "a confirmed push asks the remote for nothing more");
  assert!(!stale(cx));

  // The connection breaks before the remote takes the next commit: nobody can say how that push went.
  fs::copy(fixtures.join("lose_connection.sh"), origin.join("hooks/pre-receive")).unwrap();
  git(&project, &["commit", "--allow-empty", "-m", "Third"]);
  cx.executor().advance_clock(std::time::Duration::from_secs(5));
  cx.update_window(handle, |_, window, _| window.activate_window()).unwrap();
  cx.dispatch_action(handle, ws_ui::ShowChangesPane);
  draw_every_window(cx);
  push(cx);
  assert!(stale(cx), "the counts are marked as possibly out of date");
}

/// With the sidebar at its narrowest, the three tabs of the Git view stay inside it.
#[gpui_kit::test]
fn the_git_view_tabs_fit_the_narrowest_sidebar(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let output = std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-b", "main"]).output().unwrap();
  assert!(output.status.success(), "git init: {}", String::from_utf8_lossy(&output.stderr));
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project);
  projects.save(&data.path().join("projects.json")).unwrap();
  // A stored width under the minimum is raised to it, which gives the narrowest sidebar there can be.
  ws_storage::Preferences { welcome_shown: true, sidebar_width: Some(1), ..Default::default() }.save(&data.path().join("preferences.json")).unwrap();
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
  cx.update_window(handle, |_, window, _| {
    let header = window.find("git-view-header").bounds();
    let last = window.within("git-view-switch").find(2usize).bounds();
    assert!(last.right() <= header.right(), "the last tab ends at {:?}, past the sidebar at {:?}", last.right(), header.right());
  })
  .unwrap();
}

/// The title band's project menu marks the projects that have uncommitted changes, open or not, and leaves clean ones unmarked.
#[gpui_kit::test]
fn the_project_menu_marks_projects_with_changes(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let (changed, clean) = (data.path().join("changed"), data.path().join("clean"));
  git2::Repository::init(&changed).unwrap();
  git2::Repository::init(&clean).unwrap();
  fs::write(changed.join("example.txt"), "new\n").unwrap();
  // The clean project is added last, so the marked one is not the open one.
  let mut projects = ws_storage::ProjectList::default();
  projects.add(changed);
  projects.add(clean);
  let paths: Vec<_> = projects.projects.iter().map(|project| project.path.clone()).collect();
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
    window.click("title-projects-filter", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let marked = |path: &std::path::Path| window.try_find(SharedString::from(format!("project-menu-changes-{}", path.display()))).is_some();
    assert!(marked(&paths[0]), "the project with an untracked file is marked");
    assert!(!marked(&paths[1]), "the clean project is not marked");
  })
  .unwrap();
}
