//! The stash, bisect and Git LFS dialogs. Each shows the repository's state and changes it only when one of its buttons is
//! pressed; Git runs off the interface thread and the window re-reads the repository afterwards.

use super::*;
use crate::strings::{tr, trf};
use crate::{
  components::{feedback, soft_input, Feedback},
  theme::FONT_SIZE_SM,
};
use ws_git::{Bisect, Lfs, Mark, StashEntry};

/// What a dialog's background work answered: the text to report on success, or what failed.
type Outcome = Result<Option<String>, String>;

/// Which repository tool a dialog is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
  Stash,
  Bisect,
  Lfs,
}

/// What was last read for a tool.
#[derive(Default)]
struct Read {
  stashes: Vec<StashEntry>,
  bisect: Option<Bisect>,
  lfs: Lfs,
}

/// The content of one repository dialog.
pub(crate) struct RepositoryTool {
  tool: Tool,
  root: PathBuf,
  workspace: WeakEntity<Workspace>,
  read: Read,
  /// The stash whose changes are shown.
  inspected: Option<(String, SharedString)>,
  /// The two commits of a new bisect, or the pattern LFS should track.
  first: Entity<InputState>,
  second: Entity<InputState>,
  busy: bool,
  notice: Option<(Feedback, SharedString)>,
  _task: Option<Task<()>>,
}

impl RepositoryTool {
  /// Open a tool for a repository and read its state.
  fn new(tool: Tool, root: PathBuf, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let placeholder =
      if tool == Tool::Lfs { tr("gitMaintenancePatternToTrackForExamplePsd") } else { tr("gitMaintenanceCommitWithTheProblemForExample") };
    let first = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let second = cx.new(|cx| InputState::new(window, cx).placeholder(tr("gitMaintenanceOlderCommitWithoutItATag")));
    let mut this = Self { tool, root, workspace, read: Read::default(), inspected: None, first, second, busy: false, notice: None, _task: None };
    this.run(|_| Ok(None), cx);
    this
  }

  /// Run a change in the background, then read the tool's state again, whether it worked or not.
  fn run(&mut self, change: impl FnOnce(&Path) -> Outcome + Send + 'static, cx: &mut Context<Self>) {
    if self.busy {
      return;
    }
    self.busy = true;
    let (tool, root) = (self.tool, self.root.clone());
    let work = cx.background_executor().spawn(async move {
      let outcome = change(&root);
      let read = match tool {
        Tool::Stash => ws_git::stashes(&root).map(|stashes| Read { stashes, ..Default::default() }),
        Tool::Bisect => ws_git::bisect_state(&root).map(|bisect| Read { bisect, ..Default::default() }),
        Tool::Lfs => ws_git::lfs(&root).map(|lfs| Read { lfs, ..Default::default() }),
      };
      (outcome, read)
    });
    self._task = Some(cx.spawn(async move |this, cx| {
      let (outcome, read) = work.await;
      let _ = this.update(cx, |this, cx| {
        this.busy = false;
        this.notice = match (outcome, &read) {
          (Err(error), _) => Some((Feedback::Error, error.into())),
          (Ok(_), Err(error)) => Some((Feedback::Error, error.clone().into())),
          (Ok(done), Ok(_)) => done.map(|text| (Feedback::Success, text.into())),
        };
        this.read = read.unwrap_or_default();
        let _ = this.workspace.update(cx, |workspace, cx| workspace.refresh_after_change(cx));
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Read what a stash holds and show it under the list.
  fn inspect(&mut self, id: String, cx: &mut Context<Self>) {
    let root = self.root.clone();
    let wanted = id.clone();
    let work = cx.background_executor().spawn(async move { ws_git::stash_patch(&root, &wanted) });
    self._task = Some(cx.spawn(async move |this, cx| {
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        match result {
          Ok(patch) => this.inspected = Some((id, patch.into())),
          Err(error) => this.notice = Some((Feedback::Error, error.into())),
        }
        cx.notify();
      });
    }));
  }

  /// Ask before a stash is removed for good.
  fn confirm_drop(&mut self, entry: StashEntry, window: &mut Window, cx: &mut Context<Self>) {
    let answer = window.prompt(
      PromptLevel::Warning,
      &trf("gitMaintenanceDrop", &[&entry.selector]),
      Some(&trf("gitMaintenanceAndTheChangesItHoldsAre", &[&entry.subject])),
      &[PromptButton::ok(tr("gitMaintenanceDrop2")), PromptButton::cancel(tr("commonKeep"))],
      cx,
    );
    cx.spawn(async move |this, cx| {
      if answer.await != Ok(0) {
        return;
      }
      let _ = this.update(cx, |this, cx| {
        this.inspected = None;
        this.run(move |root| ws_git::drop_stash(root, &entry.id).map(|()| Some(tr("gitMaintenanceTheStashWasDropped").into())), cx);
      });
    })
    .detach();
  }

  /// The stash entries with their actions, and the changes of the inspected one.
  fn render_stashes(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let rows = self.read.stashes.iter().map(|entry| {
      let when = time_ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(entry.time.max(0) as u64));
      let (inspect, apply, drop) = (entry.id.clone(), entry.id.clone(), entry.clone());
      h_flex()
        .gap_2()
        .py_1()
        .child(
          v_flex()
            .flex_1()
            .min_w_0()
            .child(Label::new(entry.subject.clone()).whitespace_nowrap().overflow_hidden().text_ellipsis())
            .child(Label::new(trf("gitMaintenanceWhen", &[&entry.selector, &when])).text_size(FONT_SIZE_SM).text_color(muted)),
        )
        .child(
          Button::new(SharedString::from(format!("stash-inspect-{}", entry.id)))
            .ghost()
            .small()
            .label(tr("gitMaintenanceInspect"))
            .on_click(cx.listener(move |this, _, _, cx| this.inspect(inspect.clone(), cx))),
        )
        .child(Button::new(SharedString::from(format!("stash-apply-{}", entry.id))).small().label(tr("commonApply")).disabled(self.busy).on_click(
          cx.listener(move |this, _, _, cx| {
            let id = apply.clone();
            this.run(move |root| ws_git::apply_stash(root, &id).map(|()| Some(tr("gitMaintenanceAppliedTheStashIsKeptUntil").into())), cx);
          }),
        ))
        .child(
          Button::new(SharedString::from(format!("stash-drop-{}", entry.id)))
            .ghost()
            .small()
            .label(tr("gitMaintenanceDropEllipsis"))
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, window, cx| this.confirm_drop(drop.clone(), window, cx))),
        )
    });
    v_flex()
      .gap_2()
      .child(v_flex().id("stash-list").max_h_64().overflow_y_scroll().children(rows))
      .when(self.read.stashes.is_empty() && !self.busy, |view| view.child(Label::new(tr("gitMaintenanceNothingIsStashed")).text_color(muted)))
      .children(self.inspected.as_ref().map(|(_, patch)| {
        div()
          .id("stash-patch")
          .max_h_64()
          .overflow_y_scroll()
          .p_2()
          .rounded_md()
          .border_1()
          .border_color(cx.theme().border)
          .font_family(cx.theme().mono_font_family.clone())
          .text_size(FONT_SIZE_SM)
          .child(patch.clone())
      }))
  }

  /// The running search with its verdict buttons, or the fields that start one.
  fn render_bisect(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let Some(bisect) = &self.read.bisect else {
      return v_flex()
        .gap_2()
        .child(Label::new(tr("gitMaintenanceBisectFindsTheCommitThatIntroduced")).text_color(muted))
        .child(soft_input(&self.first, cx))
        .child(soft_input(&self.second, cx))
        .child(h_flex().justify_end().child(
          Button::new("bisect-start").primary().small().label(tr("gitMaintenanceStart")).disabled(self.busy).on_click(cx.listener(
            |this, _, _, cx| {
              let bad = this.first.read(cx).value().to_string();
              let good = this.second.read(cx).value().to_string();
              let bad = if bad.trim().is_empty() { "HEAD".to_owned() } else { bad };
              this.run(move |root| ws_git::bisect_start(root, &bad, &good).map(|step| Some(step.message)), cx);
            },
          )),
        ));
    };
    let verdict = |id: &'static str, label: &'static str, mark: Mark, cx: &mut Context<Self>| {
      Button::new(id)
        .small()
        .label(label)
        .disabled(self.busy)
        .on_click(cx.listener(move |this, _, _, cx| this.run(move |root| ws_git::bisect_mark(root, mark).map(|step| Some(step.message)), cx)))
    };
    v_flex()
      .gap_2()
      .child(Label::new(tr("gitMaintenanceTesting")).text_color(muted))
      .child(Label::new(bisect.current.clone()).font_weight(FontWeight::SEMIBOLD))
      .child(
        h_flex()
          .gap_2()
          .child(verdict("bisect-bad", tr("gitMaintenanceHasTheProblem"), Mark::Bad, cx))
          .child(verdict("bisect-good", tr("gitMaintenanceWorks"), Mark::Good, cx))
          .child(verdict("bisect-skip", tr("gitMaintenanceCannotTest"), Mark::Skip, cx))
          .child(div().flex_1())
          .child(Button::new("bisect-reset").ghost().small().label(tr("gitMaintenanceStopAndGoBack")).disabled(self.busy).on_click(
            cx.listener(|this, _, _, cx| this.run(|root| ws_git::bisect_reset(root).map(|()| Some(tr("gitMaintenanceTheBisectEnded").into())), cx)),
          )),
      )
  }

  /// The tracked patterns and files, with download and track actions.
  fn render_lfs(&self, cx: &mut Context<Self>) -> Div {
    let muted = cx.theme().muted_foreground;
    let patterns =
      if self.read.lfs.patterns.is_empty() { tr("gitMaintenanceNoTrackedPatterns").to_owned() } else { self.read.lfs.patterns.join("  ") };
    let files = self.read.lfs.files.iter().map(|file| {
      h_flex().gap_2().child(Label::new(file.path.clone()).flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis()).child(
        Label::new(if file.downloaded { tr("gitMaintenanceDownloaded") } else { tr("gitMaintenancePointerOnly") })
          .text_size(FONT_SIZE_SM)
          .text_color(muted),
      )
    });
    v_flex()
      .gap_2()
      .child(Label::new(patterns).text_color(muted))
      .child(v_flex().id("lfs-files").max_h_64().overflow_y_scroll().children(files))
      .child(h_flex().gap_2().child(div().flex_1().child(soft_input(&self.first, cx))).child(
        Button::new("lfs-track").small().label(tr("gitMaintenanceTrack")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| {
          let pattern = this.first.read(cx).value().to_string();
          this.run(move |root| ws_git::lfs_track(root, &pattern).map(|()| Some(tr("gitMaintenanceTrackedCommitGitattributesToShareIt").into())), cx);
        })),
      ))
      .child(h_flex().justify_end().child(
        Button::new("lfs-pull").primary().small().label(tr("gitMaintenanceDownloadFiles")).disabled(self.busy).on_click(
          cx.listener(|this, _, _, cx| this.run(|root| ws_git::lfs_pull(root).map(|()| Some(tr("gitMaintenanceTheFilesWereDownloaded").into())), cx)),
        ),
      ))
  }
}

impl Render for RepositoryTool {
  /// The notice of the last action above the tool's content.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let body = match self.tool {
      Tool::Stash => self.render_stashes(cx),
      Tool::Bisect => self.render_bisect(cx),
      Tool::Lfs => self.render_lfs(cx),
    };
    v_flex()
      .gap_3()
      .children(self.notice.clone().map(|(kind, text)| feedback(kind, text, cx)))
      .when(self.busy, |view| view.child(feedback(Feedback::Loading, tr("gitMaintenanceWorking"), cx)))
      .child(body)
  }
}

impl Workspace {
  /// Open one of the repository dialogs for the active project.
  fn show_repository_tool(&mut self, tool: Tool, title: &'static str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|_| self.git.is_some()) else {
      window.push_notification(crate::failure(tr("commonOpenAGitProjectFirst")), cx);
      return;
    };
    let workspace = cx.entity().downgrade();
    let view = cx.new(|cx| RepositoryTool::new(tool, root, workspace, window, cx));
    window.open_dialog(cx, move |dialog, _, _| dialog.centered_modal().title(title).width(crate::components::MODAL_WIDE).p_5().child(view.clone()));
  }

  /// List every stash with its actions.
  pub(super) fn show_stashes(&mut self, _: &crate::ShowStashes, window: &mut Window, cx: &mut Context<Self>) {
    self.show_repository_tool(Tool::Stash, tr("gitMaintenanceStashes"), window, cx);
  }

  /// Start or continue a bisect.
  pub(super) fn show_bisect(&mut self, _: &crate::ShowBisect, window: &mut Window, cx: &mut Context<Self>) {
    self.show_repository_tool(Tool::Bisect, tr("commonBisect"), window, cx);
  }

  /// Show what Git LFS keeps.
  pub(super) fn show_lfs(&mut self, _: &crate::ShowLfs, window: &mut Window, cx: &mut Context<Self>) {
    self.show_repository_tool(Tool::Lfs, tr("gitMaintenanceGitLfs"), window, cx);
  }
}
