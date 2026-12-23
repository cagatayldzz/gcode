//! The colors a user can change on top of the built-in appearances, and the file format they travel in. A value is `#rrggbb`;
//! anything else is refused on import and ignored in the preferences.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The colors that can be changed, by the name used in files.
pub const THEME_TOKENS: [&str; 12] =
  ["background", "text", "text_secondary", "surface", "surface_alt", "widget", "border", "accent", "link", "new", "deleted", "modified"];

/// Changed colors, keyed `light.text` or `dark.background`.
pub type ThemeColors = BTreeMap<String, String>;

/// Whether `value` is a `#rrggbb` color.
pub fn is_color(value: &str) -> bool {
  value.strip_prefix('#').is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Whether `key` names a color of one of the appearances.
pub(crate) fn is_key(key: &str) -> bool {
  key.split_once('.').is_some_and(|(mode, token)| matches!(mode, "light" | "dark") && THEME_TOKENS.contains(&token))
}

/// The valid entries of a JSON object; the rest is dropped.
pub(crate) fn valid_colors(value: Option<&Value>) -> ThemeColors {
  value
    .and_then(Value::as_object)
    .into_iter()
    .flatten()
    .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
    .filter(|(key, value)| is_key(key) && is_color(value))
    .collect()
}

/// The changed colors as a theme file.
pub fn export_theme(colors: &ThemeColors) -> String {
  let mode = |mode: &str| -> Map<String, Value> {
    colors.iter().filter_map(|(key, value)| Some((key.strip_prefix(mode)?.strip_prefix('.')?.to_owned(), json!(value)))).collect()
  };
  serde_json::to_string_pretty(&json!({ "light": mode("light"), "dark": mode("dark") })).unwrap_or_default()
}

/// Reads a theme file. Unlike loading the preferences it says what is wrong instead of dropping it.
pub fn import_theme(text: &str) -> Result<ThemeColors, String> {
  let root: Value = serde_json::from_str(text).map_err(|error| format!("This is not a theme file: {error}"))?;
  let root = root.as_object().ok_or("This is not a theme file: it should hold \"light\" and \"dark\" colors.")?;
  let mut colors = ThemeColors::new();
  for (mode, values) in root {
    if !matches!(mode.as_str(), "light" | "dark") {
      return Err(format!("\"{mode}\" is not an appearance; use \"light\" or \"dark\"."));
    }
    for (token, value) in values.as_object().ok_or(format!("\"{mode}\" should hold colors by name."))? {
      if !THEME_TOKENS.contains(&token.as_str()) {
        return Err(format!("\"{token}\" is not a color that can be changed."));
      }
      let value = value.as_str().filter(|value| is_color(value)).ok_or(format!("{mode}.{token} should be a color like #1f2328."))?;
      colors.insert(format!("{mode}.{token}"), value.to_owned());
    }
  }
  if colors.is_empty() {
    return Err("The theme file changes no color.".into());
  }
  Ok(colors)
}
