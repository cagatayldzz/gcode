//! Fits SVG previews into the editor pane and rasterizes them at display resolution.

use crate::strings::tr;
use gpui_kit::{
  component::{
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
    v_flex,
  },
  *,
};
use std::sync::Arc;

/// Bounds the memory used by one SVG preview, including on high-density displays.
const MAX_PREVIEW_EDGE: f32 = 4096.0;

/// Retains the parsed vector artwork and its measured aspect ratio across resizes.
pub(super) struct SvgDocument {
  svg: ParsedSvg,
  natural_size: Size<DevicePixels>,
}

impl SvgDocument {
  /// Parse once and measure the aspect ratio with a small raster instead of using intrinsic pixel dimensions.
  pub(super) fn parse(bytes: &[u8], renderer: &SvgRenderer) -> Result<Self, String> {
    let svg = renderer.parse_svg(bytes).map_err(|error| error.to_string())?;
    let probe = renderer.render_parsed(&svg, SvgSize::Size(size(DevicePixels(256), DevicePixels(256)))).map_err(|error| error.to_string())?;
    Ok(Self { svg, natural_size: probe.size(0) })
  }

  /// Choose a render width for the contained image in physical display pixels.
  pub(super) fn render_width(&self, viewport: Size<Pixels>, scale: f32) -> Option<DevicePixels> {
    if viewport.width <= Pixels::ZERO || viewport.height <= Pixels::ZERO {
      return None;
    }
    let available = ObjectFit::Contain.get_bounds(Bounds::new(point(Pixels::ZERO, Pixels::ZERO), viewport), self.natural_size).size;
    let width = f32::from(available.width) * scale;
    let height = f32::from(available.height) * scale;
    let cap = (MAX_PREVIEW_EDGE / width.max(height)).min(1.0);
    Some(DevicePixels((width * cap).ceil().max(1.0) as i32))
  }

  /// Render full-color artwork at the requested width while preserving its native ratio.
  pub(super) fn rasterize(&self, width: DevicePixels, renderer: &SvgRenderer) -> Result<Arc<RenderImage>, String> {
    renderer.render_parsed(&self.svg, SvgSize::Size(size(width, width))).map_err(|error| error.to_string())
  }
}

/// Owns one SVG preview and coalesces pane resize requests while rasterizing.
pub(super) struct SvgPreview {
  document: Arc<SvgDocument>,
  requested: Option<DevicePixels>,
  image: Option<Arc<RenderImage>>,
  task: Option<Task<()>>,
  error: Option<SharedString>,
}

impl SvgPreview {
  /// Create the preview whose render size will be decided by the laid-out pane.
  pub(super) fn new(document: Arc<SvgDocument>) -> Self {
    Self { document, requested: None, image: None, task: None, error: None }
  }

  /// Record the newest size and start a background render if the preview is idle.
  fn request(&mut self, width: DevicePixels, cx: &mut Context<Self>) {
    if self.requested == Some(width) {
      return;
    }
    self.requested = Some(width);
    if self.task.is_none() {
      self.rasterize(width, cx);
    }
  }

  /// Render off the UI thread, then handle the latest size if the pane changed again.
  fn rasterize(&mut self, width: DevicePixels, cx: &mut Context<Self>) {
    let document = self.document.clone();
    let renderer = cx.svg_renderer();
    let work = cx.background_executor().spawn(async move { document.rasterize(width, &renderer) });
    self.task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.task = None;
        if let Some(latest) = this.requested.filter(|latest| *latest != width) {
          this.rasterize(latest, cx);
        } else {
          match result {
            Ok(image) => {
              this.image = Some(image);
              this.error = None;
            }
            Err(error) => {
              this.image = None;
              this.error = Some(error.into());
            }
          }
          cx.notify();
        }
      });
    }));
  }
}

// Paint from the actual pane bounds so intrinsic image dimensions cannot affect layout.
impl Render for SvgPreview {
  /// Center and contain the preview, and rerasterize it when the pane or display scale changes.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let preview = cx.weak_entity();
    let image = self.image.clone();
    div()
      .relative()
      .size_full()
      .child(
        canvas(
          move |bounds, window, cx| {
            let Some(preview) = preview.upgrade() else { return };
            let state = preview.read(cx);
            let Some(width) = state.document.render_width(bounds.size, window.scale_factor()).filter(|width| state.requested != Some(*width)) else {
              return;
            };
            // The next render request belongs to the view, after the layout pass has ended.
            window.defer(cx, move |_, cx| preview.update(cx, |state, cx| state.request(width, cx)));
          },
          move |bounds, _, window, _| {
            let Some(image) = &image else { return };
            if bounds.size.width <= Pixels::ZERO || bounds.size.height <= Pixels::ZERO {
              return;
            }
            let fitted = ObjectFit::Contain.get_bounds(bounds, image.size(0));
            let _ = window.paint_image(bounds, fitted, Corners::default(), image.clone(), 0, false);
          },
        )
        .absolute()
        .inset_4(),
      )
      .children(self.error.clone().map(|error| {
        v_flex().size_full().child(
          Empty::new().size_full().header(
            EmptyHeader::new()
              .title(EmptyTitle::new().child(tr("svgPreviewImagePreviewUnavailable")))
              .description(EmptyDescription::new().child(error)),
          ),
        )
      }))
  }
}
