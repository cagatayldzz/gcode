//! What a phone picks for a new conversation: how it is read and when it is refused.

use serde_json::json;
use ws_remote::{Method, StartAccount, StartAssistant, StartChoice, StartMode, StartModel, StartOptions, StartPart, StartRefusal};

/// One assistant with a model that takes only one of its two levels.
fn options() -> StartOptions {
  let mode = |name: &str, disabled: Option<&str>| StartMode {
    name: name.into(),
    title: name.into(),
    description: String::new(),
    disabled: disabled.map(Into::into),
  };
  let assistant = StartAssistant {
    id: "one".into(),
    name: "One".into(),
    disabled: None,
    accounts: vec![StartAccount { id: String::new(), name: "Own".into() }],
    models: vec![StartModel { name: "Small".into(), title: "Small".into(), levels: vec!["Low".into()] }],
    efforts: vec!["Low".into(), "High".into()],
    modes: vec![mode("Ask", None), mode("Full", Some("Not yet"))],
    defaults: StartChoice { assistant: "one".into(), ..Default::default() },
  };
  StartOptions { blocked: None, assistant: Some("one".into()), assistants: vec![assistant] }
}

/// A level the picked model does not take is stale; without a model every level of the assistant is taken.
#[test]
fn a_choice_has_to_be_offered_as_it_is_written() {
  let options = options();
  let choice = StartChoice { assistant: "one".into(), effort: Some("High".into()), mode: Some("Ask".into()), ..Default::default() };
  assert_eq!(options.check(&choice), Ok(()));
  let small = StartChoice { model: Some("Small".into()), ..choice.clone() };
  assert_eq!(options.check(&small), Err(StartRefusal::Stale(StartPart::Effort)));
  let lower = StartChoice { model: Some("small".into()), ..choice.clone() };
  assert_eq!(options.check(&lower), Err(StartRefusal::Stale(StartPart::Model)));
  let full = StartChoice { mode: Some("Full".into()), ..choice };
  assert_eq!(options.check(&full), Err(StartRefusal::Disabled("Not yet".into())));
}

/// A project that may not be started in refuses whatever was picked.
#[test]
fn a_blocked_project_refuses_every_choice() {
  let options = StartOptions { blocked: Some("Trust it".into()), ..options() };
  let choice = StartChoice { assistant: "one".into(), ..Default::default() };
  assert_eq!(options.check(&choice), Err(StartRefusal::Disabled("Trust it".into())));
}

/// An older phone sends no choice; a newer one names every part it showed.
#[test]
fn a_start_is_read_with_and_without_a_choice() {
  let read = |value| serde_json::from_value::<Method>(value).unwrap();
  let plain = read(json!({ "method": "start", "project": "/p", "text": "Go" }));
  assert_eq!(plain, Method::Start { project: "/p".into(), text: "Go".into(), choice: None });
  let picked = read(json!({ "method": "start", "project": "/p", "text": "Go", "choice": { "assistant": "one", "effort": "Low" } }));
  let choice = StartChoice { assistant: "one".into(), effort: Some("Low".into()), ..Default::default() };
  assert_eq!(picked, Method::Start { project: "/p".into(), text: "Go".into(), choice: Some(choice) });
  assert_eq!(read(json!({ "method": "start_options", "project": "/p" })), Method::StartOptions { project: "/p".into() });
}
