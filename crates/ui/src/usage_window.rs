//! The Usage settings page: how much of their limits the assistants have taken, and what the session logs of this computer say was used and
//! would cost at list prices.

use crate::agent_accounts::Key;
use crate::components::{segmented, Segment};
use crate::labels::time_ago;
use crate::settings_window::look::{tile, Mark};
use crate::strings::{tr, trf};
use crate::theme::{colors, FONT_SIZE_SM};
use crate::workspace::{UsageBoard, Workspace};
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHeader, TableRow};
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
use ws_conversation::{Agent, Cache, Entry, Ledger, Purpose, Report, Sum, Usage, PROVIDERS};

/// The longest period that can be chosen; the logs are read once for it, so that choosing another is instant.
pub(crate) const DAYS: [usize; 4] = [1, 7, 30, 90];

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

/// What the rows of the breakdown stand for, in the order of the choices above it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rows {
  Models,
  Times,
  Sessions,
}

/// The most sessions the breakdown lists, the largest ones.
const SESSIONS: usize = 50;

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
  /// Whether each account is signed in; one that has not answered yet is absent.
  signed_in: HashMap<Key, bool>,
  /// The questions about who is signed in that are still under way.
  _sign_ins: Vec<Task<()>>,
  homes: Vec<(Agent, PathBuf)>,
  logs: Arc<Mutex<Cache>>,
  /// The replies of the last 90 days; `None` while they are first being read.
  entries: Option<Arc<Vec<Entry>>>,
  report: Report,
  /// The place in [`DAYS`] of the chosen period.
  period: usize,
  page: Page,
  /// What the rows of the table stand for.
  rows: Rows,
  _reading: Task<()>,
  _limits: Subscription,
  _answers: Subscription,
}

impl UsageView {
  /// Opens on the limits and starts reading the logs off the interface thread.
  pub(crate) fn new(
    workspace: Entity<Workspace>,
    assistants: Vec<Assistant>,
    limits: HashMap<Key, Answer>,
    sign_ins: Vec<(Key, Task<bool>)>,
    homes: Vec<(Agent, PathBuf)>,
    logs: Arc<Mutex<Cache>>,
    cx: &mut Context<Self>,
  ) -> Self {
    // New answers about the limits show while the page is open.
    let heard = cx.observe(&workspace, |this, workspace, cx| {
      this.limits = workspace.read(cx).usage_answers(cx);
      cx.notify();
    });
    // So do those another window or the Accounts page asked for, which the workspace does not hear of.
    let answered = cx.observe_global::<UsageBoard>(|this, cx| {
      this.limits = this.workspace.read(cx).usage_answers(cx);
      cx.notify();
    });
    let mut view = Self {
      workspace,
      assistants,
      limits,
      signed_in: HashMap::new(),
      _sign_ins: Vec::new(),
      homes,
      logs,
      entries: None,
      report: Report::default(),
      period: 1,
      page: Page::Limits,
      rows: Rows::Models,
      _reading: Task::ready(()),
      _limits: heard,
      _answers: answered,
    };
    view.read(cx);
    view.await_sign_ins(sign_ins, cx);
    view
  }

  /// Keeps each answer about who is signed in as it arrives. Earlier answers stand until the new ones are in.
  fn await_sign_ins(&mut self, sign_ins: Vec<(Key, Task<bool>)>, cx: &mut Context<Self>) {
    self._sign_ins = sign_ins
      .into_iter()
      .map(|(key, work)| {
        cx.spawn(async move |this, cx| {
          let signed_in = work.await;
          let _ = this.update(cx, |this, cx| {
            this.signed_in.insert(key, signed_in);
            cx.notify();
          });
        })
      })
      .collect();
  }

  /// Reads the logs that changed since the last time.
  fn read(&mut self, cx: &mut Context<Self>) {
    let (homes, logs) = (self.homes.clone(), self.logs.clone());
    let since = now().saturating_sub(DAYS[DAYS.len() - 1] as u64 * 86_400);
    let work = cx.background_executor().spawn(async move {
      let mut cache = logs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
      let mut entries = ws_conversation::scan(&homes, since, &mut cache);
      // Background requests keep no log; the app's own record of them completes the totals.
      ws_conversation::add_calls(&mut entries, &Ledger::in_folder(&ws_storage::data_dir()).calls(), since);
      entries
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

  /// Adds the replies up for the chosen period.
  fn add_up(&mut self) {
    let Some(entries) = &self.entries else { return };
    self.report = ws_conversation::period_report(entries, DAYS[self.period], now(), &jiff::tz::TimeZone::system());
  }

  /// The name and mark of an assistant, and the color its figures are drawn in.
  fn look(&self, agent: Agent, cx: &App) -> (SharedString, SharedString, Hsla) {
    // The colors follow the order of the adapters and repeat when there are more.
    let colors = [cx.theme().primary, cx.theme().success, cx.theme().warning, cx.theme().info];
    let color = colors[PROVIDERS.iter().position(|provider| provider.id() == agent.0).unwrap_or(0) % colors.len()];
    // The commit message service is no assistant and has its own name.
    let other = if agent.0 == "api" { tr("usageWindowCommitService") } else { agent.0 };
    let fallback = || (SharedString::from(other), SharedString::from("icons/sparkles.svg"));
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
          // A sign-in or sign-out made since the page opened shows too.
          let sign_ins = this.workspace.read(cx).sign_ins(cx);
          this.await_sign_ins(sign_ins, cx);
        })
      });
    h_flex().flex_none().gap_2().items_center().flex_wrap().child(page).child(div().flex_1()).children(period).child(refresh)
  }

  /// A card for each signed-in account of the assistants, with a line for each of its limits.
  fn limits_page(&self, cx: &mut Context<Self>) -> AnyElement {
    let palette = colors(cx);
    let now = now();
    // The account a new conversation starts on is marked among the others; with one card there is nothing to choose.
    let chosen = self.workspace.read(cx).new_conversation_account(cx);
    let several = self.assistants.len() > 1;
    let cards: Vec<Div> = self
      .assistants
      .iter()
      // Only a connected account has limits to tell about.
      .filter(|assistant| self.signed_in.get(&(assistant.id.clone(), assistant.account.clone())) == Some(&true))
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
        // An answer is kept while later questions fail, so the card says how old its figures are.
        let read = (usage.read_at > 0).then(|| {
          let age = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(usage.read_at));
          div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(trf("usageWindowReadAt", &[&age]))
        });
        Some(card.children(rows).children(read))
      })
      .collect();
    if cards.is_empty() {
      // Nothing is claimed about the accounts before all of them have answered.
      let checking = self.assistants.iter().any(|assistant| !self.signed_in.contains_key(&(assistant.id.clone(), assistant.account.clone())));
      let text = if checking { tr("commonChecking") } else { tr("usageWindowNoAccount") };
      return div().id("usage-no-account").test_support().py_6().text_color(palette.text_secondary).child(text).into_any_element();
    }
    let note = tr("usageWindowMarkBar");
    v_flex().gap_3().children(cards).child(div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(note)).into_any_element()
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
        stat("icons/circle-dollar-sign.svg", tr("usageWindowCostEstimate"), money(total.cost.total()), cx)
      } else {
        stat("icons/cpu.svg", tr("usageWindowProcessed"), short(total.tokens.total()), cx)
      })
      .child(stat("icons/messages-square.svg", tr("usageWindowSessions"), total.sessions().to_string(), cx))
      .child(stat("icons/database.svg", tr("usageWindowCachedInput"), short(total.tokens.cache_read), cx))
      .child(stat("icons/arrow-up-from-line.svg", tr("commonOutput"), short(total.tokens.output), cx))
      .child(stat("icons/piggy-bank.svg", tr("usageWindowCacheSavings"), money(total.cost.saved), cx));
    let mut note = tr("usageWindowReadSession").to_string();
    if total.unpriced > 0 {
      note.push_str(&trf("usageWindowTokensModels", &[&short(total.unpriced)]));
    }
    if total.unknown > 0 {
      note.push_str(&trf("usageWindowUnknownUsage", &[&total.unknown]));
    }
    // What the app asked for by itself, by purpose, so that none of it goes unnoticed inside the totals.
    let background = report.calls.iter().map(|(purpose, calls)| {
      let name = match purpose {
        Purpose::Title => tr("usageWindowTitles"),
        Purpose::CommitMessage => tr("usageWindowCommitMessages"),
        Purpose::Automation => tr("usageWindowAutomations"),
      };
      let mut told = trf("usageWindowCalls", &[&name, &calls.made, &short(calls.tokens)]);
      if calls.unknown > 0 {
        told.push_str(&trf("usageWindowCallsUnknown", &[&calls.unknown]));
      }
      div().child(told)
    });
    let background = (!report.calls.is_empty()).then(|| {
      let head = div().font_weight(FontWeight::SEMIBOLD).child(tr("usageWindowBackgroundCalls"));
      v_flex().id("usage-background").test_support().gap_1().child(head).children(background)
    });
    v_flex()
      .gap_4()
      .child(stats)
      .child(self.chart(&self.report, money_page, cx))
      .child(self.kinds(cx))
      .child(self.table(cx))
      .children(background)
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
    let rows: Vec<(SharedString, Option<Agent>, Sum)> = if self.rows == Rows::Sessions {
      // A log may name its session with more around the id the conversation keeps.
      let titles = self.workspace.read(cx).session_titles(cx);
      let mut sessions: Vec<(&(Agent, String), &Sum)> = report.by_session.iter().collect();
      sessions.sort_by(|first, second| weight(second.1).total_cmp(&weight(first.1)));
      sessions
        .into_iter()
        .take(SESSIONS)
        .map(|((agent, session), sum)| {
          // A conversation's earlier sessions carry its title too, so that what is left is work done outside the app's threads.
          let title = titles.iter().find(|(id, _)| session.contains(id.as_str())).map(|(_, title)| title.clone());
          // Work done in a terminal, or in a conversation that was removed, is told apart by the start of its id.
          let name = title.unwrap_or_else(|| trf("usageWindowOtherSession", &[&session.chars().take(8).collect::<String>()]).into());
          (name, Some(*agent), sum.clone())
        })
        .collect()
    } else if self.rows == Rows::Times {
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
      let mut models: Vec<(SharedString, Option<Agent>, Sum)> = report
        .models
        .iter()
        .map(|((agent, model), sum)| {
          // Some programs do not say which model answered a background request.
          let name = if model.is_empty() { SharedString::from(tr("usageWindowModelUnknown")) } else { SharedString::from(model.clone()) };
          (name, Some(*agent), sum.clone())
        })
        .collect();
      models.sort_by(|first, second| weight(&second.2).total_cmp(&weight(&first.2)));
      models
    };
    let whole = weight(&report.total);
    // The name takes the room left; the three figures stand in columns of their own at the right.
    let row = |name: AnyElement, cost: String, share: String, tokens: String| {
      TableRow::new()
        .child(TableCell::new().flex_1().min_w_0().child(name))
        .child(TableCell::new().w_24().flex_none().justify_end().child(cost))
        .child(TableCell::new().w_20().flex_none().justify_end().child(share))
        .child(TableCell::new().w_20().flex_none().justify_end().child(tokens))
    };
    let head = match self.rows {
      Rows::Models => tr("commonModel"),
      Rows::Times => tr("usageWindowWhen"),
      Rows::Sessions => tr("usageWindowSession"),
    };
    let lines: Vec<TableRow> = rows
      .into_iter()
      .map(|(name, agent, sum)| {
        let share = if whole > 0. { weight(&sum) / whole * 100. } else { 0. };
        let mark = agent.map(|agent| Icon::empty().path(self.look(agent, cx).1).size_3());
        let name = h_flex().gap_2().items_center().children(mark).child(div().truncate().child(name)).into_any_element();
        let cost = if sum.unpriced > 0 && sum.cost.total() == 0. { "—".to_string() } else { money(sum.cost.total()) };
        row(name, cost, format!("{share:.1}%"), short(sum.tokens.total()))
      })
      .collect();
    let view = cx.entity();
    let choice = segmented(
      "usage-table",
      vec![
        Segment { label: tr("usageWindowByModel"), icon: "icons/layers.svg" },
        Segment { label: tr("usageWindowByTime"), icon: "icons/calendar.svg" },
        Segment { label: tr("usageWindowBySession"), icon: "icons/messages-square.svg" },
      ],
      self.rows as usize,
      Rc::new(move |position, cx| {
        view.update(cx, |this, cx| {
          this.rows = [Rows::Models, Rows::Times, Rows::Sessions][position.min(2)];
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
      .when(lines.is_empty(), |table| table.child(div().py_3().text_color(muted).child(tr("usageWindowNothingUsed"))))
      .child(
        Table::new()
          .child(
            TableHeader::new().child(
              row(div().child(head).into_any_element(), tr("usageWindowCost").into(), tr("usageWindowShare").into(), tr("usageWindowTokens").into())
                .text_size(FONT_SIZE_SM)
                .text_color(muted),
            ),
          )
          .child(TableBody::new().children(lines)),
      )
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
    .child(tile(mark, cx).size_6().rounded_md())
    .child(div().truncate().text_size(FONT_SIZE_SM).text_color(muted).child(title))
    .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
}

/// How much of a window of `length` seconds has passed at `now`, when the time it starts again is known.
pub(crate) fn passed_share(again: Option<u64>, length: u64, now: u64) -> Option<f32> {
  again.map(|at| 1. - (at.saturating_sub(now).min(length) as f32 / length as f32))
}

/// How thick the bar of a limit is where it has room, in rems.
pub(crate) const LIMIT_BAR: f32 = 0.375;

/// How tall the mark of an even pace is, in rems. It stays the same however thick the bar is.
const PACE_MARK: f32 = 0.75;

/// The bar of a limit, `thickness` rems tall and filled by the `share` used, with a mark where an even pace would be once that much of the window has `passed`.
/// The mark reaches past the bar, so that it also shows over the filled part.
pub(crate) fn limit_bar(share: f32, passed: Option<f32>, thickness: f32, tint: Hsla, track: Hsla, cx: &App) -> Div {
  let mark = colors(cx).text_secondary;
  // The mark is centered on the bar, reaching the same distance above and below it.
  let reach = rems((thickness - PACE_MARK) / 2.);
  div()
    .relative()
    .flex_1()
    .min_w_0()
    .h(rems(thickness))
    .child(div().size_full().rounded_full().overflow_hidden().bg(track).child(div().h_full().w(relative(share)).bg(tint)))
    .children(passed.map(|passed| div().absolute().top(reach).bottom(reach).left(relative(passed)).w_0p5().bg(mark)))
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
    .child(limit_bar(share, passed, LIMIT_BAR, tint, palette.surface_alt, cx))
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
