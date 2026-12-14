//! Converts key press, paste, and file drop input into bytes for the terminal session.

/// The modifier keys held with a key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
  pub control: bool,
  pub alt: bool,
  pub shift: bool,
  /// The Command key.
  pub command: bool,
}

impl Modifiers {
  /// The xterm modifier parameter (`1 + shift + 2·alt + 4·control`), or `None` when no modifier is held.
  fn xterm(self) -> Option<u8> {
    let value = 1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.control as u8;
    (value > 1).then_some(value)
  }
}

/// Encodes a key press as the bytes a terminal program expects.
///
/// `key` is the key name (`"a"`, `"enter"`, `"left"`, …) and `text` the text the
/// key types, if any. Option (alt) with text sends the typed text, so characters
/// such as `@` on non-US layouts still work; Option with the arrow and backspace
/// keys moves by word, as in most terminals. Returns `None` for keys that send nothing.
pub fn encode_key(key: &str, text: Option<&str>, mods: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
  if mods.command {
    return match key {
      "left" => Some(vec![0x01]),
      "right" => Some(vec![0x05]),
      "backspace" => Some(vec![0x15]),
      _ => None,
    };
  }
  if let Some(bytes) = named_key(key, mods, app_cursor) {
    return Some(bytes);
  }
  let mut chars = key.chars();
  let single = match (chars.next(), chars.next()) {
    (Some(c), None) => Some(c),
    _ => None,
  };
  if mods.control {
    let byte = if key == "space" { Some(0) } else { single.and_then(control_byte) };
    // Control with Option sends the control byte behind an escape, like the Meta key in xterm.
    return byte.map(|byte| if mods.alt { vec![0x1b, byte] } else { vec![byte] });
  }
  if key == "space" {
    return Some(b" ".to_vec());
  }
  match text {
    Some(text) if !text.is_empty() => Some(text.as_bytes().to_vec()),
    _ => single.filter(|_| !mods.alt).map(|c| c.to_string().into_bytes()),
  }
}

/// Wraps pasted text in bracketed-paste markers when the program asked for them.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
  let text = text.replace("\r\n", "\r").replace('\n', "\r");
  if bracketed {
    // A pasted escape could end the bracket early and run the rest as typed commands.
    let text = text.replace('\x1b', "");
    format!("\x1b[200~{text}\x1b[201~").into_bytes()
  } else {
    text.into_bytes()
  }
}

/// Formats dropped paths as arguments of the system's default shell (PowerShell on Windows, a POSIX shell elsewhere) without
/// executing them. Each path is followed by a space, as terminals do, so a second drop does not run into the first path.
pub fn dropped_paths<'a>(paths: impl IntoIterator<Item = &'a std::path::Path>) -> String {
  dropped_paths_for(cfg!(windows), paths)
}

/// [`dropped_paths`] for the chosen system, so that both quoting styles can be checked anywhere.
pub fn dropped_paths_for<'a>(windows: bool, paths: impl IntoIterator<Item = &'a std::path::Path>) -> String {
  paths
    .into_iter()
    .map(|path| {
      let text = path.to_string_lossy();
      let argument = if windows { quote_powershell(&text) } else { escape_posix(&text) };
      argument + " "
    })
    .collect()
}

/// A POSIX shell argument: the ASCII characters a shell could act on get a backslash.
fn escape_posix(text: &str) -> String {
  let mut escaped = String::new();
  for character in text.chars() {
    // Shells only split words at ASCII whitespace, so letters like `ş` or the narrow no-break space in macOS screenshot names
    // stay as they are; a backslash before them would end up in the path of programs that read the pasted text themselves.
    if character.is_ascii() && !character.is_ascii_alphanumeric() && !matches!(character, '/' | '.' | '_' | '-') {
      escaped.push('\\');
    }
    escaped.push(character);
  }
  escaped
}

/// A PowerShell argument. The backslash is a path separator there, not an escape, so a path that needs protection goes between
/// single quotes, inside which nothing is expanded and a quote is written twice.
fn quote_powershell(text: &str) -> String {
  let plain = text.chars().all(|character| !character.is_ascii() || character.is_ascii_alphanumeric() || "\\/.:_-".contains(character));
  // PowerShell reads the typographic single quotes as quotes too.
  let quoted = text.contains(['\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}']);
  if plain && !quoted {
    return text.to_string();
  }
  let mut argument = String::from("'");
  for character in text.chars() {
    if matches!(character, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
      argument.push(character);
    }
    argument.push(character);
  }
  argument.push('\'');
  argument
}

/// Translate a key character into the terminal control byte it represents.
fn control_byte(c: char) -> Option<u8> {
  match c.to_ascii_lowercase() {
    letter @ 'a'..='z' => Some(letter as u8 - b'a' + 1),
    '@' | ' ' => Some(0),
    '[' => Some(0x1b),
    '\\' => Some(0x1c),
    ']' => Some(0x1d),
    '^' => Some(0x1e),
    '_' | '/' | '-' | '7' => Some(0x1f),
    '2' => Some(0),
    '3' => Some(0x1b),
    '4' => Some(0x1c),
    '5' => Some(0x1d),
    '6' => Some(0x1e),
    '8' => Some(0x7f),
    _ => None,
  }
}

/// Encode special keys using the terminal cursor mode and modifier state.
fn named_key(key: &str, mods: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
  let csi = |code: &str, final_byte: char| -> Vec<u8> {
    match mods.xterm() {
      Some(modifier) => format!("\x1b[{code};{modifier}{final_byte}").into_bytes(),
      None => format!("\x1b[{code}{final_byte}").into_bytes(),
    }
  };
  let cursor = |final_byte: char| -> Vec<u8> {
    if mods.xterm().is_none() && app_cursor {
      format!("\x1bO{final_byte}").into_bytes()
    } else {
      csi(if mods.xterm().is_some() { "1" } else { "" }, final_byte)
    }
  };
  let tilde = |code: &str| csi(code, '~');
  Some(match key {
    "enter" if mods.shift && !mods.alt && !mods.control => b"\x1b[13;2u".to_vec(),
    "enter" => b"\r".to_vec(),
    "tab" if mods.shift => b"\x1b[Z".to_vec(),
    "tab" => b"\t".to_vec(),
    "escape" => b"\x1b".to_vec(),
    "backspace" if mods.alt => b"\x1b\x7f".to_vec(),
    "backspace" => b"\x7f".to_vec(),
    "left" if mods.alt && !mods.control => b"\x1bb".to_vec(),
    "right" if mods.alt && !mods.control => b"\x1bf".to_vec(),
    "up" => cursor('A'),
    "down" => cursor('B'),
    "right" => cursor('C'),
    "left" => cursor('D'),
    "home" => cursor('H'),
    "end" => cursor('F'),
    "delete" => tilde("3"),
    "pageup" => tilde("5"),
    "pagedown" => tilde("6"),
    "insert" => tilde("2"),
    "f1" => function_low('P', mods),
    "f2" => function_low('Q', mods),
    "f3" => function_low('R', mods),
    "f4" => function_low('S', mods),
    "f5" => tilde("15"),
    "f6" => tilde("17"),
    "f7" => tilde("18"),
    "f8" => tilde("19"),
    "f9" => tilde("20"),
    "f10" => tilde("21"),
    "f11" => tilde("23"),
    "f12" => tilde("24"),
    _ => return None,
  })
}

/// Encode F1 through F4 with the appropriate escape sequence for their modifiers.
fn function_low(final_byte: char, mods: Modifiers) -> Vec<u8> {
  match mods.xterm() {
    Some(modifier) => format!("\x1b[1;{modifier}{final_byte}").into_bytes(),
    None => format!("\x1bO{final_byte}").into_bytes(),
  }
}
