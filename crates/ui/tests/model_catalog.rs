//! Reading the model lists the assistants give.

// The module is shared with the library, which uses more of it than this test does.
#[allow(dead_code)]
#[path = "../src/model_catalog.rs"]
mod model_catalog;

use model_catalog::{parse, Format};

/// The response line is found among the others, its own "default" is left out and earlier models are marked.
#[test]
fn a_claude_response_lists_its_models() {
  let models = parse(Format::Claude, include_str!("fixtures/claude_models.jsonl"));
  let names: Vec<_> = models.iter().map(|model| (model.name.as_str(), model.title.as_str(), model.more)).collect();
  assert_eq!(names, [("opus", "Opus 9", false), ("claude-old", "Old", true)]);
  assert_eq!(models[0].efforts, ["low", "max"]);
  assert!(parse(Format::Claude, "not json").is_empty());
}

/// Hidden models and names that are not one word of a command are left out.
#[test]
fn a_codex_catalog_lists_what_its_picker_lists() {
  let models = parse(Format::Codex, include_str!("fixtures/codex_models.json"));
  assert_eq!(models.len(), 1);
  assert_eq!((models[0].name.as_str(), models[0].efforts.clone()), ("gpt-test", vec!["low".to_string(), "ultra".to_string()]));
}
