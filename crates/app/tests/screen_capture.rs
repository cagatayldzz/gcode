//! Draws the real windows and dialogs headlessly on the GPU and saves each as a PNG, so the screen catalog shows the app exactly as
//! it renders. Every screen starts from a fresh scratch folder with a sample project, so no picture shows the user's own data.
//! Run by hand: `SCREENS_OUT=<folder> cargo test -p ws-app --test screen_capture -- --ignored --nocapture`.
//! `SCREENS_ONLY=<text>` limits the run to matching names and `SCREENS_IDS=1` prints the element ids of each screen.

use gpui_kit::{test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _}, AnyWindowHandle, App, ElementId, HeadlessAppContext, KeyBinding, KeyBindingContextPredicate};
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
  /// Presses one key.
  Key(&'static str),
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
  let preferences = Preferences {
    welcome_shown: start != Start::Welcome,
    theme: ThemeChoice::Dark,
    palette: PaletteChoice::default(),
    sidebar_width: Some(305),
    check_updates: false,
    ..Default::default()
  };
  preferences.save(&data.join("preferences.json")).unwrap();
  if start != Start::Full {
    return;
  }
  let project = root.join("storefront");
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
  trust.trust(&project);
  trust.save(&data.join("trust.json")).unwrap();
  for (title, reply, changed) in [
    ("Fix cart total rounding", "The total added floating-point prices. It now adds whole cents and converts once at the end.", true),
    ("Explain the start script", "`bun run dev` starts Vite on port 5173.", false),
  ] {
    let mut conversation = ws_conversation::Conversation::new(project.clone(), project.clone(), "claude");
    conversation.title = title.into();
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
    ];
    ws_conversation::save(&data.join("conversations"), &conversation).unwrap();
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
      Step::Click(id) | Step::Menu(id) => {
        let wanted = ElementId::from(gpui_kit::SharedString::from(id));
        let point = window
          .elements()
          .into_iter()
          .find(|element| element.path().last() == Some(&wanted) || element.path().last().is_some_and(|last| last.to_string().ends_with(id)))
          .ok_or_else(|| format!("no element {id}"))?
          .bounds()
          .center();
        let button = if matches!(step, Step::Menu(_)) { gpui_kit::MouseButton::Right } else { gpui_kit::MouseButton::Left };
        window.pointer_move(point, None, cx);
        window.pointer_down(point, button, cx);
        window.pointer_up(point, button, cx);
      }
    }
    Ok(())
  })
  .unwrap()
}

/// Opens a fresh app on a scratch folder, does the steps and saves the picture.
fn capture(out: &Path, name: &str, start: Start, steps: &[Step]) -> Result<(), String> {
  let scratch = tempfile::tempdir().unwrap();
  let root = scratch.path().canonicalize().unwrap();
  std::env::set_var(ws_product::env_name("DATA_DIR"), root.join("data"));
  std::env::set_var("HOME", &root);
  std::env::set_var("ANDROID_HOME", root.join("android"));
  seed(&root, start);
  let mut cx = HeadlessAppContext::with_platform(
    gpui_platform::current_text_system(),
    Arc::new(ws_ui::Assets),
    gpui_platform::current_headless_renderer,
  );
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
  cx.update_window(window, |_, window, _| window.resize(gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)))).unwrap();
  settle(&mut cx, window);
  let mut failed = None;
  for step in steps {
    if let Err(error) = run_step(&mut cx, window, *step) {
      failed = Some(error);
      break;
    }
    settle(&mut cx, window);
  }
  if std::env::var_os("SCREENS_IDS").is_some() {
    println!("IDS {name}: {}", ids(&mut cx, window).join(" "));
  }
  match failed {
    Some(error) => Err(error),
    None => cx.capture_screenshot(window).map_err(|error| error.to_string())?.save(out.join(format!("{name}.png"))).map_err(|error| error.to_string()),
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
