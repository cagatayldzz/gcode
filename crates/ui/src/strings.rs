//! The interface's own texts in the languages it has. A text is found by key; a language or a key without a translation shows the
//! English one, so a partial translation never shows an empty label.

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
    match tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase().as_str() {
      "tr" => Self::Turkish,
      _ => Self::English,
    }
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
}

/// The English texts: the reference every other language is checked against.
const ENGLISH: &[(&str, &str)] = &[
  ("welcome.title", "Welcome"),
  ("welcome.intro", "Three optional steps to get going. You can come back to them from the command palette."),
  ("welcome.add_project", "Add a project"),
  ("welcome.connect", "Connect an account"),
  ("welcome.shortcuts", "See the keyboard shortcuts"),
  ("welcome.skip", "Not now"),
];

/// The Turkish texts. A key missing here shows the English text.
const TURKISH: &[(&str, &str)] = &[
  ("welcome.title", "Hoş geldiniz"),
  ("welcome.intro", "Başlamak için isteğe bağlı üç adım. Komut paletinden istediğiniz zaman geri dönebilirsiniz."),
  ("welcome.add_project", "Proje ekle"),
  ("welcome.connect", "Hesap bağla"),
  ("welcome.shortcuts", "Klavye kısayollarına bak"),
  ("welcome.skip", "Şimdi değil"),
];

/// The keys every language is expected to have.
pub fn keys() -> impl Iterator<Item = &'static str> {
  ENGLISH.iter().map(|(key, _)| *key)
}

/// The text for `key` in `locale`, or in English when that language has none, or the key itself when even English has none.
pub fn text(locale: Locale, key: &'static str) -> &'static str {
  let table = match locale {
    Locale::English => ENGLISH,
    Locale::Turkish => TURKISH,
  };
  let find = |table: &'static [(&'static str, &'static str)]| table.iter().find(|(name, _)| *name == key).map(|(_, text)| *text);
  find(table).or_else(|| find(ENGLISH)).unwrap_or(key)
}

/// Whether `locale` has a translation for every key. English always does.
pub fn missing(locale: Locale) -> Vec<&'static str> {
  let table = match locale {
    Locale::English => ENGLISH,
    Locale::Turkish => TURKISH,
  };
  keys().filter(|key| !table.iter().any(|(name, _)| name == key)).collect()
}
