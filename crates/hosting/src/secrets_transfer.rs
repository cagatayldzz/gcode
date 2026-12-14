//! Moving secrets between machines: a `.env` file for the text values, or a JSON bundle that also carries files. Both hold the
//! contents in plain text, so the caller warns before writing one; [`crate::secrets_vault`] seals a bundle under a password.

use crate::{
  accounts::{KeychainStore, TokenStore},
  secrets::{Kind, Secrets, NAMESPACE},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};

/// The content of a secret that travels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
  /// A single-line value.
  Text(String),
  /// A file with the name its private copy gets.
  File { file_name: String, bytes: Vec<u8> },
}

/// One secret read from the Keychain for export, or read from a file for import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Portable {
  pub name: String,
  /// The group it is listed under; empty for none.
  pub category: String,
  /// What it is for; empty for none. Only a bundle carries it, a `.env` file has no place for it.
  pub description: String,
  pub content: Content,
}

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
  /// Secrets that were not stored before.
  pub added: usize,
  /// Secrets whose value was replaced.
  pub replaced: usize,
  /// Secrets that were left out, each with the reason.
  pub skipped: Vec<String>,
}

/// Unquotes the value of a `.env` line. Double quotes understand `\\` and `\"`; single quotes are literal; an unquoted value ends at
/// ` #`.
fn parse_value(raw: &str) -> String {
  let raw = raw.trim();
  if let Some(inner) = raw.strip_prefix('"') {
    let mut value = String::new();
    let mut escaped = false;
    for character in inner.chars() {
      match (escaped, character) {
        (true, other) => {
          value.push(other);
          escaped = false;
        }
        (false, '\\') => escaped = true,
        (false, '"') => break,
        (false, other) => value.push(other),
      }
    }
    return value;
  }
  if let Some(inner) = raw.strip_prefix('\'') {
    return inner.split('\'').next().unwrap_or_default().to_owned();
  }
  raw.split(" #").next().unwrap_or_default().trim().to_owned()
}

/// Reads `NAME=value` lines. `# [group]` starts a category; other comments and blank lines are ignored.
fn parse_env(text: &str) -> Vec<Portable> {
  let mut category = String::new();
  let mut items = Vec::new();
  for line in text.lines() {
    let line = line.trim();
    if let Some(comment) = line.strip_prefix('#') {
      // A bracketed comment is the heading that `to_env` writes before each group.
      let comment = comment.trim();
      if let Some(group) = comment.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        category = group.trim().to_owned();
      }
      continue;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let Some((name, value)) = line.split_once('=') else { continue };
    let content = Content::Text(parse_value(value));
    items.push(Portable { name: name.trim().to_owned(), category: category.clone(), description: String::new(), content });
  }
  items
}

/// Reads a bundle written by [`to_bundle`].
fn parse_bundle(text: &str) -> Result<Vec<Portable>, String> {
  let value: Value = serde_json::from_str(text).map_err(|error| format!("The file is not a valid bundle: {error}"))?;
  let list = value.get("secrets").and_then(Value::as_array).ok_or("The file is not a bundle of secrets.")?;
  let mut items = Vec::new();
  for entry in list {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let content = match entry.get("data").and_then(Value::as_str) {
      Some(data) => {
        Content::File { file_name: text("file"), bytes: STANDARD.decode(data).map_err(|_| format!("The content of {} is not valid.", text("name")))? }
      }
      None => Content::Text(text("value")),
    };
    items.push(Portable { name: text("name"), category: text("category"), description: text("description"), content });
  }
  Ok(items)
}

/// Reads the secrets of an import file: a bundle when it starts with `{`, otherwise a `.env` file.
pub fn parse(text: &str) -> Result<Vec<Portable>, String> {
  // A sealed export also starts with `{`; say what it needs instead of calling it a broken bundle.
  if crate::secrets_vault::is_sealed(text) {
    return Err("The file is encrypted; its password is needed.".into());
  }
  let items = if text.trim_start().starts_with('{') { parse_bundle(text)? } else { parse_env(text) };
  if items.is_empty() {
    return Err("The file holds no secrets.".into());
  }
  Ok(items)
}

/// Writes the text secrets as a `.env` file, one `# [group]` heading per category, and says how many files were left out.
pub fn to_env(items: &[Portable]) -> (String, usize) {
  let mut categories: Vec<&str> = Vec::new();
  for item in items {
    if !item.category.is_empty() && !categories.contains(&item.category.as_str()) {
      categories.push(&item.category);
    }
  }
  // Secrets without a category come first, before any heading, so reading them back puts them in no category.
  let mut groups = vec![""];
  groups.extend(categories);
  let mut out = String::new();
  let mut files = 0;
  for group in groups {
    let mut wrote_heading = group.is_empty();
    for item in items.iter().filter(|item| item.category == group) {
      let Content::Text(value) = &item.content else {
        files += 1;
        continue;
      };
      if !wrote_heading {
        if !out.is_empty() {
          out.push('\n');
        }
        out.push_str(&format!("# [{group}]\n"));
        wrote_heading = true;
      }
      out.push_str(&format!("{}=\"{}\"\n", item.name, value.replace('\\', "\\\\").replace('"', "\\\"")));
    }
  }
  (out, files)
}

/// Writes every secret, files included, as a JSON bundle.
pub fn to_bundle(items: &[Portable]) -> String {
  let list: Vec<Value> = items
    .iter()
    .map(|item| {
      let mut entry = match &item.content {
        Content::Text(value) => json!({ "name": item.name, "category": item.category, "value": value }),
        Content::File { file_name, bytes } => {
          json!({ "name": item.name, "category": item.category, "file": file_name, "data": STANDARD.encode(bytes) })
        }
      };
      if !item.description.is_empty() {
        entry["description"] = json!(item.description);
      }
      entry
    })
    .collect();
  serde_json::to_string_pretty(&json!({ "version": 1, "secrets": list })).unwrap_or_default()
}

impl Secrets {
  /// Reads the named secrets from the Keychain for export; a secret whose content is missing is left out.
  pub fn export(&self, names: &[String]) -> Vec<Portable> {
    self.export_in(&KeychainStore::new(Some(NAMESPACE.into())), names)
  }

  /// [`Secrets::export`] with the store chosen by the caller, for tests.
  pub fn export_in(&self, store: &dyn TokenStore, names: &[String]) -> Vec<Portable> {
    self
      .items
      .iter()
      .filter(|item| names.contains(&item.name))
      .filter_map(|item| {
        let content = match &item.kind {
          Kind::Text => Content::Text(self.text_in(store, item)?),
          Kind::File { file_name } => Content::File { file_name: file_name.clone(), bytes: self.file_bytes_in(store, &item.name)? },
        };
        Some(Portable { name: item.name.clone(), category: item.category.clone(), description: item.description.clone(), content })
      })
      .collect()
  }

  /// How many of `items` have the name of a stored secret.
  pub fn conflicts(&self, items: &[Portable]) -> usize {
    items.iter().filter(|item| self.items.iter().any(|stored| stored.name == item.name)).count()
  }

  /// Stores `items` in the Keychain; a name that exists is replaced only when `replace` is set.
  pub fn import(&mut self, items: &[Portable], replace: bool) -> ImportReport {
    self.import_in(&KeychainStore::new(Some(NAMESPACE.into())), items, replace)
  }

  /// [`Secrets::import`] with the store chosen by the caller, for tests.
  pub fn import_in(&mut self, store: &dyn TokenStore, items: &[Portable], replace: bool) -> ImportReport {
    let mut report = ImportReport::default();
    for item in items {
      let exists = self.items.iter().any(|stored| stored.name == item.name);
      if exists && !replace {
        report.skipped.push(format!("{}: already exists", item.name));
        continue;
      }
      let result = match &item.content {
        Content::Text(value) => self.set_in(store, &item.name, &item.category, value),
        Content::File { file_name, bytes } => self.set_bytes_in(store, &item.name, &item.category, file_name, bytes),
      };
      // An import that says nothing about the secret leaves the stored description.
      let result = result.and_then(|()| match item.description.as_str() {
        "" => Ok(()),
        description => self.set_description(&item.name, description),
      });
      match (result, exists) {
        (Ok(()), true) => report.replaced += 1,
        (Ok(()), false) => report.added += 1,
        (Err(reason), _) => report.skipped.push(format!("{}: {reason}", item.name)),
      }
    }
    report
  }
}
