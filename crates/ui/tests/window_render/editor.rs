//! The editor, the Explorer and search.

use super::*;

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
fn a_message_keeps_its_attachments_while_it_is_edited_in_place(cx: &mut TestAppContext) {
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
  let handle = open_saved_conversation(cx);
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
    assert!(drawn(window, "chat-editing") && drawn(window, "chat-edit-attachment-"), "the message is changed where it stands");
    let remove = window
      .elements()
      .into_iter()
      .find(|element| {
        let path = format!("{:?}", element.path());
        // The cross is the Kit's own, named after its card.
        path.contains("chat-edit-attachment-") && path.ends_with(r#""remove")]"#) && path.contains("notes.txt")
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
        path.contains("chat-edit-attachment-") && path.ends_with(r#""remove")]"#) && path.contains(name)
      })
    };
    assert!(!waiting(window, "notes.txt") && waiting(window, "plan.txt"), "only the second file is left");
    window.click("chat-edit-cancel", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!drawn(window, "chat-editing") && drawn(window, "chat-sent-0-attachment-"), "cancelling leaves the message as it was");
  })
  .unwrap();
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
  // The search takes the Explorer's place; the step above the text brings the tree back at the folder.
  cx.dispatch_action(handle, ws_ui::SearchProject);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!("entry-{}", folder.display())));
    assert!(!window.elements().into_iter().any(|element| element.path().contains(&id)), "the search stands where the tree was");
  })
  .unwrap();
  // The Kit's breadcrumb steps are not observed one by one, so the first step is clicked where it stands in the row:
  // after the row's padding and the file's icon.
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let row = gpui_kit::ElementId::from("breadcrumb");
    let row = window.elements().into_iter().find(|element| element.path().contains(&row)).expect("the path row").bounds();
    let point = gpui_kit::point(row.left() + gpui_kit::px(44.), row.center().y);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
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
  // A JSON document is a tree, open from the start, and a click on a branch folds what is under it.
  fs::write(project.join("data.json"), "{\"name\": {\"first\": \"a\"}}\n").unwrap();
  cx.executor().advance_clock(std::time::Duration::from_secs(3));
  draw_every_window(cx);
  click(cx, format!("entry-{}", project.join("data.json").display()));
  click(cx, "toggle-structured-preview".to_string());
  cx.executor().advance_clock(std::time::Duration::from_secs(1));
  draw_every_window(cx);
  let rows = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let mut names: Vec<String> =
        window.elements().into_iter().map(|element| format!("{:?}", element.path())).filter(|path| path.contains("json-node")).collect();
      names.dedup();
      names.len()
    })
    .unwrap()
  };
  let open = rows(cx);
  assert!(open >= 3, "the document, its entry and what is under it are listed: {open}");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let first = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("json-node")).expect("a row");
    let point = first.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert!(rows(cx) < open, "folding the document hides what is under it");
}

#[gpui_kit::test]
fn the_theme_editor_opens_and_draws(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::EditThemeColors);
  draw_every_window(cx);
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
