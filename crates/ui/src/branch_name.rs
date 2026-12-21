//! The name of the branch a conversation gets: a short code of the project and a number, as in `wfh-1` or `gc-2`.

/// The most letters of a code.
const LETTERS: usize = 3;

/// A letter without its accent where plain ASCII has one, so that a Turkish folder name keeps its letters.
fn plain(letter: char) -> char {
  match letter {
    'ç' | 'Ç' => 'c',
    'ğ' | 'Ğ' => 'g',
    'ı' | 'İ' => 'i',
    'ö' | 'Ö' => 'o',
    'ş' | 'Ş' => 's',
    'ü' | 'Ü' => 'u',
    other => other,
  }
}

/// The code of a project's folder name. A name of several words gives their first letters (`my-web-app` is `mwa`); one word
/// gives the consonants it starts with (`gcode` is `gc`, `wfhub` is `wfh`), or its consonants when it starts with fewer than
/// two (`notes` is `nts`). `session` when the name has no usable letters.
pub(crate) fn project_code(name: &str) -> String {
  let mut words: Vec<String> = Vec::new();
  let mut lower_before = false;
  for letter in name.chars().map(plain) {
    if !letter.is_ascii_alphanumeric() {
      words.push(String::new());
    } else {
      // A capital after a small letter starts a word too.
      if words.is_empty() || (lower_before && letter.is_ascii_uppercase()) {
        words.push(String::new());
      }
      if let Some(word) = words.last_mut() {
        word.push(letter.to_ascii_lowercase());
      }
    }
    lower_before = letter.is_ascii_lowercase();
  }
  words.retain(|word| !word.is_empty());
  let code: String = match words.as_slice() {
    [] => return "session".to_string(),
    [word] => {
      let consonant = |letter: &char| !"aeiou".contains(*letter);
      let start: String = word.chars().take_while(consonant).take(LETTERS).collect();
      if start.len() >= 2 {
        start
      } else {
        let spread: String = word.chars().filter(consonant).take(LETTERS).collect();
        if spread.len() >= 2 {
          spread
        } else {
          word.chars().take(LETTERS).collect()
        }
      }
    }
    several => several.iter().filter_map(|word| word.chars().next()).take(LETTERS).collect(),
  };
  code
}

/// The number after the highest one that `taken` names use with this code.
pub(crate) fn next_number<'a>(code: &str, taken: impl IntoIterator<Item = &'a str>) -> u32 {
  let used = taken.into_iter().filter_map(|name| name.strip_prefix(code)?.strip_prefix('-')?.parse::<u32>().ok());
  used.max().map_or(1, |highest| highest.saturating_add(1))
}
