//! Checks the language layer: tags, the fallback to English, and that the translations and the texts the screens ask for agree.

use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
};
use ws_ui::strings::{fill, key_of, placeholders, translate, Locale};

/// A string literal of a Rust file and the source that stands before it, which tells what the literal is given to.
struct Literal {
  value: String,
  before: String,
}

/// The files under `folder` with the extension `extension`, at any depth.
fn files(folder: &Path, extension: &str, found: &mut Vec<PathBuf>) {
  for entry in fs::read_dir(folder).expect("a readable source folder") {
    let path = entry.expect("a readable entry").path();
    if path.is_dir() {
      files(&path, extension, found);
    } else if path.extension().is_some_and(|name| name == extension) {
      found.push(path);
    }
  }
}

/// The string literals of Rust source, with comments and character literals skipped. `before` is the code that leads to each one,
/// without the literals in it.
fn literals(source: &str) -> Vec<Literal> {
  let chars: Vec<char> = source.chars().collect();
  let (mut at, mut code, mut found) = (0, String::new(), Vec::new());
  while at < chars.len() {
    let next = chars.get(at + 1).copied();
    match chars[at] {
      '/' if next == Some('/') => {
        while at < chars.len() && chars[at] != '\n' {
          at += 1;
        }
      }
      // A raw string has no escapes and ends at a quote followed by as many `#` as opened it.
      'r' if matches!(next, Some('"' | '#')) && !code.ends_with(|c: char| c.is_alphanumeric() || c == '_') => {
        let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
        if chars.get(at + 1 + hashes) != Some(&'"') {
          code.push('r');
          at += 1;
          continue;
        }
        at += 2 + hashes;
        let mut value = String::new();
        while at < chars.len() && !(chars[at] == '"' && chars[at + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes) {
          value.push(chars[at]);
          at += 1;
        }
        at += 1 + hashes;
        found.push(Literal { value, before: tail(&code) });
        code.push('"');
      }
      '"' => {
        let mut value = String::new();
        at += 1;
        while at < chars.len() && chars[at] != '"' {
          if chars[at] == '\\' {
            at += 1;
            match chars[at] {
              'n' => value.push('\n'),
              't' => value.push('\t'),
              'u' => {
                let digits: String = chars[at + 2..].iter().take_while(|c| **c != '}').collect();
                value.extend(u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32));
                at += 2 + digits.len();
              }
              // A backslash at the end of a line joins it with the next one, without the next one's indentation.
              '\n' => {
                while chars.get(at + 1).is_some_and(|c| c.is_whitespace()) {
                  at += 1;
                }
              }
              other => value.push(other),
            }
          } else {
            value.push(chars[at]);
          }
          at += 1;
        }
        at += 1;
        found.push(Literal { value, before: tail(&code) });
        code.push('"');
      }
      // A character literal may hold a quote; a lifetime has no closing one.
      '\'' if next == Some('\\') || chars.get(at + 2) == Some(&'\'') => {
        // Past the quote and the character, or past the escape, to the closing quote.
        at += if next == Some('\\') { 3 } else { 2 };
        while chars.get(at).is_some_and(|c| *c != '\'') {
          at += 1;
        }
        at += 1;
      }
      other => {
        code.push(other);
        at += 1;
      }
    }
  }
  found
}

/// The last stretch of the code read so far, without spaces, so that a call broken over lines reads like one on a line.
fn tail(code: &str) -> String {
  let mut last: Vec<char> = code.chars().rev().filter(|c| !c.is_whitespace()).take(60).collect();
  last.reverse();
  last.into_iter().collect()
}

/// Whether a literal is a text the layer is asked for by name: the argument of `tr` or `trf`, or one of the two of `trn`.
fn asked_for(before: &str) -> bool {
  let call = |name: &str| before.ends_with(name) && !before[..before.len() - name.len()].ends_with(|c: char| c.is_alphanumeric() || c == '_');
  if call("tr(") || call("trf(") {
    return true;
  }
  // `trn(count,"one","many")`: the count holds no literal, so what follows the last `trn(` is the count and at most one literal.
  before.rfind("trn(").is_some_and(|start| {
    let rest = &before[start + 4..];
    rest.ends_with(',') && !rest.contains(';') && rest.matches('"').count() <= 1
  })
}

/// The literals of every Rust file of the given folders, relative to this package.
fn rust_literals(folders: &[&str]) -> Vec<Literal> {
  let mut paths = Vec::new();
  for folder in folders {
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join(folder), "rs", &mut paths);
  }
  paths.iter().flat_map(|path| literals(&fs::read_to_string(path).expect("a readable source file"))).collect()
}

/// Every language but English, which the others are measured against.
fn translated() -> impl Iterator<Item = Locale> {
  Locale::ALL.into_iter().filter(|locale| *locale != Locale::English)
}

#[test]
fn tags_pick_a_language_and_unknown_ones_are_english() {
  assert_eq!(Locale::from_tag("tr"), Locale::Turkish);
  assert_eq!(Locale::from_tag("TR-tr"), Locale::Turkish);
  assert_eq!(Locale::from_tag("tr_TR"), Locale::Turkish);
  assert_eq!(Locale::from_tag(""), Locale::English);
  assert_eq!(Locale::from_tag("xx"), Locale::English);
  for locale in Locale::ALL {
    assert_eq!(Locale::from_tag(locale.tag()), locale);
  }
}

#[test]
fn a_key_and_its_english_sentence_say_the_same() {
  let key = key_of("Settings").expect("a key for the text");
  assert_eq!(translate(Locale::English, key), "Settings");
  assert_eq!(translate(Locale::Turkish, key), "Ayarlar");
  assert_eq!(translate(Locale::Turkish, "Settings"), "Ayarlar");
  assert_eq!(translate(Locale::Turkish, "No such text."), "No such text.");
}

#[test]
fn values_take_the_places_the_english_text_names() {
  assert_eq!(fill("{} of {}", "{} / {}", &[&1, &2]), "1 / 2");
  assert_eq!(fill("{who} opened {what}", "{what}: {who}", &[&"a", &"b"]), "b: a");
  // An English plural ending that the translation has no use for.
  assert_eq!(fill("{count} file{s}", "{count} dosya", &[&2, &"s"]), "2 dosya");
  assert_eq!(fill("{{}} {}", "{} {{}}", &[&3]), "3 {}");
}

#[test]
fn every_key_the_screens_ask_for_is_in_every_language() {
  let asked: BTreeSet<String> = rust_literals(&["src", "../../extensions/spotify/src"])
    .into_iter()
    .filter(|literal| asked_for(&literal.before))
    .map(|literal| literal.value)
    .collect();
  assert!(asked.len() > 1000, "only {} keys were found: the scan no longer reads the calls", asked.len());
  for locale in Locale::ALL {
    let missing: Vec<&String> = asked.iter().filter(|key| !locale.catalog().contains_key(*key)).collect();
    assert!(missing.is_empty(), "{locale:?} lacks {missing:#?}");
  }
}

#[test]
fn every_english_text_has_one_key_and_is_shown_somewhere() {
  // What can be asked for: the literals of the interface and of the extensions, and the texts kept in data files.
  let mut known: BTreeSet<String> =
    rust_literals(&["src", "../../extensions/notes/src", "../../extensions/simulator/src", "../../extensions/spotify/src"])
      .into_iter()
      .chain(rust_literals(&["../../extensions/automations/src", "../storage/src", "../git/src"]))
      .map(|literal| literal.value)
      .collect();
  let mut data = Vec::new();
  files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"), "json", &mut data);
  for path in data {
    let text = fs::read_to_string(&path).expect("a readable data file");
    known.extend(literals(&text).into_iter().map(|literal| literal.value));
  }
  let english = Locale::English.catalog();
  let unused: Vec<&String> = english.iter().filter(|(key, text)| !known.contains(*key) && !known.contains(*text)).map(|(key, _)| key).collect();
  assert!(unused.is_empty(), "keys nothing shows: {unused:#?}");
  // A sentence that comes as data is found by what it says, so two keys must not say the same.
  let repeated: Vec<&String> = english.iter().filter(|(key, text)| key_of(text) != Some(key.as_str())).map(|(key, _)| key).collect();
  assert!(repeated.is_empty(), "keys that repeat another's text: {repeated:#?}");
}

#[test]
fn a_translation_has_no_unknown_keys_and_no_places_of_its_own() {
  let english = Locale::English.catalog();
  for locale in translated() {
    for (key, translation) in locale.catalog() {
      let source = english.get(key);
      assert!(source.is_some(), "{locale:?} has the unknown key {key:?}");
      assert!(!translation.is_empty(), "{locale:?} has an empty text for {key:?}");
      let places = placeholders(source.map_or("", String::as_str));
      assert!(placeholders(translation).iter().all(|place| places.contains(place)), "{locale:?}: {translation:?} for {key:?}");
    }
  }
}

#[test]
fn every_palette_command_has_a_translated_title() {
  for locale in translated() {
    let missing: Vec<&str> =
      ws_ui::palette_command_titles().into_iter().filter(|title| !key_of(title).is_some_and(|key| locale.catalog().contains_key(key))).collect();
    assert!(missing.is_empty(), "{locale:?} lacks the commands {missing:#?}");
  }
}
