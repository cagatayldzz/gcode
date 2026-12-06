//! The code of an extension. A script is [Rhai](https://rhai.rs) source that the app runs in a sandbox: it has no files, no network, no
//! processes and no access to the interface. It is a pair of functions over a state that the app keeps for it:
//!
//! ```text
//!   update(state, event) -> state     what happens when something happens (shown, clicked, typed)
//!   view(state)          -> view      what to show, as plain elements (see `view.rs`)
//! ```
//!
//! The only things it can reach are the functions the app registers for it, and only the ones its manifest asks for in `permissions`.

use crate::{Manifest, View};
use rhai::{serde::from_dynamic, serde::to_dynamic, Dynamic, Engine, EvalAltResult, Position, Scope, AST};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// The most operations one call may run, so that a loop that never ends only stops that call.
const MAX_OPERATIONS: u64 = 5_000_000;

/// What the app lends a script, answering for the open project.
pub trait Host: Send + Sync {
  /// The open project's repository: `{"provider", "owner", "name", "url", "path"}` (`path` is what its API paths start with), or `None`.
  fn repository(&self) -> Option<Value>;

  /// A request to the open project's repository on its service, authenticated by the account the user connected. `path` is relative to
  /// the repository (the host refuses any other). The script never sees the token.
  fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String>;

  /// List the available Apple simulator devices without giving scripts process access.
  fn simulator_devices(&self) -> Result<Value, String> {
    Err("Simulator devices are not available in this host.".into())
  }

  /// Start a selected simulator using a host-validated device identifier.
  fn open_simulator(&self, _id: &str) -> Result<(), String> {
    Err("Simulator devices are not available in this host.".into())
  }

  /// List Android virtual devices without exposing process execution to scripts.
  fn android_devices(&self) -> Result<Value, String> {
    Err("Android emulators are not available in this host.".into())
  }

  /// Open a host-validated Android virtual device.
  fn open_android_emulator(&self, _name: &str) -> Result<(), String> {
    Err("Android emulators are not available in this host.".into())
  }

  /// Prepare the interactive Android SDK installer before the workspace presents it.
  fn setup_android_emulator(&self) -> Result<(), String> {
    Err("Android setup is not available in this host.".into())
  }
}

/// Something a script asked the app to do; done once its call has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
  /// Shows a short message.
  Notify(String),
  /// Opens an `https` address in the browser.
  OpenUrl(String),
  /// Starts the prepared Android SDK installer in the workspace.
  AndroidSetup,
}

/// A script that is ready to run.
pub struct Script {
  engine: Engine,
  ast: AST,
  effects: Arc<Mutex<Vec<Effect>>>,
}

/// What an `update` returns.
pub struct Update {
  pub state: Value,
  pub effects: Vec<Effect>,
}

/// Turn a host diagnostic into a Rhai error that reaches the running extension.
fn failure(message: impl Into<String>) -> Box<EvalAltResult> {
  Box::new(EvalAltResult::ErrorRuntime(message.into().into(), Position::NONE))
}

impl Script {
  /// Compiles `source` for the extension `manifest`, with the functions its permissions allow.
  pub fn load(manifest: &Manifest, source: &str, host: Arc<dyn Host>) -> Result<Script, String> {
    let mut engine = Engine::new();
    engine.set_max_operations(MAX_OPERATIONS);
    engine.set_max_call_levels(48);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(400_000);
    engine.set_max_array_size(20_000);
    engine.set_max_map_size(20_000);
    engine.disable_symbol("eval");
    let effects: Arc<Mutex<Vec<Effect>>> = Arc::default();

    let list = effects.clone();
    engine.register_fn("notify", move |message: &str| {
      list.lock().unwrap_or_else(|e| e.into_inner()).push(Effect::Notify(message.chars().take(300).collect()))
    });
    let list = effects.clone();
    engine.register_fn("open_url", move |url: &str| {
      if url.starts_with("https://") {
        list.lock().unwrap_or_else(|e| e.into_inner()).push(Effect::OpenUrl(url.to_string()));
      }
    });
    engine.register_fn("ago", |timestamp: &str| crate::time::ago(timestamp));

    // Expose the narrow device listing only to packages that request simulator access.
    if manifest.allows("simulator") {
      let simulator = host.clone();
      engine.register_fn("simulator_devices", move || -> Result<Dynamic, Box<EvalAltResult>> {
        simulator.simulator_devices().map_err(failure).and_then(to_dynamic)
      });
      let simulator = host.clone();
      engine.register_fn("open_simulator", move |id: &str| -> Result<(), Box<EvalAltResult>> { simulator.open_simulator(id).map_err(failure) });
      let simulator = host.clone();
      engine.register_fn("android_devices", move || -> Result<Dynamic, Box<EvalAltResult>> {
        simulator.android_devices().map_err(failure).and_then(to_dynamic)
      });
      let simulator = host.clone();
      engine.register_fn("open_android_emulator", move |name: &str| -> Result<(), Box<EvalAltResult>> {
        simulator.open_android_emulator(name).map_err(failure)
      });
      let simulator = host.clone();
      let list = effects.clone();
      // Only a permitted host call can queue this fixed installer, and preparation must succeed first.
      engine.register_fn("setup_android_emulator", move || -> Result<(), Box<EvalAltResult>> {
        simulator.setup_android_emulator().map_err(failure)?;
        list.lock().unwrap_or_else(|e| e.into_inner()).push(Effect::AndroidSetup);
        Ok(())
      });
    }

    if manifest.allows("repository") {
      let repository = host.clone();
      engine.register_fn("repository", move || -> Result<Dynamic, Box<EvalAltResult>> {
        match repository.repository() {
          Some(value) => to_dynamic(value),
          None => Ok(Dynamic::UNIT),
        }
      });
      let requester = host.clone();
      engine.register_fn("request", move |method: &str, path: &str| -> Result<Dynamic, Box<EvalAltResult>> {
        requester.request(method, path, None).map_err(failure).and_then(to_dynamic)
      });
      let requester = host;
      engine.register_fn("request", move |method: &str, path: &str, body: Dynamic| -> Result<Dynamic, Box<EvalAltResult>> {
        let body: Value = from_dynamic(&body)?;
        requester.request(method, path, Some(body)).map_err(failure).and_then(to_dynamic)
      });
    }

    let ast = engine.compile(source).map_err(|error| format!("{} could not be read: {error}", manifest.name))?;
    Ok(Script { engine, ast, effects })
  }

  /// Invoke an extension entry point and decode its result into host data.
  fn call(&self, name: &str, arguments: impl rhai::FuncArgs) -> Result<Value, String> {
    let result: Dynamic = self.engine.call_fn(&mut Scope::new(), &self.ast, name, arguments).map_err(|error| describe(&error))?;
    from_dynamic(&result).map_err(|error| error.to_string())
  }

  /// The first state of the script: what `init()` returns, or an empty state when it has no `init`.
  pub fn init(&self) -> Result<Value, String> {
    if self.ast.iter_functions().any(|function| function.name == "init") {
      self.call("init", ())
    } else {
      Ok(json!({}))
    }
  }

  /// Runs `update(state, event)`. The state it returns replaces `state`.
  pub fn update(&self, state: &Value, event: &Value) -> Result<Update, String> {
    self.effects.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let result = self.call("update", (to_dynamic(state).map_err(|e| e.to_string())?, to_dynamic(event).map_err(|e| e.to_string())?));
    let effects = std::mem::take(&mut *self.effects.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(Update { state: result?, effects })
  }

  /// Runs `view(state)` and reads what it returns.
  pub fn view(&self, state: &Value) -> Result<View, String> {
    let value = self.call("view", (to_dynamic(state).map_err(|e| e.to_string())?,))?;
    View::parse(&value)
  }
}

/// A message for the user from a script's failure: what the script threw, or what went wrong in it.
fn describe(error: &EvalAltResult) -> String {
  match error {
    EvalAltResult::ErrorRuntime(value, _) => value.to_string(),
    EvalAltResult::ErrorTooManyOperations(_) => "The extension took too long.".into(),
    EvalAltResult::ErrorInFunctionCall(_, _, inner, _) => describe(inner),
    other => other.to_string(),
  }
}
