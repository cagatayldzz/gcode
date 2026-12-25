//! The filter of the thread column, behind the funnel at the end of its search field: the archive, the status, when a thread
//! began and which assistant works in it. The status and the assistants take several choices, so the panel stays open.

use super::activity::Session;
use super::*;
use crate::assistants::configured_one;
use crate::components::KeyboardStop as _;
use crate::strings::{tr, uppercase};
use gpui_kit::component::popover::Popover;
use ws_conversation::Status;

/// How long ago a thread may have begun to be listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Period {
  #[default]
  All,
  Today,
  Week,
  Month,
}

// The choices in the order the panel lists them, with their names and what each lets through.
impl Period {
  /// Every choice, the widest first.
  const ALL: [Self; 4] = [Self::All, Self::Today, Self::Week, Self::Month];

  /// The name shown to the user.
  fn title(self) -> &'static str {
    match self {
      Self::All => tr("filterAllTime"),
      Self::Today => tr("navigatorSessionsToday"),
      Self::Week => tr("navLast7Days"),
      Self::Month => tr("filterLast30Days"),
    }
  }

  /// Whether a thread begun at `started` (seconds since the epoch) is within it, by the calendar of `zone` as seen at `now`.
  pub(super) fn holds(self, started: u64, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> bool {
    const DAY: i64 = 24 * 60 * 60;
    if self == Self::All {
      return true;
    }
    // A time beyond what a moment can hold is in no recent stretch.
    let Some(then) = i64::try_from(started).ok().and_then(|second| jiff::Timestamp::from_second(second).ok()) else { return false };
    let age = now.as_second() - then.as_second();
    match self {
      Self::Today => zone.to_datetime(then).date() == zone.to_datetime(now).date(),
      Self::Week => age < 7 * DAY,
      _ => age < 30 * DAY,
    }
  }
}

/// The name of a group of choices.
fn heading(words: &str, cx: &App) -> Div {
  div().px_3().pt_2().pb_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child(uppercase(words))
}

/// One choice: what stands before its name, the name, and a check at the end while it is chosen.
fn choice(id: impl Into<SharedString>, lead: Option<AnyElement>, words: SharedString, chosen: bool, cx: &App) -> Stateful<Div> {
  let palette = colors(cx);
  h_flex()
    .id(id.into())
    .keyboard_row(cx)
    .mx_1()
    .px_2()
    .min_h_8()
    .gap_2()
    .items_center()
    .rounded_md()
    .cursor_pointer()
    .hover(move |row| row.bg(palette.hover))
    .aria_label(words.clone())
    .children(lead)
    .child(div().flex_1().min_w_0().truncate().child(words))
    .children(chosen.then(|| Icon::empty().path("icons/check.svg").size_4().flex_none()))
}

impl Workspace {
  /// Whether a choice of the panel, the archive aside, leaves threads out.
  pub(super) fn sessions_narrowed(&self) -> bool {
    !self.navigator_statuses.is_empty() || self.navigator_period != Period::All || !self.navigator_hidden_providers.is_empty()
  }

  /// The funnel and its panel. The funnel is tinted while a choice changes what is listed.
  pub(super) fn render_session_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let filtering = self.sessions_narrowed() || self.navigator_archived;
    let tint = if filtering { cx.theme().primary } else { cx.theme().muted_foreground };
    let trigger = Button::new("navigator-status-filter")
      .ghost()
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/funnel.svg").text_color(tint))
      .tooltip(tr("commonFilter"))
      .accessibility_label(tr("commonFilter"));
    let workspace = cx.entity();
    // A popover rather than a menu: a menu closes at the first choice. It is built again with every frame, so the checks follow.
    Popover::new("navigator-status-popover")
      .anchor(Anchor::TopRight)
      .p_0()
      .rounded_md()
      .trigger(trigger)
      .content(move |_, _, cx| workspace.update(cx, |this, cx| this.render_session_choices(cx)))
  }

  /// The choices of the panel, group by group.
  fn render_session_choices(&self, cx: &mut Context<Self>) -> Div {
    let archived = choice("status-filter-archived", None, tr("commonArchived").into(), self.navigator_archived, cx).test_support().on_click(
      cx.listener(|this, _, _, cx| {
        this.navigator_archived = !this.navigator_archived;
        cx.notify();
      }),
    );
    let statuses: Vec<AnyElement> = Status::SHOWN
      .into_iter()
      .map(|status| {
        let chosen = self.navigator_statuses.contains(&status);
        choice(format!("status-filter-{}", status.title()), None, status.title().into(), chosen, cx)
          .test_support()
          .on_click(cx.listener(move |this, _, _, cx| {
            // A second click on a status takes it out of the choice again.
            if !this.navigator_statuses.remove(&status) {
              this.navigator_statuses.insert(status);
            }
            cx.notify();
          }))
          .into_any_element()
      })
      .collect();
    let periods: Vec<AnyElement> = Period::ALL
      .into_iter()
      .map(|period| {
        choice(format!("time-filter-{period:?}"), None, period.title().into(), self.navigator_period == period, cx)
          .test_support()
          .on_click(cx.listener(move |this, _, _, cx| {
            this.navigator_period = period;
            cx.notify();
          }))
          .into_any_element()
      })
      .collect();
    // Only assistants some thread was started with are offered; every one is chosen until the user takes it out.
    let mut ids: Vec<String> =
      self.sessions(cx).into_iter().map(|session: Session| session.assistant).filter(|assistant| !assistant.is_empty()).collect();
    ids.sort();
    ids.dedup();
    let providers: Vec<AnyElement> = ids
      .into_iter()
      .map(|id| {
        let assistant = configured_one(&self.settings.read(cx).preferences.agents, &id);
        let name: SharedString = assistant.as_ref().map_or_else(|| id.clone(), |assistant| assistant.name.clone()).into();
        let logo = crate::model_card::agent_icon(assistant.and_then(|assistant| assistant.icon.clone()).as_deref(), cx).size_4();
        let chosen = !self.navigator_hidden_providers.contains(&id);
        choice(format!("provider-filter-{id}"), Some(logo.into_any_element()), name, chosen, cx)
          .test_support()
          .on_click(cx.listener(move |this, _, _, cx| {
            if !this.navigator_hidden_providers.remove(&id) {
              this.navigator_hidden_providers.insert(id.clone());
            }
            cx.notify();
          }))
          .into_any_element()
      })
      .collect();
    v_flex()
      .w_56()
      .py_1()
      .child(archived)
      .child(heading(tr("commonStatus"), cx))
      .children(statuses)
      .child(heading(tr("filterTime"), cx))
      .children(periods)
      .when(!providers.is_empty(), |panel| panel.child(heading(tr("filterProvider"), cx)).children(providers))
  }
}
