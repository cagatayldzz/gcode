//! The extension is only a switch.

#[test]
fn the_extension_is_known_by_the_id_the_window_checks() {
  let extension = ws_spotify::extension();
  assert_eq!(extension.info().id, "spotify");
  assert!(extension.panel().is_none());
}
