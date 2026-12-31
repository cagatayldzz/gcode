//! The Profile page: who is using the app and what was done through it, counted from the assistants' session logs. What the
//! assistants used outside the app is left out. The last figures are kept, so the page shows them at once and counts again behind.

use super::look::{tile, Mark};
use super::{card, section};
use crate::settings::SettingsModel;
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{h_flex, label::Label, spinner::Spinner, v_flex, StyledExt as _},
  *,
};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, HashSet},
  path::Path,
  sync::{Arc, Mutex},
};

/// How far back the figures and the activity map reach.
const WEEKS: i32 = 53;

/// The file the last figures are kept in, in the data folder.
const FILE: &str = "profile_usage.json";

/// The logs already read while the app runs, so that counting again only opens what changed.
#[derive(Default)]
struct ReadLogs(Arc<Mutex<ws_conversation::Cache>>);

impl Global for ReadLogs {}

/// What the page tells, added up from the logs.
#[derive(Default, Serialize, Deserialize)]
struct Figures {
  tokens: u64,
  sessions: usize,
  /// The tokens of each day with any, by its number since 1970.
  days: BTreeMap<i32, u64>,
  /// The model with the most tokens.
  model: Option<String>,
  today: i32,
}

impl Figures {
  /// How many days in a row have activity up to today (a day that has not had any yet does not end it), and the longest such run.
  fn streaks(&self) -> (usize, usize) {
    let (mut longest, mut run, mut last) = (0, 0, None);
    for &day in self.days.keys() {
      run = if last == Some(day - 1) { run + 1 } else { 1 };
      longest = longest.max(run);
      last = Some(day);
    }
    let current = if last.is_some_and(|day| day >= self.today - 1) { run } else { 0 };
    (current, longest)
  }
}

/// The content of the Profile page.
pub(super) struct ProfilePage {
  model: Entity<SettingsModel>,
  /// `None` while the logs are read for the first time ever.
  figures: Option<Figures>,
  _reading: Task<()>,
}

/// The number of a moment's day in the computer's time zone.
fn day_number(seconds: u64, zone: &jiff::tz::TimeZone) -> Option<i32> {
  let date = jiff::Timestamp::from_second(seconds as i64).ok()?.to_zoned_datetime(zone.clone()).date();
  Some(date.since(jiff::civil::date(1970, 1, 1)).ok()?.get_days())
}

/// Counts what the app used. Every log of the sign-ins added in the app is its own; of the assistants' own folders, which a
/// terminal outside the app shares, only the logs of the app's conversations are.
fn count(accounts: &[(ws_conversation::Agent, std::path::PathBuf)], data: &Path, cache: &mut ws_conversation::Cache) -> Figures {
  let now = crate::usage_window::now();
  let since = now.saturating_sub(WEEKS as u64 * 7 * 86_400);
  let mut own: HashSet<String> = ws_storage::retired_sessions(data).into_iter().collect();
  own.extend(ws_conversation::load_listing(&data.join("conversations")).0.iter().flat_map(|conversation| conversation.sessions().cloned()));
  let mut entries = ws_conversation::scan(accounts, since, cache);
  entries.extend(ws_conversation::scan_sessions(&crate::usage_window::own_homes(), since, cache, &own));
  // The app's background requests are its own use too and are in no log.
  ws_conversation::add_calls(&mut entries, &ws_conversation::Ledger::in_folder(data).calls(), since);
  let zone = jiff::tz::TimeZone::system();
  let mut figures = Figures { today: day_number(now, &zone).unwrap_or_default(), ..Figures::default() };
  let (mut sessions, mut models) = (HashSet::new(), BTreeMap::<String, u64>::new());
  for entry in &entries {
    let tokens = entry.tokens.total();
    figures.tokens += tokens;
    // A background request is no session.
    if entry.helper.is_none() {
      sessions.insert(entry.session.as_str());
    }
    *models.entry(entry.model.clone()).or_default() += tokens;
    if let Some(day) = day_number(entry.at, &zone) {
      *figures.days.entry(day).or_default() += tokens;
    }
  }
  figures.sessions = sessions.len();
  figures.model = models.into_iter().max_by_key(|(_, tokens)| *tokens).map(|(model, _)| model);
  figures
}

impl ProfilePage {
  /// Shows the figures kept from the last time and counts them again off the interface thread.
  pub(super) fn new(model: Entity<SettingsModel>, cx: &mut Context<Self>) -> Self {
    let mut accounts = Vec::new();
    for account in &model.read(cx).preferences.agents.accounts {
      if let Some(provider) = ws_conversation::provider(&account.agent).filter(|provider| provider.logs().is_some()) {
        accounts.push((ws_conversation::Agent(provider.id()), account.folder()));
      }
    }
    let data = ws_storage::data_dir();
    // A small file of a year of days: read here so that the first frame already has the figures.
    let figures = std::fs::read(ws_storage::data_file(&data, FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let cache = cx.default_global::<ReadLogs>().0.clone();
    let work = cx.background_executor().spawn(async move {
      let figures = count(&accounts, &data, &mut cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
      let written = serde_json::to_vec(&figures)
        .map_err(std::io::Error::from)
        .and_then(|bytes| ws_storage::write_atomic(&ws_storage::data_file(&data, FILE), &bytes));
      if let Err(error) = written {
        ws_activity::error("usage", || format!("the figures of the profile page were not kept: {error}"));
      }
      figures
    });
    let _reading = cx.spawn(async move |this, cx| {
      let figures = work.await;
      let _ = this.update(cx, |this: &mut Self, cx| {
        this.figures = Some(figures);
        cx.notify();
      });
    });
    Self { model, figures, _reading }
  }

  /// A year of days, one column a week, each filled according to how much was done on it.
  fn activity(figures: &Figures, cx: &App) -> Div {
    let palette = colors(cx);
    let most = figures.days.values().copied().max().unwrap_or(0).max(1);
    // Day 0 was a Thursday; columns start on Monday.
    let monday = figures.today - (figures.today + 3).rem_euclid(7);
    let first = monday - (WEEKS - 1) * 7;
    h_flex().gap_0p5().p_4().justify_center().children((0..WEEKS).map(|week| {
      v_flex().gap_0p5().children((0..7).map(|weekday| {
        let day = first + week * 7 + weekday;
        let fill = match figures.days.get(&day) {
          Some(&tokens) => palette.accent.opacity(0.35 + 0.65 * (tokens as f32 / most as f32)),
          None => palette.surface_alt,
        };
        div().size_2().rounded_xs().when(day <= figures.today, |cell| cell.bg(fill))
      }))
    }))
  }
}

/// A card with one figure: its mark, the figure in large type and what it counts.
fn figure(mark: Mark, title: &'static str, value: String, cx: &App) -> Div {
  let palette = colors(cx);
  v_flex()
    .flex_1()
    .min_w_0()
    .gap_1()
    .items_center()
    .py_3()
    .rounded_xl()
    .border_1()
    .border_color(palette.border)
    .bg(palette.surface)
    .child(tile(mark, cx))
    .child(div().text_lg().font_semibold().child(value))
    .child(Label::new(title).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
}

impl Render for ProfilePage {
  /// The initials and name of the profile over its figures and activity.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let name = self.model.read(cx).profile.name.clone();
    let initials: String = name.split_whitespace().filter_map(|word| word.chars().next()).take(2).collect();
    let header = v_flex()
      .items_center()
      .gap_2()
      .child(
        div()
          .size_16()
          .rounded_full()
          .bg(palette.accent)
          .text_color(palette.on_accent)
          .flex()
          .items_center()
          .justify_center()
          .text_xl()
          .font_semibold()
          .child(crate::strings::uppercase(&initials)),
      )
      .child(div().text_xl().font_semibold().child(name));
    let Some(figures) = &self.figures else {
      return v_flex().gap_6().child(header).child(h_flex().justify_center().child(Spinner::new()));
    };
    let muted = palette.text_secondary;
    let (current, longest) = figures.streaks();
    let peak = figures.days.values().copied().max().unwrap_or(0);
    let days = |count: usize| trf("profileDays", &[&count]);
    let totals = h_flex()
      .gap_2()
      .items_stretch()
      .child(figure("icons/coins.svg", tr("profileTokens"), crate::usage_window::short(figures.tokens), cx))
      .child(figure("icons/trophy.svg", tr("profileBusiestDay"), crate::usage_window::short(peak), cx))
      .child(figure("icons/messages-square.svg", tr("usageWindowSessions"), figures.sessions.to_string(), cx))
      .child(figure("icons/flame.svg", tr("profileCurrentStreak"), days(current), cx))
      .child(figure("icons/medal.svg", tr("profileLongestStreak"), days(longest), cx));
    let model = figures.model.clone().unwrap_or_else(|| "—".to_string());
    v_flex()
      .gap_8()
      .child(header)
      .child(totals)
      .child(section(tr("commonActivity"), card(&palette, vec![Self::activity(figures, cx)])))
      .child(card(&palette, vec![super::plain_row("icons/cpu.svg", tr("profileTopModel"), div().child(model), cx)]))
      .child(Label::new(trf("profileFromLogs", &[&ws_product::NAME])).text_size(FONT_SIZE_SM).text_color(muted))
  }
}
