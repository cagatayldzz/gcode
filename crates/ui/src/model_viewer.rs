//! A 3D model the mouse turns: drag to rotate, scroll to zoom, and buttons for the named views. A changed model shows both of its
//! versions, which are turned together.

use crate::strings::tr;
use crate::{
  change_view::{ImageChanges, PreviewVersions},
  model_preview::{Model, ANGLES, DEFAULT_PITCH, PREVIEW_SIZE},
};
use gpui_kit::{
  base::Selectable as _,
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex, ActiveTheme as _, Sizable as _,
  },
  *,
};
use std::sync::Arc;

/// A model with its first picture, made on a background thread.
pub(crate) type LoadedModels = PreviewVersions<(Arc<Model>, Arc<RenderImage>)>;

/// The most the pitch tilts, so the model never turns over.
const MAX_PITCH: f32 = 89.0;

/// Degrees turned by one pixel of dragging.
const DEGREES_PER_PIXEL: f32 = 0.5;

/// The room around the pictures in the canvas, between them, and for the title above each (see [`ImageChanges::view`]).
const CANVAS_PADDING: f32 = 16.0;
const PANE_GAP: f32 = 16.0;
const PANE_TITLE: f32 = 32.0;

/// The most pixels a picture has, so that a drawing on the processor stays quick in a large window.
const MAX_PICTURE_PIXELS: f32 = 1_000_000.0;

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;

/// Reads a GLB and draws its first picture.
pub(crate) fn load_model(bytes: Vec<u8>) -> Result<(Arc<Model>, Arc<RenderImage>), String> {
  let model = Model::parse(bytes)?;
  let image = model.render(PREVIEW_SIZE, PREVIEW_SIZE, 0.0, DEFAULT_PITCH, 1.0)?;
  Ok((Arc::new(model), image))
}

/// Owns the camera and render state of an interactive model preview.
pub(crate) struct ModelViewer {
  original: Option<Arc<Model>>,
  current: Option<Arc<Model>>,
  images: ImageChanges,
  yaw: f32,
  pitch: f32,
  zoom: f32,
  /// The size in pixels of the pictures: that of the room one of them has in the canvas, so that they fill it.
  picture: (u32, u32),
  /// The canvas as it was last measured, in points.
  canvas: Option<Size<Pixels>>,
  /// Where the pointer was when it last moved with the button down.
  drag: Option<Point<Pixels>>,
  /// The drawing in progress. The view asks for one more when it changed meanwhile, so a fast drag draws the latest view and not each one.
  task: Option<Task<()>>,
  stale: bool,
  error: Option<SharedString>,
}

impl ModelViewer {
  /// Initialize preview state for the supplied original or current models.
  pub(crate) fn new(models: LoadedModels) -> Self {
    let (original, original_image) = models.original.unzip();
    let (current, current_image) = models.current.unzip();
    Self {
      original,
      current,
      images: PreviewVersions { original: original_image, current: current_image },
      yaw: 0.0,
      pitch: DEFAULT_PITCH,
      zoom: 1.0,
      picture: (PREVIEW_SIZE, PREVIEW_SIZE),
      canvas: None,
      drag: None,
      task: None,
      stale: false,
      error: None,
    }
  }

  /// Draws the models again from the current view, once the drawing in progress is over.
  fn redraw(&mut self, cx: &mut Context<Self>) {
    if self.task.is_some() {
      self.stale = true;
      return;
    }
    let (yaw, pitch, zoom) = (self.yaw, self.pitch, self.zoom);
    let (width, height) = self.picture;
    let (original, current) = (self.original.clone(), self.current.clone());
    let work = cx.background_executor().spawn(async move {
      let draw = |model: Option<Arc<Model>>| model.map(|model| model.render(width, height, yaw, pitch, zoom)).transpose();
      Ok::<_, String>((draw(original)?, draw(current)?))
    });
    self.task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        this.task = None;
        match result {
          Ok((original, current)) => {
            this.images = PreviewVersions { original, current };
            this.error = None;
          }
          Err(message) => this.error = Some(message.into()),
        }
        if std::mem::take(&mut this.stale) {
          this.redraw(cx);
        }
        cx.notify();
      });
    }));
  }

  /// Draws the pictures for the room the canvas has: the model is then cut only by the edges of the canvas, not by a square.
  fn resize(&mut self, canvas: Size<Pixels>, scale: f32, cx: &mut Context<Self>) {
    if self.canvas == Some(canvas) {
      return;
    }
    self.canvas = Some(canvas);
    let panes = self.original.is_some() as u32 + self.current.is_some() as u32;
    let panes = panes.max(1) as f32;
    let width = ((f32::from(canvas.width) - 2.0 * CANVAS_PADDING - (panes - 1.0) * PANE_GAP) / panes).max(64.0);
    let height = (f32::from(canvas.height) - 2.0 * CANVAS_PADDING - PANE_TITLE).max(64.0);
    // One picture pixel per screen pixel, fewer when that would be too many.
    let sharpness = scale.min((MAX_PICTURE_PIXELS / (width * height)).sqrt());
    let picture = ((width * sharpness) as u32, (height * sharpness) as u32);
    if picture != self.picture {
      self.picture = picture;
      self.redraw(cx);
    }
  }

  /// Update the models displayed by the preview.
  fn show(&mut self, yaw: f32, cx: &mut Context<Self>) {
    (self.yaw, self.pitch, self.zoom) = (yaw, DEFAULT_PITCH, 1.0);
    self.redraw(cx);
  }

  /// Change the camera orientation in response to a drag.
  fn rotate(&mut self, from: Point<Pixels>, to: Point<Pixels>, cx: &mut Context<Self>) {
    self.yaw = (self.yaw + f32::from(to.x - from.x) * DEGREES_PER_PIXEL).rem_euclid(360.0);
    self.pitch = (self.pitch + f32::from(to.y - from.y) * DEGREES_PER_PIXEL).clamp(-MAX_PITCH, MAX_PITCH);
    self.redraw(cx);
  }

  /// Adjust the view distance from the zoom gesture.
  fn zoom_by(&mut self, lines: f32, cx: &mut Context<Self>) {
    let zoom = (self.zoom * (lines * 0.1).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
    if zoom != self.zoom {
      self.zoom = zoom;
      self.redraw(cx);
    }
  }
}

impl Render for ModelViewer {
  /// Display the most recent render and route camera gestures back to the viewer.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let at_view = |yaw: f32| self.yaw.rem_euclid(360.0) == yaw.rem_euclid(360.0) && self.pitch == DEFAULT_PITCH && self.zoom == 1.0;
    let toolbar = h_flex()
      .justify_center()
      .items_center()
      .gap_2()
      .p_2()
      .children(ANGLES.into_iter().map(|(title, yaw)| {
        Button::new(title).ghost().small().label(tr(title)).selected(at_view(yaw)).on_click(cx.listener(move |this, _, _, cx| this.show(yaw, cx)))
      }))
      .child(Label::new(tr("modelViewerDragToRotateScrollToZoom")).text_color(theme.muted_foreground));
    let viewer = cx.entity();
    v_flex()
      .size_full()
      .min_h_0()
      .child(toolbar)
      .children(self.error.clone().map(|message| Label::new(message).px_4().text_color(theme.muted_foreground)))
      .child(
        div()
          .id("model-canvas")
          .relative()
          .flex()
          .flex_1()
          .min_h_0()
          .cursor_grab()
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, _| {
              this.drag = Some(event.position);
            }),
          )
          .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            let Some(from) = this.drag else { return };
            if event.pressed_button != Some(MouseButton::Left) {
              this.drag = None;
              return;
            }
            this.drag = Some(event.position);
            this.rotate(from, event.position, cx);
          }))
          .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.drag = None))
          .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.drag = None))
          .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
            this.zoom_by(f32::from(event.delta.pixel_delta(px(16.)).y) / 16.0, cx);
          }))
          .child(self.images.view(cx))
          // Measures the canvas; the pictures are drawn again when its size changes.
          .child(
            canvas(
              move |bounds, window, cx| {
                let (size, scale) = (bounds.size, window.scale_factor());
                if viewer.read(cx).canvas != Some(size) {
                  let viewer = viewer.clone();
                  window.defer(cx, move |_, cx| viewer.update(cx, |this, cx| this.resize(size, scale, cx)));
                }
              },
              |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
          ),
      )
  }
}
