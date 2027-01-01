//! Sending the work of a conversation without a pull request: to the branches the user picks or names, the base included, or to
//! the checked-out branch it was committed to.

use super::*;
use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use crate::theme::FONT_SIZE_SM;
use crate::{chat::Chat, connections::credentials_for_repository};
use gpui_kit::component::{
  dialog::DialogFooter,
  scroll::{Scrollbar, ScrollbarAxis, ScrollbarMode},
};
use std::{collections::HashSet, ops::Range};

/// How pushing to several branches went.
struct Pushes {
  pushed: Vec<String>,
  /// The branches that did not get the work, with why; `None` for one held back because of another.
  failed: Vec<(String, Option<String>)>,
  /// Set when the base got the work: what its branch on `origin` is at since.
  delivered: Option<Option<String>>,
}

/// The height of the branch list. It is fixed, so the dialog does not jump while the list is narrowed.
const BRANCH_LIST_HEIGHT: Rems = Rems(20.);

/// A line of the branch list. Headings and branches are equally tall, so that only the lines in view need building.
enum PushRow {
  Heading(&'static str),
  Branch(ws_git::BranchEntry),
}

/// A branch about to get the work, as the last question shows it.
struct PushTarget {
  name: SharedString,
  /// Set for the base and the default branch, which the list marks with a house.
  home: bool,
  /// Set for a name that no listed branch has, so pushing creates it.
  new: bool,
}

/// The line that names one branch in the last question, marked so that it reads as a branch whatever it is called.
fn target_row(target: &PushTarget, cx: &App) -> Div {
  let mark = if target.home {
    branch_home_mark(cx)
  } else {
    let icon = Icon::empty().path("icons/git-branch.svg").size_4().text_color(cx.theme().muted_foreground);
    div().size_6().flex_none().flex().items_center().justify_center().child(icon)
  };
  h_flex()
    .w_full()
    .h_8()
    .gap_2()
    .px_2()
    .items_center()
    .child(mark)
    .child(Label::new(target.name.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
    // A mistyped name would create a branch, so that is said before pushing.
    .when(target.new, |row| row.child(Label::new(tr("pushWorkCreates")).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground).flex_none()))
}

/// The choice of where the work goes: any number of the known branches, and optionally one that does not exist yet.
struct PushTargets {
  entries: Vec<ws_git::BranchEntry>,
  /// Kept apart from the rows shown, so a branch stays ticked while the filter hides it.
  ticked: HashSet<String>,
  /// The project's pinned and starred branches, as the branch menu has them.
  pinned: Vec<String>,
  starred: Vec<String>,
  workspace: Entity<Workspace>,
  filter: Entity<InputState>,
  scroll: UniformListScrollHandle,
  new_branch: Entity<InputState>,
  _filtering: Subscription,
}

impl PushTargets {
  /// Lists `entries` with `base` ticked, as it is where the work most often goes.
  fn new(
    entries: Vec<ws_git::BranchEntry>,
    base: &str,
    (pinned, starred): (Vec<String>, Vec<String>),
    workspace: Entity<Workspace>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let ticked = entries.iter().filter(|entry| entry.name == base).map(|entry| entry.name.clone()).collect();
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonBranchName")));
    let new_branch = cx.new(|cx| InputState::new(window, cx).placeholder(tr("pushWorkNewBranch")));
    // Other rows are listed after each keystroke, so the list starts from its top again.
    let filtering = cx.subscribe(&filter, |this: &mut Self, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        this.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
      }
    });
    Self { entries, ticked, pinned, starred, workspace, filter, scroll: UniformListScrollHandle::new(), new_branch, _filtering: filtering }
  }

  /// The chosen branches, each once. The base comes last: once the work is in it, there is nothing left to send elsewhere.
  fn targets(&self, base: &str, cx: &App) -> Vec<String> {
    // Read from the full list, so that branches the filter hides are included.
    let mut targets: Vec<String> = self.entries.iter().filter(|entry| self.ticked.contains(&entry.name)).map(|entry| entry.name.clone()).collect();
    let typed = self.new_branch.read(cx).value().trim().to_string();
    if !typed.is_empty() && !targets.contains(&typed) {
      targets.push(typed);
    }
    targets.sort_by_key(|target| target == base);
    targets
  }

  /// The chosen branches with what the last question says about each.
  fn described(&self, targets: &[String]) -> Vec<PushTarget> {
    targets
      .iter()
      .map(|name| {
        let entry = self.entries.iter().find(|entry| &entry.name == name);
        PushTarget { name: name.clone().into(), home: entry.is_some_and(|entry| entry.default), new: entry.is_none() }
      })
      .collect()
  }

  /// The lines of the list: the branches holding what was typed into the filter, whatever its case, in the branch menu's sections.
  fn rows(&self, cx: &App) -> Vec<PushRow> {
    let query = self.filter.read(cx).value().trim().to_lowercase();
    let visible = self.entries.iter().filter(|entry| entry.name.to_lowercase().contains(&query)).cloned().collect();
    let mut rows = Vec::new();
    for (label, entries) in branch_sections(visible, &self.pinned, &self.starred) {
      if let Some(label) = label.filter(|_| !entries.is_empty()) {
        rows.push(PushRow::Heading(label));
      }
      rows.extend(entries.into_iter().map(PushRow::Branch));
    }
    rows
  }

  /// One line of the list. A click anywhere on a branch ticks it or takes the tick away; its star only stars it.
  fn row(&self, row: &PushRow, cx: &mut Context<Self>) -> AnyElement {
    let entry = match row {
      PushRow::Heading(label) => return h_flex().w_full().h_8().px_2().pb_1().items_end().child(branch_section_label(*label, cx)).into_any_element(),
      PushRow::Branch(entry) => entry,
    };
    let palette = colors(cx);
    let name = SharedString::from(entry.name.clone());
    let ticked = self.ticked.contains(&entry.name);
    let toggled = entry.name.clone();
    let mark = if entry.default {
      branch_home_mark(cx).into_any_element()
    } else {
      let favorite = self.starred.contains(&entry.name);
      let (this, branch) = (cx.entity(), entry.name.clone());
      branch_favorite_button(&entry.name, favorite, cx, move |_, _, cx| {
        this.update(cx, |this, cx| {
          // The project keeps the star; the dialog's own copy moves the row to its new section.
          this.workspace.update(cx, |workspace, cx| workspace.toggle_favorite_branch(&branch, cx));
          if favorite {
            this.starred.retain(|starred| starred != &branch);
          } else {
            this.starred.push(branch.clone());
          }
          cx.notify();
        })
      })
      .into_any_element()
    };
    h_flex()
      .id(SharedString::from(format!("push-branch-{name}")))
      .keyboard_row(cx)
      .aria_label(name.clone())
      .aria_selected(ticked)
      .w_full()
      .h_8()
      .gap_2()
      .px_2()
      .items_center()
      .rounded_md()
      .cursor_pointer()
      .when(ticked, |row| row.bg(palette.selected))
      .hover(move |row| row.bg(if ticked { palette.selected_hover } else { palette.hover }))
      .child(mark)
      .child(Label::new(name).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
      .when_some(entry.time, |row, time| {
        row.child(Label::new(ago_short(time)).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground).flex_none())
      })
      // The slot is kept without a tick too, so that the times stay in one column.
      .child(div().size_4().flex_none().when(ticked, |slot| slot.child(Icon::empty().path("icons/check.svg").size_4().text_color(palette.accent))))
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.ticked.remove(&toggled) {
          this.ticked.insert(toggled.clone());
        }
        cx.notify();
      }))
      .into_any_element()
  }
}

/// The filter and the list of branches over the field for a new one.
impl Render for PushTargets {
  /// Draws the fields; what they hold is read when the dialog goes on.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let rows = self.rows(cx);
    // The list is part of the dialog rather than a menu over it, and only the rows in view are built.
    let list = if rows.is_empty() {
      Label::new(tr("commonNoMatching")).p_2().text_color(cx.theme().muted_foreground).into_any_element()
    } else {
      uniform_list(
        "push-branches",
        rows.len(),
        cx.processor(move |this, range: Range<usize>, _, cx| rows.get(range).unwrap_or_default().iter().map(|row| this.row(row, cx)).collect()),
      )
      .track_scroll(&self.scroll)
      .size_full()
      // Room for the scrollbar beside the rows.
      .pr_3()
      .into_any_element()
    };
    // Always shown, so that a list with more branches than fit says so before it is scrolled.
    let scrollbar =
      Scrollbar::new(&self.scroll).id("push-branches-scrollbar").axis(ScrollbarAxis::Vertical).mode(ScrollbarMode::Always).viewport_from_layout();
    v_flex()
      .gap_2()
      .child(crate::components::soft_input(&self.filter, cx))
      .child(div().relative().h(BRANCH_LIST_HEIGHT).child(list).child(div().absolute().inset_0().child(scrollbar)))
      .child(crate::components::soft_input(&self.new_branch, cx))
  }
}

impl Workspace {
  /// Reads the branches and asks which of them get the work.
  pub(super) fn ask_push_target(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    let conversation = &chat.read(cx).conversation;
    let Some(branch) = conversation.open_branch().cloned() else { return };
    let (id, folder) = (conversation.id.clone(), conversation.folder.clone());
    self.run_branch_job(
      id,
      move || ws_git::branch_entries(&folder),
      move |this, entries, window, cx| {
        // The work's own branch is not a target, and one that only another remote has would be made anew on `origin`.
        let mut entries: Vec<ws_git::BranchEntry> =
          entries.into_iter().filter(|entry| entry.name != branch.name && entry.remote.as_deref().is_none_or(|remote| remote == "origin")).collect();
        // The base leads the list beside the default branch, even where they are not the same one.
        for entry in &mut entries {
          entry.default |= entry.name == branch.base;
        }
        entries.sort_by_key(|entry| entry.name != branch.base);
        this.choose_push_targets(chat, entries, branch.base, window, cx);
      },
      window,
      cx,
    );
  }

  /// The dialog with the branches to tick. Nothing is sent from here; going on asks once more.
  fn choose_push_targets(
    &mut self,
    chat: Entity<Chat>,
    entries: Vec<ws_git::BranchEntry>,
    base: String,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let starred = self.projects.active.as_ref().map(|path| self.projects.favorite_branches(path).to_vec()).unwrap_or_default();
    let workspace = cx.entity();
    let pinned = self.projects.active.as_ref().map(|path| self.projects.pinned_branches(path).to_vec()).unwrap_or_default();
    let form = cx.new(|cx| PushTargets::new(entries, &base, (pinned, starred), workspace.clone(), window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
      let (workspace, chat, chosen, base) = (workspace.clone(), chat.clone(), form.clone(), base.clone());
      let next = Button::new("push-targets-next").primary().label(tr("commonContinue")).on_click(move |_, window, cx| {
        let targets = chosen.read(cx).targets(&base, cx);
        if targets.is_empty() {
          window.push_notification(Notification::info(tr("pushWorkChoose")), cx);
          return;
        }
        let described = chosen.read(cx).described(&targets);
        window.close_dialog(cx);
        workspace.update(cx, |this, cx| this.confirm_push(chat.clone(), described, window, cx));
      });
      let cancel = Button::new("push-targets-cancel").outline().label(tr("commonCancel"));
      dialog
        .centered_modal()
        .title(tr("pushWorkTitle"))
        // A stray click or key would throw the choice away, so only the close button and Cancel leave.
        .overlay_closable(false)
        .keyboard(false)
        .p_5()
        .child(form.clone())
        .footer(DialogFooter::new().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).child(next))
    });
  }

  /// Names every branch about to get the work, and pushes only on the button that says so.
  fn confirm_push(&mut self, chat: Entity<Chat>, targets: Vec<PushTarget>, window: &mut Window, cx: &mut Context<Self>) {
    let workspace = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
      let names: Vec<String> = targets.iter().map(|target| target.name.to_string()).collect();
      let (workspace, chat, chosen) = (workspace.clone(), chat.clone(), names);
      let push = Button::new("push-confirm").primary().label(tr("pushWorkPush")).on_click(move |_, window, cx| {
        window.close_dialog(cx);
        workspace.update(cx, |this, cx| {
          if let Err(error) = this.push_to(&chat, chosen.clone(), window, cx) {
            window.push_notification(crate::failure(error), cx);
          }
        });
      });
      let cancel = Button::new("push-confirm-cancel").outline().label(tr("commonCancel"));
      dialog
        .text_size(FONT_SIZE)
        .centered_modal()
        .title(tr("pushWorkConfirm"))
        .p_5()
        // Framed as a list, so that a name such as "test" is not taken for a line of text.
        .child(v_flex().p_1().border_1().border_color(cx.theme().border).rounded_md().children(targets.iter().map(|target| target_row(target, cx))))
        .footer(DialogFooter::new().child(cancel.on_click(|_, window, cx| window.close_dialog(cx))).child(push))
    });
  }

  /// Pushes what is committed to each of `targets`, in order. Work that reached its base is done, and the base here is brought up to it.
  fn push_to(&mut self, chat: &Entity<Chat>, targets: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
    let conversation = &chat.read(cx).conversation;
    // A turn may have begun while the dialog was open.
    if conversation.working || self.branch_jobs.contains_key(&conversation.id) {
      return Err(tr("branchesWaitUntilWork").into());
    }
    // Sending only a part of the work would look like sending all of it.
    if !conversation.loose_files().is_empty() {
      return Err(tr("pushWorkCommitFirst").into());
    }
    let Some(branch) = conversation.open_branch().cloned() else { return Ok(()) };
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let chat = chat.clone();
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let (place, name, base) = (folder.clone(), branch.name.clone(), branch.base.clone());
    let key = id.clone();
    self.run_branch_job(
      id,
      move || {
        let credentials = credentials_for_repository(&accounts, &place);
        let (mut pushed, mut failed) = (Vec::new(), Vec::new());
        // What the base's branch is at once it holds the work.
        let mut delivered = None;
        for target in targets {
          // With the work in its base the thread is done, so a branch that failed could not be tried again.
          if target == base && !failed.is_empty() {
            failed.push((target, None));
            continue;
          }
          match ws_git::push_work(&place, &name, &base, &target, credentials.as_ref()) {
            Ok(()) => {
              if target == base {
                delivered = Some(ws_git::remote_branch_tip(&place, &target));
              }
              pushed.push(target);
            }
            Err(error) => failed.push((target, Some(error))),
          }
        }
        Ok(Pushes { pushed, failed, delivered })
      },
      move |this, Pushes { pushed, failed, delivered }, window, cx| {
        if !pushed.is_empty() {
          this.tell_chat(
            &key,
            gpui_kit::component::notification::NotificationType::Success,
            trf("pushWorkPushed", &[&pushed.join(", ")]),
            window,
            cx,
          );
        }
        for (target, error) in failed {
          match error {
            Some(error) => this.branch_job_failure(&key, trf("pushWorkFailed", &[&target, &error]), window, cx),
            None => this.tell_chat(&key, gpui_kit::component::notification::NotificationType::Info, trf("pushWorkHeldBack", &[&target]), window, cx),
          }
        }
        if let Some(commit) = delivered {
          chat.update(cx, |chat, cx| {
            chat.note_delivered(commit);
            chat.look_for_push();
            chat.settle(cx);
          });
          this.catch_up(folder, branch.base, true, window, cx);
        }
        this.refresh_job_status(&project, cx);
        this.reload_side_diff(cx);
      },
      window,
      cx,
    );
    Ok(())
  }

  /// Pushes the checked-out branch after the work was committed to it directly. Nothing waits for a pull request then.
  pub(super) fn push_checked_out(&mut self, chat: Entity<Chat>, branch: String, window: &mut Window, cx: &mut Context<Self>) {
    if !self.can_change_branch(&chat, window, cx) {
      return;
    }
    chat.update(cx, |chat, cx| chat.set_pushing(true, cx));
    let conversation = &chat.read(cx).conversation;
    let (id, folder, project) = (conversation.id.clone(), conversation.folder.clone(), conversation.project.clone());
    let accounts = self.settings.read(cx).accounts.clone();
    let (name, key) = (branch.clone(), id.clone());
    self.run_branch_job(
      id,
      move || {
        // The folder may show another branch by now, and that one was not asked for.
        if ws_git::checked_out_branch(&folder).as_deref() != Some(name.as_str()) {
          return Err(trf("pushWorkNotCheckedOut", &[&name]));
        }
        // A plain push: a remote that moved on refuses it, and nothing there is ever replaced.
        let credentials = credentials_for_repository(&accounts, &folder);
        ws_git::publish(&folder, credentials.as_ref(), |_| {}).settled(&folder, credentials.as_ref())?;
        Ok(ws_git::branch_tip(&folder, &name))
      },
      move |this, commit: Option<String>, window, cx| {
        this.tell_chat(&key, gpui_kit::component::notification::NotificationType::Success, trf("pushWorkPushed", &[&branch]), window, cx);
        chat.update(cx, |chat, cx| {
          chat.note_delivered(commit);
          chat.look_for_push();
          chat.settle(cx);
        });
        this.refresh_job_status(&project, cx);
        this.reload_side_diff(cx);
      },
      window,
      cx,
    );
  }
}
