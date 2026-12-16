//! Checks the sizes at which large-file mode turns features off.

use ws_ui::large_file::{features_for, LANGUAGE_SERVER_OFF_BYTES, MINIMAP_OFF_BYTES};

#[test]
fn features_switch_off_at_their_stated_sizes() {
  let small = features_for(10 * 1024);
  assert!(small.minimap && small.language_server && !small.limited());
  let edge = features_for(MINIMAP_OFF_BYTES - 1);
  assert!(edge.minimap && !edge.limited());
  let large = features_for(MINIMAP_OFF_BYTES.max(LANGUAGE_SERVER_OFF_BYTES));
  assert!(!large.minimap && !large.language_server && !large.sticky_scroll && large.limited());
  assert!(features_for(0).minimap);
}
