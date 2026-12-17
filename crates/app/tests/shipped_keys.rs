//! Checks the keys the commands ship with, on every system: nothing is bound twice once the modifiers are changed for the platform.

use std::collections::HashSet;
use ws_app::platform_binding;

#[test]
fn shipped_keys_do_not_collide_on_any_system() {
  for mac in [true, false] {
    let mut seen = HashSet::new();
    for key in ws_ui::shipped_keys() {
      let bound = platform_binding(mac, key.keys, key.context);
      assert!(seen.insert(bound.clone()), "{bound:?} is bound twice (mac: {mac}) by {}", key.action.name());
    }
    assert!(seen.len() > 30, "the catalog ships too few keys");
  }
}
