//! The one layer every interface text goes through. Screen code writes the English text where it is shown and asks [`tr`] (or [`trf`]
//! for a text with values in it) for it in the language in use. A language is a data file in `locales/` that maps the English text to
//! its translation; a text without one is shown in English, so a partial translation never shows an empty label.

use std::{
  collections::HashMap,
  fmt::{Display, Write},
  sync::{
    atomic::{AtomicU8, Ordering},
    LazyLock,
  },
};

/// The languages the interface can be shown in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
  #[default]
  English,
  Turkish,
}

impl Locale {
  /// Reads a language tag such as `tr` or `tr-TR`; anything unknown is English.
  pub fn from_tag(tag: &str) -> Self {
    let language = tag.split(['-', '_']).next().unwrap_or_default();
    Self::ALL.into_iter().find(|locale| language.eq_ignore_ascii_case(locale.tag())).unwrap_or_default()
  }

  /// The tag stored in the preferences.
  pub fn tag(self) -> &'static str {
    match self {
      Self::English => "en",
      Self::Turkish => "tr",
    }
  }

  /// The language's name in itself, for a picker.
  pub fn name(self) -> &'static str {
    match self {
      Self::English => "English",
      Self::Turkish => "Türkçe",
    }
  }

  /// Every language, in the order a picker lists them.
  pub const ALL: [Locale; 2] = [Locale::English, Locale::Turkish];

  /// The translations of this language. English is the source text itself and has none.
  pub fn catalog(self) -> Option<&'static HashMap<String, String>> {
    match self {
      Self::English => None,
      Self::Turkish => Some(&TURKISH),
    }
  }
}

/// The Turkish texts, read once from their file. A broken file shows English; the tests keep it from being broken.
static TURKISH: LazyLock<HashMap<String, String>> = LazyLock::new(|| serde_json::from_str(include_str!("../locales/tr.json")).unwrap_or_default());

/// The language in use, as its position in [`Locale::ALL`]. It is one for the whole process, so that code without a view's context can
/// ask for a text; English until the preferences are read.
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Chooses the language every later text is asked for in. Returns whether it differs from the one before, so the caller can redraw.
pub fn set_locale(locale: Locale) -> bool {
  let index = Locale::ALL.iter().position(|each| *each == locale).unwrap_or_default() as u8;
  CURRENT.swap(index, Ordering::Relaxed) != index
}

/// The language in use.
pub fn locale() -> Locale {
  Locale::ALL.get(usize::from(CURRENT.load(Ordering::Relaxed))).copied().unwrap_or_default()
}

/// `english` as `locale` says it; `english` itself when that language has no translation.
pub fn translate(locale: Locale, english: &str) -> &str {
  locale.catalog().and_then(|catalog| catalog.get(english)).map_or(english, String::as_str)
}

/// `english` in the language in use.
pub fn tr(english: &str) -> &str {
  translate(locale(), english)
}

/// A text with values in it, in the language in use. `english` marks the places with `{}` or `{name}`; `args` are the values of those
/// places, in the order the English text has them.
pub fn trf(english: &'static str, args: &[&dyn Display]) -> String {
  fill(english, tr(english), args)
}

/// A counted text: `one` when `count` is one and `many` otherwise, with the count in its place. Languages that do not change the word
/// after a number translate both the same way.
pub fn trn(count: usize, one: &'static str, many: &'static str) -> String {
  trf(if count == 1 { one } else { many }, &[&count])
}

/// `text` in capitals, by the rules of the language in use: Turkish keeps the dot of its `i`.
pub fn uppercase(text: &str) -> String {
  match locale() {
    Locale::English => text.to_uppercase(),
    Locale::Turkish => text.replace('i', "İ").to_uppercase(),
  }
}

/// The places of a text, `{…}`, in order; `{{` and `}}` are literal braces and not places.
pub fn placeholders(text: &str) -> Vec<&str> {
  pieces(text).filter_map(|piece| piece.1).collect()
}

/// Splits a text into runs of literal text, each followed by the place that ends it, if any.
fn pieces(text: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
  let mut rest = text;
  std::iter::from_fn(move || {
    if rest.is_empty() {
      return None;
    }
    let Some(at) = rest.find(['{', '}']) else {
      return Some((std::mem::take(&mut rest), None));
    };
    // A doubled brace is one literal brace.
    if rest[at + 1..].starts_with(&rest[at..=at]) {
      let literal = &rest[..=at];
      rest = &rest[at + 2..];
      return Some((literal, None));
    }
    match rest[at..].find('}').filter(|_| rest[at..].starts_with('{')) {
      Some(end) => {
        let piece = (&rest[..at], Some(&rest[at..=at + end]));
        rest = &rest[at + end + 1..];
        Some(piece)
      }
      None => Some((std::mem::take(&mut rest), None)),
    }
  })
}

/// Puts the values into `translation`. A place of the translation takes the value of the same place in the English text (the second
/// `{}` the second one's), so a translation may reorder named places or leave one out, such as an English plural ending.
pub fn fill(english: &str, translation: &str, args: &[&dyn Display]) -> String {
  let places = placeholders(english);
  let mut used = vec![false; places.len()];
  let mut text = String::with_capacity(translation.len());
  for (literal, place) in pieces(translation) {
    text.push_str(literal);
    let Some(place) = place else { continue };
    // A place named twice in the translation but once in English shows the same value again.
    let index = (0..places.len()).find(|&index| places[index] == place && !used[index]).or_else(|| places.iter().position(|each| *each == place));
    if let Some((index, value)) = index.and_then(|index| args.get(index).map(|value| (index, value))) {
      used[index] = true;
      // Writing into a `String` cannot fail.
      let _ = write!(text, "{value}");
    }
  }
  text
}
