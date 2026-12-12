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

  /// The document the script saved for the open project, or `None` when it saved nothing yet.
  fn load_data(&self) -> Result<Option<Value>, String> {
    Err("This extension cannot keep data here.".into())
  }

  /// Replaces the document the script keeps for the open project.
  fn save_data(&self, _: Value) -> Result<(), String> {
    Err("This extension cannot keep data here.".into())
  }
}

/// Something a script asked the app to do; done once its call has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
  /// Shows a short message.
  Notify(String),
  /// Opens an `https` address in the browser.
  OpenUrl(String),
  /// Opens Settings on the Accounts page, where the user connects an account or gives its token more permissions.
  OpenAccounts,
  /// Requests a presentation effect from the extension’s bundled companion.
  Native(String),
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

/// Registers fixed native functions for trusted, bundled extension companions.
pub struct Bindings<'a> {
  engine: &'a mut Engine,
  effects: Arc<Mutex<Vec<Effect>>>,
}

impl Bindings<'_> {
  /// Register a read-only query that takes no script arguments.
  pub fn query(&mut self, name: &str, call: impl Fn() -> Result<Value, String> + Send + Sync + 'static) {
    self.engine.register_fn(name, move || -> Result<Dynamic, Box<EvalAltResult>> { call().map_err(failure).and_then(to_dynamic) });
  }

  /// Register a command whose single string argument must be validated by the companion.
  pub fn command(&mut self, name: &str, call: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static) {
    self.engine.register_fn(name, move |argument: &str| -> Result<(), Box<EvalAltResult>> { call(argument).map_err(failure) });
  }

  /// Register a command that prepares and queues a fixed presentation effect.
  pub fn present(&mut self, name: &str, effect: &'static str, prepare: impl Fn() -> Result<(), String> + Send + Sync + 'static) {
    let list = self.effects.clone();
    self.engine.register_fn(name, move || -> Result<(), Box<EvalAltResult>> {
      prepare().map_err(failure)?;
      list.lock().unwrap_or_else(|error| error.into_inner()).push(Effect::Native(effect.into()));
      Ok(())
    });
  }
}

impl Script {
  /// Compiles `source` for the extension `manifest`, with the functions its permissions allow.
  pub fn load(manifest: &Manifest, source: &str, host: Arc<dyn Host>) -> Result<Script, String> {
    Self::load_with(manifest, source, host, |_| {})
  }

  /// Compile a script after letting the host install its matched, trusted companion bindings.
  pub fn load_with(manifest: &Manifest, source: &str, host: Arc<dyn Host>, register: impl FnOnce(&mut Bindings<'_>)) -> Result<Script, String> {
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
    // A script cannot reach the interface, so it only asks; the window decides what opening the accounts looks like.
    let list = effects.clone();
    engine.register_fn("open_accounts", move || list.lock().unwrap_or_else(|e| e.into_inner()).push(Effect::OpenAccounts));
    engine.register_fn("ago", |timestamp: &str| crate::time::ago(timestamp));
    // A script has no clock of its own: it asks for the time as seconds, and words how long ago a time was.
    engine.register_fn("now", || crate::time::now() as i64);
    engine.register_fn("age", |seconds: i64| crate::time::ago_at(seconds.max(0) as u64));

    register(&mut Bindings { engine: &mut engine, effects: effects.clone() });

    // The `storage` permission gives a script one document per project, which the app keeps in its data folder.
    if manifest.allows("storage") {
      let reader = host.clone();
      engine.register_fn("load_data", move || -> Result<Dynamic, Box<EvalAltResult>> {
        match reader.load_data().map_err(failure)? {
          Some(value) => to_dynamic(value),
          None => Ok(Dynamic::UNIT),
        }
      });
      let writer = host.clone();
      engine.register_fn("save_data", move |value: Dynamic| -> Result<(), Box<EvalAltResult>> {
        let value: Value = from_dynamic(&value)?;
        writer.save_data(value).map_err(failure)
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
