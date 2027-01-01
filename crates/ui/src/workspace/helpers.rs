//! Free helpers shared by the workspace views.

use super::*;
use crate::strings::{tr, trf, trn};

/// The star of a branch row in either picker; its click never reaches the row around it.
pub(super) fn branch_favorite_button(
  name: &str,
  favorite: bool,
  cx: &App,
  on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
  let label = if favorite { tr("commonRemoveFavorites") } else { tr("commonAddToFavorites") };
  let palette = colors(cx);
  Button::new(SharedString::from(format!("branch-star-{name}")))
    .ghost()
    .xsmall()
    .size_6()
    .flex_none()
    .accessibility_label(trf("helpersLabelName", &[&label, &name]))
    .tooltip(label)
    .child(Icon::empty().path(if favorite { "icons/star-fill.svg" } else { "icons/star.svg" }).size_3().text_color(if favorite {
      palette.modified
    } else {
      // An empty star is only an offer; it stays paler than the name.
      palette.text_secondary.opacity(0.7)
    }))
    .on_click(move |event, window, cx| {
      cx.stop_propagation();
      on_toggle(event, window, cx);
    })
}

/// The house that marks the default branch, in the place where the other branches have their star.
pub(super) fn branch_home_mark(cx: &App) -> Div {
  div()
    .size_6()
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .child(Icon::empty().path("icons/house.svg").size_4().text_color(colors(cx).accent))
}

/// The mark of a pinned branch.
pub(super) fn branch_pin_mark(cx: &App) -> Icon {
  Icon::empty().path("icons/pin.svg").size_3p5().flex_none().text_color(cx.theme().muted_foreground)
}

/// The heading over a section of branches.
pub(super) fn branch_section_label(label: impl Into<SharedString>, cx: &App) -> Label {
  Label::new(label.into()).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground)
}

/// Branches as both pickers list them: the default one, the pinned, the starred, the most recently changed, then the rest.
pub(super) fn branch_sections(
  entries: Vec<ws_git::BranchEntry>,
  pinned: &[String],
  starred: &[String],
) -> [(Option<&'static str>, Vec<ws_git::BranchEntry>); 5] {
  // The default branch is always the first section, even when it is starred.
  let (defaults, rest): (Vec<_>, Vec<_>) = entries.into_iter().partition(|entry| entry.default);
  // A pinned branch is listed there only, also when it is starred or recent.
  let (pins, rest) = crate::branch_groups::split_pinned(rest, |entry| &entry.name, pinned);
  let (favorites, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|entry| starred.contains(&entry.name));
  let mut newest: Vec<&ws_git::BranchEntry> = rest.iter().collect();
  newest.sort_by_key(|entry| std::cmp::Reverse(entry.time));
  let recent_names: Vec<String> = newest.into_iter().take(RECENT_BRANCHES).map(|entry| entry.name.clone()).collect();
  let (mut recent, mut others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|entry| recent_names.contains(&entry.name));
  // The newest first, in the recent branches and among the others; a branch with no known time goes last.
  recent.sort_by_key(|entry| std::cmp::Reverse(entry.time));
  others.sort_by_key(|entry| std::cmp::Reverse(entry.time));
  [
    (None, defaults),
    (Some(tr("navPinned")), pins),
    (Some(tr("commonFavorites")), favorites),
    (Some(tr("commonRecentBranches")), recent),
    (Some(tr("commonOtherBranches")), others),
  ]
}

/// What a failed push, pull or fetch says about the account's token, if it says anything: the host turned the token down, or
/// accepted it but refused commits that change workflow files.
pub(super) fn refusal_kind(message: &str) -> Option<IssueKind> {
  if message.contains(ws_git::WORKFLOWS_REFUSED) {
    Some(IssueKind::Workflows)
  } else if message.contains(ws_git::TOKEN_REFUSED) {
    Some(IssueKind::Push)
  } else {
    None
  }
}

/// Whether a failed push, pull or fetch is fixed by connecting the account again: there was no login to give Git, or the host
/// turned the account's token down.
pub(super) fn needs_reconnect(message: &str) -> bool {
  message.contains(ws_git::NO_LOGIN) || message.contains(ws_git::TOKEN_REFUSED)
}

/// How long ago a commit was made, in words: "2 minutes ago", "3 hours ago", "yesterday".
pub(super) fn ago_long(seconds_since_epoch: i64) -> String {
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64);
  let seconds = (now - seconds_since_epoch).max(0);
  let plural = |count: i64, one: &'static str, many: &'static str| trn(count.try_into().unwrap_or_default(), one, many);
  match seconds {
    0..=59 => tr("commonJustNow").to_string(),
    60..=3599 => plural(seconds / 60, "{} minute ago", "{} minutes ago"),
    3600..=86399 => plural(seconds / 3600, "{} hour ago", "{} hours ago"),
    86400..=172799 => tr("helpersYesterday").to_string(),
    172800..=2_591_999 => plural(seconds / 86400, "{} day ago", "{} days ago"),
    2_592_000..=31_535_999 => plural(seconds / 2_592_000, "{} month ago", "{} months ago"),
    _ => plural(seconds / 31_536_000, "{} year ago", "{} years ago"),
  }
}

/// The short form of [`ago_long`] for narrow lists: "now", "5m ago", "3h ago", "2d ago", "3mo ago", "1y ago".
pub(super) fn ago_short(seconds_since_epoch: i64) -> String {
  let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64);
  let seconds = (now - seconds_since_epoch).max(0);
  match seconds {
    0..=59 => tr("commonJustNow").to_string(),
    60..=3599 => trf("commonMAgo", &[&(seconds / 60)]),
    3600..=86399 => trf("commonHAgo", &[&(seconds / 3600)]),
    86400..=2_591_999 => trf("commonDAgo", &[&(seconds / 86400)]),
    2_592_000..=31_535_999 => trf("helpersMoAgo", &[&(seconds / 2_592_000)]),
    _ => trf("helpersYAgo", &[&(seconds / 31_536_000)]),
  }
}

pub(super) use crate::components::time_ago;

/// A square icon button for the title bar, as tall as the repository switcher. The Kit's `Button` fixes its icon at a small
/// size, so this draws the icon itself at `size_5`.
/// A small gray rounded pill for a count (99+ above that), as the reference editor draws its counters: not a full circle.
pub(super) fn status_badge(cx: &App) -> Div {
  let palette = colors(cx);
  div()
    .min_w_4()
    .h_4()
    .flex()
    .flex_none()
    .items_center()
    .justify_center()
    .rounded_md()
    .bg(cx.theme().muted_foreground.opacity(0.25))
    .text_color(palette.text)
}

/// Center a status dot over the activity button's top-right corner. The rail-colored ring separates it from the button.
pub(super) fn activity_corner_dot(color: Hsla, cx: &App) -> Div {
  div().absolute().top_neg_1p5().right_neg_1p5().size_3().flex_none().rounded_full().bg(color).border_2().border_color(colors(cx).rail)
}

/// A blue pill with a count (99+ above that) over the activity button's top-right corner. It has the radius of the shared count
/// badge, and the rail-colored ring separates it from the button, as it does for the dot.
pub(super) fn activity_corner_count(count: usize, cx: &App) -> Div {
  let theme = cx.theme();
  status_badge(cx)
    .absolute()
    .top_neg_1p5()
    .right_neg_1p5()
    .px_1()
    .bg(theme.primary)
    .text_color(theme.primary_foreground)
    .text_size(BADGE_FONT_SIZE)
    .font_weight(FontWeight::SEMIBOLD)
    .border_2()
    .border_color(colors(cx).rail)
    .child(if count > 99 { "99+".to_string() } else { count.to_string() })
}

/// Build a compact activity button with an icon and rounded hover and selected states.
pub(super) fn activity_tab(
  id: impl Into<ElementId>,
  icon: Icon,
  tooltip: impl Into<SharedString>,
  selected: bool,
  palette: &crate::theme::Colors,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
  rail_tab(id, icon, tooltip, selected, true, palette, on_click)
}

/// The button behind `activity_tab`. Without `filled`, a chosen button is only brightened: the group around it draws the fill.
pub(super) fn rail_tab(
  id: impl Into<ElementId>,
  icon: Icon,
  tooltip: impl Into<SharedString>,
  selected: bool,
  filled: bool,
  palette: &crate::theme::Colors,
  on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
  // The same selected and hover colors as the rows of the settings menu.
  let (selected_fill, hover) = (palette.explorer_selected, palette.hover);
  let tooltip: SharedString = tooltip.into();
  let ring = palette.accent;
  div()
    .id(id)
    .test_support()
    .role(gpui_kit::accesskit::Role::Button)
    .aria_label(tooltip.clone())
    // Tab reaches the rail, Enter and Space open the page, and a ring shows where the keyboard is.
    .tab_index(0)
    .focus_visible(move |tab| tab.border_1().border_color(ring))
    .on_any_mouse_down(|_, window, _| window.prevent_default())
    // Both fills stay within the square around the icon, leaving space at the edges of the rail.
    .size_9()
    .rounded_md()
    .flex()
    .flex_none()
    .items_center()
    .justify_center()
    .cursor_pointer()
    .text_color(if selected { palette.text } else { palette.rail_text })
    .when(selected && filled, |tab| tab.bg(selected_fill))
    .when(!selected, |tab| tab.hover(move |tab| tab.bg(hover)))
    .child(icon.size_5())
    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
    .on_click(on_click)
}

pub(super) use crate::components::kind_color;

/// A heading and the commands under it, each with the keys that run it as the keymap has them now; a command with no keys shows none.
pub(super) fn shortcut_section(
  title: &'static str,
  commands: &[(&'static str, &dyn Action)],
  context: Option<&str>,
  palette: &crate::theme::Colors,
  window: &Window,
) -> impl IntoElement {
  v_flex().gap_1().child(Label::new(title).text_size(FONT_SIZE_SM).font_weight(FontWeight::SEMIBOLD).text_color(palette.text_secondary)).children(
    commands.iter().map(|(label, action)| {
      h_flex()
        .justify_between()
        .items_center()
        .py_0p5()
        .child(Label::new(*label).text_size(FONT_SIZE_SM))
        .children(Kbd::binding_for_action(*action, context, window).map(|key| key.appearance(true)))
    }),
  )
}

/// How far one step of a push, pull or fetch has got, from the percentage in git's progress line: the steps weigh differently
/// ("Receiving objects: 45% (20/46)" is the middle of a fetch, "Resolving deltas" its end).
pub(super) fn progress_fraction(line: &str) -> Option<f32> {
  let line = line.rsplit(['\r', '\n']).find(|part| part.contains('%')).unwrap_or(line);
  let percent: f32 = line.split('%').next()?.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
  let line = line.to_lowercase();
  let (start, span) = if line.contains("resolving") {
    (0.8, 0.2)
  } else if line.contains("writing") {
    (0.4, 0.6)
  } else if line.contains("receiving") {
    (0.2, 0.6)
  } else if line.contains("compressing") {
    (0.2, 0.2)
  } else {
    (0., 0.2)
  };
  Some(start + span * (percent / 100.).clamp(0., 1.))
}
