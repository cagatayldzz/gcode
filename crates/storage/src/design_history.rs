//! The earlier versions of designs, kept in the data folder. A version is the design's document and the names of its
//! assets; each asset is stored once by what it holds, since pictures are large and rarely differ between versions.

use sha2::{Digest as _, Sha256};
use std::{
  collections::{BTreeMap, BTreeSet},
  fs::{self, DirBuilder},
  io,
  path::{Path, PathBuf},
  sync::{Mutex, MutexGuard, PoisonError},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The folder of the data directory the versions are in.
const FOLDER: &str = "design-history";

/// The folder among them that holds the assets.
const BLOBS: &str = "blobs";

/// How many versions of one design are kept.
const KEPT: usize = 200;

/// Changes by hand that follow each other within this time are one version.
const JOINED: u128 = 60 * 1000;

/// Keeps a cleanup from taking an asset while a version that names it is being written.
static WRITING: Mutex<()> = Mutex::new(());

/// Holds [`WRITING`]; it guards files only, so a panic elsewhere leaves nothing half done in memory.
fn writing() -> MutexGuard<'static, ()> {
  WRITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What made a version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DesignChange {
  /// Changed on the canvas.
  Hand,
  /// Found changed in the file, as an assistant leaves it.
  File,
  /// An earlier version brought back.
  Restored,
}

impl DesignChange {
  /// The letter a version's file name ends in.
  fn letter(self) -> &'static str {
    match self {
      Self::Hand => "h",
      Self::File => "f",
      Self::Restored => "r",
    }
  }
}

/// One earlier version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DesignVersion {
  /// When it was kept, in milliseconds since 1970. It identifies the version.
  pub saved_at: u128,
  /// What made it.
  pub change: DesignChange,
}

/// A version as it is stored.
#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
  /// The design without its assets.
  document: String,
  /// The hash of each asset, by name.
  assets: BTreeMap<String, String>,
}

/// The lowercase hexadecimal SHA-256 of some bytes.
fn hash(bytes: &[u8]) -> String {
  Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The time in milliseconds since 1970.
fn now() -> u128 {
  SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis())
}

/// Makes a folder only its owner can enter.
fn private_folder(folder: &Path) -> io::Result<()> {
  let mut directory = DirBuilder::new();
  directory.recursive(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::DirBuilderExt as _;

    directory.mode(0o700);
  }
  directory.create(folder)
}

/// The version a file of a design's folder holds.
fn version_of(path: &Path) -> Option<DesignVersion> {
  let (saved_at, letter) = path.file_name()?.to_str()?.strip_suffix(".json")?.split_once('-')?;
  let change = [DesignChange::Hand, DesignChange::File, DesignChange::Restored].into_iter().find(|change| change.letter() == letter)?;
  Some(DesignVersion { saved_at: saved_at.parse().ok()?, change })
}

/// What a folder holds; nothing when it cannot be read.
fn entries(folder: &Path) -> Vec<PathBuf> {
  fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

/// The history of the designs of one data folder.
#[derive(Clone, Debug)]
pub struct DesignHistory(PathBuf);

// Recording, listing and reading versions.
impl DesignHistory {
  /// Keep the history in the data directory `data`.
  pub fn new(data: &Path) -> Self {
    Self(data.join(FOLDER))
  }

  /// The folder of one design. The path is hashed, so the history never repeats the project's layout or names.
  fn folder(&self, file: &Path) -> PathBuf {
    self.0.join(hash(file.as_os_str().as_encoded_bytes()))
  }

  /// Keeps a state of the design at `file`. A state equal to the newest version adds nothing.
  pub fn record(&self, file: &Path, document: &str, assets: &BTreeMap<String, String>, change: DesignChange) -> io::Result<()> {
    let _guard = writing();
    let blobs = self.0.join(BLOBS);
    private_folder(&blobs)?;
    let mut names = BTreeMap::new();
    for (name, data) in assets {
      let key = hash(data.as_bytes());
      if !blobs.join(&key).exists() {
        crate::write_private(&blobs.join(&key), data.as_bytes())?;
      }
      names.insert(name.clone(), key);
    }
    let stored = serde_json::to_vec(&Stored { document: document.to_string(), assets: names })?;
    let folder = self.folder(file);
    private_folder(&folder)?;
    let versions = self.versions(file)?;
    let mut saved_at = now();
    if let Some(&newest) = versions.first() {
      let path = self.path(file, newest);
      if fs::read(&path).is_ok_and(|kept| kept == stored) {
        return Ok(());
      }
      // The joined version keeps its time, so that steady work still makes a version every minute.
      if change == DesignChange::Hand && newest.change == DesignChange::Hand && saved_at.saturating_sub(newest.saved_at) < JOINED {
        return crate::write_private(&path, &stored);
      }
      saved_at = saved_at.max(newest.saved_at + 1);
    }
    crate::write_private(&self.path(file, DesignVersion { saved_at, change }), &stored)?;
    for &old in versions.iter().skip(KEPT - 1) {
      fs::remove_file(self.path(file, old))?;
    }
    Ok(())
  }

  /// Where a version of a design is.
  fn path(&self, file: &Path, version: DesignVersion) -> PathBuf {
    self.folder(file).join(format!("{}-{}.json", version.saved_at, version.change.letter()))
  }

  /// The versions of a design, newest first.
  pub fn versions(&self, file: &Path) -> io::Result<Vec<DesignVersion>> {
    let entries = match fs::read_dir(self.folder(file)) {
      Ok(entries) => entries,
      Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
      Err(error) => return Err(error),
    };
    let mut versions: Vec<DesignVersion> = entries.flatten().filter_map(|entry| version_of(&entry.path())).collect();
    versions.sort_by_key(|version| std::cmp::Reverse(version.saved_at));
    Ok(versions)
  }

  /// The document and the assets of one version.
  pub fn read(&self, file: &Path, version: DesignVersion) -> io::Result<(String, BTreeMap<String, String>)> {
    let stored: Stored = serde_json::from_slice(&fs::read(self.path(file, version))?)?;
    let mut assets = BTreeMap::new();
    for (name, key) in stored.assets {
      assets.insert(name, fs::read_to_string(self.0.join(BLOBS).join(key))?);
    }
    Ok((stored.document, assets))
  }
}

/// The versions in the data directory `data` that were kept longer ago than `age`, and the assets no other version names.
pub fn old_design_versions(data: &Path, age: Duration) -> Vec<PathBuf> {
  let history = data.join(FOLDER);
  let before = now().saturating_sub(age.as_millis());
  let mut old = Vec::new();
  let mut used = BTreeSet::new();
  let mut unreadable = false;
  for folder in entries(&history).into_iter().filter(|folder| folder.file_name().is_some_and(|name| name != BLOBS)) {
    for path in entries(&folder) {
      let Some(version) = version_of(&path) else { continue };
      if version.saved_at < before {
        old.push(path);
        continue;
      }
      match fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok()) {
        Some(stored) => used.extend(stored.assets.into_values()),
        None => unreadable = true,
      }
    }
  }
  // A version that cannot be read may name any asset, so none is taken then.
  if !unreadable {
    let spare = entries(&history.join(BLOBS))
      .into_iter()
      .filter(|blob| blob.file_name().and_then(|name| name.to_str()).is_some_and(|name| !used.contains(name)));
    old.extend(spare);
  }
  old
}

/// Removes what [`old_design_versions`] finds now, going on past a failure and returning the first one.
pub fn remove_design_versions(data: &Path, age: Duration) -> io::Result<()> {
  let _guard = writing();
  let mut failure = Ok(());
  for path in old_design_versions(data, age) {
    failure = failure.and(fs::remove_file(path));
  }
  // Folders left empty go too; one that still holds a version refuses, which is what is wanted.
  for folder in entries(&data.join(FOLDER)) {
    let _ = fs::remove_dir(folder);
  }
  failure
}
