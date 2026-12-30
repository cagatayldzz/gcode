//! The backup archive: one file that holds everything worth carrying to another machine, split into independent sections so a restore
//! can take some of them. This module is the container only (the manifest, the hashes, reading and writing); what goes into each
//! section is decided by [`crate::backup_data`] and, for the secrets, by the hosting crate.
//!
//! The file is a JSON object: a `manifest` (format version, app version, time, profiles, and for every section its size and SHA-256)
//! and `sections`, a map from a section name to its content. A section that is a JSON object or list (settings, projects) stands in
//! the file as JSON, so the file can be read by a person; any other text stands as a string. In memory every section is text, and its
//! size and hash are those of that text. Keys and sections that a newer build added are kept when a file is read and written again.

use serde_json::{json, Map, Value};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, io, path::Path};

/// The format this build writes; a file of a newer one is refused instead of half read. Format 1 wrote every section as a string; format 2 writes JSON sections as JSON. Both are read.
pub const FORMAT_VERSION: u64 = 2;

/// The largest archive a reader accepts, in bytes. The file is plain text with no compression, so the limit is also the most memory
/// a crafted file can make a reader use.
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// The most sections an archive may list; real ones hold a few per profile.
pub const MAX_SECTIONS: usize = 512;

/// The most notes a manifest may carry.
pub const MAX_NOTES: usize = 64;

/// The longest name of a section.
const MAX_NAME_CHARS: usize = 100;

/// The key of the manifest in the file.
const MANIFEST_KEY: &str = "manifest";

/// The key of the section texts in the file.
const SECTIONS_KEY: &str = "sections";

/// The section that holds the sealed secrets.
pub const SECRETS_SECTION: &str = "secrets";

/// What the manifest says about one section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionInfo {
  /// The name of the section, `kind` or `kind/profile`.
  pub name: String,
  /// The length of its text in bytes.
  pub size: u64,
  /// The SHA-256 of its text, in lower-case hexadecimal.
  pub sha256: String,
}

/// A profile as the archive records it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileEntry {
  pub id: String,
  pub name: String,
}

/// The table of contents of an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
  /// The format the file was written in.
  pub format_version: u64,
  /// The version of the app that wrote it.
  pub app_version: String,
  /// When it was written, in seconds since the Unix epoch.
  pub created: u64,
  /// The profiles whose data is in the archive.
  pub profiles: Vec<ProfileEntry>,
  /// Whether the sealed secrets are part of it.
  pub secrets_included: bool,
  /// What the reader should know: what was left out and why. Never a name or a value of a secret.
  pub notes: Vec<String>,
  /// The sections, with the size and hash of each.
  pub sections: Vec<SectionInfo>,
  /// Keys of the manifest that this build does not know, kept so that writing the file again loses nothing.
  pub unknown: Map<String, Value>,
}

/// An archive in memory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Archive {
  pub manifest: Manifest,
  /// The text of each section by name.
  sections: BTreeMap<String, String>,
  /// Top-level keys of the file that this build does not know.
  unknown: Map<String, Value>,
}

/// What checking an archive found.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Verification {
  /// Everything that is wrong; empty when the archive is intact.
  pub problems: Vec<String>,
  /// The sections whose text is missing, changed or damaged; a restore can still take the others (see [`Verification::intact`]).
  pub damaged: Vec<String>,
  /// The listed sections that match their size and hash.
  pub intact: Vec<String>,
  /// Sections this build does not know. They are not a problem: a restore reports them and leaves them alone.
  pub unknown_sections: Vec<String>,
}

impl Verification {
  /// Whether nothing is wrong with the archive.
  pub fn is_ok(&self) -> bool {
    self.problems.is_empty()
  }
}

/// The kinds of section this build understands.
pub const KNOWN_KINDS: [&str; 9] = ["profiles", "settings", "projects", "accounts", "trust", "history", "recovery", "terminals", SECRETS_SECTION];

/// Splits a section name into its kind and the profile it belongs to (`projects/work` is `("projects", Some("work"))`).
pub fn split_name(name: &str) -> (&str, Option<&str>) {
  match name.split_once('/') {
    Some((kind, profile)) => (kind, Some(profile)),
    None => (name, None),
  }
}

/// Whether a section name is `kind` or `kind/profile` built from letters, digits, `-` and `_` only, so that a name can never be read as a
/// path.
pub fn is_valid_name(name: &str) -> bool {
  let plain = |part: &str| !part.is_empty() && part.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'));
  name.chars().count() <= MAX_NAME_CHARS
    && match name.split_once('/') {
      Some((kind, profile)) => plain(kind) && plain(profile),
      None => plain(name),
    }
}

/// The lower-case hexadecimal SHA-256 of a text.
fn digest(text: &str) -> String {
  Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The one way a JSON section is written as text, so that reading it back from the file gives the same bytes and hash.
fn canonical(value: &Value) -> String {
  serde_json::to_string_pretty(value).unwrap_or_default()
}

/// The JSON object or list that `text` is the canonical form of; `None` for any other text, which the file keeps as a string.
fn embedded(text: &str) -> Option<Value> {
  serde_json::from_str::<Value>(text).ok().filter(|value| (value.is_object() || value.is_array()) && canonical(value) == text)
}

impl Archive {
  /// An empty archive for the profiles given, written by `app_version` at `created` (seconds since the epoch).
  pub fn new(app_version: &str, created: u64, profiles: Vec<ProfileEntry>) -> Self {
    let manifest = Manifest {
      format_version: FORMAT_VERSION,
      app_version: app_version.to_owned(),
      created,
      profiles,
      secrets_included: false,
      notes: Vec::new(),
      sections: Vec::new(),
      unknown: Map::new(),
    };
    Self { manifest, sections: BTreeMap::new(), unknown: Map::new() }
  }

  /// Adds a section, or replaces the one with the same name, and records its size and hash.
  pub fn add_section(&mut self, name: &str, text: String) {
    // JSON is brought into its canonical form before it is hashed, so the file can hold it as JSON.
    let text = match serde_json::from_str::<Value>(&text) {
      Ok(value) if value.is_object() || value.is_array() => canonical(&value),
      _ => text,
    };
    let info = SectionInfo { name: name.to_owned(), size: text.len() as u64, sha256: digest(&text) };
    match self.manifest.sections.iter_mut().find(|section| section.name == name) {
      Some(existing) => *existing = info,
      None => self.manifest.sections.push(info),
    }
    if name == SECRETS_SECTION {
      self.manifest.secrets_included = true;
    }
    self.sections.insert(name.to_owned(), text);
  }

  /// The text of a section.
  pub fn section(&self, name: &str) -> Option<&str> {
    self.sections.get(name).map(String::as_str)
  }

  /// The names of the sections, in the order of the manifest.
  pub fn section_names(&self) -> Vec<String> {
    self.manifest.sections.iter().map(|section| section.name.clone()).collect()
  }

  /// Records a note for the reader (what was left out and why).
  pub fn note(&mut self, text: impl Into<String>) {
    self.manifest.notes.push(text.into());
  }

  /// The archive as the text of the file.
  pub fn to_text(&self) -> String {
    let mut manifest = self.manifest.unknown.clone();
    // Always the current format: the layout written here is this build's, whatever the file that was read had.
    manifest.insert("format_version".into(), FORMAT_VERSION.into());
    manifest.insert("app_version".into(), self.manifest.app_version.clone().into());
    manifest.insert("created".into(), self.manifest.created.into());
    manifest.insert("profiles".into(), self.manifest.profiles.iter().map(|profile| json!({ "id": profile.id, "name": profile.name })).collect());
    manifest.insert("secrets_included".into(), self.manifest.secrets_included.into());
    manifest.insert("notes".into(), self.manifest.notes.clone().into());
    manifest.insert(
      "sections".into(),
      self.manifest.sections.iter().map(|section| json!({ "name": section.name, "size": section.size, "sha256": section.sha256 })).collect(),
    );
    let mut root = self.unknown.clone();
    root.insert(MANIFEST_KEY.into(), Value::Object(manifest));
    // A text that is not canonical JSON (one read from a format 1 file) stays a string, so that its hash still holds.
    let bodies = self.sections.iter().map(|(name, text)| (name.clone(), embedded(text).unwrap_or_else(|| Value::String(text.clone()))));
    root.insert(SECTIONS_KEY.into(), Value::Object(bodies.collect()));
    serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default()
  }

  /// Reads the text of an archive file. A file of a newer format, or one that is not an archive, is refused; the hashes are not
  /// checked here (see [`Archive::verify`]), so a damaged archive can still be inspected.
  pub fn parse(text: &str) -> Result<Self, String> {
    if text.len() as u64 > MAX_ARCHIVE_BYTES {
      return Err("This backup is larger than the limit of a backup file.".into());
    }
    let Value::Object(mut root) = serde_json::from_str(text).map_err(|error| format!("This is not a backup file: {error}"))? else {
      return Err("This is not a backup file.".into());
    };
    let Some(Value::Object(mut manifest)) = root.remove(MANIFEST_KEY) else { return Err("This is not a backup file: it has no manifest.".into()) };
    let version =
      manifest.remove("format_version").and_then(|version| version.as_u64()).ok_or("This is not a backup file: it has no format version.")?;
    // A newer format may arrange things differently: refuse instead of restoring half of it.
    if version > FORMAT_VERSION {
      return Err(format!("This backup was written by a newer version (format {version}); update the app to read it."));
    }
    let Some(Value::Object(bodies)) = root.remove(SECTIONS_KEY) else { return Err("This is not a backup file: it has no sections.".into()) };
    if bodies.len() > MAX_SECTIONS {
      return Err(format!("This backup lists more than {MAX_SECTIONS} sections."));
    }
    let mut sections = BTreeMap::new();
    for (name, body) in bodies {
      if !is_valid_name(&name) {
        return Err("The backup holds a section with a name that is not valid.".into());
      }
      let body = match body {
        Value::String(text) => text,
        value @ (Value::Object(_) | Value::Array(_)) if version > 1 => canonical(&value),
        _ => return Err(format!("The section {name} is not text.")),
      };
      sections.insert(name, body);
    }
    let text_of = |value: Option<Value>| value.and_then(|value| value.as_str().map(str::to_owned));
    let listed = |value: Option<Value>| value.and_then(|value| value.as_array().cloned()).unwrap_or_default();
    let profiles = listed(manifest.remove("profiles"))
      .iter()
      .filter_map(|item| Some(ProfileEntry { id: item.get("id")?.as_str()?.to_owned(), name: item.get("name")?.as_str()?.to_owned() }))
      .collect();
    let infos = listed(manifest.remove("sections"))
      .iter()
      .filter_map(|item| {
        Some(SectionInfo {
          name: item.get("name")?.as_str()?.to_owned(),
          size: item.get("size")?.as_u64()?,
          sha256: item.get("sha256")?.as_str()?.to_owned(),
        })
      })
      .collect();
    let notes = listed(manifest.remove("notes")).iter().filter_map(|note| note.as_str().map(str::to_owned)).take(MAX_NOTES).collect();
    let manifest = Manifest {
      format_version: version,
      app_version: text_of(manifest.remove("app_version")).unwrap_or_default(),
      created: manifest.remove("created").and_then(|created| created.as_u64()).unwrap_or(0),
      profiles,
      secrets_included: manifest.remove("secrets_included").and_then(|included| included.as_bool()).unwrap_or(false),
      notes,
      sections: infos,
      unknown: manifest,
    };
    Ok(Self { manifest, sections, unknown: root })
  }

  /// Checks the archive against its manifest: every listed section is there with the size and hash the manifest gives, and no text
  /// is there that the manifest does not list. Touches nothing and needs no password.
  pub fn verify(&self) -> Verification {
    let mut result = Verification::default();
    for info in &self.manifest.sections {
      match self.sections.get(&info.name) {
        None => {
          result.problems.push(format!("The section {} is listed but missing.", info.name));
          result.damaged.push(info.name.clone());
        }
        Some(text) if text.len() as u64 != info.size || digest(text) != info.sha256 => {
          result.problems.push(format!("The section {} was changed or damaged.", info.name));
          result.damaged.push(info.name.clone());
        }
        Some(_) => result.intact.push(info.name.clone()),
      }
    }
    for name in self.sections.keys() {
      if !self.manifest.sections.iter().any(|info| &info.name == name) {
        result.problems.push(format!("The section {name} is not listed in the manifest."));
      }
    }
    for info in &self.manifest.sections {
      if !KNOWN_KINDS.contains(&split_name(&info.name).0) {
        result.unknown_sections.push(info.name.clone());
      }
    }
    result
  }

  /// Writes the archive to `path`, private to the user (it can hold the list of trusted projects), and never leaves half a file.
  pub fn write(&self, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
      std::fs::create_dir_all(parent)?;
    }
    crate::write_private(path, self.to_text().as_bytes())
  }

  /// Reads an archive file.
  pub fn read(path: &Path) -> Result<Self, String> {
    // The size is checked before the file is read, so a huge file is refused without being loaded.
    let size = std::fs::metadata(path).map_err(|error| format!("Could not read the backup: {error}"))?.len();
    if size > MAX_ARCHIVE_BYTES {
      return Err("This backup is larger than the limit of a backup file.".into());
    }
    let text = std::fs::read_to_string(path).map_err(|error| format!("Could not read the backup: {error}"))?;
    Self::parse(&text)
  }
}
