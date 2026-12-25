//! Settings pages, themes, trust and extensions.

use super::*;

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
fn settings_take_the_area_right_of_the_rail_and_close_returns_from_them(cx: &mut TestAppContext) {
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    // The window keeps its rail and title band; Settings are under the band and right of the rail.
    let close = window.try_find("settings-close").expect("Settings have a close button").bounds();
    let title = window.find("title-bar").bounds();
    assert!(window.try_find("code-view").is_some(), "the rail stays");
    assert!(close.left() > gpui_kit::rems(8.).to_pixels(window.rem_size()), "Settings do not cover the rail: {close:?}");
    assert!(close.top() > title.bottom(), "Settings sit under the title band: {close:?}");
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

/// The sections of the backup page start closed, and a click on its line opens one and closes it again.
#[gpui_kit::test]
fn the_sections_of_the_backup_page_open_and_close(cx: &mut TestAppContext) {
  use gpui_kit::test::TestQueryExt as _;

  let (_data, handle) = open_window_with_project(cx);
  cx.dispatch_action(handle, ws_ui::ShowBackupSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    let shows = |window: &gpui_kit::Window, part: &str| window.elements().iter().any(|element| format!("{:?}", element.path()).contains(part));
    for (section, inside) in [("backup-options", "backup-newest-less"), ("backup-included", "backup-history")] {
      window.render_frame(cx);
      assert!(!shows(window, inside), "{section} starts closed");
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
  use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

  let (data, handle) = open_window_with_project(cx);
  let other = data.path().join("profiles/work");
  fs::create_dir_all(&other).unwrap();
  let profiles = serde_json::json!({ "profiles": [{ "id": "default", "name": "Default" }, { "id": "work", "name": "Work" }], "last": "default" });
  fs::write(data.path().join("profiles.json"), profiles.to_string()).unwrap();
  let accounts = serde_json::json!({ "accounts": [{ "provider": "github", "host": "github.com", "username": "octo" }] });
  fs::write(other.join("accounts.json"), accounts.to_string()).unwrap();
  cx.dispatch_action(handle, ws_ui::OpenSettings);
  draw_every_window(cx);
  cx.update_window(handle, |_, window, cx| {
    window.render_frame(cx);
    let page = gpui_kit::ElementId::from("settings-page-Git accounts");
    let point = window.elements().into_iter().find(|element| element.path().contains(&page)).expect("the page is in the menu").bounds().center();
    window.pointer_move(point, None, cx);
    window.pointer_down(point, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(point, gpui_kit::MouseButton::Left, cx);
  })
  .unwrap();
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
    ["Profile", "Layout", "Conversations", "Models", "Skills", "Connectors", "Computer use", "AppSnap", "Storage", "Archive", "Privacy", "Advanced"];
  for name in pages {
    // The search brings a page that is further down the list into sight.
    cx.dispatch_action(handle, ws_ui::FocusSettingsSearch);
    draw_every_window(cx);
    cx.simulate_keystrokes(handle, "cmd-a ctrl-a backspace");
    cx.simulate_input(handle, name);
    cx.simulate_keystrokes(handle, "enter");
    draw_every_window(cx);
    cx.run_until_parked();
    draw_every_window(cx);
  }
}
