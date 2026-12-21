//! The name of the branch a conversation gets, made from its first message.

/// The most words and characters taken from the message.
const WORDS: usize = 5;
const LENGTH: usize = 40;

/// A letter without its accent where plain ASCII has one, so that a Turkish message keeps its words.
fn plain(letter: char) -> char {
  match letter {
    'ç' | 'Ç' => 'c',
    'ğ' | 'Ğ' => 'g',
    'ı' | 'İ' => 'i',
    'ö' | 'Ö' => 'o',
    'ş' | 'Ş' => 's',
    'ü' | 'Ü' => 'u',
    other => other.to_ascii_lowercase(),
  }
}

/// `fix-the-login-page` for "Fix the login page!"; `session` when the message has no usable letters.
pub(crate) fn branch_name(message: &str) -> String {
  let cleaned: String = message.chars().map(plain).map(|letter| if letter.is_ascii_alphanumeric() { letter } else { ' ' }).collect();
  let mut name = cleaned.split_whitespace().take(WORDS).collect::<Vec<_>>().join("-");
  name.truncate(LENGTH);
  let name = name.trim_end_matches('-');
  if name.is_empty() {
    "session".to_string()
  } else {
    name.to_string()
  }
}
