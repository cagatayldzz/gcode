//! The git actions of a conversation, in the footer under it: one button whose menu holds every step, and the way out of a pull
//! request that conflicts with its base.

use super::{Chat, ChatEvent};
use crate::components::quiet;
use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use gpui_kit::{
  component::{button::Button, h_flex, menu::PopupMenuItem, ActiveTheme as _, Icon, Sizable as _},
  prelude::*,
  *,
};
use ws_conversation::Status;

/// A git step the user picked in the footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitAction {
  /// Commit the conversation's changes to its branch without sending them.
  Commit,
  /// Commit and push. Without a branch of its own the work goes to the one that is checked out.
  CommitPush,
  /// Send the work of the conversation's branch to a branch the user names.
  PushTo,
  /// Bring the checked-out branch up to its remote.
  Pull,
  /// Create a branch from what is checked out and switch to it.
  NewBranch,
}

/// Where the next step of a conversation's work stands.
struct GitStep {
  /// Whether it can be taken now.
  ready: bool,
  /// Whether the pull request conflicts with its base, which has to be fixed before a merge.
  conflicted: bool,
}

impl Chat {
  /// What the header shows of them: the button of the menu, with the fix before it while there is a conflict.
  /// `None` with nothing checked out and nothing to approve: outside a repository there is no git step to take.
  pub(crate) fn render_footer_git(&self, cx: &mut Context<Self>) -> Option<Div> {
    if self.checked_out.is_none() && !self.conversation.approvable() {
      return None;
    }
    let step = self.git_step();
    let fix = self.can_fix_conflicts(&step).then(|| {
      quiet(Button::new("footer-fix-conflicts"), cx)
        .small()
        .cursor_pointer()
        .icon(Icon::empty().path("icons/triangle-alert.svg").text_color(cx.theme().warning))
        .label(tr("componentsFixConflicts"))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::FixConflicts)))
    });
    // The branch this conversation's work goes to, with its name one click from being changed. Outside a repository there is none,
    // whatever name was kept.
    let branch = self.checked_out.as_ref().and_then(|_| self.conversation.own_branch()).map(|name| {
      quiet(Button::new("footer-own-branch"), cx)
        .small()
        .cursor_pointer()
        .max_w_48()
        .icon(Icon::empty().path("icons/git-branch.svg"))
        .label(name.to_string())
        // The arrow of the buttons beside it, so that the row reads as one kind of control.
        .dropdown_caret(true)
        .tooltip(trf("summaryThreadsWorkGoes", &[&name]))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::RenameBranch)))
    });
    let menu = self.git_menu(&step, cx);
    Some(h_flex().items_center().children(branch).children(fix).child(menu))
  }

  /// Reads where the conversation's work stands.
  fn git_step(&self) -> GitStep {
    let conflicted = self.conflicted && self.conversation.board_status() == Status::PullRequest;
    // A merge that is known to fail is not offered; the fix is what helps.
    GitStep { ready: self.conversation.approvable() && !conflicted, conflicted }
  }

  /// The fix is handed to the assistant, so it has to wait while the assistant is busy.
  fn can_fix_conflicts(&self, step: &GitStep) -> bool {
    step.conflicted && !self.conversation.working && !self.conversation.pushing
  }

  /// The button that opens all the steps, with the menu right under it.
  fn git_menu(&self, step: &GitStep, cx: &mut Context<Self>) -> impl IntoElement + use<> {
    let chat = cx.entity().downgrade();
    // A commit needs changes of this conversation that are not on a branch yet, or solved issues it can still close without any,
    // and nothing else at work on them.
    let can_commit = (self.conversation.changed || self.has_closable_issues()) && !self.conversation.working && !self.conversation.pushing;
    let can_push = step.ready && self.conversation.board_status() == Status::Changed;
    // Any branch can receive what is committed, while nothing is changing it.
    let can_push_to = self.conversation.open_branch().is_some() && !self.conversation.working && !self.conversation.pushing;
    // Approving changed code opens the request too, so both lead there until the branch has one.
    let can_request = step.ready && self.conversation.open_branch().is_none_or(|branch| branch.pull_request.is_none());
    // Only a branch with a request can be merged; the item is left out until then.
    let request = self.conversation.open_branch().filter(|_| self.conversation.board_status() == Status::PullRequest);
    let can_merge = request.is_some_and(|branch| branch.pull_request.is_some()).then_some(step.ready);
    quiet(Button::new("footer-git"), cx)
      .small()
      .cursor_pointer()
      // Marked like the servers button beside it; the spinner of a push takes the icon's place.
      .icon(Icon::empty().path("icons/git-branch.svg"))
      .label(tr("commonGit"))
      .dropdown_caret(true)
      .loading(self.conversation.pushing)
      .native_dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
        let item = |label: &'static str, icon: &'static str, enabled: bool, event: fn() -> ChatEvent| {
          let chat = chat.clone();
          PopupMenuItem::new(label).icon(Icon::empty().path(icon)).disabled(!enabled).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |_, cx| cx.emit(event()));
          })
        };
        let menu = menu
          .label(tr("summaryGitActions"))
          .item(item(tr("summaryCommit"), "icons/git-commit-horizontal.svg", can_commit, || ChatEvent::Git(GitAction::Commit)))
          .item(item(tr("summaryPull"), "icons/cloud-download.svg", true, || ChatEvent::Git(GitAction::Pull)))
          .item(item(tr("commonCommitPush"), "icons/cloud-upload.svg", can_push, || ChatEvent::Git(GitAction::CommitPush)))
          .item(item(tr("summaryPushTo"), "icons/cloud-upload.svg", can_push_to, || ChatEvent::Git(GitAction::PushTo)))
          .item(item(tr("commonCreatePull"), "icons/git-pull-request-create.svg", can_request, || ChatEvent::Approve))
          .item(item(tr("commonCreateBranch"), "icons/git-branch.svg", true, || ChatEvent::Git(GitAction::NewBranch)));
        match can_merge {
          Some(ready) => menu.item(item(tr("commonMergePullRequest"), "icons/git-pull-request.svg", ready, || ChatEvent::Approve)),
          None => menu,
        }
      })
  }
}
