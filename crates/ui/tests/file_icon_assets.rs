//! Checks that the desktop asset source can render the bundled file icons without an icon font.

use gpui_kit::{size, AssetSource, DevicePixels, SvgRenderer, SvgSize};
use std::sync::Arc;
use ws_ui::Assets;

/// Rasterize every SVG at the editor slot size and verify it produces a visible mask.
#[test]
fn all_bundled_file_icons_are_visible_and_component_icons_remain_available() {
  let assets = Arc::new(Assets);
  let paths = assets.list("file-icons/").unwrap();
  assert_eq!(paths.len(), 54);
  assert!(assets.load("icons/file-text.svg").unwrap().is_some());
  assert!(assets.load("file-icons/unknown.svg").unwrap().is_none());

  let renderer = SvgRenderer::new(assets.clone());
  for path in paths {
    let bytes = assets.load(path.as_ref()).unwrap().expect("listed SVG exists");
    let svg = renderer.parse_svg(&bytes).unwrap_or_else(|error| panic!("{path}: {error}"));
    let image = renderer.render_parsed(&svg, SvgSize::Size(size(DevicePixels(16), DevicePixels(16)))).unwrap();
    assert!(image.as_bytes(0).unwrap().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0), "{path} is transparent");
  }
}
