//! How attachments are shown: the tiles above a message box and under a sent message, and the underlined
//! marks in the text. A conversation and the window of a new one share all of it.

use crate::attachment_marks::{find, insertion, Kind};
// Re-exported so that the views of attachments keep one place to take these from.
pub(crate) use crate::attachment_tokens::{drop_deleted, sync_tokens};
// Two globs below export the derive of `IntoElement`, so it is named here.
use gpui_kit::IntoElement;
use gpui_kit::{
  base::SelectableText,
  component::{
    attachment::{Attachment, AttachmentMedia},
    input::{InlineTokenContext, TextareaState},
    ActiveTheme as _, Icon, Sizable as _,
  },
  prelude::*,
  *,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// What a click on a tile does.
pub(crate) type TileAction = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The longest side, in pixels, of the still picture taken from a video.
#[cfg(target_os = "macos")]
const FRAME_SIZE: &str = "640";

/// How long the system may take over the still picture of a video before the icon stays instead.
#[cfg(target_os = "macos")]
const FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// The longest side, in pixels, of the small copy that fills a tile behind its picture. So few pixels are cheap to blur and to keep,
/// and stretching them over the tile softens them further.
const BACKDROP_SIZE: u32 = 48;

/// How strongly the small copy is blurred, in its own pixels.
const BACKDROP_BLUR: f32 = 2.;

/// The largest picture file that is read to make a backdrop; a bigger one gets none.
const BACKDROP_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The blurred copy of a picture, made once per file for as long as the app runs.
enum Backdrop {}

impl Asset for Backdrop {
  type Source = PathBuf;
  type Output = Option<Arc<RenderImage>>;

  /// Reads and blurs on a background thread, so that a big picture does not stop the window.
  // An `async fn` would borrow the `App`, which the future must outlive.
  #[allow(clippy::manual_async_fn)]
  fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
    let renderer = cx.svg_renderer();
    async move { backdrop(&source, renderer) }
  }
}

/// A small blurred copy of the picture at `path`; nothing for a file that cannot be read as a picture.
fn backdrop(path: &Path, renderer: SvgRenderer) -> Option<Arc<RenderImage>> {
  use std::io::Read as _;
  let format = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
    "png" => ImageFormat::Png,
    "jpg" | "jpeg" => ImageFormat::Jpeg,
    "gif" => ImageFormat::Gif,
    "webp" => ImageFormat::Webp,
    "bmp" => ImageFormat::Bmp,
    _ => return None,
  };
  let mut bytes = Vec::new();
  std::fs::File::open(path).ok()?.take(BACKDROP_MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
  if bytes.len() as u64 > BACKDROP_MAX_BYTES {
    return None;
  }
  let decoded = Image::from_bytes(format, bytes).to_image_data(renderer).ok()?;
  let size = decoded.size(0);
  let (width, height) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
  // The channels are in the order the renderer wants; shrinking and blurring treat them all alike, so the order stays.
  let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, decoded.as_bytes(0)?)?;
  let longest = width.max(height).max(1);
  let small = image::imageops::thumbnail(&pixels, (width * BACKDROP_SIZE / longest).max(1), (height * BACKDROP_SIZE / longest).max(1));
  Some(Arc::new(RenderImage::new(vec![image::Frame::new(image::imageops::fast_blur(&small, BACKDROP_BLUR))])))
}

/// The whole picture in the middle of its parent, never cut and never enlarged, over a blurred copy of itself that covers the rest.
fn framed_picture(path: PathBuf, window: &mut Window, cx: &mut App) -> AnyElement {
  // Until the copy is ready, and for a file that gives none, only the picture shows.
  let behind = window.use_asset::<Backdrop>(&path, cx).flatten();
  div()
    .relative()
    .size_full()
    .overflow_hidden()
    .children(behind.map(|behind| img(behind).absolute().inset_0().size_full().object_fit(ObjectFit::Cover)))
    .child(img(path).absolute().inset_0().size_full().object_fit(ObjectFit::ScaleDown))
    .into_any_element()
}

/// Reads a still picture out of a video, once per video for as long as the app runs.
enum VideoFrame {}

impl Asset for VideoFrame {
  type Source = PathBuf;
  type Output = Option<PathBuf>;

  /// Runs on a background thread, so the wait for the system stops nothing.
  // An `async fn` would borrow the `App`, which the future must outlive.
  #[allow(clippy::manual_async_fn)]
  fn load(source: Self::Source, _: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
    async move { video_frame(&source) }
  }
}

/// The still picture of a video, made by Quick Look and kept in the app's data folder, so that it is made only once.
#[cfg(target_os = "macos")]
fn video_frame(video: &Path) -> Option<PathBuf> {
  use std::hash::{Hash as _, Hasher as _};
  let details = std::fs::metadata(video).ok()?;
  // A file written anew under the same name gets a folder of its own, and so a new picture.
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  (video, details.len(), details.modified().ok()).hash(&mut hasher);
  let folder = ws_storage::data_dir().join("thumbnails").join(format!("{:016x}", hasher.finish()));
  let frame = folder.join(format!("{}.png", video.file_name()?.to_string_lossy()));
  if frame.is_file() {
    return Some(frame);
  }
  std::fs::create_dir_all(&folder).ok()?;
  let mut child = std::process::Command::new("/usr/bin/qlmanage")
    .args(["-t", "-s", FRAME_SIZE, "-o"])
    .arg(&folder)
    .arg(video)
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .ok()?;
  // Quick Look is known to hang on a damaged file, so it is stopped after a while.
  let started = std::time::Instant::now();
  while child.try_wait().ok()?.is_none() {
    if started.elapsed() > FRAME_TIMEOUT {
      let _ = child.kill();
      let _ = child.wait();
      break;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  }
  frame.is_file().then_some(frame)
}

/// Other systems have no program that is sure to be there, so a video shows its icon.
#[cfg(not(target_os = "macos"))]
fn video_frame(_: &Path) -> Option<PathBuf> {
  None
}

/// The name of an attachment as it is read: without the time the app puts in front of the copies it keeps.
pub(crate) fn display_name(path: &Path) -> String {
  let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
  let kept = path.parent().is_some_and(|folder| folder == ws_storage::data_dir().join("attachments"));
  match name.split_once('-') {
    Some((stamp, rest)) if kept && stamp.bytes().all(|byte| byte.is_ascii_digit()) => rest.to_string(),
    _ => name,
  }
}

/// What fills a tile or a preview: the picture itself, a frame of a video with a play mark, or the icon of a file or folder.
#[derive(IntoElement)]
pub(crate) struct Preview {
  path: PathBuf,
  /// Whether a picture is shown whole over its blurred copy instead of being cut to fill the space.
  framed: bool,
}

impl Preview {
  /// The preview of the attachment at `path`; its parent decides the size.
  pub(crate) fn new(path: impl Into<PathBuf>) -> Self {
    Self { path: path.into(), framed: false }
  }

  /// Shows a picture, or the frame of a video, whole with blurred sides. For places large enough to look at it.
  pub(crate) fn framed(mut self) -> Self {
    self.framed = true;
    self
  }
}

impl RenderOnce for Preview {
  /// Fills its parent; the frame of a video appears once it has been read.
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let middle = || div().size_full().flex().items_center().justify_center();
    let framed = self.framed;
    // Small tiles are cut to fill their square; larger places show the whole picture.
    let still = |path: PathBuf, window: &mut Window, cx: &mut App| match framed {
      true => framed_picture(path, window, cx),
      false => img(path).size_full().object_fit(ObjectFit::Cover).into_any_element(),
    };
    match Kind::drawn(&self.path) {
      Kind::Image => still(self.path, window, cx),
      Kind::Video => {
        let frame = window.use_asset::<VideoFrame>(&self.path, cx).flatten();
        let picture = match frame {
          Some(frame) => still(frame, window, cx),
          None => middle().child(Icon::empty().path("icons/film.svg").size_6().text_color(muted)).into_any_element(),
        };
        // The play mark tells a video from a picture. It is larger where the video is large enough to look at.
        let (room, mark) = match framed {
          true => (rems(3.5), rems(1.75)),
          false => (rems(1.75), rems(1.)),
        };
        div()
          .relative()
          .size_full()
          .child(picture)
          .child(
            middle().absolute().inset_0().child(
              div()
                .size(room)
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(gpui_kit::black().opacity(0.6))
                .child(Icon::empty().path("icons/play.svg").size(mark).text_color(gpui_kit::white())),
            ),
          )
          .into_any_element()
      }
      Kind::File => middle().child(crate::file_icons::sized(&self.path, rems(2.), cx)).into_any_element(),
      Kind::Folder => middle().child(Icon::empty().path("icons/folder.svg").size_6().text_color(muted)).into_any_element(),
    }
  }
}

/// The number of an attachment in the corner of its tile, the same as in its mark. Dark under white, to be read over any picture.
pub(crate) fn number_badge(number: usize) -> Div {
  div()
    .absolute()
    .bottom_1()
    .left_1()
    .px_1()
    .rounded_sm()
    .bg(gpui_kit::black().opacity(0.6))
    .text_xs()
    .text_color(gpui_kit::white())
    .child(format!("#{number}"))
}

/// One attachment as a small square tile with its number. `remove` puts a cross on it; with `open`, a click on it does that.
pub(crate) fn tile(id_prefix: &str, path: &Path, number: Option<usize>, remove: Option<TileAction>, open: Option<TileAction>) -> impl IntoElement {
  let id = SharedString::from(format!("{id_prefix}-attachment-{}", path.display()));
  let group = id.clone();
  let kind = Kind::drawn(path);
  let openable = open.is_some();
  // The Kit draws a picture from its source, rounded with the card; the other kinds bring their own drawing.
  let media = match kind {
    Kind::Image => AttachmentMedia::new().src(path.to_path_buf()),
    _ => AttachmentMedia::new().child(Preview::new(path)),
  };
  // A picture that opens says so under the pointer; a video has its play mark already and the others only take the click.
  let magnifier = (openable && kind == Kind::Image).then(|| {
    div()
      .absolute()
      .inset_0()
      .flex()
      .items_center()
      .justify_center()
      .bg(gpui_kit::black().opacity(0.4))
      .opacity(0.)
      .group_hover(group.clone(), |cover| cover.opacity(1.))
      .child(Icon::empty().path("icons/zoom-in.svg").size_5().text_color(gpui_kit::white()))
  });
  let media = media.when_some(number, |media, number| media.overlay(number_badge(number))).when_some(magnifier, |media, cover| media.overlay(cover));
  // A card without words is a square that its media fills. The Kit adds the cross, the click and the tooltip with the name.
  let card = Attachment::new()
    .id(id.clone())
    .small()
    .axis(Axis::Vertical)
    .media(media)
    .tooltip(display_name(path))
    .when_some(remove, |card, remove| {
      card.on_remove(move |event, window, cx| {
        // The cross lies over a corner of the card, which must not be clicked along with it.
        cx.stop_propagation();
        remove(event, window, cx);
      })
    })
    .when_some(open, |card, open| card.on_click(move |event, window, cx| open(event, window, cx)));
  // The card is no element that can be found or hovered as a group, so it has a holder.
  div().id(id).test_support().group(group).flex_none().when(openable, |tile| tile.cursor_pointer()).child(card)
}

/// How a mark is drawn inside a message box: underlined in the link color of the theme.
pub(crate) fn mark_token(context: &InlineTokenContext, _: &mut Window, cx: &mut App) -> Div {
  div()
    .h(context.line_height())
    .max_w(context.available_width())
    .when(context.is_selected(), |token| token.bg(cx.theme().selection))
    .text_color(cx.theme().link)
    .underline()
    .child(context.token().label().clone())
}

/// Types the mark of the attachment with this number where the cursor is.
pub(crate) fn type_mark(input: &Entity<TextareaState>, path: &Path, number: usize, window: &mut Window, cx: &mut App) {
  let kind = Kind::of(path);
  input.update(cx, |input, cx| {
    let value = input.value();
    let before = value.get(..input.cursor()).unwrap_or(&value);
    let typed = insertion(before, kind, number);
    input.insert(typed, window, cx);
  });
}

/// The words of a sent message, which can be selected, with its marks underlined in the link color.
/// With `whole` all of them are painted as selected.
pub(crate) fn marked_words(id: String, words: String, attachments: &[PathBuf], whole: bool, cx: &App) -> AnyElement {
  // A named project shows as its label, so the marks are looked for in the shortened words.
  let projects: Vec<_> = crate::project_marks::find(&words).collect();
  let words = crate::project_marks::readable(&words).into_owned();
  let mut marked: Vec<_> = find(&words)
    .into_iter()
    .filter_map(|mark| {
      let path = attachments.get(mark.number - 1).filter(|path| Kind::drawn(path) == mark.kind)?;
      Some((mark.range, path.clone()))
    })
    .collect();
  // Each label stands where its mark did, moved back by what the marks before it lost.
  let mut lost = 0;
  for found in projects {
    let (start, length) = (found.range.start - lost, found.label().len());
    lost += found.range.len() - length;
    marked.push((start..start + length, found.path));
  }
  marked.sort_by_key(|(range, _)| range.start);
  let shown = SelectableText::new(SharedString::from(id.clone()), words.clone());
  // Selectable text cannot be told to select everything, so a message selected whole gets the same background by hand.
  let selection = HighlightStyle { background_color: Some(cx.theme().selection), ..HighlightStyle::default() };
  let selected = whole.then_some((0..words.len(), selection));
  if marked.is_empty() {
    return div().cursor_text().child(shown.highlights(selected)).into_any_element();
  }
  let style = HighlightStyle {
    color: Some(cx.theme().link),
    underline: Some(UnderlineStyle { thickness: px(1.), color: Some(cx.theme().link), wavy: false }),
    ..HighlightStyle::default()
  };
  // Highlights may not overlap, so the marks are merged into the background of the selection.
  let highlights: Vec<_> = combine_highlights(selected, marked.iter().map(|(range, _)| (range.clone(), style))).collect();
  div().cursor_text().child(shown.highlights(highlights)).into_any_element()
}

/// Copies the pictures and videos among `paths` into the app's folder of attachments, in the background so that a big one does not
/// stop the window; the order stays. One that cannot be copied is kept as it is: its original file is all there is.
pub(crate) fn keep_media(paths: Vec<PathBuf>, cx: &App) -> Task<Vec<PathBuf>> {
  let folder = ws_storage::data_dir().join("attachments");
  cx.background_executor().spawn(async move {
    paths
      .into_iter()
      .map(|path| {
        if !matches!(Kind::of(&path), Kind::Image | Kind::Video) {
          return path;
        }
        crate::mentions::keep_copy(&path, &folder).unwrap_or_else(|error| {
          ws_activity::error("attachments", || format!("Could not keep a copy of {}: {error}", path.display()));
          path
        })
      })
      .collect()
  })
}
