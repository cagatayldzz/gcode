//! Converts local paths to language-server file URIs and back.
//!
//! A POSIX path `/a/b` is `file:///a/b`. A Windows path `C:\a\b` is `file:///C:/a/b` (the drive keeps its colon, the separators become
//! slashes), and a network path `\\server\share\a` is `file://server/share/a`. The conversion itself works on text, so both styles are
//! covered by tests on every platform; [`file_uri`] and [`file_path`] use the style of the platform the program runs on.

use std::path::{Path, PathBuf};

/// How the paths of a platform are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStyle {
  /// `/home/user/file`; a backslash is an ordinary character of a name.
  Posix,
  /// `C:\Users\user\file` and `\\server\share\file`; both kinds of separator are accepted.
  Windows,
}

impl PathStyle {
  /// The style of the platform this program runs on.
  pub const fn native() -> Self {
    if cfg!(windows) {
      Self::Windows
    } else {
      Self::Posix
    }
  }
}

/// Whether `text` starts with a drive letter and a colon (`C:`).
fn has_drive(text: &str) -> bool {
  let bytes = text.as_bytes();
  bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Appends `text` percent-encoded; slashes and the characters a URI never changes stay as they are.
fn push_encoded(uri: &mut String, text: &str) {
  for byte in text.bytes() {
    match byte {
      b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => uri.push(byte as char),
      other => uri.push_str(&format!("%{other:02X}")),
    }
  }
}

/// The `file://` address of the absolute path written as `text` in `style`.
pub fn uri_from_text(text: &str, style: PathStyle) -> String {
  let mut uri = String::with_capacity(text.len() + 8);
  uri.push_str("file://");
  if style == PathStyle::Posix {
    push_encoded(&mut uri, text);
    return uri;
  }
  // The prefix Windows adds to long and canonical paths names the same file as the plain form.
  let text = match text.strip_prefix(r"\\?\") {
    Some(rest) => match rest.strip_prefix(r"UNC\") {
      Some(unc) => return unc_uri(unc),
      None => rest,
    },
    None => text,
  };
  if let Some(unc) = text.strip_prefix(r"\\").or_else(|| text.strip_prefix("//")) {
    return unc_uri(unc);
  }
  let slashed = text.replace('\\', "/");
  if has_drive(&slashed) {
    // The drive is part of the path: the address has an empty host, then `/C:/…`.
    uri.push('/');
    uri.push_str(&slashed[..1]);
    uri.push(':');
    push_encoded(&mut uri, &slashed[2..]);
  } else {
    push_encoded(&mut uri, &slashed);
  }
  uri
}

/// The address of a network path whose text, without the leading two backslashes, is `server\share\…`.
fn unc_uri(rest: &str) -> String {
  let mut uri = String::from("file://");
  push_encoded(&mut uri, &rest.replace('\\', "/"));
  uri
}

/// Decodes the percent escapes of `text`; `None` for a bad escape or text that is not UTF-8.
fn decode(text: &str) -> Option<String> {
  let bytes = text.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut index = 0;
  while index < bytes.len() {
    if bytes[index] == b'%' {
      let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
      out.push(u8::from_str_radix(hex, 16).ok()?);
      index += 3;
    } else {
      out.push(bytes[index]);
      index += 1;
    }
  }
  String::from_utf8(out).ok()
}

/// The path, written in `style`, of a `file://` address; `None` for any other address and for forms that name no local path (a host on
/// a platform without network paths, or a drive on one that has none).
pub fn path_text_from_uri(uri: &str, style: PathStyle) -> Option<String> {
  let rest = uri.strip_prefix("file://")?;
  // The part before the first slash is the host; empty and `localhost` mean this machine.
  let (host, path) = match rest.find('/') {
    Some(slash) => rest.split_at(slash),
    None => (rest, ""),
  };
  let host = decode(host)?;
  let local = host.is_empty() || host.eq_ignore_ascii_case("localhost");
  let path = decode(path)?;
  match style {
    PathStyle::Posix => local.then_some(path),
    PathStyle::Windows if local => {
      // `/C:/work/main.rs` is the drive C; any other path stays rooted at the current drive.
      let drive = path.strip_prefix('/').filter(|rest| has_drive(rest) && rest[2..].chars().next().is_none_or(|next| next == '/'));
      let mut text = drive.unwrap_or(&path).replace('/', "\\");
      // Servers often write the drive in lower case (`c:`), the way editors do; the paths of this program use upper case, and the
      // documents are looked up by path, so the letter is normalized or diagnostics of an open file would not find it.
      if drive.is_some() {
        text[..1].make_ascii_uppercase();
      }
      Some(text)
    }
    // A host is the server of a network path: `\\server\share\…`.
    PathStyle::Windows => Some(format!(r"\\{host}{}", path.replace('/', "\\"))),
  }
}

/// The `file://` address of an absolute path.
pub fn file_uri(path: &Path) -> String {
  uri_from_text(&path.to_string_lossy(), PathStyle::native())
}

/// The path of a `file://` address, or `None` for any other address.
pub fn file_path(uri: &str) -> Option<PathBuf> {
  path_text_from_uri(uri, PathStyle::native()).map(PathBuf::from)
}
