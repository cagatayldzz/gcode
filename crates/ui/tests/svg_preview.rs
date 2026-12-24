//! Exercises editor SVG preview sizing against small icons and rectangular artwork.

// The included files ask the interface's language layer for their texts.
#[allow(unused_imports)]
mod strings {
  pub use ws_ui::strings::{tr, trf, trn};
}

#[path = "../src/editor/svg_preview.rs"]
#[allow(dead_code)]
mod svg_preview;

use gpui_kit::{point, px, size, Bounds, DevicePixels, ObjectFit, SvgRenderer};
use std::sync::Arc;
use svg_preview::SvgDocument;
use ws_ui::Assets;

/// A small packaged icon should be rerendered at the pane's display resolution.
#[test]
fn small_svg_icons_render_at_display_resolution_without_overflow() {
  let renderer = SvgRenderer::new(Arc::new(Assets));
  let bytes = include_bytes!("../assets/seti/svg/scss.svg");
  let document = SvgDocument::parse(bytes, &renderer).unwrap();
  let viewport = size(px(900.0), px(600.0));
  let width = document.render_width(viewport, 2.0).unwrap();
  assert_eq!(width, DevicePixels(1200));

  let image = document.rasterize(width, &renderer).unwrap();
  assert_eq!(image.size(0), size(DevicePixels(1200), DevicePixels(1200)));
  let pane = Bounds::new(point(px(10.0), px(20.0)), viewport);
  let contained = ObjectFit::Contain.get_bounds(pane, image.size(0));
  assert_eq!(contained, Bounds::new(point(px(160.0), px(20.0)), size(px(600.0), px(600.0))));
}

/// A narrow SVG keeps its aspect ratio and respects the texture budget on a large display.
#[test]
fn portrait_svg_fits_the_pane_and_stays_within_the_pixel_budget() {
  let renderer = SvgRenderer::new(Arc::new(Assets));
  let artwork = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200"><rect width="100" height="200"/></svg>"#;
  let document = SvgDocument::parse(artwork, &renderer).unwrap();
  let width = document.render_width(size(px(5000.0), px(5000.0)), 2.0).unwrap();
  assert_eq!(width, DevicePixels(2048));
  let image = document.rasterize(width, &renderer).unwrap();
  assert_eq!(image.size(0), size(DevicePixels(2048), DevicePixels(4096)));
  assert!(document.render_width(size(px(0.0), px(100.0)), 2.0).is_none());
}
