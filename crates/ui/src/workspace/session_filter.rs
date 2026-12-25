//! The filter of the thread column, behind the funnel at the end of its search field: the archive, the status, when a thread
//! began and which assistant works in it. It is the system's own menu, so it closes at each choice; several statuses or
//! assistants are chosen by opening it again.

use super::activity::Session;
use super::*;
use crate::assistants::configured_one;
use crate::menu::{Menu, MenuButton as _};
use crate::strings::tr;
use gpui_kit::component::{menu::PopupMenuItem, Side};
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

  /// The funnel and its menu. The funnel is tinted while a choice changes what is listed.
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
    let workspace = cx.entity().downgrade();
    trigger.native_dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
      // The menu is built when it opens, so its ticks are those of that moment.
      let Some(workspace) = workspace.upgrade() else { return menu };
      workspace.update(cx, |this, cx| this.session_choices(menu, cx))
    })
  }

  /// The choices of the menu, group by group.
  fn session_choices(&self, menu: Menu, cx: &mut Context<Self>) -> Menu {
    let workspace = cx.entity().downgrade();
    // A row with a tick that changes the workspace when it is chosen.
    let choice = |words: SharedString, chosen: bool, change: Rc<dyn Fn(&mut Workspace)>| {
      let workspace = workspace.clone();
      PopupMenuItem::new(words).checked(chosen).on_click(move |_, _, cx| {
        let _ = workspace.update(cx, |this, cx| {
          change(this);
          cx.notify();
        });
      })
    };
    let mut menu = menu.check_side(Side::Right).item(choice(
      tr("commonArchived").into(),
      self.navigator_archived,
      Rc::new(|this| this.navigator_archived = !this.navigator_archived),
    ));
    menu = menu.separator().label(tr("commonStatus"));
    for status in Status::SHOWN {
      // A second choice of a status takes it out again.
      let toggle = Rc::new(move |this: &mut Workspace| {
        if !this.navigator_statuses.remove(&status) {
          this.navigator_statuses.insert(status);
        }
      });
      menu = menu.item(choice(status.title().into(), self.navigator_statuses.contains(&status), toggle));
    }
    menu = menu.separator().label(tr("filterTime"));
    for period in Period::ALL {
      let pick = Rc::new(move |this: &mut Workspace| this.navigator_period = period);
      menu = menu.item(choice(period.title().into(), self.navigator_period == period, pick));
    }
    // Only assistants some thread was started with are offered; every one is chosen until the user takes it out.
    let mut ids: Vec<String> =
      self.sessions(cx).into_iter().map(|session: Session| session.assistant).filter(|assistant| !assistant.is_empty()).collect();
    ids.sort();
    ids.dedup();
    if !ids.is_empty() {
      menu = menu.separator().label(tr("filterProvider"));
    }
    for id in ids {
      let assistant = configured_one(&self.settings.read(cx).preferences.agents, &id);
      let name: SharedString = assistant.map_or_else(|| id.clone(), |assistant| assistant.name.clone()).into();
      let chosen = !self.navigator_hidden_providers.contains(&id);
      let toggle = Rc::new(move |this: &mut Workspace| {
        if !this.navigator_hidden_providers.remove(&id) {
          this.navigator_hidden_providers.insert(id.clone());
        }
      });
      menu = menu.item(choice(name, chosen, toggle));
    }
    menu
  }
}
