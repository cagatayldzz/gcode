//! Settings, Accounts under Agents: each agent's own sign-in and the ones added beside it, which account new conversations use,
//! and how much of its limits it has used.

use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  agent_settings::update_agents,
  assistants::{enabled, Assistant},
  components::{usage_meter, CenteredModal as _},
  settings::{SettingsModel, Store},
  settings_window::{card, row},
  theme::{colors, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::PopupMenuItem,
    v_flex, Icon, IconName, Sizable as _, WindowExt as _,
  },
  *,
};
use std::{
  collections::HashMap,
  process::Command,
  time::{SystemTime, UNIX_EPOCH},
};
use ws_conversation::{Start, Usage};
use ws_storage::{AgentAccount, AgentPreferences};

/// What an agent says about one sign-in.
#[derive(Clone, Default)]
struct Status {
  signed_in: bool,
  email: String,
  plan: String,
}

/// An account is an agent's id and, for an added one, its own id.
pub(crate) type Key = (String, Option<String>);

/// Asks an agent how much of its limits one account has used; only the ones with an adapter can say it.
pub(crate) fn read_usage(agent: &str, program: &str, variable: &str, folder: Option<std::path::PathBuf>) -> Option<Usage> {
  let provider = ws_conversation::provider(agent)?;
  let (shell, words) = Start::login_shell(program, &provider.usage_arguments());
  let mut command = Command::new(shell);
  command.args(words);
  // The home folder, so that no project's own settings or hooks take part in the question.
  if let Some(home) = std::env::home_dir() {
    command.current_dir(home);
  }
  if let Some(folder) = folder {
    command.env(variable, folder);
  }
  provider.read_usage(command)
}

/// The content of the page.
pub(crate) struct AgentAccountsPage {
  store: Store,
  workspace: Entity<Workspace>,
  statuses: HashMap<Key, Status>,
  /// What each account has used, once its agent has said; `None` when it could not.
  usage: HashMap<Key, Option<Usage>>,
  checks: Vec<Task<()>>,
}

impl AgentAccountsPage {
  /// Makes the page and asks every agent who is signed in.
  pub(crate) fn new(model: Entity<SettingsModel>, workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
    let mut this = Self { store: Store(model), workspace, statuses: HashMap::new(), usage: HashMap::new(), checks: Vec::new() };
    this.check(cx);
    this
  }

  /// Every account: the agent's own first, then the added ones.
  fn accounts(agents: &AgentPreferences) -> Vec<(Assistant, Option<AgentAccount>)> {
    enabled(agents)
      .into_iter()
      .filter(|assistant| assistant.account.is_some())
      .flat_map(|assistant| {
        let added = agents.accounts.iter().filter(|account| account.agent == assistant.id).cloned().map(Some);
        std::iter::once(None).chain(added).map(|account| (assistant.clone(), account)).collect::<Vec<_>>()
      })
      .collect()
  }

  /// Asks for the state and the usage of each account, off the interface thread.
  fn check(&mut self, cx: &mut Context<Self>) {
    self.checks.clear();
    for (assistant, account) in Self::accounts(&self.store.preferences(cx).agents) {
      let Some(commands) = assistant.account.clone() else { continue };
      let (shell, words) = Start::login_shell(&assistant.program, &commands.status);
      let folder = account.as_ref().map(AgentAccount::folder);
      let key: Key = (assistant.id.clone(), account.map(|account| account.id));
      let (agent, program, variable, at) = (assistant.id, assistant.program, commands.variable.clone(), folder.clone());
      let used = cx.background_executor().spawn(async move { read_usage(&agent, &program, &variable, at) });
      let used_key = key.clone();
      self.checks.push(cx.spawn(async move |this, cx| {
        let usage = used.await;
        let _ = this.update(cx, |this, cx| {
          this.usage.insert(used_key, usage);
          cx.notify();
        });
      }));
      let work = cx.background_executor().spawn(async move {
        let mut command = Command::new(shell);
        command.args(words);
        if let Some(folder) = folder {
          command.env(commands.variable, folder);
        }
        let output = command.output().ok()?;
        // An agent that answers in JSON says who it is; the others only whether they are signed in.
        let said: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
        let text = |name: &str| said.get(name).and_then(|value| value.as_str()).unwrap_or_default().to_string();
        let signed_in = said.get("loggedIn").and_then(|value| value.as_bool()).unwrap_or(output.status.success());
        Some(Status { signed_in, email: text("email"), plan: text("subscriptionType") })
      });
      self.checks.push(cx.spawn(async move |this, cx| {
        let status = work.await.unwrap_or_default();
        let _ = this.update(cx, |this, cx| {
          this.name_after_email(&key, &status, cx);
          this.statuses.insert(key, status);
          cx.notify();
        });
      }));
    }
    cx.notify();
  }

  /// Gives an added account that still has its numbered name the email it signed in with, so that accounts can be told apart
  /// where only the name is shown.
  fn name_after_email(&mut self, key: &Key, status: &Status, cx: &mut Context<Self>) {
    let Some(id) = key.1.clone().filter(|_| !status.email.is_empty()) else { return };
    let unnamed = self.store.preferences(cx).agents.account(&id).is_some_and(|account| account.name.starts_with("Account "));
    if unnamed {
      let email = status.email.clone();
      update_agents(&self.store, cx, |agents| {
        if let Some(account) = agents.accounts.iter_mut().find(|account| account.id == id) {
          account.name = email;
        }
      });
    }
  }

  /// Adds an account of an agent and starts its sign-in.
  fn add(&mut self, assistant: Assistant, window: &mut Window, cx: &mut Context<Self>) {
    let id = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos()).to_string();
    let count = self.store.preferences(cx).agents.accounts.iter().filter(|account| account.agent == assistant.id).count();
    let account = AgentAccount { id, agent: assistant.id.clone(), name: trf("agentAccountsAccount", &[&(count + 2)]) };
    if let Err(error) = std::fs::create_dir_all(account.folder()) {
      window.push_notification(crate::failure(trf("agentAccountsCouldNotMakeTheAccountsFolder", &[&error])), cx);
      return;
    }
    update_agents(&self.store, cx, |agents| agents.accounts.push(account.clone()));
    self.sign(&assistant, Some(&account), true, window, cx);
  }

  /// Signs in or out in the computer's terminal, where the agent shows its link and asks its questions.
  fn sign(&mut self, assistant: &Assistant, account: Option<&AgentAccount>, sign_in: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(commands) = assistant.account.clone() else { return };
    let arguments = if sign_in { &commands.login } else { &commands.logout };
    // The terminal carries the account in use, so the built-in sign-in has to set it aside.
    let mut line = match account {
      Some(account) => format!("{}={} ", commands.variable, crate::assistants::quoted(&account.folder().to_string_lossy())),
      None => crate::agent_settings::own_sign_in_prefix(&self.store.preferences(cx).agents, &assistant.id, &commands.variable),
    };
    line.push_str(&assistant.program);
    for word in arguments {
      line.push(' ');
      line.push_str(word);
    }
    self.workspace.update(cx, |workspace, cx| workspace.run_in_computer_terminal(line, window, cx));
  }

  /// Takes an added account away; its folder with the sign-in is deleted after a yes.
  fn ask_remove(&mut self, account: AgentAccount, window: &mut Window, cx: &mut Context<Self>) {
    let page = cx.entity();
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (page, account) = (page.clone(), account.clone());
      alert
        .centered_modal()
        .title(tr("agentAccountsRemoveThisAccount"))
        .description(tr("agentAccountsItsSignInAndTheSessions"))
        .confirm()
        .ok_text(tr("commonRemove"))
        .on_ok(move |_, window, cx| {
          page.update(cx, |this, cx| this.remove(&account, window, cx));
          true
        })
    });
  }

  /// Deletes the account's folder and forgets it.
  fn remove(&mut self, account: &AgentAccount, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(error) = std::fs::remove_dir_all(account.folder()) {
      if error.kind() != std::io::ErrorKind::NotFound {
        window.push_notification(crate::failure(trf("agentAccountsCouldNotRemoveTheAccountError", &[&error])), cx);
        return;
      }
    }
    let id = account.id.clone();
    update_agents(&self.store, cx, |agents| {
      agents.accounts.retain(|other| other.id != id);
      agents.selected.retain(|_, selected| *selected != id);
    });
  }

  /// One account: whether it is the chosen one, who it is, what it has used and its menu.
  fn account_row(&self, assistant: &Assistant, account: Option<AgentAccount>, agents: &AgentPreferences, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let key: Key = (assistant.id.clone(), account.as_ref().map(|account| account.id.clone()));
    let chosen = agents.selected_account(&assistant.id).map(|selected| selected.id.clone()) == key.1;
    let status = self.statuses.get(&key);
    let who = match status {
      None => tr("commonChecking").to_string(),
      Some(status) if !status.email.is_empty() => status.email.clone(),
      Some(status) if status.signed_in => tr("agentAccountsSignedIn").to_string(),
      Some(_) => tr("agentAccountsNotSignedIn").to_string(),
    };
    let kind = account.as_ref().map_or_else(|| tr("commonBuiltIn").to_string(), |account| account.name.clone());
    let plan = status.map(|status| status.plan.clone()).filter(|plan| !plan.is_empty());
    let detail = [Some(assistant.name.clone()), Some(kind), plan].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    // What the agent said when asked; until then, what the latest conversation on the account was told.
    let asked = self.usage.get(&key);
    let usage = asked
      .cloned()
      .flatten()
      .unwrap_or_else(|| Usage { limits: self.workspace.read(cx).account_limits(&assistant.id, key.1.as_deref(), cx).0, ..Usage::default() });
    let windows = [("5-hour", usage.limits.five_hours, usage.five_hours_resets), (tr("commonWeekly"), usage.limits.week, usage.week_resets)];
    let meters: Vec<Div> = windows
      .into_iter()
      .filter_map(|(title, limit, resets)| {
        let limit = limit?;
        let resets =
          resets.map(|at| trf("agentAccountsResetsAt", &[&at])).or_else(|| (limit.resets_at > 0).then(|| crate::chat::remaining(limit.resets_at)));
        Some(usage_meter(title, limit.used, resets, cx).flex_1())
      })
      .collect();
    // A line in place of the bars while the answer is awaited, so that the card does not look finished without them.
    let waiting = meters.is_empty() && asked.is_none() && ws_conversation::provider(&assistant.id).is_some();
    let page = cx.entity();
    let signed_in = status.is_some_and(|status| status.signed_in);
    let menu_id = format!("account-menu-{}-{}", assistant.id, key.1.as_deref().unwrap_or("builtin"));
    let menu = {
      let (assistant, account) = (assistant.clone(), account.clone());
      Button::new(SharedString::from(menu_id))
        .tooltip(tr("agentAccountsAccountActions"))
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .native_dropdown_menu(move |mut menu, _, _| {
          let (page_sign, sign_assistant, sign_account) = (page.clone(), assistant.clone(), account.clone());
          menu = menu.item(PopupMenuItem::new(if signed_in { tr("agentAccountsSignOut") } else { tr("agentAccountsSignIn") }).on_click(
            move |_, window, cx| page_sign.update(cx, |this, cx| this.sign(&sign_assistant, sign_account.as_ref(), !signed_in, window, cx)),
          ));
          if let Some(account) = account.clone() {
            let page = page.clone();
            menu = menu.item(
              PopupMenuItem::new(tr("agentAccountsRemove"))
                .on_click(move |_, window, cx| page.update(cx, |this, cx| this.ask_remove(account.clone(), window, cx))),
            );
          }
          menu
        })
    };
    let initial: String = who.chars().next().into_iter().flat_map(char::to_uppercase).collect();
    let use_id = SharedString::from(format!("account-use-{}-{}", assistant.id, key.1.as_deref().unwrap_or("builtin")));
    let (use_store, use_agent, use_account) = (self.store.clone(), assistant.id.clone(), key.1.clone());
    let head = h_flex()
      .gap_3()
      .items_center()
      .child(
        div()
          .size_9()
          .flex_none()
          .flex()
          .items_center()
          .justify_center()
          .rounded_full()
          .bg(palette.accent.opacity(0.14))
          .text_color(palette.accent)
          .font_weight(FontWeight::SEMIBOLD)
          .child(initial),
      )
      .child(
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(who).font_weight(FontWeight::SEMIBOLD))
          .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(palette.text_secondary)),
      )
      // The account new conversations use says so; each other one offers to become it.
      .child(if chosen {
        h_flex()
          .gap_1()
          .items_center()
          .px_2()
          .py_0p5()
          .rounded_md()
          .bg(palette.accent.opacity(0.14))
          .text_color(palette.accent)
          .text_size(FONT_SIZE_SM)
          .font_weight(FontWeight::MEDIUM)
          .child(Icon::empty().path("icons/check.svg").size_3p5())
          .child(tr("agentAccountsInUse"))
          .into_any_element()
      } else {
        Button::new(use_id)
          .small()
          .outline()
          .label(tr("agentAccountsUse"))
          .on_click(move |_, _, cx| use_for_new(&use_store, use_agent.clone(), use_account.clone(), cx))
          .into_any_element()
      })
      .child(menu);
    v_flex()
      .w_full()
      .gap_3()
      .p_4()
      .rounded_md()
      .border_1()
      .border_color(if chosen { palette.accent.opacity(0.5) } else { palette.border })
      .bg(palette.surface)
      .child(head)
      .children((!meters.is_empty()).then(|| h_flex().gap_6().items_start().children(meters)))
      .children(waiting.then(|| div().text_size(FONT_SIZE_SM).text_color(palette.text_secondary).child(tr("agentAccountsReadingUsage"))))
  }
}

/// Makes `account` of `agent` the one new conversations use; `None` is the agent's own sign-in.
pub(crate) fn use_for_new(store: &Store, agent: String, account: Option<String>, cx: &mut App) {
  update_agents(store, cx, |agents| match account {
    Some(account) => {
      agents.selected.insert(agent, account);
    }
    None => {
      agents.selected.remove(&agent);
    }
  });
}

// Draw the toolbar and the accounts.
impl Render for AgentAccountsPage {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let agents = self.store.preferences(cx).agents;
    let rows: Vec<Div> = Self::accounts(&agents).into_iter().map(|(assistant, account)| self.account_row(&assistant, account, &agents, cx)).collect();
    let page = cx.entity();
    let addable: Vec<Assistant> = enabled(&agents).into_iter().filter(|assistant| assistant.account.is_some()).collect();
    let toolbar = h_flex()
      .gap_2()
      .justify_end()
      .child(Button::new("accounts-refresh").ghost().small().label(tr("commonRefresh")).on_click(cx.listener(|this, _, _, cx| this.check(cx))))
      .child(Button::new("accounts-add").small().outline().label(tr("agentAccountsAddAccount")).dropdown_caret(true).native_dropdown_menu(
        move |mut menu, _, _| {
          for assistant in &addable {
            let (page, assistant) = (page.clone(), assistant.clone());
            menu = menu.item(
              PopupMenuItem::new(assistant.name.clone())
                .on_click(move |_, window, cx| page.update(cx, |this, cx| this.add(assistant.clone(), window, cx))),
            );
          }
          menu
        },
      ));
    let list = if rows.is_empty() {
      card(&palette, vec![row(tr("agentAccountsNoAccounts"), tr("agentAccountsTurnOnAnAgentWithAccounts"), div(), &palette)])
    } else {
      v_flex().gap_2().children(rows)
    };
    v_flex()
      .gap_3()
      .child(toolbar)
      .child(list)
      .child(Label::new(tr("agentAccountsNewConversationsStartOnTheAccount")).text_size(FONT_SIZE_SM).text_color(palette.text_secondary))
  }
}
