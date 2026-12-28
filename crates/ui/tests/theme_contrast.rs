//! Checks that the text of both appearances stays readable, so a palette edit that makes it faint fails here.

use ws_storage::PaletteChoice;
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
  let families =
    [PaletteChoice::GitHub, PaletteChoice::Carbon, PaletteChoice::Own, PaletteChoice::Vercel, PaletteChoice::AzureDevOps, PaletteChoice::GitLab];
  for family in families {
    for dark in [true, false] {
      for (name, ratio, least) in palette_contrast(family, dark) {
        assert!(ratio >= least, "{name} has contrast {ratio:.2} in {family:?}, {}; it needs {least}", if dark { "dark" } else { "light" });
      }
    }
  }
}

#[test]
fn a_custom_color_that_makes_text_faint_is_reported() {
  let changes = [("light.text".to_string(), "#f0f0f0".to_string())].into();
  assert!(ws_ui::contrast_of(PaletteChoice::GitHub, false, &changes).iter().any(|(_, ratio, least)| ratio < least));
  assert!(
    ws_ui::contrast_of(PaletteChoice::GitHub, true, &changes).iter().all(|(_, ratio, least)| ratio >= least),
    "only the light appearance changed"
  );
}

#[test]
fn a_custom_accent_that_hides_the_focus_outline_is_reported() {
  let changes = [("light.accent".to_string(), "#c0c0c0".to_string())].into();
  let weak: Vec<_> =
    ws_ui::contrast_of(PaletteChoice::GitHub, false, &changes).into_iter().filter(|(_, ratio, least)| ratio < least).map(|(name, ..)| name).collect();
  assert!(weak.contains(&"the focus outline on the window"), "reported: {weak:?}");
  assert!(weak.contains(&"text on the accent color"), "reported: {weak:?}");
}
