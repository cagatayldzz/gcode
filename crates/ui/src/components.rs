//! Interface pieces used in more than one place.

use crate::menu::MenuOnRightClick as _;
use crate::strings::{tr, trf};
use crate::theme::{colors, project_color, row_divider, Colors, FONT_SIZE, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    clipboard::Clipboard,
    dialog::{AlertDialog, Dialog, DialogEntrance},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode, ScrollbarThumbStyle},
    skeleton::Skeleton,
    text::{TextView, TextViewStyle},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
  },
  *,
};
use std::{rc::Rc, time::Duration};
use ws_process::Server;
use ws_storage::{Project, ProjectAction};

/// How long one step of a mark that says work is going on lasts. Such a mark stays on screen for minutes and every frame of it
/// draws the whole window again, so it moves in steps, not at the refresh rate of the display.
const WORK_STEP: Duration = Duration::from_millis(100);

/// The endless animation of such a mark: `steps` steps a round, on the clock all of them share, so that any number of marks
/// costs one redraw per step.
pub(crate) fn working_animation(steps: u32) -> Animation {
  Animation::new(WORK_STEP * steps).repeat_synced().with_steps(steps as usize)
}

/// The spinner of work that goes on for long, such as an assistant's turn. The Kit's `Spinner` is for short waits: it redraws
/// with every frame of the display.
pub(crate) fn working_spinner(id: impl Into<ElementId>, color: Hsla) -> impl IntoElement {
  Icon::new(IconName::Loader)
    .xsmall()
    .text_color(color)
    .with_animation(id, working_animation(8), |icon, turned| icon.transform(Transformation::rotate(percentage(turned))))
}

/// Words that say what is being done right now, slowly fading out and back in.
pub(crate) fn working_text(words: impl Into<SharedString>) -> impl IntoElement {
  let words: SharedString = words.into();
  div()
    .min_w_0()
    .child(words.clone())
    .with_animation(words, working_animation(16), |line, faded| line.opacity(1. - 0.5 * (faded * std::f32::consts::PI).sin()))
}

/// The one mark for reading something again, everywhere.
pub(crate) const REFRESH_ICON: &str = "icons/rotate-cw.svg";

/// How long the refresh mark takes to turn once.
const SPIN: Duration = Duration::from_millis(600);

/// Makes a plain element that takes clicks usable without a pointer and known to a screen reader as a button: Tab reaches it,
/// Enter and Space click it, and the focus shows while the keyboard moves it. A press with the pointer leaves the focus where it
/// is, as with the Kit's buttons. The element still needs its own name when its text does not give one.
pub(crate) trait KeyboardStop: StatefulInteractiveElement + Styled {
  /// For an element that has a border of its own: the border takes the focus color.
  fn keyboard_stop(self, cx: &App) -> Self {
    let ring = cx.theme().ring;
    self
      .role(gpui_kit::accesskit::Role::Button)
      .tab_index(0)
      .focus_visible(move |style| style.border_color(ring))
      .on_any_mouse_down(|_, window, _| window.prevent_default())
  }

  /// For an element without a border: one is drawn while it has the keyboard focus.
  fn keyboard_row(self, cx: &App) -> Self {
    let ring = cx.theme().ring;
    self
      .role(gpui_kit::accesskit::Role::Button)
      .tab_index(0)
      .focus_visible(move |style| style.border_1().border_color(ring))
      .on_any_mouse_down(|_, window, _| window.prevent_default())
  }
}

/// Every clickable element can be made a keyboard stop.
impl<E: StatefulInteractiveElement + Styled> KeyboardStop for E {}

/// What a click does.
type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A refresh button whose mark turns once when clicked, so that the click is seen to do something even when nothing changes.
#[derive(IntoElement)]
pub(crate) struct SpinButton {
  id: SharedString,
  button: Button,
  tint: Hsla,
  on_click: Click,
}

impl SpinButton {
  /// `button` is the button without its mark; `id` keeps the count of clicks and must be its own.
  pub fn new(id: impl Into<SharedString>, button: Button, tint: Hsla, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
    Self { id: id.into(), button, tint, on_click: Rc::new(on_click) }
  }
}

impl RenderOnce for SpinButton {
  /// The mark is animated anew for each click: the count is part of the animation's id.
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let turns = window.use_keyed_state(self.id, cx, |_, _| 0usize);
    let count = *turns.read(cx);
    let icon = Icon::empty().path(REFRESH_ICON).size_4().text_color(self.tint);
    let icon = match count {
      0 => icon.into_any_element(),
      _ => icon
        .with_animation(("spin", count), Animation::new(SPIN).with_easing(ease_in_out), |icon, turned| icon.rotate(percentage(turned)))
        .into_any_element(),
    };
    let on_click = self.on_click;
    self.button.child(icon).on_click(move |event, window, cx| {
      turns.update(cx, |count, cx| {
        *count += 1;
        cx.notify();
      });
      on_click(event, window, cx);
    })
  }
}

/// What the menus call showing a file in the system's file manager.
pub(crate) const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
  "Reveal in Finder"
} else if cfg!(windows) {
  "Reveal in File Explorer"
} else {
  "Reveal in File Manager"
};

/// What the menus call opening a file outside the app. Only macOS lets the app ask which application.
pub(crate) const OPEN_WITH_LABEL: &str = if cfg!(target_os = "macos") { "Open With…" } else { "Open With Default Application" };

/// Where deleted files go.
pub(crate) const TRASH_NAME: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// The bordered square that holds an icon in a list row: the Extensions list and the lists of extensions' own panels share it.
/// `tint` colors the icon; without one it takes the text color.
pub(crate) fn icon_tile(path: impl Into<SharedString>, tint: Option<Hsla>, palette: &Colors) -> Div {
  div()
    .flex_none()
    .size_8()
    .rounded_md()
    .border_1()
    .border_color(palette.border)
    .bg(palette.surface_alt)
    .flex()
    .items_center()
    .justify_center()
    .child(Icon::empty().path(path.into()).size_4().text_color(tint.unwrap_or(palette.text)))
}

/// The heading of a group of rows: its name in bold and, when given, how many rows it holds in a quieter color.
pub(crate) fn section_heading(title: impl Into<SharedString>, count: Option<SharedString>, palette: &Colors) -> Div {
  h_flex()
    .gap_2()
    .px_3()
    .pt_3()
    .pb_1()
    .items_center()
    .child(Label::new(title.into()).font_weight(FontWeight::SEMIBOLD))
    .children(count.map(|count| Label::new(count).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)))
}

/// The width of a modal that asks or confirms something.
pub(crate) const MODAL_WIDTH: Pixels = px(480.);

/// The width of a modal that shows lists, code or tables.
pub(crate) const MODAL_WIDE: Pixels = px(720.);

/// The share of the window's width a large modal takes, as the settings and the usage window do.
pub(crate) const LARGE_MODAL_WIDTH_SHARE: f32 = 0.82;

/// The share of the window's height a large modal takes.
pub(crate) const LARGE_MODAL_HEIGHT_SHARE: f32 = 0.86;

/// The widest a large modal gets, in root ems, so that its rows stay easy to read on a big screen.
pub(crate) const LARGE_MODAL_MAX_REMS: f32 = 72.;

/// The width of a modal that searches and picks.
pub(crate) const PICKER_WIDTH: Pixels = px(560.);

/// Shares the fade transition for centered dialogs and alerts.
pub(crate) trait CenteredModal {
  /// Keep the modal centered while its opacity changes.
  fn centered_modal(self) -> Self;
}

// Preserve the standard dialog's content and controls while applying the shared transition.
impl CenteredModal for Dialog {
  /// Center the dialog and fade it in and out.
  fn centered_modal(self) -> Self {
    // A dialog is drawn outside the window's own content, so it is told the app's text size; left alone it is larger.
    let dialog = self.centered().entrance(DialogEntrance::Fade).width(MODAL_WIDTH).text_size(FONT_SIZE);
    // Solid over the glass too (see `theme::modal_fill`).
    match crate::theme::modal_fill() {
      Some(fill) => dialog.bg(fill),
      None => dialog,
    }
  }
}

// Apply the same transition to alerts while retaining their confirmation behavior.
impl CenteredModal for AlertDialog {
  /// Center the alert and fade it in and out.
  fn centered_modal(self) -> Self {
    let alert = self.centered().entrance(DialogEntrance::Fade).width(MODAL_WIDTH).text_size(FONT_SIZE);
    match crate::theme::modal_fill() {
      Some(fill) => alert.bg(fill),
      None => alert,
    }
  }
}

/// The blue fill of a chosen avatar, tab or option. The kit's own primary style inverts the text color,
/// which is black on white in a dark theme.
pub(crate) fn selected_style(cx: &App) -> ButtonCustomVariant {
  let primary = cx.theme().primary;
  ButtonCustomVariant::new(cx).color(primary).foreground(colors(cx).on_accent).hover(primary).active(primary)
}

/// The text field every search and form shares: a soft filled box with a thin line, and the kit's blue ring while it has the
/// keyboard. The line keeps the field findable where its fill is close to what is under it, as in the light themes. The kit's own
/// `theme.input` border is as strong as a checkbox's.
pub(crate) fn soft_input(state: &Entity<InputState>, cx: &App) -> Input {
  // The kit draws the ring itself while the field is focused, over this border.
  Input::new(state).bg(crate::theme::raised(colors(cx).surface_alt, cx)).border_color(colors(cx).border)
}

/// A multi-line field with the same soft border.
pub(crate) fn soft_textarea(state: &Entity<TextareaState>, cx: &App) -> Textarea {
  Textarea::new(state).border_color(colors(cx).border)
}

/// A path for display: the home folder is written as `~`.
pub(crate) fn display_path(path: &std::path::Path) -> String {
  let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
  match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
    Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
    Some(rest) => format!("~/{}", rest.display()),
    None => path.display().to_string(),
  }
}

pub(crate) use crate::labels::{size_label, time_ago};

/// How a project's avatar is drawn: the repository menu and the project list in Settings share it.
#[derive(Clone)]
pub(crate) struct AvatarLook {
  pub fill: Option<Hsla>,
  pub text: Hsla,
  /// The asset path of the chosen icon; the first letter is drawn when there is none.
  pub icon: Option<SharedString>,
  pub letter: String,
}

/// The look of a project's avatar. A chosen color tints it, and fills it while the project is open; without a color
/// the theme's blue marks the open project.
pub(crate) fn avatar_look(project: &Project, selected: bool, cx: &App) -> AvatarLook {
  let palette = colors(cx);
  let primary = cx.theme().primary;
  let color = project.color.as_deref().and_then(project_color);
  let (fill, text) = match (selected, color) {
    (true, Some(color)) => (Some(color), white()),
    (true, None) => (Some(primary), palette.on_accent),
    (false, Some(color)) => (Some(color.opacity(0.2)), color),
    (false, None) => (None, palette.rail_text),
  };
  AvatarLook {
    fill,
    text,
    icon: project.icon.as_deref().and_then(icon_path),
    letter: project.name().chars().take(1).flat_map(char::to_uppercase).collect(),
  }
}

/// One tab of a tab strip (editor files, terminals): a rounded pill, filled and bold while shown.
/// The tab is the `strip-tab` group that `tab_close` reacts to. The caller adds the click handler.
pub(crate) fn strip_tab(id: SharedString, label: impl IntoElement, shown: bool, close: impl IntoElement, cx: &App) -> Stateful<Div> {
  let c = colors(cx);
  let hover = crate::theme::raised(c.hover, cx);
  h_flex()
    .id(id)
    .relative()
    .h_7()
    .px_2()
    .gap_2()
    .items_center()
    .rounded_md()
    .text_size(FONT_SIZE)
    .cursor_pointer()
    .group("strip-tab")
    .when(shown, |tab| tab.bg(crate::theme::raised(c.surface_alt, cx)).text_color(c.text).font_weight(FontWeight::SEMIBOLD))
    .when(!shown, |tab| tab.text_color(c.text_secondary).hover(move |tab| tab.bg(hover)))
    .child(label)
    .child(close)
}

/// The close control of a tab, sized like the reference editor's: a small square with a small close icon and a soft hover background.
/// The icon shows on the shown tab and on any hovered tab. A tab with unsaved changes shows a dot instead until the pointer is on the tab.
pub(crate) fn tab_close(
  id: impl Into<ElementId>,
  dirty: bool,
  shown: bool,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
  cx: &App,
) -> impl IntoElement {
  let c = colors(cx);
  // The icon is hidden while the dot stands in for it, and while an inactive tab is not hovered.
  let icon_hidden = dirty || !shown;
  // A Kit button keeps the control observable and accessible; the wrapper fades it with the tab's hover group.
  let button = Button::new(id)
    .ghost()
    .compact()
    .size_4()
    .p_0()
    .rounded_md()
    .cursor_pointer()
    .icon(Icon::empty().path("icons/x.svg").size_3p5())
    .tooltip(if cfg!(target_os = "macos") { tr("componentsCloseW") } else { tr("componentsCloseCtrlW") })
    .on_click(move |event, window, cx| {
      // The click must not also reach the tab and select it.
      cx.stop_propagation();
      on_click(event, window, cx);
    });
  div()
    .relative()
    .flex_none()
    .size_4()
    .child(div().when(icon_hidden, |icon| icon.opacity(0.)).group_hover("strip-tab", |icon| icon.opacity(1.)).child(button))
    .when(dirty, |slot| {
      // The dot is centered over the button and fades out when the tab is hovered.
      slot.child(
        div()
          .absolute()
          .inset_0()
          .flex()
          .items_center()
          .justify_center()
          .group_hover("strip-tab", |dot| dot.opacity(0.))
          .child(div().size_2().rounded_full().bg(c.text)),
      )
    })
}

/// The strip that holds the tabs, with a line under it.
pub(crate) fn strip(cx: &App) -> Div {
  // As tall as the title band, so that the strip fits in it.
  h_flex().h(crate::workspace::TOOLBAR_HEIGHT).flex_none().px_2().gap_1().items_center().border_b_1().border_color(colors(cx).border)
}

/// A bar of a skeleton: a quiet placeholder for text that is being read. `width` is a share of the line, in percent.
fn skeleton_bar(width: f32, height: Pixels) -> impl IntoElement {
  Skeleton::new().w(relative(width / 100.)).h(height).rounded_md()
}

/// Placeholder rows for a list of two-line entries (commits, files), shown while what the list holds is being read.
pub(crate) fn skeleton_list(rows: usize) -> AnyElement {
  v_flex()
    .size_full()
    .gap_3()
    .px_3()
    .py_2()
    .children((0..rows).map(|row| {
      // The widths vary a little, as text does.
      let (first, second) = [(86., 48.), (72., 38.), (92., 52.), (64., 44.)][row % 4];
      v_flex().gap_1p5().child(skeleton_bar(first, px(12.))).child(skeleton_bar(second, px(10.)))
    }))
    .into_any_element()
}

/// A placeholder for the main area of a commit or a change: its title, its files and a body of lines.
pub(crate) fn skeleton_page() -> AnyElement {
  v_flex()
    .size_full()
    .child(v_flex().gap_2().p_4().child(skeleton_bar(55., px(16.))).child(skeleton_bar(30., px(12.))))
    .child(h_flex().flex_1().min_h_0().child(div().w_64().flex_none().h_full().child(skeleton_list(10))).child(skeleton_lines(16)))
    .into_any_element()
}

/// Placeholder lines for the body of a diff or a file that is being read.
pub(crate) fn skeleton_lines(count: usize) -> AnyElement {
  v_flex()
    .flex_1()
    .min_w_0()
    .gap_2()
    .p_4()
    .children((0..count).map(|line| skeleton_bar([90., 70., 80., 45., 60., 85.][line % 6], px(12.))))
    .into_any_element()
}

/// The text size of a path in the Changes list.
pub(crate) const CHANGE_PATH_FONT_SIZE: Pixels = px(14.);

/// Escape Markdown punctuation so plain text displays as written.
pub(crate) fn plain_markdown(text: &str) -> String {
  let mut escaped = String::with_capacity(text.len());
  for character in text.chars() {
    if "\\`*_{}[]<>()#+-.!|~".contains(character) {
      escaped.push('\\');
    }
    escaped.push(character);
  }
  escaped
}

/// A changed file's path above its diff: a copy button, then the path as text that can be selected with the mouse. A renamed file
/// shows where it was before, then an arrow. `id` tells the path bars of different places apart.
pub(crate) fn file_path_bar(id: &str, path: &str, from: Option<&str>, cx: &App) -> impl IntoElement {
  let text = match from {
    Some(from) => format!("{} → {}", plain_markdown(from), plain_markdown(path)),
    None => plain_markdown(path),
  };
  h_flex()
    .min_w_0()
    .gap_2()
    .items_center()
    .child(
      div()
        .flex_none()
        .cursor_pointer()
        .child(Clipboard::new(SharedString::from(format!("copy-{id}-path"))).value(path.to_string()).tooltip(tr("commonCopyRelativePath"))),
    )
    .child(
      TextView::markdown(SharedString::from(format!("{id}-path")), text)
        .selectable(true)
        .style(TextViewStyle { paragraph_gap: rems(0.), ..Default::default() })
        .min_w_0()
        .text_size(crate::theme::FONT_SIZE_SM)
        .text_color(cx.theme().foreground),
    )
}

/// The color of a changed file's mark: green for new, red for deleted, amber for modified and so on.
pub(crate) fn change_kind_icon(kind: ws_git::ChangeKind) -> &'static str {
  match kind {
    ws_git::ChangeKind::New => "icons/file-plus.svg",
    ws_git::ChangeKind::Modified => "icons/file-pen-line.svg",
    ws_git::ChangeKind::Deleted => "icons/file-minus.svg",
    ws_git::ChangeKind::Renamed => "icons/file-symlink.svg",
    ws_git::ChangeKind::Conflicted => "icons/triangle-alert.svg",
  }
}

/// Choose the palette color associated with a Git change kind.
pub(crate) fn kind_color(kind: ws_git::ChangeKind, palette: &crate::theme::Colors) -> Hsla {
  match kind {
    ws_git::ChangeKind::New => palette.new,
    ws_git::ChangeKind::Modified => palette.modified,
    ws_git::ChangeKind::Deleted => palette.deleted,
    ws_git::ChangeKind::Renamed => palette.renamed,
    ws_git::ChangeKind::Conflicted => palette.conflicted,
  }
}

/// The mark of a kind of change, as in the Changes list: a square with a plus for a new file, a dot for a modified one and so on.
pub(crate) fn change_kind_mark(kind: ws_git::ChangeKind, cx: &App) -> Icon {
  Icon::empty().path(change_kind_icon(kind)).size_4().text_color(kind_color(kind, &colors(cx)))
}

/// The strip of a scrollbar that stays in view: a column of its own beside a list, a shade darker than the list, with a thin round thumb,
/// so that it never covers what the list shows. Put it after the list in a row; the list is the part with `flex_1`.
pub(crate) fn scrollbar_strip<H: ScrollbarHandle + Clone>(handle: &H, id: impl Into<ElementId>, cx: &App) -> Div {
  scrollbar_strip_on_axis(handle, id, ScrollbarAxis::Vertical, cx)
}

/// Keep the track and thumb styling identical on both axes.
fn scrollbar_strip_on_axis<H: ScrollbarHandle + Clone>(handle: &H, id: impl Into<ElementId>, axis: ScrollbarAxis, cx: &App) -> Div {
  let palette = colors(cx);
  div()
    .relative()
    .flex_none()
    .bg(palette.surface)
    .border_color(palette.border)
    .map(|strip| match axis {
      ScrollbarAxis::Horizontal => strip.w_full().h(STRIP_WIDTH).border_t_1(),
      _ => strip.w(STRIP_WIDTH).h_full().border_l_1(),
    })
    .child(Scrollbar::new(handle).axis(axis).id(id).mode(ScrollbarMode::Always).viewport_from_layout().styles(|styles| {
      let thumb = |style: ScrollbarThumbStyle| style.width(STRIP_THUMB_WIDTH).inset(STRIP_THUMB_INSET).radius(STRIP_THUMB_WIDTH);
      styles
        .track(|track| track.width(STRIP_WIDTH))
        .track_hover(|track| track.width(STRIP_WIDTH))
        .track_active(|track| track.width(STRIP_WIDTH))
        .thumb(thumb)
        .thumb_hover(thumb)
        .thumb_active(thumb)
    }))
}

/// Give clickable sidebar rows a full-width divider and consistent horizontal padding.
pub(crate) fn sidebar_list_row(palette: &Colors) -> Div {
  h_flex().px_3().border_b_1().border_color(row_divider(palette)).cursor_pointer()
}

/// A list with the Kit's scrollbar over its right edge, the one the explorer has: it shows while the list scrolls and fades out when it is
/// idle, so it takes no column of its own and a short list has nothing to show.
pub(crate) fn scrolling_row<H: ScrollbarHandle + Clone>(body: impl IntoElement, handle: &H, id: impl Into<ElementId>, cx: &App) -> Div {
  scrolling_row_in_mode(body, handle, id, ScrollbarMode::Scrolling, cx)
}

/// [`scrolling_row`] with the scrollbar shown in the given mode: `Always` keeps it on screen, for a list the eye should find it in.
pub(crate) fn scrolling_row_in_mode<H: ScrollbarHandle + Clone>(
  body: impl IntoElement,
  handle: &H,
  id: impl Into<ElementId>,
  mode: ScrollbarMode,
  cx: &App,
) -> Div {
  div()
    .relative()
    .flex_1()
    .min_h_0()
    .bg(crate::theme::surface(colors(cx).background, cx))
    .child(div().size_full().child(body))
    .child(div().absolute().inset_0().child(Scrollbar::new(handle).id(id).axis(ScrollbarAxis::Vertical).mode(mode).viewport_from_layout()))
}

/// The strip of [`scrollbar_strip`], and the thumb in it: a little narrower than the Kit's 16 pixels.
pub(crate) const STRIP_WIDTH: Pixels = px(13.);
const STRIP_THUMB_WIDTH: Pixels = px(6.);
const STRIP_THUMB_INSET: Pixels = px(3.);

/// Adapts the scroll state of a virtualized list (diff rows, commits) to the Kit scrollbar.
#[derive(Clone)]
pub(crate) struct ListScrollbar(pub(crate) ListState);

impl ScrollbarHandle for ListScrollbar {
  fn viewport_bounds(&self) -> Bounds<Pixels> {
    self.0.viewport_bounds()
  }

  fn offset(&self) -> Point<Pixels> {
    self.0.scroll_px_offset_for_scrollbar()
  }

  fn set_offset(&self, offset: Point<Pixels>) {
    let end = self.0.max_offset_for_scrollbar().y;
    // During a drag the range is frozen. At its end, anchor to the last row so newly measured rows cannot move the thumb back up.
    if end > Pixels::ZERO && -offset.y >= end {
      self.0.scroll_to_end();
    } else {
      self.0.set_offset_from_scrollbar(offset);
    }
  }

  fn content_size(&self) -> Size<Pixels> {
    self.0.content_size()
  }

  /// Tell the underlying scroll handle that thumb dragging has started.
  fn start_drag(&self) {
    self.0.scrollbar_drag_started();
  }

  /// Finish the scrollbar gesture on the underlying scroll handle.
  fn end_drag(&self) {
    self.0.scrollbar_drag_ended();
  }
}

/// The kinds of status text a view shows in place of content, so loading, failing, being empty and succeeding look the same everywhere.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Feedback {
  /// Work is under way.
  Loading,
  /// Something failed; the text says what and what to do.
  Error,
  /// There is nothing to show yet.
  Empty,
  /// An action went through.
  Success,
  /// Neutral information.
  Info,
}

/// One line of status text in the color of its kind.
pub(crate) fn feedback(kind: Feedback, text: impl Into<SharedString>, cx: &App) -> Label {
  let theme = cx.theme();
  let color = match kind {
    Feedback::Error => theme.danger,
    Feedback::Success => theme.success,
    Feedback::Loading | Feedback::Empty | Feedback::Info => theme.muted_foreground,
  };
  let text: SharedString = text.into();
  // A loading line ends in an ellipsis so it reads as unfinished.
  let text = if kind == Feedback::Loading && !text.ends_with('…') { SharedString::from(format!("{text}…")) } else { text };
  Label::new(text).text_size(crate::theme::FONT_SIZE_SM).text_color(color)
}

/// The icons a project can take instead of its first letter.
pub(crate) const PROJECT_ICONS: [&str; 20] = [
  "rocket",
  "code",
  "terminal",
  "globe",
  "database",
  "server",
  "package",
  "zap",
  "flame",
  "leaf",
  "bug",
  "cpu",
  "gamepad-2",
  "music",
  "camera",
  "book-open",
  "heart",
  "star",
  "cloud",
  "shield",
];

/// The asset path of a project icon, if `name` is one of [`PROJECT_ICONS`].
pub(crate) fn icon_path(name: &str) -> Option<SharedString> {
  PROJECT_ICONS.contains(&name).then(|| SharedString::from(format!("icons/{name}.svg")))
}

/// What is said about a branch that fell behind `origin`.
pub(crate) fn behind_text(behind: &ws_git::BehindBase) -> String {
  let commits = if behind.commits == 1 { "commit" } else { "commits" };
  trf("componentsCommitsBehind", &[&behind.base, &behind.commits, &commits])
}

/// One line above a message box about the repository, with the button that does something about it.
pub(crate) fn repository_notice(text: String, action: Button, cx: &App) -> AnyElement {
  h_flex()
    .w_full()
    .px_3()
    .py_1()
    .gap_2()
    .items_center()
    .rounded_md()
    .border_1()
    .border_color(colors(cx).border)
    // Solid, so that the messages do not show through it.
    .bg(Hsla { a: 1., ..cx.theme().background })
    .text_xs()
    .child(Icon::empty().path("icons/triangle-alert.svg").size_3p5().flex_none().text_color(cx.theme().warning))
    .child(div().flex_1().min_w_0().child(text))
    .child(action.xsmall().outline())
    .into_any_element()
}

/// The icon and the color of a conversation's status. A pull request that conflicts with its base looks like it.
pub(crate) fn status_look(status: ws_conversation::Status, conflicted: bool, cx: &App) -> (&'static str, Hsla) {
  use ws_conversation::Status;
  let theme = cx.theme();
  match status {
    Status::PullRequest if conflicted => ("icons/triangle-alert.svg", colors(cx).conflicted),
    Status::Draft => ("status/draft.svg", theme.muted_foreground),
    Status::Working => ("status/in-progress.svg", theme.warning),
    Status::Approval => ("status/in-review.svg", theme.primary),
    Status::Changed => ("status/changed.svg", colors(cx).conflicted),
    Status::PullRequest => ("status/pull-request.svg", colors(cx).renamed),
    Status::Done => ("status/done.svg", theme.success),
    // Where no one assistant is meant, such as beside a conversation list's filter; a conversation shows its assistant's logo.
    Status::Chat => ("icons/message-square.svg", theme.muted_foreground),
  }
}

/// The mark of a conversation's status. Talk that changed no code has no work to report on, so it wears the logo of its assistant,
/// given as `logo`.
pub(crate) fn status_icon(status: ws_conversation::Status, conflicted: bool, logo: Option<&str>, cx: &App) -> Icon {
  if status == ws_conversation::Status::Chat {
    return crate::model_card::agent_icon(logo, cx);
  }
  let (icon, tint) = status_look(status, conflicted, cx);
  Icon::empty().path(icon).text_color(tint)
}

/// A conversation's status as its icon alone, for the row that names it. The tooltip says the name and what it means.
pub(crate) fn status_mark(status: ws_conversation::Status, conflicted: bool, logo: Option<&str>, cx: &App) -> Stateful<Div> {
  // A conflict is what holds a pull request back, so it is said instead of the usual sentence.
  let about: SharedString = if conflicted && status == ws_conversation::Status::PullRequest {
    tr("componentsPullRequest").into()
  } else {
    format!("{}: {}", status.title(), status.description()).into()
  };
  div()
    .id("chat-status")
    .flex_none()
    .child(status_icon(status, conflicted, logo, cx).size_4())
    .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
}

/// What approving a conversation does next, as the name of its button.
pub(crate) fn approval_label(conversation: &ws_conversation::Conversation, conflicted: bool) -> &'static str {
  match conversation.open_branch().filter(|_| conversation.board_status() == ws_conversation::Status::PullRequest) {
    Some(_) if conflicted => tr("componentsFixConflicts"),
    Some(branch) if branch.pull_request.is_some() => tr("commonMergePullRequest"),
    // Opening it failed, so the button tries again.
    Some(_) => tr("componentsOpenPull"),
    None => tr("commonCommitPush"),
  }
}

/// What opening a surface does.
type Open = Box<dyn Fn(&mut Window, &mut App)>;

/// One surface an empty pane can open: what it is called, what it is for, and what opens it.
pub(crate) struct Surface {
  pub id: &'static str,
  pub title: &'static str,
  pub about: &'static str,
  pub icon: &'static str,
  pub open: Open,
}

/// What can be opened in an empty pane: a small tile each, in a row, with what it is for in its tooltip.
pub(crate) fn surface_picker(surfaces: Vec<Surface>, cx: &App) -> Div {
  picker(surfaces, false, cx)
}

/// The same choices one under another, for a tall and narrow pane.
pub(crate) fn surface_column(surfaces: Vec<Surface>, cx: &App) -> Div {
  picker(surfaces, true, cx)
}

/// The list of choices under its heading, laid out as a row of tiles or as a column of lines.
fn picker(surfaces: Vec<Surface>, column: bool, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let tiles = surfaces.into_iter().map(|surface| {
    let Surface { id, title, about, icon, open } = surface;
    // A tile stacks the mark over the name; a line of the column puts them side by side.
    let tile = match column {
      true => h_flex().id(id).w_48().px_3().py_2p5().gap_2p5(),
      false => v_flex().id(id).w_20().py_2p5().gap_1p5(),
    };
    tile
      .items_center()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .cursor_pointer()
      .keyboard_stop(cx)
      .aria_label(title)
      .hover(|tile| tile.bg(palette.hover))
      .child(Icon::empty().path(icon).size_4().text_color(muted))
      .child(div().text_size(FONT_SIZE_SM).child(title))
      .tooltip(move |window, cx| Tooltip::new(about).build(window, cx))
      .on_click(move |_, window, cx| open(window, cx))
      // A plain element is seen by the headless tests only when it says so.
      .test_support()
  });
  v_flex()
    .size_full()
    .items_center()
    .justify_center()
    .gap_2()
    .px_3()
    .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(tr("componentsOpenASurface")))
    .child(match column {
      true => v_flex().items_center().gap_2().children(tiles),
      false => h_flex().flex_wrap().justify_center().gap_2().children(tiles),
    })
}

/// One switch of a panel at the end of the title band, filled while its panel is open. The caller adds what a click does.
pub(crate) fn layout_switch(id: &'static str, icon: &'static str, on: bool, tooltip: &'static str) -> Button {
  Button::new(id).cursor_pointer().ghost().small().size_7().rounded_md().icon(Icon::empty().path(icon)).selected(on).tooltip(tooltip)
}

/// What a row of the project card asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardRequest {
  /// Run, change or delete the action at this place in the list.
  Run(usize),
  Edit(usize),
  Delete(usize),
  Add,
  /// Show the server on this port.
  Open(u16),
  /// End the server on this port.
  Stop(u16),
}

/// The least width, in rems, of a page that keeps its card beside it: the card's and enough for the page to stay usable.
const CARD_PAGE_REMS: f32 = 37.;

/// Remembers the width the row of a page and its card was drawn with, so the card can give way when the row is narrow.
#[derive(Clone, Default)]
pub(crate) struct CardRoom(std::rc::Rc<std::cell::Cell<Pixels>>);

impl CardRoom {
  /// Whether the card fits beside its page. Before the first frame nothing is known, and it does.
  pub(crate) fn fits(&self, rem: Pixels) -> bool {
    self.0.get() == Pixels::ZERO || self.0.get() >= rem * CARD_PAGE_REMS
  }

  /// Notes the width just drawn and, when that changes whether the card fits, draws `view` again.
  pub(crate) fn measured<V: 'static>(&self, width: Pixels, view: &WeakEntity<V>, window: &mut Window, cx: &mut App) {
    let rem = window.rem_size();
    let fitted = self.fits(rem);
    self.0.set(width);
    if fitted != self.fits(rem) {
      let view = view.clone();
      window.defer(cx, move |_, cx| {
        let _ = view.update(cx, |_, cx| cx.notify());
      });
    }
  }
}

/// The frame of the card at the right of a conversation, shared by a running conversation and a new one. It is filled like the page
/// under it, so the border alone marks it; the sidebar's color would stand on the page as a dark patch. The fill goes through
/// `raised`, so on a see-through window it takes the tint behind it instead of sitting there as an opaque block.
pub(crate) fn side_card(cx: &App) -> Div {
  let palette = colors(cx);
  v_flex().w_full().rounded_md().border_1().border_color(palette.border).bg(crate::theme::raised(palette.background, cx))
}

/// Carries a row's request to whoever owns the card.
pub(crate) type CardAct = Rc<dyn Fn(CardRequest, &mut Window, &mut App)>;

/// One line of the card: an icon and words, filled under the pointer.
fn card_row(id: SharedString, icon: SharedString, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  h_flex()
    .id(id)
    .gap_2p5()
    .px_2()
    .py_0p5()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    .hover(|row| row.bg(palette.hover))
    .child(Icon::empty().path(icon).size_4().flex_none().text_color(cx.theme().muted_foreground))
}

/// The project's actions under their heading, as a grid of low cards each run by a click, with the button that adds one at the end
/// of the heading. The first `saved` are the user's own, changed or deleted from their menu; the others come from the project's
/// `tasks.json` and show their command under the pointer.
pub(crate) fn actions_section(actions: &[ProjectAction], saved: usize, act: CardAct, cx: &App) -> Div {
  let palette = colors(cx);
  let muted = cx.theme().muted_foreground;
  let cards = actions.iter().enumerate().map(|(index, action)| {
    let id = SharedString::from(format!("card-action-{}", action.name));
    let (run, menu) = (act.clone(), act.clone());
    // A long name is cut off on the card, so the pointer shows it whole. A command from the file was not typed by this user, so
    // it is what the pointer shows there, before the click.
    let about = SharedString::from(if index < saved { action.name.clone() } else { action.command.clone() });
    // The mark stands beside the name, which keeps the card one line high. A plain element is seen by the headless tests only when
    // it says so.
    let card = h_flex()
      .id(id.clone())
      .w_full()
      .h_8()
      .px_1()
      .gap_1()
      .items_center()
      .justify_center()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .cursor_pointer()
      .hover(|card| card.bg(palette.hover))
      .child(Icon::empty().path(crate::project_action_form::action_icon(&action.icon)).size_3p5().flex_none().text_color(muted))
      .child(div().min_w_0().truncate().text_size(FONT_SIZE_SM).child(action.name.clone()))
      .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
      .on_click(move |_, window, cx| run(CardRequest::Run(index), window, cx))
      .test_support();
    // The file is not edited from here.
    if index >= saved {
      return div().min_w_0().child(card).into_any_element();
    }
    div()
      .id(SharedString::from(format!("{id}-menu")))
      .min_w_0()
      .child(card)
      .native_context_menu(
        move |shown, _, _| {
          let (edit, delete) = (menu.clone(), menu.clone());
          shown
            .item(
              PopupMenuItem::new(tr("commonEditEllipsis"))
                .icon(Icon::empty().path("icons/pencil.svg"))
                .on_click(move |_, window, cx| edit(CardRequest::Edit(index), window, cx)),
            )
            .item(
              PopupMenuItem::new(tr("commonDelete"))
                .icon(Icon::empty().path("icons/trash.svg"))
                .on_click(move |_, window, cx| delete(CardRequest::Delete(index), window, cx)),
            )
        },
        cx,
      )
      .into_any_element()
  });
  // The cards borrow the handler until they are built, so the button keeps its own.
  let add_act = act.clone();
  let add = Button::new("card-add-action")
    .ghost()
    .xsmall()
    .cursor_pointer()
    .icon(Icon::empty().path("icons/plus.svg"))
    .tooltip(tr("componentsAddAction"))
    .on_click(move |_, window, cx| add_act(CardRequest::Add, window, cx));
  let heading = h_flex()
    .justify_between()
    .items_center()
    .pl_2()
    .pb_1()
    .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(tr("commonActions")))
    .child(add);
  // Without actions only the heading is left, with nothing under it.
  v_flex().child(heading).when(!actions.is_empty(), |section| section.child(div().grid().grid_cols(3).gap_1p5().px_1().children(cards)))
}

/// The local servers of the project, under their heading; `None` while there are none. A click shows one beside the conversation.
pub(crate) fn server_rows(servers: &[Server], act: CardAct, cx: &App) -> Option<Div> {
  if servers.is_empty() {
    return None;
  }
  let muted = cx.theme().muted_foreground;
  let rows = servers.iter().map(|server| {
    let (port, act, stop, menu_act) = (server.port, act.clone(), act.clone(), act.clone());
    let (stoppable, stopping) = (server.stoppable, server.stopping);
    let group = SharedString::from(format!("server-group-{port}"));
    let button = stoppable.then(|| {
      let button = Button::new(SharedString::from(format!("card-server-stop-{port}")))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/square.svg"))
        .tooltip(trf("componentsStopServerPort", &[&port]))
        .loading(stopping)
        .disabled(stopping)
        .on_click(move |_, window, cx| {
          // The row under the button opens the address, which a stop must not do.
          cx.stop_propagation();
          stop(CardRequest::Stop(port), window, cx)
        });
      // Seen while the pointer is on the row, and for as long as the server is being stopped.
      div().ml_auto().flex_none().when(!stopping, |room| room.invisible().group_hover(group.clone(), |room| room.visible())).child(button)
    });
    let row = card_row(SharedString::from(format!("card-server-{port}")), "icons/globe.svg".into(), cx)
      .group(group.clone())
      .child(v_flex().min_w_0().child(format!("localhost:{port}")).child(
        div().text_size(FONT_SIZE_SM).text_color(muted).truncate().child(if stopping {
          tr("commonStopping").to_string()
        } else {
          server.program.clone()
        }),
      ))
      .children(button)
      .on_click(move |_, window, cx| act(CardRequest::Open(port), window, cx))
      .test_support();
    div().id(SharedString::from(format!("card-server-menu-{port}"))).child(row).native_context_menu(
      move |menu, _, _| {
        let (open, stop) = (menu_act.clone(), menu_act.clone());
        let menu = menu.item(PopupMenuItem::new(tr("commonOpen")).on_click(move |_, window, cx| open(CardRequest::Open(port), window, cx)));
        if !stoppable {
          return menu;
        }
        menu.item(
          PopupMenuItem::new(tr("componentsStopServer")).disabled(stopping).on_click(move |_, window, cx| stop(CardRequest::Stop(port), window, cx)),
        )
      },
      cx,
    )
  });
  Some(v_flex().child(div().px_2().text_size(FONT_SIZE_SM).text_color(muted).child(tr("componentsServers"))).children(rows))
}

/// One choice of a [`segmented`] control: what it is called and its mark.
pub(crate) struct Segment {
  pub label: &'static str,
  pub icon: &'static str,
}

/// What a [`segmented`] control does with the position that was chosen.
pub(crate) type PickSegment = Rc<dyn Fn(usize, &mut App)>;

/// A row of choices in one track, the chosen one raised. Each is named by `id` and its label.
pub(crate) fn segmented(id: &'static str, segments: Vec<Segment>, chosen: usize, pick: PickSegment, cx: &App) -> Div {
  let palette = colors(cx);
  let accent = cx.theme().primary;
  h_flex().p_1().gap_1().rounded_md().bg(palette.surface_alt).children(segments.into_iter().enumerate().map(|(position, segment)| {
    let selected = position == chosen;
    let pick = pick.clone();
    h_flex()
      .id(SharedString::from(format!("{id}-{}", segment.label)))
      .test_support()
      .keyboard_stop(cx)
      .aria_label(segment.label)
      // As wide as its label, plus an equal share of any room left: equal widths would cut the longer labels short.
      .flex_auto()
      .min_w_0()
      .h_8()
      .px_2p5()
      .gap_1p5()
      .items_center()
      .justify_center()
      .rounded_md()
      .cursor_pointer()
      .border_1()
      .border_color(if selected { palette.border } else { gpui_kit::transparent_black() })
      .when(selected, |choice| choice.bg(palette.background).shadow_xs())
      .when(!selected, |choice| choice.text_color(palette.text_secondary).hover(|choice| choice.bg(palette.hover)))
      .child(Icon::empty().path(segment.icon).size_4().flex_none().when(selected, |icon| icon.text_color(accent)))
      // A translated label can be longer than its share of the track: it is cut with an ellipsis.
      .child(div().min_w_0().truncate().text_size(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM).child(segment.label))
      .on_click(move |_, _, cx| pick(position, cx))
  }))
}

/// How much of a limit is used: the name and the share over a bar that warns as it fills, with when it starts again under it.
pub(crate) fn usage_meter(title: &'static str, used: f64, note: Option<String>, cx: &App) -> Div {
  let palette = colors(cx);
  let share = used.clamp(0., 1.) as f32;
  let tint = match share {
    share if share >= 0.85 => cx.theme().danger,
    share if share >= 0.6 => cx.theme().warning,
    _ => cx.theme().primary,
  };
  v_flex()
    .gap_1()
    .min_w_0()
    .child(
      h_flex()
        .justify_between()
        .gap_2()
        .text_size(FONT_SIZE_SM)
        .child(div().text_color(palette.text_secondary).child(title))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{}%", (used * 100.).round()))),
    )
    .child(
      div()
        .h_1p5()
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(palette.surface_alt)
        .child(div().h_full().w(relative(share)).rounded_full().bg(tint)),
    )
    .children(note.map(|note| div().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(note)))
}

/// `text` with `line` after it, on a line of its own.
pub(crate) fn with_line(text: &str, line: &str) -> String {
  let text = text.trim_end();
  if text.is_empty() {
    line.to_string()
  } else {
    format!("{text}\n{line}")
  }
}
