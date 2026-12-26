//! What the window shows about the work at hand: how much of the account's limits is taken, with its accounts, in the row under
//! the message box, and the Git and project actions in the header of a conversation or of one being written.

use super::*;
use crate::components::quiet;
use crate::strings::{tr, trf};
use crate::{
  account_names,
  agent_accounts::Key,
  assistants::{enabled, Assistant},
  components::{CardRequest, SpinButton},
  menu::{DropdownButton, Menu, MenuButton as _},
  usage_window::{limit_bar, now, passed_share, Answer, FIVE_HOURS, WEEK},
};
use gpui_kit::{
  component::{button::ButtonCustomVariant, popover::Popover},
  Anchor,
};
use ws_conversation::{reset_time, Limit, Usage};
use ws_storage::ProjectAction;

/// What the popover of the usage meter shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UsagePage {
  /// The two limits of the account in use.
  Limits,
  /// The accounts of its assistant, to choose another.
  Accounts,
}

/// The actions at the right of a conversation's header. A view of its own, drawn by the window, which knows the project, its
/// servers and its actions; the conversation only places it.
pub(super) struct HeaderActions(pub(super) WeakEntity<Workspace>);

impl Render for HeaderActions {
  /// The window's actions for the conversation shown; nothing once the window is gone.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.0.update(cx, |workspace, cx| workspace.render_actions(Anchor::TopRight, cx)).unwrap_or_else(|_| div())
  }
}

/// The meter of the account's limits under a conversation's message box. A view of its own for the same reason as the header's
/// actions: the window knows the account and its limits, and the conversation only places it.
pub(super) struct UsageMeter(pub(super) WeakEntity<Workspace>);

impl Render for UsageMeter {
  /// The window's meter; nothing without an account to tell about, or once the window is gone.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.0.update(cx, |workspace, cx| workspace.render_footer_usage(cx)).ok().flatten().unwrap_or_else(div)
  }
}

/// One limit window of an account, ready to be drawn.
struct LimitWindow {
  /// Its share of the limit that is taken, from 0 to 1; `None` while the assistant has not said.
  used: Option<f32>,
  /// Where an even pace would be by now.
  passed: Option<f32>,
  /// When it starts over, in seconds since 1970.
  again: Option<u64>,
}

impl LimitWindow {
  /// Reads a window of `length` seconds from the limit and the words the assistant said about when it starts over.
  fn new(limit: Option<Limit>, words: Option<&str>, length: u64) -> Self {
    let now = now();
    // Claude Code may say only in words when a window starts over.
    let again = limit.and_then(|limit| (limit.resets_at > 0).then_some(limit.resets_at).or_else(|| words.and_then(|text| reset_time(text, now))));
    Self { used: limit.map(|limit| limit.used.clamp(0., 1.) as f32), passed: passed_share(again, length, now), again }
  }

  /// The share taken as a percentage, or a dash while it is unknown.
  fn percent(&self) -> String {
    self.used.map_or_else(|| "—".to_string(), |used| format!("{}%", (used * 100.).round()))
  }

  /// The bar with the mark of an even pace.
  fn bar(&self, cx: &App) -> Div {
    let share = self.used.unwrap_or(0.);
    let tint = match share {
      share if share >= 0.85 => cx.theme().danger,
      share if share >= 0.6 => cx.theme().warning,
      _ => cx.theme().primary,
    };
    limit_bar(share, self.passed, tint, colors(cx).border, cx)
  }
}

/// The time left until `resets_at` in as few letters as the footer has room for.
fn time_left(resets_at: u64) -> String {
  let minutes = resets_at.saturating_sub(now()) / 60;
  match minutes {
    0..60 => trf("footerMinutes", &[&minutes]),
    60..1440 => trf("footerHoursMinutes", &[&(minutes / 60), &(minutes % 60)]),
    _ => trf("footerDaysHours", &[&(minutes / 1440), &(minutes % 1440 / 60)]),
  }
}

/// The two windows of a usage, the 5-hour one first.
fn windows(usage: &Usage) -> [LimitWindow; 2] {
  [
    LimitWindow::new(usage.limits.five_hours, usage.five_hours_resets.as_deref(), FIVE_HOURS),
    LimitWindow::new(usage.limits.week, usage.week_resets.as_deref(), WEEK),
  ]
}

impl Workspace {
  /// The assistant and account the footer tells about: those of the conversation being written, else the ones chosen for the app,
  /// which a conversation moves to with its next message.
  fn footer_account(&self, cx: &App) -> Option<(Assistant, Option<String>)> {
    let (agent, account) = self.new_conversation_account(cx)?;
    let assistant = enabled(&self.settings.read(cx).preferences.agents).into_iter().find(|assistant| assistant.id == agent)?;
    Some((assistant, account))
  }

  /// The Git actions of the conversation shown, the project's servers and its actions, in a row. `anchor` is the corner of their
  /// menus that stays at the button: a top one opens them downwards.
  pub(super) fn render_actions(&self, anchor: Anchor, cx: &mut Context<Self>) -> Div {
    h_flex()
      .flex_none()
      .gap_1()
      .items_center()
      .children(self.render_footer_git_actions(cx))
      .children(self.render_footer_servers(anchor, cx))
      .children(self.render_footer_actions(anchor, cx))
  }

  /// The git actions of the conversation shown, set apart from the project's actions by a line. A conversation being written has
  /// none yet.
  fn render_footer_git_actions(&self, cx: &mut Context<Self>) -> Option<Div> {
    let buttons = self.card_chat()?.update(cx, |chat, cx| chat.render_footer_git(cx))?;
    Some(h_flex().gap_1().items_center().child(buttons).child(div().w_px().h_4().bg(colors(cx).border)))
  }

  /// The button whose menu lists the project's local servers, to open or stop one. `None` while there are none.
  fn render_footer_servers(&self, anchor: Anchor, cx: &mut Context<Self>) -> Option<AnyElement> {
    let project = self.card_project(cx).filter(|_| !self.servers.is_empty())?;
    let trigger = quiet(Button::new("footer-servers"), cx).small().cursor_pointer().icon(Icon::empty().path("icons/globe.svg")).label(format!(
      "{} {}",
      tr("componentsServers"),
      self.servers.len()
    ));
    let workspace = cx.entity().downgrade();
    let menu = trigger.native_dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
      let Some(entity) = workspace.upgrade() else { return menu };
      let servers = entity.read(cx).servers.clone();
      // One row for each server, which opens to what can be done with it.
      servers.iter().fold(menu, |menu: Menu, server| {
        let (port, stoppable, stopping) = (server.port, server.stoppable, server.stopping);
        let state = if stopping { tr("commonStopping").to_string() } else { server.program.clone() };
        let icon = Icon::empty().path("icons/globe.svg");
        menu.submenu_with_icon(Some(icon), format!("localhost:{port} · {state}"), window, cx, |menu, _, _| {
          let act = |request: fn(u16) -> CardRequest| {
            let (workspace, project) = (workspace.clone(), project.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
              let _ = workspace.update(cx, |this, cx| this.card_request(project.clone(), request(port), window, cx));
            }
          };
          let menu = menu.item(PopupMenuItem::new(tr("commonOpen")).on_click(act(CardRequest::Open)));
          if !stoppable {
            return menu;
          }
          menu.item(PopupMenuItem::new(tr("componentsStopServer")).disabled(stopping).on_click(act(CardRequest::Stop)))
        })
      })
    });
    Some(menu.into_any_element())
  }

  /// The meter of the account's limits, which opens its popover. It follows what conversations report and the regular questions,
  /// so it has no refresh button of its own; that one is in the popover. `None` without an account whose limits can be asked for.
  pub(super) fn render_footer_usage(&self, cx: &mut Context<Self>) -> Option<Div> {
    let (assistant, account) = self.footer_account(cx)?;
    // Only an assistant with an adapter can say what its limits are.
    ws_conversation::provider(&assistant.id)?;
    let palette = colors(cx);
    let [five_hours, week] = windows(&self.known_usage(&(assistant.id.clone(), account), cx));
    let line = |window: &LimitWindow| [Some(window.percent()), window.again.map(time_left)].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let said = SharedString::from(format!("{} · {}", line(&five_hours), line(&week)));
    // The row is shared with the branch: only the shares are written, and the popover tells when each window starts over.
    let shares = format!("{} · {}", five_hours.percent(), week.percent());
    // Under the pointer each share is named, with when its window starts over.
    let explained =
      SharedString::from(format!("{}: {} · {}: {}", tr("footerFiveHourLimit"), line(&five_hours), tr("footerWeeklyLimit"), line(&week)));
    // The meter paints no background of its own: the area around it does, so that it stays lit while its popover is open.
    let bare = ButtonCustomVariant::new(cx).foreground(cx.theme().foreground);
    let trigger =
      Button::new("footer-usage").custom(bare).small().cursor_pointer().tooltip(explained).accessibility_label(tr("usageButtonUsage")).child(
        h_flex()
          // The figures as one value, for a screen reader and the tests.
          .id("footer-usage-said")
          .test_support()
          .role(gpui_kit::accesskit::Role::Group)
          .aria_value(said.clone())
          .gap_2()
          .items_center()
          .child(crate::model_card::agent_icon(assistant.icon.as_deref(), cx).size_3p5())
          .child(h_flex().w_10().child(five_hours.bar(cx)))
          .child(div().min_w_0().truncate().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(shares)),
      );
    let workspace = cx.entity();
    let popover = Popover::new("footer-usage-popover")
      // The meter sits under the message box, so the popover opens upwards.
      .anchor(Anchor::BottomLeft)
      .p_0()
      .rounded_md()
      .open(self.footer_usage.is_some())
      .on_open_change({
        let workspace = workspace.clone();
        move |open, _, cx| {
          let open = *open;
          workspace.update(cx, |this, cx| {
            this.footer_usage = open.then_some(UsagePage::Limits);
            // Looking is a request for current figures of every account.
            if open {
              this.refresh_usage(cx);
            }
            cx.notify();
          })
        }
      })
      .trigger(trigger)
      .content(move |_, _, cx| workspace.update(cx, |this, cx| this.render_usage_popover(cx)));
    // The area stays lit while the popover it opened is on screen.
    let open = self.footer_usage.is_some();
    Some(h_flex().items_center().rounded_md().when(open, |area| area.bg(palette.hover)).hover(|area| area.bg(palette.hover)).child(popover))
  }

  /// The content of the popover: the limits of the account in use, or the accounts to choose from.
  fn render_usage_popover(&self, cx: &mut Context<Self>) -> Div {
    let content = v_flex().w_80().p_3().gap_2().text_size(FONT_SIZE_SM);
    let Some((assistant, account)) = self.footer_account(cx) else { return content };
    match self.footer_usage {
      Some(UsagePage::Accounts) => self.render_usage_accounts(content, assistant, account, cx),
      _ => self.render_usage_limits(content, assistant, account, cx),
    }
  }

  /// The first page: which account, and a card for each of its limits.
  fn render_usage_limits(&self, content: Div, assistant: Assistant, account: Option<String>, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let usage = self.known_usage(&(assistant.id.clone(), account.clone()), cx);
    let labels = account_names::labels(&self.settings.read(cx).preferences.agents, &assistant.id, cx);
    let label = labels.into_iter().find(|(id, _)| *id == account).map(|(_, label)| label).unwrap_or_default();
    // An account that was only reported by a conversation has not answered, so there is no time to tell.
    let updated = (usage.read_at > 0).then(|| trf("footerUpdated", &[&(now().saturating_sub(usage.read_at) / 60)]));
    // Asks for the figures again, beside the time of the last answer that it renews.
    let refresh = SpinButton::new(
      "footer-usage-refresh",
      Button::new("footer-usage-refresh").ghost().xsmall().cursor_pointer().tooltip(tr("commonRefresh")).accessibility_label(tr("commonRefresh")),
      muted,
      {
        let workspace = cx.entity();
        move |_, _, cx| workspace.update(cx, |this, cx| this.refresh_usage(cx))
      },
    )
    .small_mark();
    let head = h_flex()
      .gap_2p5()
      .items_center()
      .child(crate::model_card::agent_icon(assistant.icon.as_deref(), cx).size_5())
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(div().font_weight(FontWeight::SEMIBOLD).child(trf("footerUsageTitle", &[&assistant.name])))
          .children(updated.map(|updated| div().text_color(muted).child(updated))),
      )
      .child(refresh);
    let choose = h_flex()
      .id("footer-usage-account")
      .gap_2()
      .px_2()
      .py_1()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(div().flex_1().min_w_0().truncate().child(label))
      .child(Icon::new(IconName::ChevronRight).size_3p5().text_color(muted))
      .test_support()
      .on_click(cx.listener(|this, _, _, cx| {
        this.footer_usage = Some(UsagePage::Accounts);
        cx.notify();
      }));
    let cards = windows(&usage).into_iter().zip([tr("footerFiveHourLimit"), tr("footerWeeklyLimit")]).map(|(window, title)| {
      let left = window.used.map(|used| trf("footerRemaining", &[&(100. - (used * 100.).round())]));
      v_flex()
        .gap_1p5()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(palette.border)
        .child(
          h_flex()
            .justify_between()
            .child(div().text_color(muted).child(title))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(trf("footerUsed", &[&window.percent()]))),
        )
        .child(h_flex().child(window.bar(cx)))
        .child(h_flex().justify_between().text_color(muted).children(left).children(window.again.map(crate::chat::remaining)))
    });
    content.child(head).child(choose).children(cards)
  }

  /// The second page: every account of the assistant with its limits, the one in use ticked, and the ways to add and manage them.
  fn render_usage_accounts(&self, content: Div, assistant: Assistant, chosen: Option<String>, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let answers = self.usage_answers(cx);
    let labels = account_names::labels(&self.settings.read(cx).preferences.agents, &assistant.id, cx);
    let back = h_flex()
      .gap_2()
      .items_center()
      .child(Button::new("footer-accounts-back").ghost().xsmall().cursor_pointer().icon(IconName::ChevronLeft).on_click(cx.listener(
        |this, _, _, cx| {
          this.footer_usage = Some(UsagePage::Limits);
          cx.notify();
        },
      )))
      .child(div().font_weight(FontWeight::SEMIBOLD).child(trf("footerAccountsTitle", &[&assistant.name])));
    let rows: Vec<_> = labels
      .into_iter()
      .map(|(account, label)| {
        let key: Key = (assistant.id.clone(), account.clone());
        let state = match answers.get(&key) {
          Some(Answer::Said(_)) => Some((tr("commonReady"), cx.theme().success)),
          Some(Answer::Waiting) => Some((tr("commonChecking"), muted)),
          _ => None,
        };
        let meters = windows(&self.known_usage(&key, cx)).into_iter().zip([tr("usageButton5h"), tr("usageButton1w")]).map(|(window, title)| {
          let when = [Some(title.to_string()), window.again.map(time_left)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
          v_flex()
            .flex_1()
            .gap_1()
            .child(h_flex().justify_between().text_color(muted).child(when).child(window.percent()))
            .child(h_flex().child(window.bar(cx)))
        });
        let ticked = account == chosen;
        let agent = assistant.id.clone();
        v_flex()
          .id(SharedString::from(format!("footer-account-{}", account.as_deref().unwrap_or("builtin"))))
          .gap_1p5()
          .p_3()
          .rounded_md()
          .border_1()
          .border_color(if ticked { palette.accent.opacity(0.5) } else { palette.border })
          .cursor_pointer()
          .hover(|row| row.bg(palette.hover))
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(label))
              .children(state.map(|(state, tint)| div().text_color(tint).child(state)))
              .children(ticked.then(|| Icon::new(IconName::Check).size_3p5().text_color(palette.accent))),
          )
          .child(h_flex().gap_3().children(meters))
          .test_support()
          .on_click(cx.listener(move |this, _, window, cx| this.use_account(agent.clone(), account.clone(), window, cx)))
      })
      .collect();
    // The Kit centres a button's own icon and label, so these two hand it a full-width row that starts at the left instead.
    let row = |icon: Option<Icon>, label: SharedString| h_flex().w_full().gap_1().items_center().children(icon).child(label);
    // An assistant without a sign-in of its own to run cannot be given another one.
    let add = assistant.account.is_some().then(|| {
      let assistant = assistant.clone();
      Button::new("footer-account-add")
        .ghost()
        .small()
        .cursor_pointer()
        .accessibility_label(tr("accountAddAccount"))
        .child(row(Some(Icon::empty().path("icons/plus.svg").size_3p5()), tr("accountAddAccount").into()))
        .on_click(cx.listener(move |this, _, window, cx| {
          this.footer_usage = None;
          this.add_agent_account(assistant.clone(), window, cx);
        }))
    });
    let manage = Button::new("footer-account-manage")
      .ghost()
      .small()
      .cursor_pointer()
      .accessibility_label(tr("footerManageAccounts"))
      .child(row(None, tr("footerManageAccounts").into()))
      .on_click(cx.listener(|this, _, window, cx| {
        this.footer_usage = None;
        this.open_settings_page("Agent accounts", window, cx);
      }));
    content.child(back).child(div().text_color(muted).child(tr("footerChoosingAccount"))).children(rows).children(add).child(manage)
  }

  /// The button that opens the menu of the project's actions, where a row runs one. It reads "Action" whichever ran last.
  /// `None` without a project.
  fn render_footer_actions(&self, anchor: Anchor, cx: &mut Context<Self>) -> Option<DropdownButton> {
    let project = self.card_project(cx)?;
    let (actions, saved) = self.actions_of(&project);
    // Marked like the Git and servers buttons beside it.
    let button = quiet(Button::new("footer-action"), cx)
      .small()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/zap.svg"))
      .label(tr("footerAction"))
      .dropdown_caret(true)
      .tooltip(tr("commonActions"));
    let workspace = cx.entity().downgrade();
    let menu = button.native_dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
      let item = |action: &ProjectAction, request: fn(usize) -> CardRequest, at: usize| {
        let (workspace, project) = (workspace.clone(), project.clone());
        let icon = Icon::empty().path(crate::project_action_form::action_icon(&action.icon));
        PopupMenuItem::new(action.name.clone()).icon(icon).on_click(move |_, window, cx| {
          let _ = workspace.update(cx, |this, cx| this.card_request(project.clone(), request(at), window, cx));
        })
      };
      let menu = actions.iter().enumerate().fold(menu, |menu: Menu, (at, action)| menu.item(item(action, CardRequest::Run, at)));
      let menu = if actions.is_empty() { menu } else { menu.separator() };
      // Only the user's own actions can be changed here; the others belong to the project's `tasks.json`.
      let menu = if saved == 0 {
        menu
      } else {
        let menu = menu.submenu_with_icon(Some(Icon::empty().path("icons/pencil.svg")), tr("footerEditAction"), window, cx, |menu, _, _| {
          actions[..saved].iter().enumerate().fold(menu, |menu, (at, action)| menu.item(item(action, CardRequest::Edit, at)))
        });
        menu.submenu_with_icon(Some(Icon::empty().path("icons/trash.svg")), tr("commonDelete"), window, cx, |menu, _, _| {
          actions[..saved].iter().enumerate().fold(menu, |menu, (at, action)| menu.item(item(action, CardRequest::Delete, at)))
        })
      };
      let (workspace, project) = (workspace.clone(), project.clone());
      menu.item(PopupMenuItem::new(tr("componentsAddAction")).icon(Icon::empty().path("icons/plus.svg")).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.card_request(project.clone(), CardRequest::Add, window, cx));
      }))
    });
    Some(menu)
  }
}
