//! Conversations, drafts, the activity views and usage.

use super::*;

/// A card of the thread column opens its conversation, whose card lists what its project has.
#[gpui_kit::test]
fn a_thread_card_opens_its_conversation(cx: &mut TestAppContext) {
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
  cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  let drawn = |window: &mut gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the card");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(drawn(window, "chat-view"), "the conversation is shown");
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-action").is_some(), "the footer offers the commands of the conversation's project");
  })
  .unwrap();
}

#[gpui_kit::test]
fn a_clicked_picture_shows_large_until_escape(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  // Far taller than any window, so that a picture sized by its own proportions would run past the bottom.
  image::RgbaImage::new(100, 2000).save(project.join("shot.png")).unwrap();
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
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation(cx);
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
    let picture = window
      .elements()
      .into_iter()
      .find(|element| format!("{:?}", element.path()).contains("image-preview-picture"))
      .expect("the large picture")
      .bounds();
    let view = window.viewport_size();
    assert!(picture.top() >= gpui_kit::px(0.) && picture.bottom() <= view.height, "the whole picture is inside the window: {picture:?}");
    let offers_download = window.elements().iter().any(|element| format!("{:?}", element.path()).contains("image-preview-download"));
    assert!(offers_download, "the large picture can be saved");
    // The first row of the right click menu copies the picture.
    let middle = picture.center();
    window.pointer_move(middle, None, cx);
    window.pointer_down(middle, gpui_kit::MouseButton::Right, cx);
    window.pointer_up(middle, gpui_kit::MouseButton::Right, cx);
  })
  .unwrap();
  draw_every_window(cx);
  for key in ["down", "enter"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  let copied = cx.update(|cx| cx.read_from_clipboard()).expect("something on the clipboard");
  assert!(matches!(copied.entries().first(), Some(gpui_kit::ClipboardEntry::Image(_))), "the picture itself is copied");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(shown(window), "copying leaves the picture up");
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

/// The thread list holds conversations only: a plain shell is not one.
#[gpui_kit::test]
fn the_thread_list_leaves_plain_shells_out(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  allow_shell_threads(cx);
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let paths: Vec<String> = window.elements().into_iter().map(|element| format!("{:?}", element.path())).collect();
    assert!(paths.iter().any(|path| path.contains("threads-empty-new")), "the list says it is empty");
    assert!(!paths.iter().any(|path| path.contains("nav-session-")), "a shell is not listed");
  })
  .unwrap();
}

/// A saved conversation opened from the thread list shows its messages and the box for the next one.
#[gpui_kit::test]
fn a_saved_conversation_opens_from_the_thread_list(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("qq-chat");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Say hello", "assistant": "claude",
    "items": [{ "kind": "user", "text": "Say hello", "at": 1 }, { "kind": "reply", "text": "Hello", "at": 2 }],
    "unsent": { "text": "kept words" },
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
  // The code view has no column of conversations: the conversation is reached from the thread column.
  cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the row");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("chat-send").is_some(), "the box for the next message");
    // The conversation's title bar has no button for a new one: the list of threads has it.
    assert!(window.try_find("chat-new").is_none());
    assert!(window.try_find("chat-side-button").is_some());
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

  // What was left in the box came back with the cursor at its end, and what is typed after it is saved with the conversation.
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  cx.run_until_parked();
  let unsent = ws_conversation::load_all(&data.path().join("conversations")).remove(0).unsent.expect("the unsent message");
  assert!(unsent.text.starts_with("kept wordsx\nx\n"), "{:?}", unsent.text);
}

// The column beside the rail has a search field, the project filter and a button that starts a conversation in the open project; with
// no thread yet it says so and offers the same button.
#[gpui_kit::test]
fn the_session_column_filters_by_project_and_starts_a_thread(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  // The column of sessions comes with the window the rail button opens.
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("navigator-projects-filter").is_some(), "the project filter is in the header");
    assert!(window.try_find("navigator-status-filter").is_some(), "the status filter is beside it");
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
  // The rail button does not toggle: a second click stays on the window of a new conversation.
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("composer-send").is_some(), "the window of a new conversation stays");
  })
  .unwrap();
  // The conversation belongs to the open project, so no folder for project-less threads is made.
  assert!(!data.path().join("threads").exists());
}

/// The footer shows how much of the default agent's 5-hour limit is used. It asks at the start and no more by itself, and opening
/// the popover asks only once the answer has aged.
#[gpui_kit::test]
fn the_footer_shows_the_five_hour_limit(cx: &mut TestAppContext) {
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
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  let seconds = std::time::Duration::from_secs;
  // Each step lets time pass, may open the popover, and says what the footer reads then.
  let mut step = |used: &str, wait: u64, open: bool, expected: &str| {
    fs::write(data.path().join("used"), used).unwrap();
    cx.executor().advance_clock(seconds(wait));
    draw_every_window(cx);
    if open {
      cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("footer-usage", cx);
      })
      .unwrap();
      draw_every_window(cx);
    }
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let said = window.find("footer-usage-said").value().map(ToString::to_string).unwrap_or_default();
      assert!(said.starts_with(&format!("{expected}%")), "the footer says {expected}%: {said}");
    })
    .unwrap();
    if open {
      cx.simulate_keystrokes(handle, "escape");
      draw_every_window(cx);
    }
  };
  step("49", 3, false, "49");
  step("60", 301, false, "49");
  step("60", 0, true, "60");
  step("75", 1, true, "60");
  step("75", 301, true, "75");
}

/// The footer's meter tells about the selected agent only; its popover lists the accounts of every connected one.
#[gpui_kit::test]
fn the_footer_meters_the_selected_agent_and_lists_every_one(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  // Both agents are stand-ins, copied to where the test can write; Claude Code's reads its share from the file beside it.
  for (agent, script) in [("claude", "claude_usage.sh"), ("codex", "codex_usage.sh")] {
    let program = data.path().join(script);
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(script), &program).unwrap();
    let provider = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
    preferences.agents.providers.insert(agent.into(), provider);
  }
  fs::write(data.path().join("used"), "49").unwrap();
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
  // Longer than the time between two questions, so the agents are asked.
  cx.executor().advance_clock(std::time::Duration::from_secs(301));
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let said = window.find("footer-usage-said").value().map(ToString::to_string).unwrap_or_default();
    assert!(said.starts_with("49%") && !said.contains("21%"), "the footer tells about the selected agent only: {said}");
    window.click("footer-usage", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    for id in ["footer-account-claude-builtin", "footer-account-codex-builtin"] {
      assert!(window.try_find(id).is_some(), "{id} is listed");
    }
    // The search has the cursor, and an agent's name keeps its accounts only.
    window.input("codex", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-account-codex-builtin").is_some(), "the searched agent's account stays");
    assert!(window.try_find("footer-account-claude-builtin").is_none(), "the other agent's account is filtered out");
  })
  .unwrap();
}

/// A conversation read on an account other than the chosen one says where its next message goes.
#[gpui_kit::test]
fn a_conversation_on_another_account_says_where_it_goes_on(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let saved = serde_json::json!({
    "id": "7", "project": project, "folder": project, "title": "Other account", "assistant": "claude", "account": "2",
    "items": [{ "kind": "user", "text": "Hello", "at": 1 }, { "kind": "reply", "text": "Done", "at": 2 }],
  });
  fs::write(data.path().join("conversations/7.json"), saved.to_string()).unwrap();
  // Without the update check nothing is asked of a program.
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  preferences.agents.accounts.push(ws_storage::AgentAccount { id: "2".into(), agent: "claude".into(), name: "Account 2".into() });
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
    // The next message leaves the other account, which the box says before anything is sent.
    assert!(window.try_find("chat-continues").is_some(), "the box says where the next message goes");
  })
  .unwrap();
}

/// Opens the settings on their Usage page and draws it.
fn open_usage_page(handle: gpui_kit::AnyWindowHandle, cx: &mut TestAppContext) {
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  // The line may be out of sight in the list, so the page is asked for through the search.
  super::settings::show_settings_page(cx, handle, "Usage");
}

/// The Usage page of the settings says that an assistant gave no figures, and shows them once it does.
#[gpui_kit::test]
fn the_usage_page_explains_missing_limits(cx: &mut TestAppContext) {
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
  open_usage_page(handle, cx);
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

/// The Usage page has no card for an account that is not signed in, and gets one when it is read again after signing in.
#[gpui_kit::test]
fn the_usage_page_leaves_out_accounts_not_signed_in(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let program = data.path().join("claude_usage.sh");
  fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_usage.sh"), &program).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  // Only the stand-in is asked, never a program of this computer.
  preferences.agents.providers.insert("codex".into(), ws_storage::AgentProvider { disabled: true, ..Default::default() });
  preferences.save(&data.path().join("preferences.json")).unwrap();
  fs::write(data.path().join("used"), "?").unwrap();
  fs::write(data.path().join("signed_out"), "").unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  open_usage_page(handle, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_none(), "no card without a sign-in");
    assert!(window.try_find("usage-no-account").is_some(), "the page says that no account is connected");
    fs::remove_file(data.path().join("signed_out")).unwrap();
    window.click("usage-refresh", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_some(), "the signed-in account has its card");
  })
  .unwrap();
}

/// The Usage page tells about every account, also with the update checks and so the questions by itself turned off.
#[gpui_kit::test]
fn the_usage_page_lists_every_account(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let program = data.path().join("claude_usage.sh");
  fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_usage.sh"), &program).unwrap();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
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
  open_usage_page(handle, cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("limit-silent-claude").is_some(), "the card of the own sign-in was asked");
    assert!(window.try_find("limit-silent-claude-2").is_some(), "the card of the added account was asked");
    assert!(window.try_find("usage-in-use-claude").is_some(), "new conversations start on the own sign-in");
    window.click("usage-use-claude-2", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("usage-in-use-claude-2").is_some(), "the added account is the one in use now");
    assert!(window.try_find("usage-use-claude").is_some(), "the own sign-in can be chosen again");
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

/// The new conversation window draws, its model card opens, and a star put on a model is kept in the preferences.
#[gpui_kit::test]
fn the_model_card_of_a_new_conversation_stars_a_model(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  // Each click changes what the next frame shows, so every step draws before it clicks.
  for id in ["composer-model", "pick-star-claude/Opus", "pick-tab-favorites"] {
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
  // The permissions are a button of their own, beside the model's.
  cx.simulate_keystrokes(handle, "escape");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("composer-permissions", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // The last row of the menu is the mode that asks for nothing.
  cx.simulate_keystrokes(handle, "up enter");
  draw_every_window(cx);
  let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(data.path().join("preferences.json")).unwrap()).unwrap();
  let favorites = saved.pointer("/agents/favorites").or_else(|| saved.pointer("/data/agents/favorites"));
  assert_eq!(favorites, Some(&serde_json::json!(["claude/Opus"])), "{saved}");
}

/// A long thread list can be scrolled with the wheel and scrollbar and returned to the top with its button.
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
  let cards = |window: &gpui_kit::Window| {
    let cards = window.elements().into_iter().filter(|element| format!("{:?}", element.path()).contains("nav-session-chat-"));
    cards.map(|card| card.bounds()).collect::<Vec<_>>()
  };
  // The place of the highest card says how far the list is scrolled.
  let top = |window: &gpui_kit::Window| cards(window).iter().map(|card| card.top()).min().expect("the threads are listed");
  let start = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(window.try_find("navigator-scroll-top").is_none(), "the list is already at the top");
      let start = top(window);
      // The bar shows once the list scrolls, so the wheel moves it a little first.
      let card = cards(window)[0];
      let wheel = gpui_kit::ScrollEvent {
        position: card.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-80.))),
        ..Default::default()
      };
      window.dispatch_event(gpui_kit::InputEvent::to_platform_input(wheel), cx);
      window.render_frame(cx);
      let scrolled = top(window);
      assert!(scrolled < start, "the wheel scrolls the list");
      assert!(window.try_find("navigator-scroll-top").is_some(), "scrolling down reveals the button");
      // The bar lies over the padding beside the cards, with its thumb at the top of the list.
      let thumb = gpui_kit::point(card.right() + gpui_kit::px(2.), start + gpui_kit::px(20.));
      window.drag(thumb, gpui_kit::point(thumb.x, thumb.y + gpui_kit::px(200.)), cx);
      window.render_frame(cx);
      assert!(top(window) < scrolled - gpui_kit::px(200.), "dragging the scrollbar moves the list further than the pointer went");
      window.click("navigator-scroll-top", cx);
      start
    })
    .unwrap();
  // Advance each timer separately so that the glide can schedule the next frame.
  for _ in 0..30 {
    cx.executor().advance_clock(std::time::Duration::from_millis(16));
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert_eq!(top(window), start, "the first card is back in its original position");
    assert!(window.try_find("navigator-scroll-top").is_none(), "the button disappears at the top");
  })
  .unwrap();
}

/// Only the latest done threads have a row at first, and *Show more* adds the next ones until all are listed.
#[gpui_kit::test]
fn done_threads_are_listed_a_few_at_a_time(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(data.path().join("conversations")).unwrap();
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  // Leave done threads hidden after the first click so both full pages can be counted.
  for id in 1..=55 {
    let saved = serde_json::json!({
      "id": id.to_string(), "project": project, "folder": project, "title": format!("Thread {id}"), "assistant": "claude",
      "marked_done": true,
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
    let rows = |window: &gpui_kit::Window| {
      window.elements().into_iter().filter(|element| element.path().last().is_some_and(|id| format!("{id:?}").contains("nav-session-chat-"))).count()
    };
    assert_eq!(rows(window), 25, "the first page has 25 done threads");
    assert!(window.try_find("navigator-show-more").is_some(), "the rest is offered");
    // The button is under the last card, so the list is scrolled to its end first.
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).unwrap();
    let wheel = gpui_kit::ScrollEvent {
      position: card.bounds().center(),
      delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-10_000.))),
      ..Default::default()
    };
    window.dispatch_event(gpui_kit::InputEvent::to_platform_input(wheel), cx);
    window.render_frame(cx);
    window.click("navigator-show-more", cx);
    window.render_frame(cx);
    assert_eq!(rows(window), 50, "showing more adds 25 done threads");
  })
  .unwrap();
}

/// The thread column lists the threads of the projects the profile's project menu shows, and those of no project: the saved
/// conversations are shared by every profile, so a project this profile does not list keeps its threads out.
#[gpui_kit::test]
fn the_thread_column_lists_only_the_threads_of_this_profiles_projects(cx: &mut TestAppContext) {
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
    assert!(window.try_find("chat-project").is_some(), "the header names the project before the title");
    // Dragging across the title selects it, so that it can be copied.
    let title = window.find("chat-title").bounds();
    let (start, end) =
      (gpui_kit::point(title.left() + gpui_kit::px(1.), title.center().y), gpui_kit::point(title.right() - gpui_kit::px(1.), title.center().y));
    window.pointer_move(start, None, cx);
    window.pointer_down(start, gpui_kit::MouseButton::Left, cx);
    window.pointer_move(end, Some(gpui_kit::MouseButton::Left), cx);
    window.pointer_up(end, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
    assert_eq!(gpui_kit::base::TextSelection::selected_text(window, cx), "Elsewhere");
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
    assert!(window.try_find("terminal-switch-dot").is_none(), "no shell, no dot on the drawer's switch");
  })
  .unwrap();
  press(cx, "drawer-surface-terminal");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(has_terminal_pane(window) && window.try_find("drawer-surface-terminal").is_none());
    assert!(window.try_find("terminal-switch-dot").is_some(), "the drawer's switch tells of its shell");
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
    assert!(window.try_find("terminal-switch-dot").is_some(), "also while the drawer is closed");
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

/// The panel at the right is each thread's own: a new one starts with it closed, and a draft brings back what it had open.
#[gpui_kit::test]
fn every_thread_has_a_right_panel_of_its_own(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project_trust(cx, true);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  // Each click changes what the next frame shows, so every step draws before the next one.
  let press = |cx: &mut TestAppContext, id: SharedString| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  let type_message = |cx: &mut TestAppContext, text: &str| {
    cx.simulate_input(handle, text);
    draw_every_window(cx);
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    draw_every_window(cx);
  };
  let tabs = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      (window.try_find("side-panel-close").is_some(), window.try_find("side-diff-close").is_some(), window.try_find("side-code-close").is_some())
    })
    .unwrap()
  };

  // The panel is opened before anything is written, and stays when the first words make the draft.
  press(cx, "composer-side-button".into());
  type_message(cx, "first");
  press(cx, "side-surface-diff".into());
  assert_eq!(tabs(cx), (true, true, false));
  let first = ws_conversation::load_drafts(&data.path().join("drafts"))[0].id.clone();

  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  assert_eq!(tabs(cx), (false, false, false), "a new thread starts with its panel closed");
  press(cx, "composer-side-button".into());
  press(cx, "side-surface-code".into());
  assert_eq!(tabs(cx), (true, false, true), "and with tabs of its own");

  press(cx, format!("nav-session-draft-{first}").into());
  assert_eq!(tabs(cx), (true, true, false), "the draft has what it had");
}

/// A tab of the right panel moves into a second panel by its right click menu, and comes back with the cross there.
#[gpui_kit::test]
fn a_tab_of_the_right_panel_moves_to_a_second_one(cx: &mut TestAppContext) {
  use gpui_kit::test::TestEventExt as _;

  let (_data, handle) = open_window_with_project_trust(cx, true);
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
  let shown = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      (window.try_find("side-diff-close").is_some(), window.try_find("side-code-close").is_some(), window.try_find("beside-back").is_some())
    })
    .unwrap()
  };
  press(cx, "composer-side-button");
  press(cx, "side-surface-diff");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The cross lies inside the tab, which the right click reaches through it.
    let point = window.try_find("side-diff-close").expect("the tab of the changes").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Right, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Right, cx);
  })
  .unwrap();
  draw_every_window(cx);
  for key in ["down", "enter"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  assert_eq!(shown(cx), (false, false, true), "the changes are in the second panel");
  press(cx, "beside-back");
  assert_eq!(shown(cx), (true, false, false), "and back in the panel");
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

/// Enter on a project suggestion names the project in the message instead of sending it, and a Markdown heading closes the
/// suggestions.
#[gpui_kit::test]
fn a_hash_in_the_new_thread_box_offers_projects(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("alpha");
  let target = data.path().join("hexumi");
  let mut projects = ws_storage::ProjectList::default();
  for path in [&project, &target] {
    fs::create_dir(path).unwrap();
    projects.add(path.clone());
  }
  projects.save(&data.path().join("projects.json")).unwrap();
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
  let menu_is_open = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find("composer-project-matches").is_some()
    })
    .unwrap()
  };

  cx.simulate_input(handle, "#");
  assert!(menu_is_open(cx));
  cx.simulate_input(handle, " Heading");
  assert!(!menu_is_open(cx));
  cx.simulate_keystrokes(handle, "secondary-a backspace");
  cx.simulate_input(handle, "fix #alp");
  assert!(menu_is_open(cx));
  cx.simulate_keystrokes(handle, "enter");
  assert!(!menu_is_open(cx));

  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let drafts = ws_conversation::load_drafts(&data.path().join("drafts"));
  assert_eq!(drafts.len(), 1);
  assert_eq!(drafts[0].project, target, "naming a project leaves the conversation where it was");
  assert_eq!(drafts[0].text, format!("fix {} ", ws_ui::project_marks::mark("alpha", &project)));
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

/// Leaving the window of a new conversation for another page and coming back with the Activity button goes on with its draft.
#[gpui_kit::test]
fn the_activity_button_returns_to_the_draft_that_was_left(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.simulate_input(handle, "fix");
  draw_every_window(cx);
  cx.dispatch_action(handle, ws_ui::ShowInbox);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // More typing lands in the same draft, after what was there.
  cx.simulate_input(handle, " it");
  draw_every_window(cx);
  cx.executor().advance_clock(std::time::Duration::from_millis(500));
  draw_every_window(cx);
  let drafts = ws_conversation::load_drafts(&data.path().join("drafts"));
  assert_eq!(drafts.iter().map(|draft| draft.text.as_str()).collect::<Vec<_>>(), ["fix it"]);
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

// The status filter stays open while choices are made, so a second status is ticked without opening it again, and both stay.
#[gpui_kit::test]
fn the_status_filter_keeps_the_statuses_ticked_one_after_another(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("navigator-status-filter", cx);
  })
  .unwrap();
  draw_every_window(cx);
  for row in ["session-filter-status-Working", "session-filter-status-Done"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(row, cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("session-filter-menu").is_some(), "the filter is still open");
  })
  .unwrap();
}

// The rail opens the Automations page, which offers the ready-made automations.
#[gpui_kit::test]
fn the_rail_opens_the_automations_page(cx: &mut TestAppContext) {
  save_a_ready_made_automation(cx, true);
}

// Running an automation by hand in a project that is not trusted yet asks for trust, as the user is there to answer.
#[gpui_kit::test]
fn running_an_automation_in_an_untrusted_project_asks_for_trust(cx: &mut TestAppContext) {
  use gpui_kit::component::WindowExt as _;

  let (_data, handle) = save_a_ready_made_automation(cx, false);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("automation-run", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.has_active_dialog(cx), "the run waits for the answer");
  })
  .unwrap();
}

// The usage meter of a saved automation opens the accounts, and the one picked there is kept for its runs.
#[gpui_kit::test]
fn an_automation_keeps_the_account_picked_on_its_page(cx: &mut TestAppContext) {
  let (_data, handle) = save_a_ready_made_automation(cx, true);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("footer-usage", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("footer-account-claude-builtin", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-account-claude-builtin").is_none(), "picking closes the popover");
  })
  .unwrap();
}

/// Opens the Automations page of a window whose project is trusted or not, and saves a ready-made task there.
fn save_a_ready_made_automation(cx: &mut TestAppContext, trusted: bool) -> (Scratch, gpui_kit::AnyWindowHandle) {
  use gpui_kit::component::WindowExt as _;

  let (data, handle) = open_window_with_project_trust(cx, trusted);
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
    // A ready-made task of the introduction opens the editor with everything a new automation needs.
    window.click("automation-template-Solve similar issues", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automation-save").is_some(), "the editor is on the page");
    assert!(!window.has_active_dialog(cx), "the editor is not a dialog");
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("automation-save", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automation-save").is_none(), "the filled form was saved and closed");
    assert!(window.try_find("automation-run").is_some(), "the saved automation is shown");
    assert!(window.try_find("automation-info-panel").is_some(), "its facts and actions are in the panel beside it");
  })
  .unwrap();
  (data, handle)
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

  // Where the reply is drawn says how far the list is scrolled: the further down, the higher up it is. The message above it cannot
  // tell, as the list reports only what is in view. The reply is named differently once its turn has ended, and stays in its place.
  let place = |cx: &mut TestAppContext| {
    draw_every_window(cx);
    cx.update_window(handle, |_, window, _| {
      let reply = window.try_find("chat-writing-0-menu").or_else(|| window.try_find("chat-reply-1-menu"));
      reply.map(|reply| f32::from(reply.bounds().top()))
    })
    .unwrap()
  };
  // A streaming reply is drawn at most once a frame, timed by the app's clock, which in a test moves only when it is told to.
  let wait = |cx: &mut TestAppContext| {
    std::thread::sleep(std::time::Duration::from_millis(20));
    cx.executor().advance_clock(std::time::Duration::from_millis(20));
  };
  // Draws until the list has moved away from `before`, as it does when more of the reply arrives while the end is followed.
  let moved_from = |cx: &mut TestAppContext, before: f32| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      wait(cx);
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
      wait(cx);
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
    let tiles = window
      .elements()
      .into_iter()
      .filter(|element| {
        // Each card has one cross, which is the Kit's own.
        let path = format!("{:?}", element.path());
        path.contains("composer-attachment-") && path.ends_with(r#""remove")]"#)
      })
      .count();
    assert!(tiles >= 2, "both pictures wait above the box");
  })
  .unwrap();

  // Deleting the marks with the text takes the pictures away too.
  cx.simulate_keystrokes(handle, "secondary-a backspace");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let tiles = window
      .elements()
      .into_iter()
      .filter(|element| {
        // Each card has one cross, which is the Kit's own.
        let path = format!("{:?}", element.path());
        path.contains("composer-attachment-") && path.ends_with(r#""remove")]"#)
      })
      .count();
    assert_eq!(tiles, 0, "no picture waits without its mark");
  })
  .unwrap();
}

/// A picture dragged in from another app lands in the message box even while a menu is open over it: the menu closes as the drag
/// enters, since its layer covers the whole window.
#[gpui_kit::test]
fn a_picture_can_be_dropped_while_the_projects_menu_is_open(cx: &mut TestAppContext) {
  use gpui_kit::{point, px, ExternalPaths, FileDropEvent, InputEvent as _};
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
    window.click("navigator-projects-filter", cx);
  })
  .unwrap();
  draw_every_window(cx);
  let target = cx
    .update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      assert!(window.try_find("project-menu-all").is_some(), "the menu is open");
      let bounds = window.find("composer-view").bounds();
      point(bounds.right() - px(40.), bounds.bottom() - px(40.))
    })
    .unwrap();

  let picture = data.path().join("dropped.png");
  image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])).save(&picture).unwrap();
  // The system reports the drag as it enters, then as it moves, then the release; a frame is drawn between them.
  let events = [
    FileDropEvent::Entered { position: target, paths: ExternalPaths(vec![picture].into()) },
    FileDropEvent::Pending { position: target },
    FileDropEvent::Submit { position: target },
  ];
  for event in events {
    cx.update_window(handle, |_, window, cx| {
      window.dispatch_event(event.to_platform_input(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  }

  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("project-menu-all").is_none(), "the menu closed");
  })
  .unwrap();
  let attached = std::fs::read_dir(data.path().join("attachments")).map_or(0, |entries| entries.count());
  assert_eq!(attached, 1, "the dropped picture waits with the message");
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
  // Narrower still, the buttons at the left of the box wrap rather than push the send button past its frame.
  cx.simulate_window_resize(handle, gpui_kit::size(gpui_kit::px(580.), gpui_kit::px(700.)));
  draw_every_window(cx);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let frame = window.find("message-box").bounds();
    for id in ["composer-attach", "composer-send"] {
      let button = window.find(id).bounds();
      assert!(button.left() >= frame.left() && button.right() <= frame.right(), "{id} {button:?} leaves the box {frame:?}");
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

/// A thread set to one line keeps its pin and its last update, and drops the other lines, also after a restart.
#[gpui_kit::test]
fn a_compact_thread_row_takes_one_line(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({ "compact": true, "pinned": true }));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let elements = window.elements();
    let part = |name: &str| elements.iter().find(|element| format!("{:?}", element.path()).contains(name)).expect("the part").bounds();
    let (pin, updated) = (part("session-pinned"), part("session-updated"));
    assert!(pin.right() <= updated.left(), "the pin {pin:?} stands before the last update {updated:?}");
    let row = part("nav-session-chat-");
    assert!(row.size.height < gpui_kit::px(48.), "the row {row:?} is one line tall");
  })
  .unwrap();
}

/// Every row of the list says how long ago its thread was last updated.
#[gpui_kit::test]
fn a_thread_row_says_when_it_was_last_updated(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({}));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.elements().iter().any(|element| format!("{:?}", element.path()).contains("session-updated")));
  })
  .unwrap();
}

/// A thread whose answer was not read is marked in the list until it is opened.
#[gpui_kit::test]
fn an_unread_thread_is_marked_until_it_is_opened(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({ "unseen": true }));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("session-unread", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!window.elements().iter().any(|element| format!("{:?}", element.path()).contains("session-unread")));
  })
  .unwrap();
}

/// A thread read in another window or app is no longer marked here, though nothing else of it changed.
#[gpui_kit::test]
fn a_thread_read_elsewhere_loses_its_unread_mark(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  // Conversations are only kept in step between windows where assistants can outlive the app.
  cx.update(ws_ui::enable_background_chats);
  let (data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({ "unseen": true }));
  cx.update_window(handle, |_, window, cx| window.click("activity-toggle", cx)).unwrap();
  draw_every_window(cx);
  let marked = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().iter().any(|element| format!("{:?}", element.path()).contains("session-unread"))
    })
    .unwrap()
  };
  assert!(marked(cx));
  // The other side reads it, which saves the same work without the mark.
  let folder = data.path().join("conversations");
  let mut read = ws_conversation::load(&folder, "7").unwrap();
  read.unseen = false;
  ws_conversation::save(&folder, &read).unwrap();
  // The saved conversations are looked at every second, and the next wait only starts once a look was taken in.
  for _ in 0..2 {
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    draw_every_window(cx);
  }
  assert!(!marked(cx));
}

/// A request for permission waits in the conversation, and approving it lets the assistant go on.
#[gpui_kit::test]
fn an_approved_permission_request_reaches_the_assistant(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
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
  cx.simulate_input(handle, "permit");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  // The assistant is a real process, so its request and its end are waited for.
  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn(&mut TestAppContext) -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready(cx) {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  wait_until(cx, "the request is shown", &|cx| cx.update_window(handle, |_, window, _| window.try_find("chat-allow-ask1").is_some()).unwrap());
  cx.update_window(handle, |_, window, cx| window.click("chat-allow-ask1", cx)).unwrap();
  let answers = project.join("answers");
  wait_until(cx, "the answer reaches the assistant", &|_| fs::read_to_string(&answers).is_ok_and(|text| text.contains("allow")));
  wait_until(cx, "the request is gone", &|cx| cx.update_window(handle, |_, window, _| window.try_find("chat-allow-ask1").is_none()).unwrap());
}

/// A chosen account close to its 5-hour limit stops the running conversation and asks; choosing another account has it go on
/// there.
#[gpui_kit::test]
fn an_account_near_its_limit_stops_the_turn_and_offers_another(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  // Without the update check nothing is asked of a program, so the figure is the one the conversation reports.
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  preferences.agents.accounts.push(ws_storage::AgentAccount { id: "2".into(), agent: "claude".into(), name: "Account 2".into() });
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
  cx.simulate_input(handle, "nearlimit");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  // The assistant is a real process, so its report and its end are waited for.
  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn(&mut TestAppContext) -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready(cx) {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  let choice = "limit-switch-claude-2";
  wait_until(cx, "the other account is offered", &|cx| cx.update_window(handle, |_, window, _| window.try_find(choice).is_some()).unwrap());
  cx.update_window(handle, |_, window, cx| window.click(choice, cx)).unwrap();
  let sent = project.join("sent.log");
  wait_until(cx, "the turn goes on", &|_| fs::read_to_string(&sent).is_ok_and(|text| text.contains("go on where you left off")));
}

/// A turn that fails on a used up limit is offered to another account, which finishes its work.
#[gpui_kit::test]
fn a_turn_cut_off_by_the_limit_is_finished_on_another_account(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  // Without the update check nothing is asked of a program, so the figure is the one the conversation reports.
  let mut preferences = ws_storage::Preferences { welcome_shown: true, check_updates: false, check_usage: false, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  preferences.agents.accounts.push(ws_storage::AgentAccount { id: "2".into(), agent: "claude".into(), name: "Account 2".into() });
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
  cx.simulate_input(handle, "fail");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  // The assistant is a real process, so its report and its end are waited for.
  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn(&mut TestAppContext) -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready(cx) {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  let choice = "limit-switch-claude-2";
  wait_until(cx, "the other account is offered", &|cx| cx.update_window(handle, |_, window, _| window.try_find(choice).is_some()).unwrap());
  cx.update_window(handle, |_, window, cx| window.click(choice, cx)).unwrap();
  let sent = project.join("sent.log");
  wait_until(cx, "the turn goes on", &|_| fs::read_to_string(&sent).is_ok_and(|text| text.contains("go on where you left off")));
}

/// Deleting the conversation on screen leads to the window of a new one.
#[gpui_kit::test]
fn deleting_the_open_conversation_shows_a_new_thread(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation(cx);
  let drawn = |window: &mut gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(drawn(window, "chat-view") && !drawn(window, "composer-send"), "the conversation has the main area");
    let card = window.elements().into_iter().find(|element| format!("{:?}", element.path()).contains("nav-session-chat-")).expect("the card");
    let point = card.bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Right, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Right, cx);
  })
  .unwrap();
  draw_every_window(cx);
  // "Delete conversation" is the last row of the menu; Enter then agrees to the question that follows.
  for keys in ["up", "enter", "enter"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.dispatch_keystroke(gpui_kit::Keystroke::parse(keys).unwrap(), cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!drawn(window, "chat-view"), "the deleted conversation is gone from the screen");
    assert!(drawn(window, "composer-send"), "the window of a new conversation is shown");
  })
  .unwrap();
}

/// The files are saved before a turn, and what the turn wrote is put back with one button and a confirmation.
#[gpui_kit::test]
fn a_turn_is_taken_back_from_its_checkpoint(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  let initialized = std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-q"]).status().unwrap();
  assert!(initialized.success());
  fs::write(project.join("notes.txt"), "before\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let assistant = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), assistant);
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
  cx.simulate_input(handle, "change");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn(&mut TestAppContext) -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready(cx) {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  wait_until(cx, "the finished turn offers to restore", &|cx| {
    cx.update_window(handle, |_, window, _| window.try_find("chat-restore-0").is_some()).unwrap()
  });
  let notes = project.join("notes.txt");
  assert_eq!(fs::read_to_string(&notes).unwrap(), "after\n");
  cx.update_window(handle, |_, window, cx| window.click("chat-restore-0", cx)).unwrap();
  draw_every_window(cx);
  assert_eq!(fs::read_to_string(&notes).unwrap(), "after\n", "nothing changes before the question is answered");
  cx.update_window(handle, |_, window, cx| window.click("ok", cx)).unwrap();
  wait_until(cx, "the file is back", &|_| fs::read_to_string(&notes).is_ok_and(|text| text == "before\n"));
}

/// A file changed by a command is recorded with its line counts, and the changes button lists it at the right.
#[gpui_kit::test]
fn a_file_changed_by_a_command_is_listed_in_the_changes(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  let initialized = std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-q"]).status().unwrap();
  assert!(initialized.success());
  fs::write(project.join("notes.txt"), "before\n").unwrap();
  for arguments in [&["add", "notes.txt"][..], &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "Start"]] {
    assert!(std::process::Command::new("git").arg("-C").arg(&project).args(arguments).status().unwrap().success());
  }
  // Changed by hand before the conversation, so it is not the conversation's.
  fs::write(project.join("other.txt"), "by hand\n").unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let assistant = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), assistant);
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
  cx.simulate_input(handle, "script");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn(&mut TestAppContext) -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready(cx) {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  let saved = || {
    let folder = data.path().join("conversations");
    ws_conversation::load_all(&folder).iter().filter_map(|saved| ws_conversation::saved_text(&folder, &saved.id)).collect::<String>()
  };
  wait_until(cx, "the lines are counted and saved", &|_| {
    let text: String = saved().split_whitespace().collect();
    text.contains(r#""added":2,"removed":1"#)
  });
  cx.update_window(handle, |_, window, cx| window.click("chat-changes", cx)).unwrap();
  wait_until(cx, "the changed file is listed", &|cx| {
    cx.run_until_parked();
    cx.update_window(handle, |_, window, _| window.try_find("side-diff-file-notes.txt").is_some()).unwrap()
  });
  // What the conversation did not change itself is not listed beside it.
  cx.update_window(handle, |_, window, _| {
    let listed = |file: &'static str| window.try_find(gpui_kit::ElementId::from(file)).is_some();
    assert!(listed("side-diff-file-notes.txt") && !listed("side-diff-file-other.txt"));
  })
  .unwrap();
  // The same button closes the panel while the changes are on screen.
  cx.update_window(handle, |_, window, cx| window.click("chat-changes", cx)).unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, _| assert!(window.try_find("side-diff-file-notes.txt").is_none())).unwrap();
}

/// A command that finishes while another conversation's command still runs in the folder does not get what that one wrote.
#[gpui_kit::test]
fn a_running_command_keeps_its_files_from_another_conversation(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  let initialized = std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-q"]).status().unwrap();
  assert!(initialized.success());
  fs::write(project.join("kept.txt"), "kept\n").unwrap();
  for arguments in [&["add", "kept.txt"][..], &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "Start"]] {
    assert!(std::process::Command::new("git").arg("-C").arg(&project).args(arguments).status().unwrap().success());
  }
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let assistant = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), assistant);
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
  let send = |cx: &mut TestAppContext, message: &str| {
    cx.dispatch_action(handle, ws_ui::NewThread);
    draw_every_window(cx);
    cx.simulate_input(handle, message);
    draw_every_window(cx);
    cx.simulate_keystrokes(handle, "enter");
  };
  let wait_until = |cx: &mut TestAppContext, what: &str, ready: &dyn Fn() -> bool| {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
      draw_every_window(cx);
      if ready() {
        return;
      }
      assert!(std::time::Instant::now() < deadline, "{what}");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  };
  let folder = data.path().join("conversations");
  // How many conversations count `slow.txt` among their own files.
  let owners = || ws_conversation::load_all(&folder).iter().filter(|saved| saved.touched.iter().any(|file| file.ends_with("slow.txt"))).count();

  send(cx, "slowwrite");
  wait_until(cx, "the first command wrote its file", &|| project.join("slow.txt").exists());
  send(cx, "quick");
  wait_until(cx, "the second turn ends", &|| {
    ws_conversation::load_all(&folder)
      .iter()
      .any(|saved| ws_conversation::saved_text(&folder, &saved.id).is_some_and(|text| text.contains("looked around")))
  });
  // The folder is looked at off the interface thread, so a wrong claim would arrive a moment after the turn.
  let settled = std::time::Instant::now() + std::time::Duration::from_secs(2);
  wait_until(cx, "the folder was looked at", &|| std::time::Instant::now() > settled);
  assert_eq!(owners(), 0, "the file of the running command was given away");
  fs::write(project.join("go"), "").unwrap();
  wait_until(cx, "the command that wrote the file is given it", &|| owners() == 1);
}

/// A file that a command removes and a later one writes again is not recorded among the changes of the turn.
#[gpui_kit::test]
fn the_recorded_changes_leave_out_a_file_that_came_back(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  let initialized = std::process::Command::new("git").arg("-C").arg(&project).args(["init", "-q"]).status().unwrap();
  assert!(initialized.success());
  fs::write(project.join("kept.txt"), "kept\n").unwrap();
  // What the stand-in notes for tests is no work of the turn, whether it is written before or after the first look at the folder.
  fs::write(project.join(".git/info/exclude"), "*.log\nreceived\n").unwrap();
  for arguments in [&["add", "kept.txt"][..], &["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "Start"]] {
    assert!(std::process::Command::new("git").arg("-C").arg(&project).args(arguments).status().unwrap().success());
  }
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let assistant = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), assistant);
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
  cx.simulate_input(handle, "rebuild");
  draw_every_window(cx);
  cx.simulate_keystrokes(handle, "enter");

  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  // The turn is over once it can be restored, and every look at the folder was made before that.
  loop {
    draw_every_window(cx);
    let ended = cx.update_window(handle, |_, window, _| window.try_find("chat-restore-0").is_some()).unwrap();
    let saved = ws_conversation::load_all(&data.path().join("conversations"));
    let listed = saved.first().and_then(|conversation| conversation.turn_changes.values().next()).map(|record| record.files.len());
    if ended && listed == Some(40) {
      break;
    }
    assert!(std::time::Instant::now() < deadline, "the returned file leaves the record: {listed:?}");
    std::thread::sleep(std::time::Duration::from_millis(20));
  }
}

/// The band under a new conversation offers the actions and opens the accounts with their limits.
#[gpui_kit::test]
fn the_footer_opens_the_usage(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  allow_shell_threads(cx);
  cx.dispatch_action(handle, ws_ui::NewThread);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-action").is_some(), "the actions are offered");
    window.click("footer-usage", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("footer-account-claude-builtin").is_some(), "the accounts are listed");
  })
  .unwrap();
}

// The filter of the search field takes the threads of an assistant out of the list, and puts them back.
#[gpui_kit::test]
fn the_filter_takes_an_assistant_out_of_the_thread_list(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let (_data, _repository, handle) = open_project_with_thread(cx, serde_json::json!({}));
  let listed = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().into_iter().any(|element| format!("{:?}", element.path()).contains("nav-session-chat-"))
    })
    .unwrap()
  };
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  assert!(listed(cx));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("navigator-status-filter", cx);
  })
  .unwrap();
  draw_every_window(cx);
  // The panel stays open, so the same row takes the assistant out and puts it back.
  for shown in [false, true] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click("session-filter-provider-claude", cx);
    })
    .unwrap();
    draw_every_window(cx);
    assert_eq!(listed(cx), shown);
  }
}

// The rail opens the Inbox at its top, which offers to connect a service while there is nothing to list.
#[gpui_kit::test]
fn the_rail_opens_the_inbox(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("inbox-view", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("inbox-add-connection").is_some());
    assert!(window.try_find("inbox-refresh").is_some() || window.try_find("inbox-mark-read").is_some());
  })
  .unwrap();
}

// The funnel at the end of the inbox's search field opens its filters, which stay open while choices are made.
#[gpui_kit::test]
fn the_inbox_opens_its_filters_from_the_funnel(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project_trust(cx, true);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("inbox-view", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("inbox-filter-menu").is_none(), "the panel starts closed");
    window.click("inbox-filter", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    for id in ["inbox-filter-mine", "inbox-filter-updated-week", "inbox-filter-status-merged", "inbox-filter-type-pulls"] {
      assert!(window.try_find(id).is_some(), "{id} is in the panel");
    }
    assert!(window.try_find("inbox-filter-clear").is_none(), "there is nothing to clear");
    window.click("inbox-filter-mine", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("inbox-filter-clear").is_some(), "a choice can be taken back");
    assert!(window.try_find("inbox-back").is_none(), "no item is open");
  })
  .unwrap();
}

/// Activating the system's notification about a conversation shows that conversation.
#[gpui_kit::test]
fn an_activated_notification_opens_its_conversation(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  let shows_chat = |window: &mut gpui_kit::Window| window.elements().iter().any(|element| format!("{:?}", element.path()).contains("chat-view"));
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(!shows_chat(window), "no conversation is shown yet");
  })
  .unwrap();
  let tag = format!("chat/{}", conversation.id).into();
  cx.simulate_system_notification_response(gpui_kit::SystemNotificationResponse { tag, action_id: None });
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(shows_chat(window), "the conversation is shown");
  })
  .unwrap();
}

// A conversation an automation started is a thread like any other; its line on the Automations page shows it in a panel there,
// from which it can be opened in full.
#[gpui_kit::test]
fn the_runs_of_an_automation_are_listed_on_its_page_and_among_the_threads(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  conversation.automation = "nightly".into();
  conversation.items.push(ws_conversation::Item::User { text: "look around".to_string(), at: 5 });
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  // The run opened a conversation for one of its issues.
  let mut grouped = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  grouped.id = "grouped".into();
  grouped.automation = "nightly".into();
  grouped.started_by = Some(conversation.id.clone());
  grouped.items.push(ws_conversation::Item::User { text: "Issue group: #2".to_string(), at: 7 });
  ws_conversation::save(&data.path().join("conversations"), &grouped).unwrap();
  // Switched off, so that the schedule starts nothing while the test runs.
  let automation =
    ws_storage::Automation { id: "nightly".into(), name: "Nightly".into(), project: project.clone(), enabled: false, ..Default::default() };
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.automations.push(automation);
  preferences.save(&data.path().join("preferences.json")).unwrap();
  enable_extensions(&data, &["automations"]);
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    let registry = ws_extensions::Registry::new([std::sync::Arc::new(AutomationsSwitch) as std::sync::Arc<dyn ws_extensions::Extension>]);
    ws_ui::use_extensions(registry, cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("activity-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let listed = window.elements().into_iter().any(|element| format!("{:?}", element.path()).contains("nav-session-chat-"));
    assert!(listed, "a run is a thread of the list");
    window.click("automations-toggle", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("automation-item-nightly", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automation-run-row-grouped-7").is_none(), "the group is folded into its run");
    window.click(SharedString::from(format!("automation-run-row-{}-5", conversation.id)), cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automation-run-row-grouped-7").is_some(), "the run shows its conversations");
  })
  .unwrap();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automations-view").is_some(), "the page stays");
    assert!(window.try_find("automation-run-panel").is_some(), "the conversation is shown beside it");
    window.click("automation-run-open", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("automations-view").is_none(), "the conversation took the page's place");
  })
  .unwrap();
}

// A run is among the threads while it is in progress and stays there once its turn has ended, as do the runs before it.
#[gpui_kit::test]
fn runs_of_automations_stay_among_the_threads_once_they_end(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir_all(&project).unwrap();
  fs::write(data.path().join("projects.json"), serde_json::json!({ "projects": [{ "path": project }], "active": project }).to_string()).unwrap();
  // The stand-in assistant stays at work until the test writes `finish`.
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_stream.sh");
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  preferences.agents.default_agent = "claude".into();
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  // Switched off, so that only the button starts it.
  let automation = ws_storage::Automation {
    id: "nightly".into(),
    name: "Nightly".into(),
    prompt: "look around".into(),
    agent: "claude".into(),
    project: project.clone(),
    enabled: false,
    ..Default::default()
  };
  preferences.agents.automations.push(automation);
  preferences.save(&data.path().join("preferences.json")).unwrap();
  trust(&data, &project);
  // An earlier run named the issue it took, which the next one has to leave alone.
  let mut earlier = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  earlier.automation = "nightly".into();
  earlier.items.push(ws_conversation::Item::Reply { text: "Claimed issues: #41".to_string(), at: 5 });
  ws_conversation::save(&data.path().join("conversations"), &earlier).unwrap();
  enable_extensions(&data, &["automations"]);
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    let registry = ws_extensions::Registry::new([std::sync::Arc::new(AutomationsSwitch) as std::sync::Arc<dyn ws_extensions::Extension>]);
    ws_ui::use_extensions(registry, cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);
  let handle = cx.windows()[0];
  for id in ["automations-toggle", "automation-item-nightly", "automation-run", "activity-toggle"] {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  }
  // How many rows of conversations the thread list shows. A row is named after the conversation's entity, and so are its parts.
  let listed = |cx: &mut TestAppContext| {
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let rows: std::collections::HashSet<String> = window
        .elements()
        .into_iter()
        .filter_map(|element| {
          let path = format!("{:?}", element.path());
          let (_, row) = path.split_once("nav-session-chat-")?;
          Some(row.chars().take_while(char::is_ascii_digit).collect())
        })
        .collect();
      rows.len()
    })
    .unwrap()
  };
  assert_eq!(listed(cx), 2, "the run at work is listed beside the one that is over");
  // What the run was sent, once it is saved.
  let told = || {
    let saved = ws_conversation::load_all(&data.path().join("conversations"));
    saved
      .iter()
      .flat_map(|conversation| &conversation.items)
      .any(|item| matches!(item, ws_conversation::Item::User { text, .. } if text.contains("taken by other conversations: #41.")))
  };
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while !told() {
    assert!(std::time::Instant::now() < deadline, "the run was not told of the taken issue");
    std::thread::sleep(std::time::Duration::from_millis(20));
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    draw_every_window(cx);
  }

  fs::write(project.join("finish"), "").unwrap();
  // The saved automation notes how the run ended.
  let ended = || {
    let saved = ws_storage::Preferences::load(&data.path().join("preferences.json"));
    saved.agents.automations.iter().flat_map(|automation| &automation.runs).any(|run| run.ended > 0)
  };
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
  while !ended() {
    assert!(std::time::Instant::now() < deadline, "the run did not end");
    std::thread::sleep(std::time::Duration::from_millis(20));
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    draw_every_window(cx);
  }
  assert_eq!(listed(cx), 2, "the finished run stays in the list");
}

/// Where the cards of the listed conversations are, from the top down.
fn chat_cards(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) -> Vec<gpui_kit::Point<gpui_kit::Pixels>> {
  use gpui_kit::test::TestQueryExt as _;
  let mut cards = Vec::new();
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // A card's own element is the one whose last id names it; what it holds is left out.
    cards = window
      .elements()
      .into_iter()
      .filter(|element| element.path().last().is_some_and(|id| format!("{id:?}").contains("nav-session-chat-")))
      .map(|element| element.bounds().center())
      .collect();
  })
  .unwrap();
  cards.sort_by(|a, b| a.y.partial_cmp(&b.y).expect("cards have a place"));
  cards
}

/// Presses the left button where a card is, which puts its conversation on screen.
fn show_card(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, point: gpui_kit::Point<gpui_kit::Pixels>) {
  use gpui_kit::test::TestEventExt as _;
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
  draw_every_window(cx);
}

/// Lets the shared look at the saved conversations run and its findings reach the window.
fn look_for_saves(cx: &mut TestAppContext) {
  cx.executor().advance_clock(std::time::Duration::from_secs(2));
  draw_every_window(cx);
}

/// A conversation that another app deletes while it is on screen stays until the user leaves it, and one that is saved again
/// before then is not removed at all.
#[gpui_kit::test]
fn a_conversation_deleted_elsewhere_leaves_the_list_once_it_is_off_screen(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let folder = data.path().join("conversations");
  let conversations = [0, 1].map(|_| ws_conversation::Conversation::new(project.clone(), project.clone(), "claude"));
  for conversation in &conversations {
    ws_conversation::save(&folder, conversation).unwrap();
  }
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    // Only an app whose assistants can outlive it looks for what others save.
    ws_ui::enable_background_chats(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation(cx);
  let cards = chat_cards(cx, handle);
  assert_eq!(cards.len(), 2);

  // The first card is on screen. Which conversation that is does not show, so both are deleted and saved again in turn.
  for conversation in &conversations {
    ws_conversation::remove(&folder, &conversation.id).unwrap();
    look_for_saves(cx);
    ws_conversation::save(&folder, conversation).unwrap();
    look_for_saves(cx);
  }
  let other = chat_cards(cx, handle)[1];
  show_card(cx, handle, other);
  look_for_saves(cx);
  assert_eq!(chat_cards(cx, handle).len(), 2, "what was saved again is not removed");

  for conversation in &conversations {
    ws_conversation::remove(&folder, &conversation.id).unwrap();
  }
  look_for_saves(cx);
  assert_eq!(chat_cards(cx, handle).len(), 1, "the one on screen stays and the other leaves");
  cx.dispatch_action(handle, ws_ui::ShowFullTerminal);
  look_for_saves(cx);
  assert_eq!(chat_cards(cx, handle).len(), 0, "it leaves once the user has left it");
}

/// Background work of an assistant that another running app drives shows on the message box here, until it ends or that app goes.
#[gpui_kit::test]
fn background_work_of_another_app_shows_on_the_message_box(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;
  let data = scratch_data_dir();
  let project = data.path().join("project");
  fs::create_dir(&project).unwrap();
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.path().join("projects.json")).unwrap();
  let conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
  ws_conversation::save(&data.path().join("conversations"), &conversation).unwrap();
  allow_shell_threads(cx);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::enable_background_chats(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  let handle = open_saved_conversation(cx);
  let shown = |cx: &mut TestAppContext| {
    look_for_saves(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.elements().iter().any(|element| format!("{:?}", element.path()).contains("chat-background-b1"))
    })
    .unwrap()
  };

  // Stands in for the other app: it holds the owner lock as long as its assistant runs.
  let relay = data.path().join("relays").join(&conversation.id);
  fs::create_dir_all(&relay).unwrap();
  let owner = fs::File::create(relay.join("owner")).unwrap();
  owner.lock_shared().unwrap();
  let task = ws_conversation::BackgroundTask { id: "b1".into(), description: "Run tests".into(), started: 1 };
  ws_conversation::set_background(&relay, std::slice::from_ref(&task));
  assert!(shown(cx), "work between turns is shown although nothing is busy");
  ws_conversation::set_background(&relay, &[]);
  assert!(!shown(cx));
  ws_conversation::set_background(&relay, &[task]);
  assert!(shown(cx));
  drop(owner);
  assert!(!shown(cx), "the work ended with the app that drove it");
}
