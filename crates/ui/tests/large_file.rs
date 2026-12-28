//! Checks the sizes at which large-file mode turns features off.

use ws_ui::large_file::{features_for, LANGUAGE_SERVER_OFF_BYTES};

#[test]
fn features_switch_off_at_their_stated_sizes() {
  let small = features_for(10 * 1024);
  assert!(small.language_server && !small.limited());
  let edge = features_for(LANGUAGE_SERVER_OFF_BYTES - 1);
  assert!(edge.language_server && !edge.limited());
  let large = features_for(LANGUAGE_SERVER_OFF_BYTES);
  assert!(!large.language_server && large.limited());
  assert!(features_for(0).language_server);
}
