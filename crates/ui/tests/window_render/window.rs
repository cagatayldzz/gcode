//! The window itself: its start, layout, projects, profiles and command palette.

use super::*;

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

  // The rail opens a full terminal area and stays there on a second click; Code restores the existing sidebar.
  click(cx, "terminal-full-toggle");
  verify(cx, false, true);
  click(cx, "terminal-full-toggle");
  verify(cx, false, true);
  click(cx, "code-view");
  verify(cx, true, false);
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

/// The panel at the right has a diff and a code view of its own, each in a tab that closes.
#[gpui_kit::test]
fn the_right_panel_opens_its_own_diff_and_code_views(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (data, handle) = open_window_with_project_trust(cx, true);
  fs::write(data.path().join("project/notes.txt"), "text\n").expect("write a file");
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
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-code-collapse").is_some(), "the code view is the project's folder tree");
  })
  .unwrap();
  // A file of the tree opens in the column beside the panel, with a tab of its own.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("notes.txt")).expect("the file in the tree");
    let point = row.bounds().center();
    use gpui_kit::test::TestEventExt as _;
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let opened = window.elements().into_iter().any(|element| format!("{:?}", element.path()).contains("composer-side-file-split"));
    assert!(opened, "the file has a column of its own");
  })
  .unwrap();
  press(cx, "side-code-close");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("side-surface-code").is_some(), "with nothing open the panel offers its choices again");
  })
  .unwrap();
}

/// The diff of the right panel shows nothing until a file is clicked, and clicking that file again closes it.
#[gpui_kit::test]
fn the_side_diff_shows_a_file_only_while_it_is_chosen(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  let project = data.path().join("project");
  git2::Repository::init(&project).expect("create the repository");
  fs::write(project.join("note.txt"), "changed\n").expect("write a changed file");
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  let click_row = |cx: &mut TestAppContext| press(cx, "side-diff-file-note.txt");
  // The button of the diff's header is there exactly while a diff is shown.
  let shown = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find("side-diff-open").is_some()
    })
    .unwrap()
  };
  press(cx, "composer-side-button");
  press(cx, "side-surface-diff");
  assert!(!shown(cx), "no file is chosen for the user");
  click_row(cx);
  assert!(shown(cx));
  click_row(cx);
  assert!(!shown(cx), "clicking the chosen file again closes its diff");
  // The click left the keyboard in the list.
  cx.dispatch_action(handle, ws_ui::SelectNextRow);
  draw_every_window(cx);
  assert!(shown(cx), "down chooses a file when none is");
  cx.dispatch_action(handle, ws_ui::SelectNextRow);
  draw_every_window(cx);
  assert!(shown(cx), "down on the last file keeps its diff open");
}

/// A changed picture has no lines, so the right panel shows it small, and a click shows it large until Escape.
#[gpui_kit::test]
fn the_side_diff_shows_a_picture_small_and_large(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  let project = data.path().join("project");
  git2::Repository::init(&project).expect("create the repository");
  image::RgbaImage::new(8, 8).save(project.join("icon.png")).expect("write a picture");
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  let found = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find(id).is_some()
    })
    .unwrap()
  };
  press(cx, "composer-side-button");
  press(cx, "side-surface-diff");
  press(cx, "side-diff-file-icon.png");
  assert!(found(cx, "side-diff-thumbnail"), "the picture is shown in place of the lines");
  press(cx, "side-diff-thumbnail");
  assert!(found(cx, "image-preview"), "a click shows it large");
  cx.simulate_keystrokes(handle, "escape");
  draw_every_window(cx);
  assert!(!found(cx, "image-preview"), "Escape puts it away");
}

/// The split button of the title band opens the second group while no file is open and nothing holds the keyboard focus.
#[gpui_kit::test]
fn the_split_button_works_without_an_open_file(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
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
  // What held the focus can leave the screen, as a closed tab or a conversation does: the button must not depend on it.
  cx.update_window(handle, |_, window, cx| {
    window.blur(cx);
    window.render_frame(cx);
    window.click("split-editor-from-tabs", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("surface-terminal").is_some());
  })
  .unwrap();
}

/// The focused element can leave the screen with its view. The rail and the shortcuts must go on working after that.
#[gpui_kit::test]
fn the_rail_works_after_the_focused_element_left_the_screen(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  draw_every_window(cx);
  // A handle that no element tracks stands for the field of a view that is not drawn any more.
  cx.update_window(handle, |_, window, cx| {
    let gone = cx.focus_handle();
    window.focus(&gone, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("inbox-view", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("inbox-add-connection").is_some(), "the Inbox opened");
  })
  .unwrap();
}

/// One click leaves a conversation for a view of the side panel, also while the terminal drawer is open under it.
#[gpui_kit::test]
fn the_rail_leaves_a_conversation_with_an_open_drawer_in_one_click(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let shows_chat = |window: &mut gpui_kit::Window| window.elements().iter().any(|element| format!("{:?}", element.path()).contains("chat-view"));
  for button in ["code-view", "extensions-toggle"] {
    let data = scratch_data_dir();
    let project = data.path().join("project");
    fs::create_dir(&project).unwrap();
    let mut projects = ws_storage::ProjectList::default();
    projects.add(project.clone());
    projects.save(&data.path().join("projects.json")).unwrap();
    let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
    conversation.items.push(ws_conversation::Item::User { text: "hello".to_string(), at: 0 });
    ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
    allow_shell_threads(cx);
    cx.update(|cx| {
      gpui_kit::init(cx);
      ws_ui::init(cx);
      ws_ui::open_window(Profile::default_profile(), cx);
    });
    let handle = open_saved_conversation(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("chat-terminal-button", cx);
    })
    .unwrap();
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(shows_chat(window), "{button}: the conversation is shown");
      assert!(has_terminal_pane(window), "the drawer is open under the conversation");
      window.click(button, cx);
    })
    .unwrap();
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(!shows_chat(window), "{button} left the conversation");
      window.remove_window();
    })
    .unwrap();
    draw_every_window(cx);
  }
}

#[gpui_kit::test]
fn typing_before_the_background_reads_finish_is_kept_beside_the_restored_drafts(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let drafts = data.path().join("drafts");
  let mut saved = ws_conversation::ThreadDraft::new();
  saved.project = project.clone();
  saved.text = "written in the last run".to_string();
  ws_conversation::save_draft(&drafts, &saved).unwrap();
  allow_shell_threads(cx);
  // The window is made here and not through `open_window`, which makes it in a later task: by then the reads could be done.
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
  });
  let handle: gpui_kit::AnyWindowHandle = cx
    .add_window(|window, cx| {
      let workspace = cx.new(|cx| ws_ui::Workspace::new(Profile::default_profile(), window, cx));
      gpui_kit::base::Root::new(workspace, window, cx)
    })
    .into();
  // Updating a window runs no background task, so none of the saved drafts has been read while these keys arrive.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
    window.render_frame(cx);
    window.click("threads-add", cx);
  })
  .unwrap();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    for character in "typed".chars() {
      window.dispatch_keystroke(gpui_kit::Keystroke { key: character.into(), key_char: Some(character.into()), ..Default::default() }, cx);
    }
  })
  .unwrap();
  draw_every_window(cx);
  // Past the pause after which a draft is written.
  cx.executor().advance_clock(std::time::Duration::from_secs(1));
  draw_every_window(cx);
  let mut texts: Vec<String> = ws_conversation::load_drafts(&drafts).into_iter().map(|draft| draft.text).collect();
  texts.sort();
  assert_eq!(texts, ["typed", "written in the last run"]);
}
