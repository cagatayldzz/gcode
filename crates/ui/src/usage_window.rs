//! The Usage settings page: how much of their limits the assistants have taken, and what the session logs of this computer say was used and
//! would cost at list prices.

use crate::agent_accounts::Key;
use crate::components::{segmented, Segment};
use crate::settings_window::look::{tile, Mark, Tint};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use crate::workspace::Workspace;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
  },
  *,
};
use std::{
  collections::HashMap,
  path::PathBuf,
  rc::Rc,
  sync::{Arc, Mutex},
};
use ws_conversation::{Agent, Cache, Entry, Report, Sum, Usage, PROVIDERS};

/// The longest period that can be chosen; the logs are read once for it, so that choosing another is instant.
const DAYS: [usize; 4] = [1, 7, 30, 90];

/// How long the two limit windows are, in seconds.
pub(crate) const FIVE_HOURS: u64 = 18_000;
pub(crate) const WEEK: u64 = 604_800;

/// One account of an assistant the window tells about.
pub(crate) struct Assistant {
  pub agent: Agent,
  pub id: String,
  /// The added account; `None` is the assistant's own sign-in.
  pub account: Option<String>,
  /// Which account this is, when the assistant has more than one.
  pub label: Option<SharedString>,
  pub name: SharedString,
  pub icon: SharedString,
}

/// What is known about the limits of an assistant's account.
#[derive(Clone)]
pub(crate) enum Answer {
  /// It is being asked for the first time.
  Waiting,
  /// It was asked and gave no figures.
  Silent,
  Said(Usage),
}

/// What the page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
  Limits,
  Cost,
  Tokens,
}

/// The sign-in folders the agents use by themselves, where their logs are.
pub(crate) fn own_homes() -> Vec<(Agent, PathBuf)> {
  let home = std::env::home_dir().unwrap_or_default();
  let folder = |variable: &str, name: &str| std::env::var_os(variable).map_or_else(|| home.join(name), PathBuf::from);
  PROVIDERS.iter().filter_map(|provider| provider.logs().map(|logs| (Agent(provider.id()), folder(logs.variable, logs.home)))).collect()
}

/// The content of the Usage settings page.
pub(crate) struct UsageView {
  workspace: Entity<Workspace>,
  assistants: Vec<Assistant>,
  limits: HashMap<Key, Answer>,
  homes: Vec<(Agent, PathBuf)>,
  logs: Arc<Mutex<Cache>>,
  /// The replies of the last 90 days; `None` while they are first being read.
  entries: Option<Arc<Vec<Entry>>>,
  report: Report,
  /// The last seven days, told under the limits whichever period is chosen for the figures.
  week: Report,
  /// The place in [`DAYS`] of the chosen period.
  period: usize,
  page: Page,
  by_day: bool,
  _reading: Task<()>,
  _limits: Subscription,
}

impl UsageView {
  /// Opens on the limits and starts reading the logs off the interface thread.
  pub(crate) fn new(
    workspace: Entity<Workspace>,
    assistants: Vec<Assistant>,
    limits: HashMap<Key, Answer>,
    homes: Vec<(Agent, PathBuf)>,
    logs: Arc<Mutex<Cache>>,
    cx: &mut Context<Self>,
  ) -> Self {
    // New answers about the limits show while the page is open.
    let heard = cx.observe(&workspace, |this, workspace, cx| {
      this.limits = workspace.read(cx).usage_answers(cx);
      cx.notify();
    });
    let mut view = Self {
      workspace,
      assistants,
      limits,
      homes,
      logs,
      entries: None,
      report: Report::default(),
      week: Report::default(),
      period: 1,
      page: Page::Limits,
      by_day: false,
      _reading: Task::ready(()),
      _limits: heard,
    };
    view.read(cx);
    view
  }

  /// Reads the logs that changed since the last time.
  fn read(&mut self, cx: &mut Context<Self>) {
    let (homes, logs) = (self.homes.clone(), self.logs.clone());
    let since = now().saturating_sub(DAYS[DAYS.len() - 1] as u64 * 86_400);
    let work = cx.background_executor().spawn(async move {
      let mut cache = logs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      ws_conversation::scan(&homes, since, &mut cache)
    });
    self._reading = cx.spawn(async move |this, cx| {
      let entries = work.await;
      let _ = this.update(cx, |this, cx| {
        this.entries = Some(Arc::new(entries));
        this.add_up();
        cx.notify();
      });
    });
  }

  /// Adds the replies up for the chosen period, and for the week the limits page tells about.
  fn add_up(&mut self) {
    let Some(entries) = &self.entries else { return };
    self.report = Self::report_of(entries, DAYS[self.period]);
    self.week = Self::report_of(entries, 7);
  }

  /// The replies of the last `days`: by the hour for one day, else by the day.
  fn report_of(entries: &[Entry], days: usize) -> Report {
    if days == 1 {
      let since = now().saturating_sub(86_400);
      ws_conversation::report(entries, 24, |at| at.checked_sub(since).map(|age| (age / 3_600) as usize))
    } else {
      let zone = jiff::tz::TimeZone::system();
      let day = |at: u64| jiff::Timestamp::from_second(at as i64).ok().map(|moment| moment.to_zoned_datetime(zone.clone()).date());
      let today = day(now());
      ws_conversation::report(entries, days, |at| {
        let ago = today?.since(day(at)?).ok()?.get_days();
        usize::try_from(ago).ok().and_then(|ago| (days - 1).checked_sub(ago))
      })
    }
  }

  /// The name and mark of an assistant, and the color its figures are drawn in.
  fn look(&self, agent: Agent, cx: &App) -> (SharedString, SharedString, Hsla) {
    // The colors follow the order of the adapters and repeat when there are more.
    let colors = [cx.theme().primary, cx.theme().success, cx.theme().warning, cx.theme().info];
    let color = colors[PROVIDERS.iter().position(|provider| provider.id() == agent.0).unwrap_or(0) % colors.len()];
    let fallback = || (SharedString::from(agent.0), SharedString::from("icons/sparkles.svg"));
    let (name, icon) =
      self.assistants.iter().find(|assistant| assistant.agent == agent).map_or_else(fallback, |found| (found.name.clone(), found.icon.clone()));
    (name, icon, color)
  }

  /// The row of choices over the content: the page, and for figures the period.
  fn toolbar(&self, cx: &mut Context<Self>) -> Div {
    let view = cx.entity();
    let pages = [
      (Page::Limits, tr("usageWindowLimits"), "icons/gauge.svg"),
      (Page::Cost, tr("usageWindowCost"), "icons/coins.svg"),
      (Page::Tokens, tr("usageWindowTokens"), "icons/layers.svg"),
    ];
    let chosen = pages.iter().position(|page| page.0 == self.page).unwrap_or(0);
    let pick = view.clone();
    let page = segmented(
      "usage-page",
      pages.iter().map(|(_, label, icon)| Segment { label, icon }).collect(),
      chosen,
      Rc::new(move |position, cx| {
        pick.update(cx, |this, cx| {
          this.page = [Page::Limits, Page::Cost, Page::Tokens][position];
          cx.notify();
        })
      }),
      cx,
    );
    let pick = view.clone();
    let period = (self.page != Page::Limits).then(|| {
      segmented(
        "usage-period",
        ["24h", "7d", "30d", "90d"].into_iter().map(|label| Segment { label, icon: "icons/calendar.svg" }).collect(),
        self.period,
        Rc::new(move |position, cx| {
          pick.update(cx, |this, cx| {
            this.period = position;
            this.add_up();
            cx.notify();
          })
        }),
        cx,
      )
    });
    let refresh = Button::new("usage-refresh")
      .ghost()
      .small()
      .size_7()
      .rounded_md()
      .icon(Icon::empty().path(crate::components::REFRESH_ICON))
      .tooltip(tr("usageWindowReadAgain"))
      .on_click(move |_, _, cx| {
        view.update(cx, |this, cx| {
          this.read(cx);
          this.workspace.update(cx, |workspace, cx| workspace.refresh_usage(cx));
        })
      });
    h_flex().flex_none().gap_2().items_center().flex_wrap().child(page).child(div().flex_1()).children(period).child(refresh)
  }

  /// A card for each account of the assistants, with a line for each of its limits.
  fn limits_page(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let now = now();
    // The account a new conversation starts on is marked among the others; with one card there is nothing to choose.
    let chosen = self.workspace.read(cx).new_conversation_account(cx);
    let several = self.assistants.len() > 1;
    let cards: Vec<Div> = self
      .assistants
      .iter()
      .filter_map(|assistant| {
        let head = h_flex()
          .gap_2()
          .items_center()
          .font_weight(FontWeight::SEMIBOLD)
          .child(Icon::empty().path(assistant.icon.clone()).size_4())
          .child(assistant.name.clone())
          .children(assistant.label.clone().map(|label| div().font_weight(FontWeight::NORMAL).text_color(palette.text_secondary).child(label)));
        // The assistant's own sign-in goes by the assistant's id alone, an added account by both.
        let of = assistant.account.as_ref().map_or_else(|| assistant.id.clone(), |account| format!("{}-{account}", assistant.id));
        // The chosen account says so; each other one offers to become it.
        let choice = several.then(|| {
          if chosen.as_ref().is_some_and(|key| key.0 == assistant.id && key.1 == assistant.account) {
            return h_flex()
              .id(SharedString::from(format!("usage-in-use-{of}")))
              .test_support()
              .h_6()
              .px_2()
              .gap_1()
              .items_center()
              .rounded_md()
              .bg(palette.accent.opacity(0.15))
              .text_size(FONT_SIZE_SM)
              .text_color(palette.accent)
              .child(Icon::empty().path("icons/check.svg").size_3p5())
              .child(tr("agentAccountsInUse"))
              .into_any_element();
          }
          let (workspace, agent, account) = (self.workspace.clone(), assistant.id.clone(), assistant.account.clone());
          Button::new(SharedString::from(format!("usage-use-{of}")))
            .small()
            .primary()
            .label(tr("agentAccountsUse"))
            .tooltip(tr("usageWindowStartNew"))
            .on_click(cx.listener(move |_, _, window, cx| {
              workspace.update(cx, |this, cx| this.use_account(agent.clone(), account.clone(), window, cx));
              cx.notify();
            }))
            .into_any_element()
        });
        // Every head is as tall as the button, so that the chosen card does not differ in height from the others.
        let head = head.h_7().child(div().flex_1()).children(choice);
        // The chosen account is also outlined, so that it is found without reading the cards.
        let in_use = several && chosen.as_ref().is_some_and(|key| key.0 == assistant.id && key.1 == assistant.account);
        let edge = if in_use { palette.accent } else { palette.border };
        let card = v_flex().p_4().gap_3().rounded_md().border_1().border_color(edge).child(head);
        // Without figures the card says why, so that an account that is signed in does not look forgotten.
        let note = |id: &str, text: &'static str| {
          let id = SharedString::from(format!("limit-{id}-{of}"));
          div().id(id).test_support().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(text)
        };
        let usage = match self.limits.get(&(assistant.id.clone(), assistant.account.clone()))? {
          Answer::Said(usage) => usage,
          Answer::Waiting => return Some(card.child(note("waiting", tr("usageWindowReadingLimits")))),
          Answer::Silent => return Some(card.child(note("silent", tr("usageWindowGaveNo")))),
        };
        let color = self.look(assistant.agent, cx).2;
        let windows = [
          (tr("usageWindow5Hours"), FIVE_HOURS, usage.limits.five_hours, &usage.five_hours_resets),
          (tr("usageWindowWeek"), WEEK, usage.limits.week, &usage.week_resets),
        ];
        let rows = windows.into_iter().filter_map(|(title, length, limit, said)| {
          let limit = limit?;
          let again =
            (limit.resets_at > 0).then_some(limit.resets_at).or_else(|| said.as_deref().and_then(|text| ws_conversation::reset_time(text, now)));
          Some(limit_row(SharedString::from(format!("limit-{of}-{title}")), title, limit.used, length, again, said.clone(), color, cx))
        });
        Some(card.children(rows))
      })
      .collect();
    if cards.is_empty() {
      return div().py_6().text_color(palette.text_secondary).child(tr("usageWindowNoAssistant")).into_any_element();
    }
    let note = tr("usageWindowMarkBar");
    v_flex()
      .gap_3()
      .children(cards)
      .child(div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(note))
      .child(self.week_summary(cx))
      .into_any_element()
  }

  /// What the last seven days came to, under the limits: the totals and a bar for each day, with a way to the full figures.
  fn week_summary(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let more = Button::new("usage-see-costs").ghost().small().label(tr("usageWindowSeeCosts")).on_click(cx.listener(|this, _, _, cx| {
      // The page opens on the period that was summed up here.
      this.page = Page::Cost;
      this.period = 1;
      this.add_up();
      cx.notify();
    }));
    let head = h_flex().pt_3().justify_between().items_center().child(div().font_weight(FontWeight::SEMIBOLD).child(tr("navLast7Days"))).child(more);
    let section = v_flex().gap_3().child(head);
    // The logs may still be on their way, or hold nothing for the week.
    if self.entries.is_none() {
      return section.child(h_flex().gap_2().text_color(muted).child(Spinner::new()).child(tr("usageWindowReadingSession")));
    }
    let total = &self.week.total;
    if total.tokens.total() == 0 {
      return section.child(div().text_color(muted).child(tr("usageWindowNothingUsed")));
    }
    let stats = h_flex()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(stat(("icons/circle-dollar-sign.svg", Tint::Green), tr("usageWindowCostEstimate"), money(total.cost.total()), cx))
      .child(stat(("icons/cpu.svg", Tint::Blue), tr("usageWindowProcessed"), short(total.tokens.total()), cx))
      .child(stat(("icons/messages-square.svg", Tint::Purple), tr("usageWindowSessions"), total.sessions().to_string(), cx))
      .child(stat(("icons/piggy-bank.svg", Tint::Yellow), tr("usageWindowCacheSavings"), money(total.cost.saved), cx));
    section.child(stats).child(self.chart(&self.week, true, cx))
  }

  /// The figures of the period: totals, the chart over time, the kinds of tokens and the table.
  fn figures_page(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    if self.entries.is_none() {
      return h_flex()
        .py_8()
        .gap_2()
        .justify_center()
        .text_color(muted)
        .child(Spinner::new())
        .child(tr("usageWindowReadingSession"))
        .into_any_element();
    }
    let report = &self.report;
    let money_page = self.page == Page::Cost;
    let total = &report.total;
    let stats = h_flex()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(if money_page {
        stat(("icons/circle-dollar-sign.svg", Tint::Green), tr("usageWindowCostEstimate"), money(total.cost.total()), cx)
      } else {
        stat(("icons/cpu.svg", Tint::Blue), tr("usageWindowProcessed"), short(total.tokens.total()), cx)
      })
      .child(stat(("icons/messages-square.svg", Tint::Purple), tr("usageWindowSessions"), total.sessions().to_string(), cx))
      .child(stat(("icons/database.svg", Tint::Cyan), tr("usageWindowCachedInput"), short(total.tokens.cache_read), cx))
      .child(stat(("icons/arrow-up-from-line.svg", Tint::Orange), tr("commonOutput"), short(total.tokens.output), cx))
      .child(stat(("icons/piggy-bank.svg", Tint::Yellow), tr("usageWindowCacheSavings"), money(total.cost.saved), cx));
    let mut note = tr("usageWindowReadSession").to_string();
    if total.unpriced > 0 {
      note.push_str(&trf("usageWindowTokensModels", &[&short(total.unpriced)]));
    }
    v_flex()
      .gap_4()
      .child(stats)
      .child(self.chart(&self.report, money_page, cx))
      .child(self.kinds(cx))
      .child(self.table(cx))
      .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(note))
      .into_any_element()
  }

  /// A bar for each hour or day, split by assistant, over a legend with each one's share.
  fn chart(&self, report: &Report, money_page: bool, cx: &App) -> Div {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let value = move |sum: &Sum| if money_page { sum.cost.total() } else { sum.tokens.total() as f64 };
    let said = move |number: f64| if money_page { money(number) } else { short(number as u64) };
    let top = report.buckets.iter().map(|bucket| bucket.values().map(value).sum::<f64>()).fold(0., f64::max);
    let count = report.buckets.len();
    let bars = report.buckets.iter().enumerate().map(|(index, bucket)| {
      let segments = bucket.iter().map(|(agent, sum)| {
        let share = if top > 0. { (value(sum) / top) as f32 } else { 0. };
        div().w_full().h(relative(share)).bg(self.look(*agent, cx).2.opacity(0.8))
      });
      let mut told = vec![bucket_name(index, count)];
      told.extend(bucket.iter().map(|(agent, sum)| format!("{}: {}", self.look(*agent, cx).0, said(value(sum)))));
      let told = SharedString::from(told.join("  ·  "));
      v_flex()
        .id(("usage-bar", index))
        .flex_1()
        .min_w_0()
        .h_full()
        .justify_end()
        .rounded_sm()
        .hover(|bar| bar.bg(palette.hover))
        .tooltip(move |window, cx| Tooltip::new(told.clone()).build(window, cx))
        .children(segments)
    });
    let legend = report.agents.iter().map(|(agent, sum)| {
      let (name, icon, color) = self.look(*agent, cx);
      let whole = value(&report.total);
      let share = if whole > 0. { value(sum) / whole * 100. } else { 0. };
      h_flex()
        .gap_1p5()
        .items_center()
        .child(div().size_2().rounded_full().bg(color))
        .child(Icon::empty().path(icon).size_3())
        .child(name)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(said(value(sum))))
        .child(div().text_color(muted).child(trf("usageWindowShare1", &[&format_args!("{:.1}", share), &sum.sessions()])))
    });
    // Only the report of one day has twenty-four bars.
    let title = match (money_page, count == 24) {
      (true, true) => tr("usageWindowCostByHour"),
      (true, false) => tr("usageWindowCostByDay"),
      (false, true) => tr("usageWindowTokensHour"),
      (false, false) => tr("usageWindowTokensByDay"),
    };
    v_flex()
      .p_4()
      .gap_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(
        h_flex()
          .justify_between()
          .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
          .child(div().text_size(FONT_SIZE_SM).text_color(muted).child(trf("usageWindowHighest", &[&said(top)]))),
      )
      .child(h_flex().h_24().gap_px().items_end().border_b_1().border_color(palette.border).children(bars))
      .child(
        h_flex()
          .justify_between()
          .text_size(FONT_SIZE_SM)
          .text_color(muted)
          .child(bucket_name(0, count))
          .child(bucket_name(count / 2, count))
          .child(bucket_name(count.saturating_sub(1), count)),
      )
      .child(h_flex().flex_wrap().gap_4().text_size(FONT_SIZE_SM).children(legend))
  }

  /// One bar split by the kind of tokens, over what each kind came to.
  fn kinds(&self, cx: &App) -> Div {
    let palette = colors(cx);
    let (tokens, cost) = (self.report.total.tokens, self.report.total.cost);
    let money_page = self.page == Page::Cost;
    let strength = [1., 0.7, 0.45, 0.3, 0.18];
    let kinds: Vec<(&'static str, f64)> = if money_page {
      vec![
        (tr("usageWindowInput"), cost.input),
        (tr("usageWindowCacheWrite"), cost.cache_write),
        (tr("usageWindowCacheRead"), cost.cache_read),
        (tr("commonOutput"), cost.output),
      ]
    } else {
      vec![
        (tr("usageWindowInput"), tokens.input as f64),
        (tr("usageWindowCacheWrite"), tokens.cache_write as f64),
        (tr("usageWindowCacheRead"), tokens.cache_read as f64),
        (tr("commonThinking"), tokens.thinking as f64),
        (tr("usageWindowOtherOutput"), tokens.output.saturating_sub(tokens.thinking) as f64),
      ]
    };
    let whole: f64 = kinds.iter().map(|kind| kind.1).sum();
    let tint = |index: usize| cx.theme().foreground.opacity(strength[index]);
    let bar = kinds.iter().enumerate().map(|(index, kind)| {
      let share = if whole > 0. { (kind.1 / whole) as f32 } else { 0. };
      div().h_full().w(relative(share)).bg(tint(index))
    });
    let legend = kinds.iter().enumerate().map(|(index, (name, number))| {
      h_flex()
        .gap_1p5()
        .items_center()
        .child(div().size_2().rounded_sm().bg(tint(index)))
        .child(div().text_color(palette.text_secondary).child(*name))
        .child(if money_page { money(*number) } else { short(*number as u64) })
    });
    v_flex()
      .gap_2()
      .child(div().font_weight(FontWeight::SEMIBOLD).child(if money_page { tr("usageWindowCostByKind") } else { tr("usageWindowTokensKind") }))
      .child(h_flex().h_2().rounded_full().overflow_hidden().bg(palette.surface_alt).children(bar))
      .child(h_flex().flex_wrap().gap_4().text_size(FONT_SIZE_SM).children(legend))
  }

  /// The figures by model or by hour or day, largest or newest first.
  fn table(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let report = &self.report;
    let money_page = self.page == Page::Cost;
    let weight = move |sum: &Sum| if money_page { sum.cost.total() } else { sum.tokens.total() as f64 };
    let rows: Vec<(SharedString, Option<Agent>, Sum)> = if self.by_day {
      let count = report.buckets.len();
      report
        .buckets
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, bucket)| !bucket.is_empty())
        .map(|(index, bucket)| {
          let mut sum = Sum::default();
          bucket.values().for_each(|part| sum.merge(part));
          (bucket_name(index, count).into(), None, sum)
        })
        .collect()
    } else {
      let mut models: Vec<(SharedString, Option<Agent>, Sum)> =
        report.models.iter().map(|((agent, model), sum)| (SharedString::from(model.clone()), Some(*agent), sum.clone())).collect();
      models.sort_by(|first, second| weight(&second.2).total_cmp(&weight(&first.2)));
      models
    };
    let whole = weight(&report.total);
    let cells = |name: AnyElement, cost: String, share: String, tokens: String| {
      h_flex()
        .py_1p5()
        .gap_3()
        .border_b_1()
        .border_color(palette.border)
        .child(div().flex_1().min_w_0().child(name))
        .child(h_flex().w_24().justify_end().child(cost))
        .child(h_flex().w_16().justify_end().child(share))
        .child(h_flex().w_16().justify_end().child(tokens))
    };
    let head = if self.by_day { tr("usageWindowWhen") } else { tr("commonModel") };
    let lines: Vec<Div> = rows
      .into_iter()
      .map(|(name, agent, sum)| {
        let share = if whole > 0. { weight(&sum) / whole * 100. } else { 0. };
        let mark = agent.map(|agent| Icon::empty().path(self.look(agent, cx).1).size_3());
        let name = h_flex().gap_2().items_center().children(mark).child(div().truncate().child(name)).into_any_element();
        let cost = if sum.unpriced > 0 && sum.cost.total() == 0. { "—".to_string() } else { money(sum.cost.total()) };
        cells(name, cost, format!("{share:.1}%"), short(sum.tokens.total()))
      })
      .collect();
    let view = cx.entity();
    let choice = segmented(
      "usage-table",
      vec![
        Segment { label: tr("usageWindowByModel"), icon: "icons/layers.svg" },
        Segment { label: tr("usageWindowByTime"), icon: "icons/calendar.svg" },
      ],
      usize::from(self.by_day),
      Rc::new(move |position, cx| {
        view.update(cx, |this, cx| {
          this.by_day = position == 1;
          cx.notify();
        })
      }),
      cx,
    );
    v_flex()
      .child(
        h_flex()
          .pb_1()
          .justify_between()
          .items_center()
          .child(div().font_weight(FontWeight::SEMIBOLD).child(tr("usageWindowBreakdown")))
          .child(choice),
      )
      .child(
        cells(div().child(head).into_any_element(), tr("usageWindowCost").into(), tr("usageWindowShare").into(), tr("usageWindowTokens").into())
          .text_size(FONT_SIZE_SM)
          .text_color(muted),
      )
      .when(lines.is_empty(), |table| table.child(div().py_3().text_color(muted).child(tr("usageWindowNothingUsed"))))
      .children(lines)
  }
}

impl Render for UsageView {
  /// The toolbar, and under it the chosen page. The settings page around it does the scrolling.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let page = match self.page {
      Page::Limits => self.limits_page(cx),
      Page::Cost | Page::Tokens => self.figures_page(cx),
    };
    v_flex().w_full().gap_4().child(self.toolbar(cx)).child(page)
  }
}

/// One total of a period: its mark, then what it is over its figure.
fn stat(mark: Mark, title: &'static str, value: String, cx: &App) -> Div {
  let muted = colors(cx).text_secondary;
  v_flex()
    .flex_1()
    .min_w_0()
    .px_3()
    .py_3()
    .gap_1()
    .child(tile(mark.0, mark.1, cx).size_6().rounded_md())
    .child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(title))
    .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
}

/// How much of a window of `length` seconds has passed at `now`, when the time it starts again is known.
pub(crate) fn passed_share(again: Option<u64>, length: u64, now: u64) -> Option<f32> {
  again.map(|at| 1. - (at.saturating_sub(now).min(length) as f32 / length as f32))
}

/// The bar of a limit, filled by the `share` used, with a mark where an even pace would be once that much of the window has `passed`.
/// The mark reaches past the bar, so that it also shows over the filled part.
pub(crate) fn limit_bar(share: f32, passed: Option<f32>, tint: Hsla, track: Hsla, cx: &App) -> Div {
  let mark = colors(cx).text_secondary;
  div()
    .relative()
    .flex_1()
    .min_w_0()
    .h_1p5()
    .child(div().size_full().rounded_full().overflow_hidden().bg(track).child(div().h_full().w(relative(share)).bg(tint)))
    .children(passed.map(|passed| div().absolute().top(rems(-0.1875)).bottom(rems(-0.1875)).left(relative(passed)).w_0p5().bg(mark)))
}

/// One limit on one line: its window, a bar with a mark where an even pace would be, the share used and when it starts again.
fn limit_row(
  id: SharedString,
  title: &'static str,
  used: f64,
  length: u64,
  again: Option<u64>,
  said: Option<String>,
  color: Hsla,
  cx: &App,
) -> Stateful<Div> {
  let palette = colors(cx);
  let muted = palette.text_secondary;
  let share = used.clamp(0., 1.) as f32;
  let passed = passed_share(again, length, now());
  let ahead = passed.is_some_and(|passed| share > passed + 0.05);
  let tint = match share {
    share if share >= 0.85 => cx.theme().danger,
    share if share >= 0.6 || ahead => cx.theme().warning,
    _ => color,
  };
  let when = again.map(crate::chat::remaining).or_else(|| said.map(|text| trf("usageWindowResetsText", &[&text]))).unwrap_or_default();
  let pace = SharedString::from(match (passed, ahead) {
    (None, _) => tr("usageWindowWhenStarts"),
    (Some(_), true) => tr("usageWindowAheadEven"),
    (Some(_), false) => tr("usageWindowWithinEven"),
  });
  h_flex()
    .id(id)
    .gap_3()
    .items_center()
    .text_size(FONT_SIZE_SM)
    .child(div().w_12().flex_none().text_color(muted).child(title))
    .child(limit_bar(share, passed, tint, palette.surface_alt, cx))
    .child(h_flex().w_10().flex_none().justify_end().font_weight(FontWeight::SEMIBOLD).child(format!("{}%", (used * 100.).round())))
    .child(h_flex().w_32().flex_none().justify_end().text_color(muted).child(when))
    .tooltip(move |window, cx| Tooltip::new(pace.clone()).build(window, cx))
}

/// The hour or day a bar stands for, counting back from now.
fn bucket_name(index: usize, count: usize) -> String {
  let ago = count.saturating_sub(index + 1) as i64;
  let zone = jiff::tz::TimeZone::system();
  // Twenty-four bars are the hours of one day; other periods have a bar for each day.
  let (seconds, format) = if count == 24 { (3_600, "%H:00") } else { (86_400, "%b %-d") };
  jiff::Timestamp::from_second(now() as i64 - ago * seconds)
    .map_or_else(|_| String::new(), |moment| moment.to_zoned_datetime(zone).strftime(format).to_string())
}

/// Seconds since 1970.
pub(crate) fn now() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |age| age.as_secs())
}

/// Dollars with cents and grouped thousands.
fn money(value: f64) -> String {
  let cents = (value * 100.).round() as u64;
  let mut whole = (cents / 100).to_string();
  let mut at = whole.len();
  while at > 3 {
    at -= 3;
    whole.insert(at, ',');
  }
  format!("${whole}.{:02}", cents % 100)
}

/// A count in few characters.
pub(crate) fn short(count: u64) -> String {
  match count {
    0..1_000 => count.to_string(),
    1_000..1_000_000 => format!("{:.1}K", count as f64 / 1e3),
    1_000_000..1_000_000_000 => format!("{:.1}M", count as f64 / 1e6),
    _ => format!("{:.2}B", count as f64 / 1e9),
  }
}
