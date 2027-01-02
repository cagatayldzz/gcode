//! Interface pieces used in more than one place.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::theme::{colors, project_color, row_divider, Colors, FONT_SIZE, FONT_SIZE_SM};
use gpui_kit::component::{
  progress::Progress,
  tab::{Tab, TabBar},
  tag::Tag,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  base::{text::CodeBlock, transition, Progress as BaseProgress, Transition},
  component::{
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    clipboard::Clipboard,
    dialog::{AlertDialog, Dialog, DialogEntrance},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    label::Label,
    menu::PopupMenuItem,
    plot::shape::{Arc, ArcData},
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode, ScrollbarThumbStyle},
    separator::Separator,
    skeleton::Skeleton,
    text::{TextView, TextViewStyle},
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
  },
  *,
};
use std::{rc::Rc, time::Duration};
use ws_storage::Project;

/// How long one step of a mark that says work is going on lasts. Such a mark stays on screen for minutes and every frame of it
/// draws the whole window again, so it moves in steps, not at the refresh rate of the display.
const WORK_STEP: Duration = Duration::from_millis(100);

/// The endless animation of such a mark: `steps` steps a round, on the clock all of them share, so that any number of marks
/// costs one redraw per step.
pub(crate) fn working_animation(steps: u32) -> Animation {
  Animation::new(WORK_STEP * steps).repeat_synced().with_steps(steps as usize)
}

/// Nine small dots that light up in turn while the assistant is busy.
pub(crate) fn thinking_dots(id: &'static str, color: Hsla) -> impl IntoElement {
  div().flex_none().size_3().with_animation(id, working_animation(9), move |grid, delta| {
    let rows = (0..3).map(|row| {
      let dots = (0..3).map(|column| {
        // The light runs along the diagonals.
        let phase = (delta - (row + column) as f32 / 6.).rem_euclid(1.);
        div().size(rems(0.1875)).rounded_full().bg(color.opacity(0.25 + 0.75 * (1. - phase)))
      });
      h_flex().justify_between().children(dots)
    });
    grid.child(v_flex().size_full().justify_between().children(rows))
  })
}

/// Three small bars that rise and fall while music plays, as tall as the line of the pill around them.
pub(crate) fn playing_bars(id: &'static str, color: Hsla) -> impl IntoElement {
  h_flex().flex_none().size_2p5().items_end().justify_between().with_animation(id, working_animation(8), move |row, delta| {
    // Each bar starts at its own point of the round, so that they never move as one block.
    let bars = [0., 0.45, 0.2].map(|start| {
      let level = 0.5 + 0.5 * ((delta + start) * std::f32::consts::TAU).sin();
      div().w(rems(0.125)).h(relative(0.3 + 0.7 * level)).rounded_full().bg(color)
    });
    row.children(bars)
  })
}

/// Words that say what is being done right now, slowly fading out and back in.
pub(crate) fn working_text(words: impl Into<SharedString>) -> impl IntoElement {
  let words: SharedString = words.into();
  div()
    .min_w_0()
    .child(words.clone())
    .with_animation(words, working_animation(16), |line, faded| line.opacity(1. - 0.5 * (faded * std::f32::consts::PI).sin()))
}

/// The line of a [`ThinRing`] as a share of its width: half as thick as the line of the Kit's `ProgressCircle`.
const THIN_RING_STROKE: f32 = 0.075;

/// A progress ring with a thin line around what it holds. The Kit's `ProgressCircle` has no setting for the thickness of its
/// line, so the ring is put together here from the same parts.
#[derive(IntoElement)]
pub(crate) struct ThinRing {
  /// Keeps the animations of the ring apart from those of other elements.
  id: &'static str,
  /// The percentage that is done, from 0 to 100.
  value: f32,
  /// Whether the amount of work is unknown, so that an arc goes round instead.
  loading: bool,
  /// What is shown in the middle of the ring.
  child: AnyElement,
}

impl ThinRing {
  /// A ring around `child`, filled to `value` percent; while `loading` the value is not shown.
  pub(crate) fn new(id: &'static str, value: f32, loading: bool, child: impl IntoElement) -> Self {
    Self { id, value: value.clamp(0., 100.), loading, child: child.into_any_element() }
  }

  /// Paints the faint full circle and, over it, the arc from `start` to `end` percent.
  fn arcs(start: f32, end: f32, color: Hsla) -> impl IntoElement {
    canvas(
      |_, _, _| {},
      move |bounds, _, window, _| {
        let width = bounds.size.width.min(bounds.size.height).as_f32();
        // The outer edge stays on the bounds, so a thinner line does not make the ring smaller.
        let arc = Arc::new().inner_radius(width * (0.5 - THIN_RING_STROKE)).outer_radius(width * 0.5);
        let turn = std::f32::consts::TAU;
        arc.paint(&ArcData::new(&(), 0, 100., 0., turn), color.opacity(0.2), &bounds, window);
        if end > 0. {
          arc.paint(&ArcData::new(&(), 1, end, start / 100. * turn, end / 100. * turn), color, &bounds, window);
        }
      },
    )
    .absolute()
    .size_full()
  }
}

impl RenderOnce for ThinRing {
  /// Draws the ring, gliding between reported values and going round while there is none.
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let motion = cx.theme().motion_tokens();
    let change = Transition::new(motion.duration_normal).easing(motion.easing_move.clone());
    // An easing curve may overshoot, but the ring cannot sweep more than once around.
    let shown = transition((self.id, "value"), self.value, change, window, cx).clamp(0., 100.);
    let color = cx.theme().progress_bar;
    let ring =
      BaseProgress::new(self.id).value(self.value).indeterminate(self.loading).flex().items_center().justify_center().size_5().child(self.child);
    if self.loading {
      // The head of the arc goes round first and its tail follows in the second half.
      ring
        .with_animation("thin-ring-loading", Animation::new(Duration::from_secs(1)).repeat(), move |ring, delta| {
          let end = ease_in_out(delta) * 100.;
          let start = ease_in_out(((delta - 0.5) / 0.5).clamp(0., 1.)) * 100.;
          ring.child(Self::arcs(start, end, color))
        })
        .into_any_element()
    } else {
      ring.child(Self::arcs(0., shown, color)).into_any_element()
    }
  }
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
    // The mark is a child of the button, not its `icon`, so that it can turn; the Kit does not size a child. It is given the size of
    // a small button's icon, to match the buttons beside it.
    let icon = Icon::empty().path(REFRESH_ICON).text_color(self.tint).size_3p5();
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

/// A button in the quiet color of secondary text, filled only under the pointer: the actions in a band or a header.
pub(crate) fn quiet(button: Button, cx: &App) -> Button {
  let palette = colors(cx);
  button.custom(ButtonCustomVariant::new(cx).foreground(palette.text_secondary).hover(palette.hover).active(palette.hover))
}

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

/// The width of a modal that searches and picks, or shows settings under tabs.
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

/// The head of a column that lists things: a magnifier and a bare field across the column, with a line under it. The thread
/// column, the commit history, the list of Settings pages and the project and branch menus share it; a button of theirs goes at its end.
pub(crate) fn search_row(state: &Entity<InputState>, cx: &App) -> Div {
  let muted = cx.theme().muted_foreground;
  h_flex()
    .flex_none()
    .h_10()
    .px_3()
    .gap_1()
    .items_center()
    .border_b_1()
    .border_color(colors(cx).border)
    .child(Icon::new(gpui_kit::component::IconName::Search).size_3p5().flex_none().text_color(muted))
    .child(div().flex_1().min_w_0().child(Input::new(state).appearance(false)))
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
  // As tall as the rows of tabs of the devices, pages and side panel, so that the lines under them meet.
  h_flex().h_10().flex_none().px_2().gap_1().items_center().border_b_1().border_color(colors(cx).border)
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
  let shown = match from {
    Some(from) => format!("{from} → {path}"),
    None => path.to_string(),
  };
  path_bar(id, path, &shown, cx.theme().foreground)
}

/// The layout behind the path bars: a button that copies `path`, then `shown` in `color` as selectable text under a text cursor.
/// The two differ where the path is written for reading, such as with marks between its folders.
pub(crate) fn path_bar(id: &str, path: &str, shown: &str, color: Hsla) -> impl IntoElement {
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
    // The selectable text does not set a cursor of its own, so its box shows the one that says it can be selected.
    .child(
      div().min_w_0().cursor_text().child(
        TextView::markdown(SharedString::from(format!("{id}-path")), plain_markdown(shown))
          .selectable(true)
          .style(TextViewStyle { paragraph_gap: rems(0.), ..Default::default() })
          .min_w_0()
          .text_size(crate::theme::FONT_SIZE_SM)
          .text_color(color),
      ),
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
/// It stands in a diff's header, so it is as small as the icons of the extra small buttons beside it.
pub(crate) fn change_kind_mark(kind: ws_git::ChangeKind, cx: &App) -> Icon {
  Icon::empty().path(change_kind_icon(kind)).size_3().text_color(kind_color(kind, &colors(cx)))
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
      // Stretched by the row and not `h_full`: a row whose height comes from its list's cap has none to take a share of, which leaves
      // the strip with no height and nothing drawn in it.
      _ => strip.w(STRIP_WIDTH).self_stretch().border_l_1(),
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

/// The shared number of frames in a scroll to an edge or a message.
pub(crate) const SCROLL_GLIDE_STEPS: u32 = 18;

/// The share of the remaining distance to cover this frame for a cubic ease out.
pub(crate) fn scroll_glide_fraction(step: u32) -> f32 {
  let remaining = |step: u32| (1. - step as f32 / SCROLL_GLIDE_STEPS as f32).powi(3);
  1. - remaining(step) / remaining(step - 1)
}

/// A round scroll control with its own solid background so content never shows through it.
pub(crate) fn scroll_edge_button(
  id: &'static str,
  icon: &'static str,
  label: &'static str,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
  cx: &App,
) -> Div {
  div().rounded_full().shadow_md().bg(crate::theme::modal_fill().unwrap_or(cx.theme().popover)).child(
    Button::new(id)
      .cursor_pointer()
      .size_8()
      .rounded_full()
      .outline()
      .icon(Icon::empty().path(icon))
      .tooltip(label)
      .accessibility_label(label)
      .on_click(on_click),
  )
}

/// A list with the Kit's scrollbar over its right edge, the one the explorer has: it shows while the list scrolls and fades out when it is
/// idle, so it takes no column of its own and a short list has nothing to show. Its users are the columns beside the rail, so it
/// has the rail's fill.
pub(crate) fn scrolling_row<H: ScrollbarHandle + Clone>(body: impl IntoElement, handle: &H, id: impl Into<ElementId>, cx: &App) -> Div {
  scrolling_row_in_mode(body, handle, id, ScrollbarMode::Scrolling, cx).bg(crate::theme::surface(colors(cx).rail, cx))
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
  // A conflict is asked about first, before the pull request counts as one more thing that needs approval.
  if conflicted && status == Status::PullRequest {
    return ("icons/triangle-alert.svg", colors(cx).conflicted);
  }
  match status.shown() {
    Status::Draft => ("status/draft.svg", theme.muted_foreground),
    Status::Working => ("status/in-progress.svg", theme.warning),
    Status::Done => ("status/done.svg", theme.success),
    // Blue, so that a conversation that only talked stands out from a draft's gray mark.
    Status::Chat => ("status/open.svg", theme.blue),
    // The assistant stands still until it is answered, so this one is marked as a warning.
    Status::Approval => ("icons/circle-alert.svg", theme.warning),
    _ => ("status/in-review.svg", theme.primary),
  }
}

/// The mark of a conversation's status.
pub(crate) fn status_icon(status: ws_conversation::Status, conflicted: bool, cx: &App) -> Icon {
  let (icon, tint) = status_look(status, conflicted, cx);
  Icon::empty().path(icon).text_color(tint)
}

/// What a conversation's status says about itself in a tooltip: its name and what it means.
pub(crate) fn status_about(status: ws_conversation::Status) -> SharedString {
  format!("{}: {}", status.title(), status.description()).into()
}

/// A conversation's status as its icon alone, for the row that names it. The tooltip says the name and what it means.
pub(crate) fn status_mark(status: ws_conversation::Status, conflicted: bool, cx: &App) -> Stateful<Div> {
  // A conflict is what holds a pull request back, so it is said instead of the usual sentence.
  let about: SharedString =
    if conflicted && status == ws_conversation::Status::PullRequest { tr("componentsPullRequest").into() } else { status_about(status) };
  div()
    .id("chat-status")
    .flex_none()
    .child(status_icon(status, conflicted, cx).size_4())
    .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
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

/// The switch of the terminal drawer, with a dot in the theme's color while the project has a shell there, so that a terminal
/// left running behind a closed drawer is not forgotten.
pub(crate) fn terminal_switch(button: Button, has_shell: bool, cx: &App) -> Div {
  // The dot lies over the button's corner and takes no clicks of its own.
  let dot = div().id("terminal-switch-dot").test_support().absolute().top_0p5().right_0p5().size_1p5().rounded_full().bg(cx.theme().primary);
  div().relative().flex_none().child(button).when(has_shell, |switch| switch.child(dot))
}

/// The steps of one slow pulse, three seconds of [`WORK_STEP`], calm enough to sit in a list without asking for attention.
const PULSE_STEPS: u32 = 30;

/// A terminal icon that slowly fades out and back in while a command runs in a shell of the project.
pub(crate) fn running_terminal_mark(color: Hsla) -> impl IntoElement {
  div().id("session-terminal").test_support().flex_none().child(Icon::empty().path("icons/terminal.svg").size_3p5().text_color(color)).with_animation(
    "session-terminal-pulse",
    working_animation(PULSE_STEPS),
    |mark, delta| mark.opacity(1. - 0.75 * (delta * std::f32::consts::PI).sin()),
  )
}

/// What a row of the project card asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardRequest {
  /// Run the action at this place in the list.
  Run(usize),
  /// Order, change and delete the saved actions.
  Manage,
  Add,
  /// Show the server on this port.
  Open(u16),
  /// End the server on this port.
  Stop(u16),
}

/// One choice of a [`segmented`] control: what it is called and its mark.
pub(crate) struct Segment {
  pub label: &'static str,
  pub icon: &'static str,
}

/// What a [`segmented`] control does with the position that was chosen.
pub(crate) type PickSegment = Rc<dyn Fn(usize, &mut App)>;

/// A row of choices in one track, the chosen one raised: the Kit's segmented tab bar, named by `id`.
pub(crate) fn segmented(id: &'static str, segments: Vec<Segment>, chosen: usize, pick: PickSegment, cx: &App) -> TabBar {
  let palette = colors(cx);
  let accent = cx.theme().primary;
  TabBar::new(id).segmented().bg(palette.surface_alt).selected_index(chosen).on_click(move |position, _, cx| pick(*position, cx)).children(
    segments.into_iter().enumerate().map(|(position, segment)| {
      // As wide as its label, plus an equal share of any room left: equal widths would cut the longer labels short.
      Tab::new().cursor_pointer().flex_auto().aria_label(segment.label).child(
        h_flex()
          .gap_1p5()
          .items_center()
          .justify_center()
          .child(Icon::empty().path(segment.icon).size_4().flex_none().when(position == chosen, |icon| icon.text_color(accent)))
          .child(div().text_size(FONT_SIZE_SM).child(segment.label)),
      )
    }),
  )
}

/// A single choice as a button naming the chosen one, whose system menu offers `labels` and hands the picked position to
/// `pick`. Used by the settings, where the choices would otherwise take a row of buttons each.
pub(crate) fn choice_menu(id: &'static str, labels: Vec<SharedString>, chosen: usize, pick: PickSegment) -> impl IntoElement {
  let label = labels.get(chosen).cloned().unwrap_or_default();
  // The button ends its row, so the menu hangs from its right edge and stays inside the window.
  Button::new(id).small().outline().label(label).dropdown_caret(true).native_dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
    labels.iter().enumerate().fold(menu, |menu, (position, label)| {
      let pick = pick.clone();
      menu.item(PopupMenuItem::new(label.clone()).checked(position == chosen).on_click(move |_, _, cx| pick(position, cx)))
    })
  })
}

/// How much of a limit is used: the name and the share over a bar that warns as it fills, with when it starts again under it.
pub(crate) fn usage_meter(id: SharedString, title: impl Into<SharedString>, used: f64, note: Option<String>, cx: &App) -> Div {
  let palette = colors(cx);
  // The title is shown and also names the bar, so it is kept to be used twice.
  let title: SharedString = title.into();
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
        .child(div().min_w_0().truncate().text_color(palette.text_secondary).child(title.clone()))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{}%", (used * 100.).round()))),
    )
    .child(Progress::new(id).small().color(tint).value(share * 100.).accessibility_label(title))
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

/// The issue `message` names, for the row under a message box: its number, with the title as tooltip and a click that opens it.
pub(crate) fn issue_place(message: &str) -> Option<impl IntoElement> {
  let issue = ws_conversation::named_issues(message).next()?;
  // The text is the user's to edit, so only a web address is opened.
  let address = SharedString::from(issue.address.to_owned());
  let title = SharedString::from(if issue.title.is_empty() { issue.address } else { issue.title }.to_owned());
  let number = SharedString::from(format!("#{}", issue.number));
  Some(
    h_flex()
      .id(SharedString::from(format!("issue-place-{}", issue.number)))
      .test_support()
      .gap_1p5()
      .flex_none()
      .items_center()
      .cursor_pointer()
      .child(Icon::empty().path("icons/circle-dot.svg").size_3p5())
      .child(Label::new(number))
      .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
      .on_click(move |_, _, cx| {
        if address.starts_with("https://") || address.starts_with("http://") {
          cx.open_url(&address);
        }
      }),
  )
}

/// Room above the code of a block for its language and copy button, so that neither covers the first line. It is given to every
/// text view that shows [`code_block_actions`].
pub(crate) fn code_block_room() -> StyleRefinement {
  StyleRefinement::default().pt_8()
}

/// The corner of a fenced code block: its language and a button that copies the whole code. The language is drawn here because a
/// block with actions no longer draws its own.
pub(crate) fn code_block_actions(block: &CodeBlock, _: &mut Window, cx: &mut App) -> impl IntoElement {
  let language = block.lang().filter(|language| !language.is_empty());
  h_flex()
    .gap_2()
    .items_center()
    .when_some(language, |row, language| row.child(div().text_xs().text_color(cx.theme().muted_foreground).child(language)))
    // The block scopes the ids of its actions, so one id serves every block.
    .child(Clipboard::new("copy-code").value(block.code()).tooltip(tr("commonCopy")))
}

/// The Kit's themed text style with [`code_block_room`], for its base text view, which the transcript uses and which takes a whole
/// style and not a change to the theme's. The colors are the ones the component layer gives its own text views.
pub(crate) fn transcript_text_style(cx: &App) -> gpui_kit::base::TextViewStyle {
  let theme = cx.theme();
  let radius = theme.semantic_tokens().radius.md;
  let mut rounded = StyleRefinement::default();
  rounded.corner_radii.top_left = Some(radius.into());
  rounded.corner_radii.top_right = Some(radius.into());
  rounded.corner_radii.bottom_left = Some(radius.into());
  rounded.corner_radii.bottom_right = Some(radius.into());
  let mut code_block = code_block_room();
  code_block.corner_radii = rounded.corner_radii.clone();
  gpui_kit::base::TextViewStyle::default()
    .with_foreground(theme.foreground)
    .with_muted_foreground(theme.muted_foreground)
    .with_link(theme.link)
    .with_link_hover(theme.link_hover)
    .with_selection(theme.selection)
    .with_code_background(theme.muted)
    .with_border(theme.border)
    .with_code_block(code_block)
    .with_table(rounded)
    .with_table_head(StyleRefinement::default().bg(theme.table_head).text_color(theme.table_head_foreground))
    .with_table_row_hover(theme.table_hover)
    .with_inline_code(HighlightStyle { background_color: Some(theme.accent), ..Default::default() })
    .with_dark(theme.is_dark())
}

/// The button under a list that was read only in part: it reads the next page, and spins while that page is on its way.
pub(crate) fn load_more_button(id: &'static str, label: impl Into<SharedString>, loading: bool) -> Button {
  Button::new(id).outline().small().w_full().label(label.into()).loading(loading).disabled(loading)
}

/// A small chip at the foot of a card in a side column: its text after an optional mark, such as a dot or an icon.
pub(crate) fn chip(text: impl Into<SharedString>, mark: Option<AnyElement>, cx: &App) -> Tag {
  let palette = colors(cx);
  Tag::custom(crate::theme::raised(palette.surface_alt, cx), palette.text_secondary, transparent_black())
    .small()
    .flex_none()
    .max_w_24()
    .gap_1()
    .text_size(FONT_SIZE_SM)
    .children(mark)
    .child(div().min_w_0().truncate().child(text.into()))
}

/// The colored dot that marks a chip.
pub(crate) fn chip_dot(color: Hsla) -> AnyElement {
  div().flex_none().size_1p5().rounded_full().bg(color).into_any_element()
}

/// The heading above a stretch of a side column's list: a small muted name over a line.
pub(crate) fn list_heading(id: impl Into<ElementId>, title: &'static str, cx: &App) -> AnyElement {
  tinted_list_heading(id, title, cx.theme().muted_foreground)
}

/// The same heading with its name in another color, for a stretch that asks for attention.
pub(crate) fn tinted_list_heading(id: impl Into<ElementId>, title: impl Into<SharedString>, color: Hsla) -> AnyElement {
  v_flex()
    .id(id.into())
    .test_support()
    .flex_none()
    .w_full()
    .px_3()
    .py_1p5()
    .gap_1p5()
    .text_xs()
    // A label takes the theme's foreground on its own, so the color is set on it and not on the column.
    .child(Label::new(title.into()).truncate().font_weight(FontWeight::SEMIBOLD).text_color(color))
    .child(Separator::horizontal())
    .into_any_element()
}

/// What a settings row says at its left: a muted icon and the name of the setting.
pub(crate) fn row_name(icon: &'static str, title: &'static str, palette: &Colors) -> Div {
  h_flex()
    .flex_none()
    .gap_2()
    .items_center()
    .child(Icon::empty().path(icon).size_4().text_color(palette.text_secondary))
    .child(div().text_color(palette.text_secondary).child(title))
}

/// A settings row that opens a menu of choices, each a value and the words shown for it. The whole row is the button, with the
/// name of the setting at the left and the chosen value at the right, and the chosen one is ticked.
pub(crate) fn choice_row<T: Clone + PartialEq + 'static>(
  id: &'static str,
  icon: &'static str,
  title: &'static str,
  choices: Vec<(T, SharedString)>,
  current: T,
  palette: &Colors,
  choose: impl Fn(T, &mut App) + Clone + 'static,
) -> impl IntoElement {
  let value = choices.iter().find(|(value, _)| *value == current).map(|(_, label)| label.clone()).unwrap_or_default();
  let choices = choices.into_iter().map(|(choice, label)| (choice.clone(), label, choice == current)).collect();
  menu_row(id, icon, title, value, choices, palette, choose)
}

/// A settings row like [`choice_row`] in which any number of the choices can be ticked: each comes with whether it is, and `value`
/// is what the row says they amount to.
pub(crate) fn menu_row<T: Clone + 'static>(
  id: &'static str,
  icon: &'static str,
  title: &'static str,
  value: SharedString,
  choices: Vec<(T, SharedString, bool)>,
  palette: &Colors,
  choose: impl Fn(T, &mut App) + Clone + 'static,
) -> impl IntoElement {
  // The words are children rather than the button's label, so the label read aloud has to be given.
  let said = format!("{title}: {value}");
  let words = h_flex()
    .flex_1()
    .min_w_0()
    .gap_3()
    .items_center()
    .justify_between()
    .child(row_name(icon, title, palette))
    .child(div().min_w_0().truncate().child(value));
  Button::new(id).ghost().w_full().h_9().px_2().accessibility_label(said).child(words).dropdown_caret(true).native_dropdown_menu(
    move |mut menu, _, _| {
      for (value, label, checked) in &choices {
        let (choose, value) = (choose.clone(), value.clone());
        menu = menu.item(PopupMenuItem::new(label.clone()).checked(*checked).on_click(move |_, _, cx| choose(value.clone(), cx)));
      }
      menu
    },
  )
}

/// The bordered box that holds settings rows which belong together.
pub(crate) fn rows(palette: &Colors) -> Div {
  v_flex().p_1().gap_0p5().rounded_lg().border_1().border_color(palette.border)
}
