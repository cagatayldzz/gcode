//! Settings pages, themes, trust and extensions.

use gpui_kit::{point, px, MouseButton, MouseDownEvent, PlatformInput};

use super::*;

/// Opens the page of this name through the search, since its line may be out of sight in the list.
pub(super) fn show_settings_page(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, name: &str) {
  cx.dispatch_action(handle, ws_ui::FocusSettingsSearch);
  draw_every_window(cx);
  // What an earlier call typed is rubbed out first.
  cx.simulate_keystrokes(handle, &format!("end{}", " backspace".repeat(40)));
  cx.simulate_input(handle, name);
  cx.simulate_keystrokes(handle, "enter");
  draw_every_window(cx);
}

/// The trust page lists a trusted project with the secrets it may receive and takes its trust back.
#[gpui_kit::test]
fn the_trust_page_lists_a_trusted_project_and_revokes_it(cx: &mut TestAppContext) {
  let grants = serde_json::json!([{ "secret": "EXAMPLE_KEY", "project": "{project}", "process": null }]);
  let (data, handle) = open_window_with_trust_grants(cx, true, grants);
  let canonical = data.path().join("project").canonicalize().unwrap();
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Trust");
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
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Agents");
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

#[gpui_kit::test]
fn the_language_servers_page_lists_every_family_and_saves_a_switched_off_one(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Language servers");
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
fn settings_open_in_a_modal_that_only_escape_and_the_close_button_close(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Appearance");
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The window stays as it was under the modal.
    assert!(window.try_find("code-view").is_some(), "the rail stays");
    assert!(window.try_find("settings-view").is_some(), "Settings are a modal over it");
    assert!(window.try_find("custom-colors").is_some(), "the theme settings are on the Appearance page");
    for id in [
      "scheme-system",
      "scheme-light",
      "scheme-dark",
      "theme-own",
      "theme-github",
      "theme-carbon",
      "theme-vercel",
      "theme-azure-devops",
      "theme-gitlab",
    ] {
      assert!(window.try_find(id).is_some(), "{id} is a card of the Appearance page");
    }
  })
  .unwrap();
  // Neither the command that opened them nor a press beside the modal leaves them.
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("custom-colors").is_some(), "the shown page stays");
    window.dispatch_event(
      PlatformInput::MouseDown(MouseDownEvent { position: point(px(4.), px(4.)), button: MouseButton::Left, ..Default::default() }),
      cx,
    );
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-view").is_some(), "a press beside the modal keeps it");
  })
  .unwrap();
  // Escape does, also after that press.
  cx.update(|cx| cx.bind_keys([gpui_kit::KeyBinding::new("escape", ws_ui::CloseSettings, Some("SettingsModal"))]));
  // The first Escape empties the search that led to the page, the second closes.
  cx.simulate_keystrokes(handle, "escape escape");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-view").is_none(), "Escape closes the modal");
  })
  .unwrap();
  // The close button closes them too.
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("settings-close", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-view").is_none(), "the button closes the modal");
  })
  .unwrap();
}

/// The Backup page connects R2 with two buttons; the fields for typing the keys are behind their own line.
#[gpui_kit::test]
fn the_backup_page_offers_cloudflare_r2(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ShowBackupSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("r2-open-cloudflare").is_some() && window.try_find("r2-connect").is_some());
    assert!(window.try_find("r2-save").is_none() && window.try_find("r2-upload").is_none());
    window.click("r2-manual", cx);
    window.render_frame(cx);
    assert!(window.try_find("r2-save").is_some());
  })
  .unwrap();
  assert!(!data.path().join("r2.json").exists(), "opening the page sets nothing up");
}

#[gpui_kit::test]
fn settings_pages_are_chosen_with_the_keyboard(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  // The first page matching "server" shows as it is typed; the arrows walk the matches and come back to it.
  cx.simulate_input(handle, "server");
  draw_every_window(cx);
  let shows = |cx: &mut TestAppContext| {
    cx.update_window(handle, |_, window, cx| {
      use gpui_kit::test::TestQueryExt as _;

      window.render_frame(cx);
      window.elements().iter().any(|element| format!("{:?}", element.path()).contains("language_servers.rs"))
    })
    .unwrap()
  };
  assert!(shows(cx), "the language servers page is drawn");
  cx.simulate_keystrokes(handle, "down");
  draw_every_window(cx);
  assert!(!shows(cx), "the next match took its place");
  cx.simulate_keystrokes(handle, "up");
  draw_every_window(cx);
  assert!(shows(cx), "the language servers page is back");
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

/// The Keyboard shortcuts page draws from the keymap, and a changed preference page offers its defaults back.
#[gpui_kit::test]
fn settings_lists_shortcuts_and_restores_defaults(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  let click_page = |name: &'static str, cx: &mut TestAppContext| show_settings_page(cx, handle, name);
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

/// The sections of the backup page start closed, and a click on its line opens one and closes it again.
#[gpui_kit::test]
fn the_sections_of_the_backup_page_open_and_close(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ShowBackupSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    let shows = |window: &gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
    window.render_frame(cx);
    assert!(shows(window, "backup-secrets"), "the secrets switch is seen without opening a section");
    for (section, inside) in [("backup-options", "backup-newest"), ("backup-included", "backup-history")] {
      window.render_frame(cx);
      assert!(!shows(window, inside), "{section} starts closed");
      // The sections are at the foot of the page, below what the window shows at first.
      let down = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-4000.)));
      window.scroll("settings-body", down, cx);
      window.render_frame(cx);
      window.click(section, cx);
      window.render_frame(cx);
      assert!(shows(window, inside), "{section} shows what it holds");
      window.click(section, cx);
      window.render_frame(cx);
      assert!(!shows(window, inside), "{section} closes again");
    }
  })
  .unwrap();
}

/// The Git accounts page offers what other profiles have connected.
#[gpui_kit::test]
fn the_git_accounts_page_offers_the_accounts_of_other_profiles(cx: &mut TestAppContext) {
  let (data, handle) = open_window_with_project(cx);
  let other = data.path().join("profiles/work");
  fs::create_dir_all(&other).unwrap();
  let profiles = serde_json::json!({ "profiles": [{ "id": "default", "name": "Default" }, { "id": "work", "name": "Work" }], "last": "default" });
  fs::write(data.path().join("profiles.json"), profiles.to_string()).unwrap();
  let accounts = serde_json::json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] });
  fs::write(other.join("accounts.json"), accounts.to_string()).unwrap();
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Git accounts");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("account-import-github:github.com:octo").is_some(), "the other profile's account is offered");
    assert!(window.try_find("account-import-all").is_none(), "one account needs no button for all");
  })
  .unwrap();
}

/// Every page of the list opens from it and draws with a project open.
#[gpui_kit::test]
fn every_settings_page_opens_and_draws(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  let pages =
    ["Profile", "General", "Layout", "Conversations", "Models", "Skills", "Connectors", "Computer use", "AppSnap", "Storage", "Archive", "Privacy"];
  for name in pages {
    show_settings_page(cx, handle, name);
    cx.run_until_parked();
    draw_every_window(cx);
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      let titled = window.try_find(gpui_kit::SharedString::from(format!("settings-title-{name}"))).is_some();
      assert!(titled, "{name} has its title");
    })
    .unwrap();
  }
}

/// The archive page draws the archived conversations, brings a ticked one back and opens another by its title.
#[gpui_kit::test]
fn the_archive_page_restores_a_ticked_conversation_and_opens_another(cx: &mut TestAppContext) {
  let other = serde_json::json!({ "id": "8", "title": "Ticket", "archived": true });
  let (data, _repository, handle) = open_project_with_threads(cx, serde_json::json!({ "archived": true }), &[other]);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Archive");
  cx.run_until_parked();
  draw_every_window(cx);
  let press = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.click(id, cx);
    })
    .unwrap();
    draw_every_window(cx);
  };
  let shown = |cx: &mut TestAppContext, id: &'static str| {
    cx.update_window(handle, |_, window, cx| {
      window.render_frame(cx);
      window.try_find(id).is_some()
    })
    .unwrap()
  };

  press(cx, "archive-pick-7");
  press(cx, "archive-restore-picked");
  assert!(!shown(cx, "archive-pick-7"), "the restored conversation left the list");
  assert!(shown(cx, "archive-pick-8"), "the other one is still there");

  press(cx, "archive-open-8");
  assert!(!shown(cx, "archive-pick-8"), "Settings gave way to the conversation");
  let saved: serde_json::Value = serde_json::from_str(&ws_conversation::saved_text(&data.path().join("conversations"), "8").unwrap()).unwrap();
  assert_eq!(saved["archived"], true, "reading it does not bring it back");
}

/// A project with many archived conversations lists one page of them and the next one when asked.
#[gpui_kit::test]
fn the_archive_page_lists_a_long_project_a_page_at_a_time(cx: &mut TestAppContext) {
  let others: Vec<_> = (100..125).map(|id| serde_json::json!({ "id": id.to_string(), "title": "Ticket", "archived": true, "updated": id })).collect();
  let (_data, _repository, handle) = open_project_with_threads(cx, serde_json::json!({ "archived": true, "updated": 1 }), &others);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  show_settings_page(cx, handle, "Archive");
  cx.run_until_parked();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("archive-pick-100").is_some(), "the first page is listed");
    assert!(window.try_find("archive-pick-7").is_none(), "the oldest one waits for the next page");
    // The button is under the last row, so the page is scrolled to its end first.
    let down = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-4000.)));
    window.scroll("settings-body", down, cx);
    window.render_frame(cx);
    window.click("archive-more-project", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("archive-pick-7").is_some(), "the next page is listed");
    assert!(window.try_find("archive-more-project").is_none(), "nothing is left to list");
  })
  .unwrap();
}

/// A click on a row of the list shows that page, and a search leaves only the rows that match it.
#[gpui_kit::test]
fn the_settings_list_opens_a_page_with_one_click_and_is_narrowed_by_the_search(cx: &mut TestAppContext) {
  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    window.click("settings-page-Appearance", cx);
  })
  .unwrap();
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-title-Appearance").is_some(), "the clicked page is shown");
  })
  .unwrap();
  cx.simulate_input(handle, "trust");
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("settings-page-Appearance").is_none(), "a page that does not match leaves the list");
    assert!(window.try_find("settings-title-Trust").is_some(), "the first match is shown");
  })
  .unwrap();
}
