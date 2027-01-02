//! The filter of the thread column, behind the funnel at the end of its search field: the archive, the status, when a thread
//! began and which assistant works in it. The panel is the shared one of `filter_panel`, which stays open while several
//! statuses or assistants are chosen.

use super::activity::Session;
use super::*;
use crate::assistants::configured_one;
use crate::filter_panel::{filter_choice, filter_heading, filter_popover};
use crate::strings::tr;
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

// The choices in the order the menu lists them, with their names and what each lets through.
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

  /// The icon in front of the name.
  fn icon(self) -> &'static str {
    match self {
      Self::All => "icons/infinity.svg",
      Self::Today => "icons/sun.svg",
      Self::Week => "icons/calendar-days.svg",
      Self::Month => "icons/calendar.svg",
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

impl Workspace {
  /// Whether a choice of the menu, the archive aside, leaves threads out.
  pub(super) fn sessions_narrowed(&self) -> bool {
    !self.navigator_statuses.is_empty() || self.navigator_period != Period::All || !self.navigator_hidden_providers.is_empty()
  }

  /// The funnel and its panel. The funnel is tinted while a choice changes what is listed.
  pub(super) fn render_session_filter(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let filtering = self.sessions_narrowed() || self.navigator_archived;
    let workspace = cx.entity();
    let rows = move |cx: &mut App| workspace.update(cx, |this, cx| this.session_choices(cx));
    filter_popover("navigator-filter-popover", "navigator-status-filter", "session-filter-menu", filtering, rows, cx)
  }

  /// The rows of the panel, group by group.
  fn session_choices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let workspace = cx.entity().downgrade();
    let muted = cx.theme().muted_foreground;
    // A row that changes the workspace when it is pressed.
    let choice = |id: String, icon: Icon, words: SharedString, chosen: bool, change: Rc<dyn Fn(&mut Workspace)>, cx: &App| {
      let workspace = workspace.clone();
      let press = move |cx: &mut App| {
        let _ = workspace.update(cx, |this, cx| {
          change(this);
          cx.notify();
        });
      };
      filter_choice(id, icon, words, chosen, press, cx)
    };
    // An icon that says nothing by its color is quiet, like the headings.
    let plain = |path: &'static str| Icon::empty().path(path).text_color(muted);
    let mut rows = vec![choice(
      "session-filter-archived".into(),
      plain("icons/archive.svg"),
      tr("commonArchived").into(),
      self.navigator_archived,
      Rc::new(|this| this.navigator_archived = !this.navigator_archived),
      cx,
    )];
    rows.push(filter_heading(tr("commonStatus"), cx));
    for status in Status::SHOWN {
      // A second choice of a status takes it out again.
      let toggle = Rc::new(move |this: &mut Workspace| {
        if !this.navigator_statuses.remove(&status) {
          this.navigator_statuses.insert(status);
        }
      });
      let chosen = self.navigator_statuses.contains(&status);
      // The status carries the same mark and color as in the thread list.
      let mark = crate::components::status_icon(status, false, cx);
      rows.push(choice(format!("session-filter-status-{status:?}"), mark, status.title().into(), chosen, toggle, cx));
    }
    rows.push(filter_heading(tr("commonTime"), cx));
    for period in Period::ALL {
      let pick = Rc::new(move |this: &mut Workspace| this.navigator_period = period);
      let chosen = self.navigator_period == period;
      rows.push(choice(format!("session-filter-period-{period:?}"), plain(period.icon()), period.title().into(), chosen, pick, cx));
    }
    // Only assistants some thread was started with are offered; every one is chosen until the user takes it out.
    let mut ids: Vec<String> =
      self.sessions(cx).into_iter().map(|session: Session| session.assistant).filter(|assistant| !assistant.is_empty()).collect();
    ids.sort();
    ids.dedup();
    if !ids.is_empty() {
      rows.push(filter_heading(tr("filterProvider"), cx));
    }
    for id in ids {
      let assistant = configured_one(&self.settings.read(cx).preferences.agents, &id);
      // The assistant's own logo; one no longer configured gets the plain mark.
      let logo = crate::model_card::agent_icon(assistant.as_ref().and_then(|assistant| assistant.icon.as_deref()), cx);
      let name: SharedString = assistant.map_or_else(|| id.clone(), |assistant| assistant.name.clone()).into();
      let chosen = !self.navigator_hidden_providers.contains(&id);
      let row = format!("session-filter-provider-{id}");
      let toggle = Rc::new(move |this: &mut Workspace| {
        if !this.navigator_hidden_providers.remove(&id) {
          this.navigator_hidden_providers.insert(id.clone());
        }
      });
      rows.push(choice(row, logo, name, chosen, toggle, cx));
    }
    rows
  }
}
