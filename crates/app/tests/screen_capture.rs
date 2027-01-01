//! Draws the real windows and dialogs headlessly on the GPU and saves each as a PNG, so the screen catalog shows the app exactly as
//! it renders. Every screen starts from a fresh scratch folder with a sample project, so no picture shows the user's own data.
//! Run by hand: `SCREENS_OUT=<folder> cargo test -p ws-app --test screen_capture -- --ignored --nocapture`.
//! `SCREENS_ONLY=<text>` limits the run to matching names and `SCREENS_IDS=1` prints the element ids of each screen.

use gpui_kit::{
  test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
  AnyWindowHandle, App, HeadlessAppContext, KeyBinding, KeyBindingContextPredicate,
};
use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
  rc::Rc,
  sync::Arc,
  time::Duration,
};
use ws_storage::{PaletteChoice, Preferences, Profile, ThemeChoice};

/// One thing done to the window before it is pictured.
#[derive(Clone, Copy)]
enum Step {
  /// Dispatches a command by its registered name.
  Act(&'static str),
  /// Clicks the element with this id.
  Click(&'static str),
  /// Right-clicks the element with this id.
  Menu(&'static str),
  /// Gives programs that run beside the app, such as the stand-in assistant, time to answer.
  Wait,
  /// Presses one key.
  Key(&'static str),
  /// Types a text, one key at a time.
  Type(&'static str),
  /// Clicks a point of the window, for the parts that have no id.
  At(f32, f32),
  /// Right-clicks a point of the window.
  MenuAt(f32, f32),
}

/// The data a screen starts with.
#[derive(Clone, Copy, PartialEq)]
enum Start {
  /// A trusted Git project with changes, history and saved conversations.
  Full,
  /// No project and no conversation.
  Empty,
  /// A first launch.
  Welcome,
  /// The full project, stopped in a merge with a conflict.
  Conflict,
  /// The full project, whose folder is gone.
  Missing,
  /// The full project before anybody trusted it.
  Untrusted,
}

/// Runs a Git command in the sample repository.
fn git(folder: &Path, args: &[&str]) {
  let output = Command::new("git")
    .args(["-c", "user.name=Alex", "-c", "user.email=alex@example.com", "-c", "commit.gpgsign=false"])
    .args(args)
    .current_dir(folder)
    .output()
    .expect("run git");
  assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// Writes a sample file, creating its folders.
fn write(folder: &Path, name: &str, text: &str) {
  let path = folder.join(name);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

/// Fills the scratch folder with the preferences and, for a full start, the project and its conversations.
fn seed(root: &Path, start: Start) {
  let data = root.join("data");
  fs::create_dir_all(data.join("conversations")).unwrap();
  let mut preferences = Preferences {
    welcome_shown: start != Start::Welcome,
    theme: ThemeChoice::Dark,
    palette: PaletteChoice::default(),
    sidebar_width: Some(305),
    check_updates: false,
    check_usage: false,
    ..Default::default()
  };
  if matches!(start, Start::Empty | Start::Welcome) {
    preferences.save(&data.join("preferences.json")).unwrap();
    return;
  }
  let project = root.join("storefront");
  // Conversations are answered by a stand-in, so live states can be reached without a model or an account.
  let assistant = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/capture_assistant.sh");
  preferences.agents.default_agent = "claude".into();
  preferences.agents.providers.entry("claude".into()).or_default().command = assistant.display().to_string();
  preferences.agents.automations = vec![ws_storage::Automation {
    id: "review".into(),
    name: "Review open changes".into(),
    project: project.clone(),
    agent: "claude".into(),
    prompt: "Read the changes that are not committed and list the problems.".into(),
    enabled: false,
    ..Default::default()
  }];
  preferences.save(&data.join("preferences.json")).unwrap();
  fs::write(data.join("extensions.json"), r#"{ "version": 1, "enabled": ["automations", "notes", "simulator", "spotify"] }"#).unwrap();
  fs::write(data.join("secrets.json"), r#"["API_TOKEN", "DATABASE_URL", "WEBHOOK_SECRET"]"#).unwrap();
  let cart = "export function Cart() {\n  const { items } = useCart();\n  const total = sum(items.map((item) => item.price));\n  return <Total value={total} />;\n}\n";
  write(&project, "src/components/Cart.tsx", cart);
  write(&project, "src/components/Header.tsx", "export function Header() {\n  return <header>Storefront</header>;\n}\n");
  write(&project, "package.json", "{\n  \"name\": \"storefront\",\n  \"scripts\": { \"dev\": \"vite\", \"test\": \"vitest\" }\n}\n");
  write(&project, "README.md", "# Storefront\n\nRun `bun run dev`.\n");
  git(&project, &["init", "-b", "main"]);
  git(&project, &["add", "."]);
  git(&project, &["commit", "-m", "Add the storefront"]);
  git(&project, &["branch", "release/1.0"]);
  git(&project, &["tag", "v1.0.0"]);
  write(&project, "README.md", "# Storefront\n\nRun `bun run dev` to start.\n");
  git(&project, &["commit", "-am", "Describe how to start"]);
  write(&project, "src/components/Cart.tsx", &cart.replace("sum(items.map((item) => item.price))", "sum(items.map(cents)) / 100"));
  write(&project, "src/components/Total.tsx", "export function Total({ value }) {\n  return <b>{value}</b>;\n}\n");
  let mut projects = ws_storage::ProjectList::default();
  projects.add(project.clone());
  projects.save(&data.join("projects.json")).unwrap();
  let mut trust = ws_storage::Trust::default();
  if start != Start::Untrusted {
    trust.trust(&project);
  }
  trust.save(&data.join("trust.json")).unwrap();
  for (age, (title, reply, changed)) in [
    ("Fix cart total rounding", "The total added floating-point prices. It now adds whole cents and converts once at the end.", true),
    ("Explain the start script", "`bun run dev` starts Vite on port 5173.", false),
  ]
  .into_iter()
  .enumerate()
  .map(|(index, entry)| (index as u64 * 60, entry))
  {
    let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
    conversation.title = title.into();
    // Distinct times keep the list, and so its menus, in the same order on every run.
    conversation.updated = conversation.updated.saturating_sub(age);
    conversation.changed = changed;
    conversation.items = vec![
      ws_conversation::Item::User { text: title.into(), at: conversation.updated },
      ws_conversation::Item::Tool {
        id: "1".into(),
        name: "Read".into(),
        summary: "src/components/Cart.tsx".into(),
        output: Some("ok".into()),
        failed: false,
      },
      ws_conversation::Item::Worked { milliseconds: 48_000 },
      ws_conversation::Item::Reply { text: reply.into(), at: conversation.updated },
    ]
    .into();
    ws_conversation::save(&data.join("conversations"), &conversation).unwrap();
  }
  if start == Start::Conflict {
    git(&project, &["stash", "--include-untracked"]);
    git(&project, &["checkout", "-b", "prices"]);
    write(&project, "README.md", "# Storefront\n\nRun `bun dev` to serve the shop.\n");
    git(&project, &["commit", "-am", "Name the dev command"]);
    git(&project, &["checkout", "main"]);
    write(&project, "README.md", "# Storefront\n\nRun `npm start` to serve the shop.\n");
    git(&project, &["commit", "-am", "Start with npm"]);
    // The merge stops on the conflict, which is what the screen shows, so its failing status is expected.
    let _ = Command::new("git").args(["merge", "prices"]).current_dir(&project).output().expect("run git");
  }
  if start == Start::Missing {
    fs::remove_dir_all(&project).unwrap();
  }
}

/// Binds the shipped keys, so menus and tooltips name them as the application does.
fn bind_keys(cx: &mut App) {
  let mut bound = Vec::new();
  for key in ws_ui::shipped_keys() {
    let (keys, context) = ws_app::platform_binding(true, key.keys, key.context);
    bound.push(ws_app::keymap::Bound { keys, context, action: key.action });
  }
  ws_ui::publish_keymap(bound.iter().map(ws_app::keymap::Bound::entry).collect(), cx);
  for bound in bound {
    let predicate = bound.context.as_deref().and_then(|context| KeyBindingContextPredicate::parse(context).ok()).map(Rc::new);
    if let Ok(binding) = KeyBinding::load(&bound.keys, bound.action, predicate, false, None, cx) {
      cx.bind_keys([binding]);
    }
  }
}

/// Lets background work, timers and animations finish and draws the result.
fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
  for _ in 0..8 {
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(500));
    // Shells and file watchers run on threads of their own, which the test clock does not drive.
    std::thread::sleep(Duration::from_millis(40));
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
  }
}

/// Every element id on screen, for finding what a step can click.
fn ids(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
  cx.update_window(window, |_, window, _| {
    let mut ids: Vec<String> = window.elements().into_iter().filter_map(|element| element.path().last().map(|id| id.to_string())).collect();
    ids.sort();
    ids.dedup();
    ids
  })
  .unwrap()
}

/// Presses and releases a mouse button at a point.
fn press(window: &mut gpui_kit::Window, point: gpui_kit::Point<gpui_kit::Pixels>, right: bool, cx: &mut App) {
  let button = if right { gpui_kit::MouseButton::Right } else { gpui_kit::MouseButton::Left };
  window.pointer_move(point, None, cx);
  window.pointer_down(point, button, cx);
  window.pointer_up(point, button, cx);
}

/// Does one step, or says why it cannot.
fn run_step(cx: &mut HeadlessAppContext, window: AnyWindowHandle, step: Step) -> Result<(), String> {
  cx.update_window(window, |_, window, cx| {
    match step {
      Step::Act(name) => {
        let action = cx.build_action(name, None).map_err(|error| error.to_string())?;
        window.dispatch_action(action, cx);
      }
      Step::Key(key) => {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).map_err(|error| error.to_string())?, cx);
      }
      Step::Type(text) => {
        for character in text.chars() {
          let key = if character == ' ' { "space".to_string() } else { character.to_string() };
          let stroke = gpui_kit::Keystroke { modifiers: Default::default(), key, key_char: Some(character.to_string()) };
          window.dispatch_keystroke(stroke, cx);
        }
      }
      // Waiting is done by the caller, between window updates.
      Step::Wait => {}
      Step::Click(id) | Step::Menu(id) => {
        // A trailing `*` names the start of an id that goes on with a number or a path.
        let found = window.elements().into_iter().find(|element| {
          element.path().last().is_some_and(|last| {
            let last = last.to_string();
            id.strip_suffix('*').map_or(last == id, |start| last.starts_with(start))
          })
        });
        let point = found.ok_or_else(|| format!("no element {id}"))?.bounds().center();
        press(window, point, matches!(step, Step::Menu(_)), cx);
      }
      Step::At(x, y) | Step::MenuAt(x, y) => {
        let point = gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
        press(window, point, matches!(step, Step::MenuAt(..)), cx);
      }
    }
    Ok(())
  })
  .unwrap()
}

/// Opens a fresh app on a scratch folder, does the steps and saves the picture.
fn capture(out: &Path, name: &str, start: Start, steps: &[Step]) -> Result<(), String> {
  // A short folder outside the user's own temporary folder, so paths in notices tell nothing about the computer.
  let scratch = tempfile::tempdir_in("/tmp").unwrap();
  let root = scratch.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root.join("data"));
  std::env::set_var("HOME", &root);
  // Tool folders named by the environment, as `cargo test` does, would lead back to the user's own home.
  for (variable, folder) in [("CARGO_HOME", "cargo"), ("RUSTUP_HOME", "rustup"), ("GOPATH", "go")] {
    std::env::set_var(variable, root.join(folder));
  }
  std::env::remove_var("GOBIN");
  // Only the system's own programs are found, so no page lists a tool installed under the user's home folder.
  let programs = root.join("bin");
  fs::create_dir_all(&programs).unwrap();
  let xcrun = programs.join("xcrun");
  fs::write(&xcrun, include_str!("fixtures/capture_xcrun.sh")).unwrap();
  Command::new("/bin/chmod").arg("+x").arg(&xcrun).status().expect("make the stand-in executable");
  std::env::set_var("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", programs.display()));
  std::env::set_var("ANDROID_HOME", root.join("android"));
  seed(&root, start);
  // Terminals run a stand-in shell, and `login` stays quiet, so nothing about this computer is printed in them.
  let shell = root.join("zsh");
  fs::write(&shell, include_str!("fixtures/capture_shell.sh")).unwrap();
  Command::new("chmod").arg("+x").arg(&shell).status().expect("make the shell executable");
  fs::write(root.join(".hushlogin"), "").unwrap();
  std::env::set_var("SHELL", &shell);
  let mut cx =
    HeadlessAppContext::with_platform(gpui_platform::current_text_system(), Arc::new(ws_ui::Assets), gpui_platform::current_headless_renderer);
  cx.allow_parking();
  cx.update(|cx| {
    gpui_kit::init(cx);
    bind_keys(cx);
    ws_ui::use_extensions(ws_app::extensions(), cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  cx.run_until_parked();
  let window = cx.update(|cx| cx.windows()[0]);
  settle(&mut cx, window);
  let mut failed = None;
  for step in steps {
    if let Err(error) = run_step(&mut cx, window, *step) {
      failed = Some(error);
      break;
    }
    settle(&mut cx, window);
    if matches!(step, Step::Wait) {
      for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(500));
        settle(&mut cx, window);
      }
    }
  }
  if std::env::var_os("SCREENS_IDS").is_some() {
    println!("IDS {name}: {}", ids(&mut cx, window).join(" "));
  }
  match failed {
    Some(error) => Err(error),
    None => {
      cx.capture_screenshot(window).map_err(|error| error.to_string())?.save(out.join(format!("{name}.png"))).map_err(|error| error.to_string())
    }
  }
}

mod scenarios;

/// Captures every screen of the catalog and lists the ones that could not be reached.
#[test]
#[ignore = "writes images; run by hand"]
fn capture_screens() {
  let out = PathBuf::from(std::env::var_os("SCREENS_OUT").expect("set SCREENS_OUT to the folder for the images"));
  fs::create_dir_all(&out).unwrap();
  let only = std::env::var("SCREENS_ONLY").ok();
  let mut done = Vec::new();
  let mut failures = Vec::new();
  for (group, title, start, steps) in scenarios::all() {
    let name = format!("{group} {title}").to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    if only.as_ref().is_some_and(|only| !only.split(',').any(|part| name.contains(part))) {
      continue;
    }
    let result = std::panic::catch_unwind(|| capture(&out, &name, start, &steps)).unwrap_or_else(|_| Err("panicked".into()));
    match result {
      Ok(()) => done.push(serde_json::json!({ "group": group, "title": title, "file": format!("{name}.png") })),
      Err(error) => failures.push(format!("{name}: {error}")),
    }
  }
  fs::write(out.join("manifest.js"), format!("window.SCREENS = {};\n", serde_json::Value::Array(done.clone()))).unwrap();
  println!("captured {} screens, {} failed", done.len(), failures.len());
  for failure in failures {
    println!("FAILED {failure}");
  }
}
