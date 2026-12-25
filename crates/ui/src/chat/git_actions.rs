//! The git actions of the thread details: the row that carries the work on to its next step, with the other steps in its menu,
//! and the row that fixes a pull request that conflicts with its base.

use super::{Chat, ChatEvent};
use crate::components::{approval_label, KeyboardStop as _};
use crate::menu::MenuButton as _;
use crate::strings::tr;
use crate::theme::colors;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::PopupMenuItem,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
  },
  prelude::*,
  *,
};
use ws_conversation::Status;

/// A git step the user picked in the thread details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitAction {
  /// Commit the conversation's changes to its branch without sending them.
  Commit,
  /// Send the work of the conversation's branch to a branch the user names.
  PushTo,
  /// Bring the checked-out branch up to its remote.
  Pull,
  /// Create a branch from what is checked out and switch to it.
  NewBranch,
}

impl Chat {
  /// The rows under the branch: the next step of the work with a menu of all the steps, and above it the way out of a conflict.
  pub(super) fn render_git_actions(&self, cx: &mut Context<Self>) -> Div {
    let palette = colors(cx);
    let status = self.conversation.board_status();
    let approvable = self.conversation.approvable();
    let conflicted = self.conflicted && status == Status::PullRequest;
    // A merge that is known to fail is not offered; the row above it is what helps.
    let ready = approvable && !conflicted;
    let request = self.conversation.open_branch().filter(|_| status == Status::PullRequest);
    // With nothing to approve the row still names the first step, greyed out, so that it does not come and go.
    let label = match request {
      Some(branch) if branch.pull_request.is_some() => tr("commonMergePullRequest"),
      _ => approval_label(&self.conversation, false),
    };
    let icon = match request {
      Some(_) => "icons/git-pull-request.svg",
      None => "icons/cloud-upload.svg",
    };

    // The fix is handed to the assistant, so it has to wait while the assistant is busy.
    let fix = (conflicted && !self.conversation.working && !self.conversation.pushing).then(|| {
      h_flex()
        .id("summary-fix-conflicts")
        .test_support()
        .keyboard_row(cx)
        .aria_label(tr("componentsFixConflicts"))
        .gap_2p5()
        .px_2()
        .py_0p5()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|row| row.bg(palette.hover))
        .child(Icon::empty().path("icons/triangle-alert.svg").size_4().text_color(cx.theme().warning))
        .child(tr("componentsFixConflicts"))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::FixConflicts)))
    });

    // It lines up with the rows above: the same space between icon and words, and both at the start. The button centers its
    // content and gives no way to change that, so an empty element after the label takes up the rest of the width.
    let main = Button::new("chat-approve")
      .ghost()
      .small()
      .flex_1()
      .cursor_pointer()
      .icon(Icon::empty().path(icon).size_4().mr_1p5())
      .label(label)
      .child(div().flex_1())
      .loading(self.conversation.pushing)
      .disabled(!ready)
      .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Approve)));

    let chat = cx.entity().downgrade();
    // A commit needs changes of this conversation that are not on a branch yet, and nothing else at work on them.
    let can_commit = self.conversation.changed && !self.conversation.working && !self.conversation.pushing && self.conversation.parent.is_none();
    let can_push = ready && status == Status::Changed;
    // Any branch can receive what is committed, while nothing is changing it.
    let can_push_to = self.conversation.open_branch().is_some() && !self.conversation.working && !self.conversation.pushing;
    // Approving changed code opens the request too, so both lead there until the branch has one.
    let can_request = ready && self.conversation.open_branch().is_none_or(|branch| branch.pull_request.is_none());
    let more = Button::new("summary-git-more")
      .ghost()
      .small()
      .icon(IconName::ChevronDown)
      .accessibility_label(tr("summaryGitActions"))
      .tooltip(tr("summaryGitActions"))
      .native_dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
        let item = |label: &'static str, icon: &'static str, enabled: bool, event: fn() -> ChatEvent| {
          let chat = chat.clone();
          PopupMenuItem::new(label).icon(Icon::empty().path(icon)).disabled(!enabled).on_click(move |_, _, cx| {
            let _ = chat.update(cx, |_, cx| cx.emit(event()));
          })
        };
        menu
          .label(tr("summaryGitActions"))
          .item(item(tr("summaryCommit"), "icons/git-commit-horizontal.svg", can_commit, || ChatEvent::Git(GitAction::Commit)))
          .item(item(tr("summaryPull"), "icons/cloud-download.svg", true, || ChatEvent::Git(GitAction::Pull)))
          .item(item(tr("commonCommitPush"), "icons/cloud-upload.svg", can_push, || ChatEvent::Approve))
          .item(item(tr("summaryPushTo"), "icons/cloud-upload.svg", can_push_to, || ChatEvent::Git(GitAction::PushTo)))
          .item(item(tr("commonCreatePull"), "icons/git-pull-request-create.svg", can_request, || ChatEvent::Approve))
          .item(item(tr("commonCreateBranch"), "icons/git-branch.svg", true, || ChatEvent::Git(GitAction::NewBranch)))
      });

    v_flex().children(fix).child(h_flex().w_full().gap_1().items_center().child(main).child(more))
  }
}
