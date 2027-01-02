//! The scheduled tasks as a paired phone manages them, against a real window and a stand-in assistant: a run happens without any
//! phone and is read back afterwards, a change of time zone moves the next run, and nothing changes or starts while the extension
//! is off.

use gpui_kit::{AppContext, TestAppContext};
use serde_json::Value;
use std::{
  fs,
  path::Path,
  sync::Arc,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ws_remote::{AutomationDraft, Method};
use ws_storage::{Every, Profile};

/// Stands in for the Automations extension, which the interface only knows by its id.
struct AutomationsSwitch;

impl ws_extensions::Extension for AutomationsSwitch {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("automations", "Automations", "", "", "0.1.0", "icons/calendar-clock.svg");
    &INFO
  }
}

/// Switches the extension on or off, as the Extensions view would.
fn switch_extension(cx: &mut TestAppContext, data: &Path, on: bool) {
  let ids: &[&str] = if on { &["automations"] } else { &[] };
  fs::write(data.join("extensions.json"), serde_json::json!({ "enabled": ids }).to_string()).unwrap();
  cx.update(|cx| ws_ui::use_extensions(ws_extensions::Registry::new([Arc::new(AutomationsSwitch) as Arc<dyn ws_extensions::Extension>]), cx));
}

/// Draws every window and lets the work that follows from it run.
fn draw(cx: &mut TestAppContext) {
  cx.run_until_parked();
  for handle in cx.windows() {
    cx.update_window(handle, |_, window, cx| drop(window.draw(cx))).expect("draw the window");
  }
  cx.run_until_parked();
}

/// Answers a request of the phone.
fn ask(cx: &mut TestAppContext, method: Method) -> Result<Value, String> {
  let answer = cx.update(|cx| ws_ui::answer_remote(method, cx));
  draw(cx);
  answer
}

/// The only automation, as the phone is told about it.
fn automation(cx: &mut TestAppContext) -> Value {
  ask(cx, Method::Automations).unwrap()["automations"][0].clone()
}

/// A daily automation at 09:00 of `zone` in the project, as the phone's form writes it.
fn draft(project: &str, zone: &str) -> AutomationDraft {
  AutomationDraft {
    name: "Nightly".into(),
    prompt: "Check the build".into(),
    project: project.into(),
    agent: "claude".into(),
    once: false,
    every: Every::Day,
    time: "09:00".into(),
    weekday: 0,
    zone: zone.into(),
  }
}

/// A due automation runs once although no phone is connected, its result is there to read afterwards, a new zone moves the next
/// run, and with the extension off it is listed and left alone.
#[gpui_kit::test]
fn a_phone_reads_a_run_it_was_not_there_for(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string())
    .unwrap();
  let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.automations.push(ws_storage::Automation {
    id: "1".into(),
    name: "Nightly".into(),
    project: project.clone(),
    agent: "claude".into(),
    prompt: "Check the build".into(),
    enabled: true,
    last_run: now - 2 * Every::Day.seconds(),
    ..Default::default()
  });
  preferences.save(&root.join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project.canonicalize().unwrap());
  trust.save(&root.join("trust.json")).unwrap();
  // The stand-in runs as a program of its own, outside the test's scheduler.
  cx.executor().allow_parking();
  switch_extension(cx, root, true);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  // The schedule is looked at every minute; several looks start one run.
  for _ in 0..3 {
    cx.executor().advance_clock(Duration::from_secs(61));
    draw(cx);
  }
  let deadline = Instant::now() + Duration::from_secs(30);
  while automation(cx)["runs"][0]["outcome"] != "succeeded" {
    assert!(Instant::now() < deadline, "timed out waiting for the run");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  let ran = automation(cx);
  assert_eq!(ran["runs"].as_array().unwrap().len(), 1);
  let thread = ran["runs"][0]["conversation"].as_str().expect("the run links its conversation").to_string();
  let detail = ask(cx, Method::Thread { thread }).unwrap();
  // The prompt is followed by the note on the issues that are taken.
  assert!(detail["items"][0]["text"].as_str().unwrap().starts_with("Check the build\n\n---\n"));

  let path = project.to_string_lossy().into_owned();
  let save = |zone| Method::SaveAutomation { automation: Some("1".into()), draft: draft(&path, zone) };
  ask(cx, save("Europe/London")).unwrap();
  let london = automation(cx);
  ask(cx, save("Asia/Tokyo")).unwrap();
  let tokyo = automation(cx);
  assert_eq!((london["time"].as_str(), tokyo["time"].as_str()), (Some("09:00"), Some("09:00")));
  assert_ne!(london["next_run"], tokyo["next_run"]);
  assert_eq!(tokyo["zone"], "Asia/Tokyo");
  assert_eq!(tokyo["runs"].as_array().unwrap().len(), 1, "an edit keeps the history");

  ask(cx, Method::SwitchAutomation { automation: "1".into(), enabled: false }).unwrap();
  assert_eq!(automation(cx)["state"], "paused");
  ask(cx, Method::SwitchAutomation { automation: "1".into(), enabled: true }).unwrap();

  switch_extension(cx, root, false);
  draw(cx);
  let listed = ask(cx, Method::Automations).unwrap();
  assert_eq!(listed["on"], false);
  assert_eq!(listed["automations"].as_array().unwrap().len(), 1);
  for method in [save("UTC"), Method::RunAutomation { automation: "1".into() }, Method::SwitchAutomation { automation: "1".into(), enabled: false }] {
    assert!(ask(cx, method).is_err());
  }
  assert!(ask(cx, Method::DeleteAutomation { automation: "1".into() }).is_err());
  assert_eq!(automation(cx), tokyo);

  // Deleted for good; asking again, as after a lost answer, is no error.
  switch_extension(cx, root, true);
  draw(cx);
  for _ in 0..2 {
    ask(cx, Method::DeleteAutomation { automation: "1".into() }).unwrap();
  }
  assert!(ask(cx, Method::Automations).unwrap()["automations"].as_array().unwrap().is_empty());
}

/// A phone names only listed projects and known zones.
#[gpui_kit::test]
fn a_phone_cannot_name_a_folder_of_its_own(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string())
    .unwrap();
  ws_storage::Preferences { welcome_shown: true, ..Default::default() }.save(&root.join("preferences.json")).unwrap();
  cx.executor().allow_parking();
  switch_extension(cx, root, true);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);
  let path = project.to_string_lossy().into_owned();
  for draft in [draft("/somewhere/else", "UTC"), draft(&path, "Mars/Olympus")] {
    assert!(ask(cx, Method::SaveAutomation { automation: None, draft }).is_err());
  }
  ask(cx, Method::SaveAutomation { automation: None, draft: draft(&path, "UTC") }).unwrap();
  assert_eq!(automation(cx)["state"], "scheduled");
}

/// A run that names groups of issues opens one conversation for each and is over only once those have finished.
#[gpui_kit::test]
fn a_run_opens_a_conversation_for_each_group_of_issues(cx: &mut TestAppContext) {
  let _turn = crate::turn();
  let dir = tempfile::tempdir().expect("create a data directory");
  let root = dir.path();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root);
  let project = root.join("project");
  fs::create_dir(&project).unwrap();
  fs::write(root.join("projects.json"), serde_json::json!({ "projects": [{ "path": project, "listed": true }], "active": project }).to_string())
    .unwrap();
  let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
  let mut preferences = ws_storage::Preferences { welcome_shown: true, ..Default::default() };
  let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_turns.sh");
  let claude = ws_storage::AgentProvider { command: program.display().to_string(), ..Default::default() };
  preferences.agents.providers.insert("claude".into(), claude);
  preferences.agents.automations.push(ws_storage::Automation {
    id: "1".into(),
    name: "Nightly".into(),
    project: project.clone(),
    agent: "claude".into(),
    prompt: "listgroups".into(),
    enabled: true,
    last_run: now - 2 * Every::Day.seconds(),
    ..Default::default()
  });
  preferences.save(&root.join("preferences.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  trust.trust(&project.canonicalize().unwrap());
  trust.save(&root.join("trust.json")).unwrap();
  // The stand-in runs as a program of its own, outside the test's scheduler.
  cx.executor().allow_parking();
  switch_extension(cx, root, true);
  cx.update(|cx| {
    gpui_kit::init(cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw(cx);

  cx.executor().advance_clock(Duration::from_secs(61));
  draw(cx);
  // One group waits for the file `go`: the other one ending does not end the run, and nothing else starts meanwhile.
  let waiting = Instant::now() + Duration::from_secs(4);
  while Instant::now() < waiting {
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  cx.executor().advance_clock(Duration::from_secs(61));
  draw(cx);
  let going = automation(cx);
  assert_eq!(going["runs"].as_array().unwrap().len(), 1);
  assert_eq!(going["runs"][0]["outcome"], "running");
  fs::write(project.join("go"), "").unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  while automation(cx)["runs"][0]["outcome"] != "succeeded" {
    assert!(Instant::now() < deadline, "timed out waiting for the run");
    std::thread::sleep(Duration::from_millis(20));
    draw(cx);
  }
  let run = automation(cx)["runs"][0]["conversation"].as_str().expect("the run links its conversation").to_string();
  // The conversations are written a moment after their turns end.
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    let saved = ws_conversation::load_all(&root.join("conversations"));
    let groups: Vec<_> = saved.iter().filter(|conversation| conversation.started_by.as_deref() == Some(run.as_str())).collect();
    let mut titles: Vec<&str> = groups.iter().map(|conversation| conversation.title.as_str()).collect();
    titles.sort_unstable();
    let ended = groups.iter().all(|conversation| conversation.automation == "1" && conversation.items.len() > 1);
    if titles == ["Fix the gated five", "Fix two"] && ended {
      break;
    }
    assert!(Instant::now() < deadline, "the group conversations were not saved: {titles:?}");
    std::thread::sleep(Duration::from_millis(20));
    cx.executor().advance_clock(Duration::from_secs(1));
    draw(cx);
  }
}
