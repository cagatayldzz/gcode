//! The models each installed assistant says it has. The lists are read from the programs themselves, so a new model shows without a
//! change of the app; until they are read, the built-in list of `assets/assistants.json` stands in.

use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
  },
};

/// How an assistant is asked for its models and how its answer reads.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
  /// Answers an `initialize` request on its standard input with a JSON line.
  Claude,
  /// Prints its catalog as one JSON document.
  Codex,
}

/// The request that makes a `Claude` program list its models, without sending anything to a model.
pub(crate) const CLAUDE_REQUEST: &str = "{\"type\":\"control_request\",\"request_id\":\"models\",\"request\":{\"subtype\":\"initialize\"}}\n";

/// One model as its program describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
  /// The value the program is given to use the model.
  pub name: String,
  /// What the program calls it.
  pub title: String,
  /// The reasoning levels it takes, as the program names them.
  pub efforts: Vec<String>,
  /// The program lists it among the further ones, mostly earlier models.
  pub more: bool,
}

/// What is known about the installed assistants.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Catalog {
  /// The models of each assistant, by its id.
  pub models: BTreeMap<String, Vec<Found>>,
  /// The assistants whose program is not installed.
  pub missing: BTreeSet<String>,
}

/// The catalog of the running app. It is process-wide, like the programs it describes.
static CURRENT: Mutex<Option<Catalog>> = Mutex::new(None);

/// How many times the catalog was replaced, so that what is derived from it knows when to be rebuilt.
static REVISION: AtomicU64 = AtomicU64::new(0);

/// The number of the current catalog.
pub(crate) fn revision() -> u64 {
  REVISION.load(Ordering::Acquire)
}

/// The catalog as far as it is known.
pub(crate) fn current() -> Catalog {
  CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone().unwrap_or_default()
}

/// Replaces the catalog.
pub(crate) fn publish(catalog: Catalog) {
  *CURRENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(catalog);
  // Counted after the replacement, so that nothing built from the old catalog carries the new number.
  REVISION.fetch_add(1, Ordering::Release);
}

/// A name that can be a word of a command: the answer of a program is not trusted to be one.
fn usable(name: &str) -> bool {
  !name.is_empty() && !name.starts_with('-') && name.chars().all(|one| one.is_ascii_alphanumeric() || "._:/-[]".contains(one))
}

/// The models in a program's answer; empty when it cannot be read.
pub(crate) fn parse(format: Format, output: &str) -> Vec<Found> {
  let models = match format {
    Format::Claude => claude(output),
    Format::Codex => codex(output),
  };
  models.into_iter().filter(|model| usable(&model.name) && model.efforts.iter().all(|effort| usable(effort))).collect()
}

/// The models of the response line among the lines a `Claude` program writes.
fn claude(output: &str) -> Vec<Found> {
  /// One entry of the response.
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Model {
    value: String,
    display_name: String,
    #[serde(default)]
    overflow: bool,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
  }
  let listed = output.lines().find_map(|line| {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let models = value.pointer("/response/response/models")?.clone();
    serde_json::from_value::<Vec<Model>>(models).ok()
  });
  listed
    .unwrap_or_default()
    .into_iter()
    // Its own "default" is the card's "Default" row.
    .filter(|model| model.value != "default")
    .map(|model| Found { name: model.value, title: model.display_name, efforts: model.supported_effort_levels, more: model.overflow })
    .collect()
}

/// The models of a `Codex` catalog that its own picker lists, in its order.
fn codex(output: &str) -> Vec<Found> {
  /// The whole document.
  #[derive(Deserialize)]
  struct Document {
    models: Vec<Model>,
  }
  /// One entry of it.
  #[derive(Deserialize)]
  struct Model {
    slug: String,
    display_name: String,
    #[serde(default)]
    visibility: String,
    #[serde(default)]
    supported_reasoning_levels: Vec<Level>,
  }
  /// One reasoning level of a model.
  #[derive(Deserialize)]
  struct Level {
    effort: String,
  }
  let Ok(document) = serde_json::from_str::<Document>(output) else { return Vec::new() };
  document
    .models
    .into_iter()
    .filter(|model| model.visibility == "list")
    .map(|model| Found {
      name: model.slug,
      title: model.display_name,
      efforts: model.supported_reasoning_levels.into_iter().map(|level| level.effort).collect(),
      more: false,
    })
    .collect()
}
