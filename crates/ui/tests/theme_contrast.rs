//! Checks that the text of both appearances stays readable, so a palette edit that makes it faint fails here.

use ws_ui::{contrast_ratio, palette_contrast};

#[test]
fn contrast_follows_the_wcag_definition() {
  let black = gpui_kit::hsla(0., 0., 0., 1.);
  let white = gpui_kit::hsla(0., 0., 1., 1.);
  assert!((contrast_ratio(black, white) - 21.0).abs() < 0.1);
  assert!((contrast_ratio(white, white) - 1.0).abs() < 0.001);
}

#[test]
fn both_appearances_keep_their_text_readable() {
  for dark in [true, false] {
    for (name, ratio, least) in palette_contrast(dark) {
      assert!(ratio >= least, "{name} has contrast {ratio:.2} in the {} appearance; it needs {least}", if dark { "dark" } else { "light" });
    }
  }
}
