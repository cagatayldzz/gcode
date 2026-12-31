//! What the window shows about the work at hand: how much of each agent's limits is taken, with its accounts, in the row under
//! the message box, and the Git and project actions in the header of a conversation or of one being written.

use super::*;
use crate::components::quiet;
use crate::strings::{tr, trf};
use crate::{
  account_names,
  agent_accounts::Key,
  assistants::{enabled, Assistant},
  components::CardRequest,
  menu::{DropdownButton, Menu, MenuButton as _},
  usage_window::{limit_bar, now, passed_share, Answer, FIVE_HOURS, WEEK},
};
use gpui_kit::{
  component::{button::ButtonCustomVariant, popover::Popover},
  Anchor,
};
use ws_conversation::{reset_time, Limit, Usage};
use ws_storage::{Automation, ProjectAction, OWN_SIGN_IN};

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

/// How thick the bars of the meter under the message box and of its popover are, in rems: thinner than the usage page's, to sit
/// quietly.
const METER_BAR: f32 = 0.25;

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

  /// The bar, `thickness` rems tall, with the mark of an even pace.
  fn bar(&self, thickness: f32, cx: &App) -> Div {
    let share = self.used.unwrap_or(0.);
    let tint = match share {
      share if share >= 0.85 => cx.theme().danger,
      share if share >= 0.6 => cx.theme().warning,
      _ => cx.theme().primary,
    };
    limit_bar(share, self.passed, thickness, tint, colors(cx).border, cx)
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
  /// The assistants and accounts the footer tells about, in the order of the settings. For the agent of the conversation being
  /// written it is the account chosen there; for every other one, the account chosen for the app. Another agent is listed only
  /// once its limits are known, so that one that is not signed in takes no room.
  fn footer_accounts(&self, cx: &App) -> Vec<(Assistant, Option<String>)> {
    let current = self.new_conversation_account(cx);
    let agents = &self.settings.read(cx).preferences.agents;
    enabled(agents)
      .into_iter()
      // Only an assistant with an adapter can say what its limits are.
      .filter(|assistant| ws_conversation::provider(&assistant.id).is_some())
      .filter_map(|assistant| match &current {
        Some((agent, account)) if *agent == assistant.id => Some((assistant, account.clone())),
        _ => {
          let account = agents.selected_account(&assistant.id).map(|account| account.id.clone());
          let known = self.known_usage(&(assistant.id.clone(), account.clone()), cx).limits;
          (known != Default::default()).then_some((assistant, account))
        }
      })
      .collect()
  }

  /// The Git actions of the conversation shown, the project's servers and its actions, in a row. `anchor` is the corner of their
  /// menus that stays at the button: a top one opens them downwards.
  pub(super) fn render_actions(&self, anchor: Anchor, cx: &mut Context<Self>) -> Div {
    // A conversation being written has no Git actions yet, and a project without local servers has no button for them.
    let groups = [
      self.render_footer_git_actions(cx),
      self.render_footer_servers(anchor, cx),
      self.render_footer_actions(anchor, cx).map(IntoElement::into_any_element),
    ];
    let line = colors(cx).border;
    // A line sets each button apart from the one before it. It is placed between the buttons that are there, so that none is
    // left at either end of the row.
    h_flex().flex_none().gap_1().items_center().children(
      groups
        .into_iter()
        .flatten()
        .enumerate()
        .flat_map(|(at, group)| [(at > 0).then(|| div().w_px().h_4().bg(line).into_any_element()), Some(group)])
        .flatten(),
    )
  }

  /// The git actions of the conversation shown. A conversation being written has none yet.
  fn render_footer_git_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    self.card_chat()?.update(cx, |chat, cx| chat.render_footer_git(cx)).map(IntoElement::into_any_element)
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

  /// The meter of the limits of the selected agent, which opens the popover about every account. It follows what conversations
  /// report and the regular questions, so it has no refresh button; opening it asks again. `None` when the selected agent cannot
  /// say what its limits are.
  pub(super) fn render_footer_usage(&self, cx: &mut Context<Self>) -> Option<Div> {
    // The agent the next message goes to: that of the conversation being written, else the one chosen for the app.
    let (selected, _) = self.new_conversation_account(cx)?;
    let (assistant, account) = self.footer_accounts(cx).into_iter().find(|(assistant, _)| assistant.id == selected)?;
    Some(self.usage_meter(assistant, account, None, cx))
  }

  /// The same meter for the account the runs of `automation` use, whose popover chooses it. `None` when its agent cannot say
  /// what its limits are.
  pub(crate) fn render_automation_usage(&self, automation: &Automation, cx: &mut Context<Self>) -> Option<Div> {
    let agents = &self.settings.read(cx).preferences.agents;
    let assistant =
      enabled(agents).into_iter().find(|assistant| assistant.id == automation.agent && ws_conversation::provider(&assistant.id).is_some())?;
    // A removed account leaves the agent's own sign-in on the meter; the run itself says that the account is gone.
    let account = agents.automation_account(automation).ok().flatten().map(|account| account.id.clone());
    Some(self.usage_meter(assistant, account, Some(automation.id.clone()), cx))
  }

  /// The meter of one account and the popover it opens. With `automation`, the popover chooses the account of that automation;
  /// without, the one the next message goes to.
  fn usage_meter(&self, assistant: Assistant, account: Option<String>, automation: Option<String>, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let line = |window: &LimitWindow| [Some(window.percent()), window.again.map(time_left)].into_iter().flatten().collect::<Vec<_>>().join(" ");
    // The names of the windows are in the full text color, so that they stand out from the gray shares.
    let name = |title: &'static str| div().text_color(cx.theme().foreground).child(tr(title));
    let share = |window: &LimitWindow| format!("({})", window.percent());
    let [five_hours, week] = windows(&self.known_usage(&(assistant.id.clone(), account), cx));
    let said = SharedString::from(format!("{} · {}", line(&five_hours), line(&week)));
    // Under the pointer each share is named, with when its window starts over.
    let explained =
      SharedString::from(format!("{}: {} · {}: {}", tr("footerFiveHourLimit"), line(&five_hours), tr("footerWeeklyLimit"), line(&week)));
    // The row is shared with the branch: only the window and its share are written, and the popover tells when each one starts
    // over.
    let shares = h_flex()
      .min_w_0()
      .gap_1()
      .overflow_hidden()
      .whitespace_nowrap()
      .text_size(FONT_SIZE_SM)
      .text_color(palette.text_secondary)
      .child(name("usageButton5h"))
      .child(share(&five_hours))
      .child("-")
      .child(name("usageButton1w"))
      .child(share(&week));
    let meter = h_flex()
      .min_w_0()
      .gap_2()
      .items_center()
      .child(crate::model_card::agent_icon(assistant.icon.as_deref(), cx).size_3p5().flex_none())
      // Wide enough for the share taken and the mark of an even pace to be told apart.
      .child(h_flex().flex_none().w_16().child(five_hours.bar(METER_BAR, cx)))
      .child(shares);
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
          .child(meter),
      );
    let workspace = cx.entity();
    let open = if automation.is_some() { self.automation_usage } else { self.footer_usage };
    let popover = Popover::new("footer-usage-popover")
      // Under the message box the popover opens upwards; at the top of an automation, downwards.
      .anchor(if automation.is_some() { Anchor::TopLeft } else { Anchor::BottomLeft })
      .p_0()
      .rounded_md()
      .open(open)
      .on_open_change({
        let workspace = workspace.clone();
        let of_automation = automation.is_some();
        move |open, window, cx| {
          let open = *open;
          workspace.update(cx, |this, cx| {
            *(if of_automation { &mut this.automation_usage } else { &mut this.footer_usage }) = open;
            // Looking is a request for current figures of every account.
            if open {
              this.refresh_usage(cx);
              // Every opening starts from an empty search, with the cursor in it.
              this.account_filter.update(cx, |input, cx| input.set_value("", window, cx));
              // The search field is made on the next frame, so the focus is asked for after it.
              let filter = this.account_filter.clone();
              window.defer(cx, move |window, cx| filter.read(cx).focus_handle(cx).focus(window, cx));
            }
            cx.notify();
          })
        }
      })
      .trigger(trigger)
      .content(move |_, _, cx| workspace.update(cx, |this, cx| this.render_usage_popover(automation.as_deref(), cx)));
    // The area stays lit while the popover it opened is on screen.
    h_flex().items_center().rounded_md().when(open, |area| area.bg(palette.hover)).hover(|area| area.bg(palette.hover)).child(popover)
  }

  /// The content of the popover: a search with the way to manage accounts beside it, then every account of the connected agents with its limits, in one list like the project menu's, each
  /// marked with its agent's icon and the one in use highlighted: that of `automation`, else the one the next message goes to.
  fn render_usage_popover(&self, automation: Option<&str>, cx: &mut Context<Self>) -> Div {
    // Several agents with several accounts can outgrow the window, so the list scrolls.
    let list = v_flex().id("footer-usage-accounts").max_h(rems(28.)).overflow_y_scroll().py_1().gap_1();
    let query = self.account_filter.read(cx).value().trim().to_lowercase();
    let palette = colors(cx);
    let muted = palette.text_secondary;
    let answers = self.usage_answers(cx);
    let mut rows = Vec::new();
    // Every agent has an account in use, but only one of them is the meter's.
    let agents = &self.settings.read(cx).preferences.agents;
    let current = match automation {
      Some(id) => agents.automations.iter().find(|saved| saved.id == id).map(|saved| {
        let account = agents.automation_account(saved).ok().flatten().map(|account| account.id.clone());
        (saved.agent.clone(), account)
      }),
      None => self.new_conversation_account(cx),
    };
    let mut listed = self.footer_accounts(cx);
    if automation.is_some() {
      // Runs are conversations, so only agents that talk in them can do one. The automation's own agent is listed even while
      // its limits are unknown.
      listed.retain(|(assistant, _)| !assistant.chat.is_empty());
      let own = current.as_ref().filter(|(agent, _)| listed.iter().all(|(assistant, _)| assistant.id != *agent));
      if let Some((agent, account)) = own {
        listed.extend(enabled(agents).into_iter().find(|assistant| assistant.id == *agent).map(|assistant| (assistant, account.clone())));
      }
    }
    for (assistant, _) in listed {
      let labels = account_names::labels(&self.settings.read(cx).preferences.agents, &assistant.id, cx);
      // The agent's name finds all of its accounts, as no heading of its own is there to say it.
      let agent_matches = assistant.name.to_lowercase().contains(&query);
      let found = labels.into_iter().filter(|(_, label)| agent_matches || label.to_lowercase().contains(&query));
      // The agents' accounts follow each other without headings: the icon before each name says whose it is.
      rows.extend(found.filter_map(|(account, label)| {
        let key: Key = (assistant.id.clone(), account.clone());
        let ticked = current.as_ref() == Some(&key);
        // An account whose session ended is left out; only the one in use stays, to say why it has no figures.
        let signed_out = self.known_usage(&key, cx).signed_out;
        if signed_out && !ticked {
          return None;
        }
        // Figures say enough once they are there; only the wait for them is named.
        let checking = matches!(answers.get(&key), Some(Answer::Waiting));
        let meters = windows(&self.known_usage(&key, cx)).into_iter().zip([tr("usageButton5h"), tr("usageButton1w")]).map(|(window, title)| {
          let when = [Some(title.to_string()), window.again.map(time_left)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
          v_flex()
            .flex_1()
            .gap_0p5()
            .child(h_flex().justify_between().text_color(muted).child(when).child(window.percent()))
            .child(h_flex().child(window.bar(METER_BAR, cx)))
        });
        let agent = assistant.id.clone();
        let automation = automation.map(str::to_string);
        let row = v_flex()
          .id(SharedString::from(format!("footer-account-{}-{}", assistant.id, account.as_deref().unwrap_or("builtin"))))
          .flex_none()
          .gap_1p5()
          .px_3()
          .py_2p5()
          .cursor_pointer()
          // The account in use is highlighted across the whole row, as the open project is in its menu.
          .when(ticked, |row| row.bg(palette.selected))
          .hover(|row| row.bg(if ticked { palette.selected_hover } else { palette.hover }))
          .child(
            h_flex()
              .gap_2()
              .items_center()
              .child(crate::model_card::agent_icon(assistant.icon.as_deref(), cx).size_3p5().flex_none())
              .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(label))
              .children(checking.then(|| div().text_color(muted).child(tr("commonChecking"))))
              .children(signed_out.then(|| div().text_color(muted).child(tr("accountNotSigned")))),
          )
          // The meters start under the name, past the width of the icon and the gap after it.
          .child(h_flex().gap_3().pl(rems(1.375)).children(meters))
          .test_support()
          .on_click(cx.listener(move |this, _, window, cx| match &automation {
            Some(id) => this.use_automation_account(id, agent.clone(), account.clone(), cx),
            None => this.use_account(agent.clone(), account.clone(), window, cx),
          }));
        Some(row)
      }));
    }
    let manage = Button::new("footer-account-manage")
      .ghost()
      .xsmall()
      .size_6()
      .flex_none()
      .cursor_pointer()
      .icon(Icon::empty().path("icons/settings.svg").size_3p5().text_color(muted))
      .accessibility_label(tr("footerManageAccounts"))
      .tooltip(tr("footerManageAccounts"))
      .on_click(cx.listener(|this, _, window, cx| {
        (this.footer_usage, this.automation_usage) = (false, false);
        this.open_settings_page("Agent accounts", window, cx);
      }));
    let none = rows.is_empty().then(|| div().px_3().py_1().text_color(muted).child(tr("footerNoMatchingAccounts")));
    v_flex()
      .w_72()
      .text_size(FONT_SIZE_SM)
      // The search row of the project menu, with the way to the settings, where accounts are added, at its end.
      .child(crate::components::search_row(&self.account_filter, cx).child(manage))
      .child(list.children(none).children(rows))
  }

  /// Makes the runs of the automation `id` use this account of `agent`, and closes the popover it was chosen in.
  fn use_automation_account(&mut self, id: &str, agent: String, account: Option<String>, cx: &mut Context<Self>) {
    self.automation_usage = false;
    self.settings.update(cx, |model, cx| {
      if let Some(automation) = model.preferences.agents.automations.iter_mut().find(|automation| automation.id == id) {
        // Another agent has other models, so its choices start over.
        if automation.agent != agent {
          (automation.agent, automation.model, automation.effort) = (agent, String::new(), String::new());
        }
        automation.account = account.unwrap_or_else(|| OWN_SIGN_IN.to_string());
        cx.notify();
      }
    });
    cx.notify();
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
