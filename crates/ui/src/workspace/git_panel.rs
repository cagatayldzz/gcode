//! The Git tab of the side panel: the branch with its actions, the choice between what is uncommitted and a comparison with another
//! branch, the changed files, the commit box; the comparison and the graph of commits are its other views.

use super::*;
use crate::menu::MenuButton as _;
use crate::strings::{tr, trf, trn};
use gpui_kit::component::menu::PopupMenuItem;

/// One row of the changed files: in the tree view a folder heads the files in it.
pub(super) enum ChangeRow<'a> {
  Folder(String),
  File(&'a ws_git::Change),
}

/// What follows a commit that succeeded.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterCommit {
  Stay,
  Push,
  PullRequest,
}

/// The next thing to do with a branch that has nothing to commit; the numbers are commits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NextStep {
  Publish,
  Pull(usize),
  Push(usize),
}

/// How old the line counts may get while the Git tab is shown.
pub(super) const LINE_COUNTS_INTERVAL: Duration = Duration::from_secs(3);

/// With more changed files than this the lines are not counted: reading every file would cost more than the numbers help.
pub(super) const LINE_COUNTS_LIMIT: usize = 500;

/// The filter field appears once there are more changed files than fit at a glance.
const FILTER_AFTER: usize = 10;

impl Workspace {
  /// The changed files that match the filter, as the list shows them: by path, or grouped under their folders.
  pub(super) fn change_rows(&self, query: &str) -> Vec<ChangeRow<'_>> {
    let Some(git) = self.git.as_ref() else { return Vec::new() };
    let mut files: Vec<&ws_git::Change> =
      git.changes.iter().filter(|change| query.is_empty() || change.path.to_string_lossy().to_lowercase().contains(query)).collect();
    if !self.git_tree {
      return files.into_iter().map(ChangeRow::File).collect();
    }
    files.sort_by_key(|change| (change.path.parent().map(Path::to_path_buf), change.path.file_name().map(|name| name.to_owned())));
    let mut rows = Vec::new();
    let mut folder = String::new();
    for change in files {
      let parent = change.path.parent().map(|parent| parent.display().to_string()).unwrap_or_default();
      if parent != folder {
        folder.clone_from(&parent);
        rows.push(ChangeRow::Folder(parent));
      }
      rows.push(ChangeRow::File(change));
    }
    rows
  }

  /// The message of the commit box as Git takes it: the first line is the summary, the rest the description.
  pub(super) fn commit_parts(&self, cx: &App) -> (String, String) {
    let message = self.commit_message.read(cx).value().to_string();
    let (summary, description) = message.split_once('\n').unwrap_or((&message, ""));
    (summary.trim().to_string(), description.trim().to_string())
  }

  /// Puts a summary and a description in the commit box, with the empty line between them that Git expects.
  pub(super) fn set_commit_message(&mut self, summary: &str, description: &str, window: &mut Window, cx: &mut Context<Self>) {
    let message = if description.trim().is_empty() { summary.to_string() } else { format!("{summary}\n\n{description}") };
    self.commit_message.update(cx, |input, cx| input.set_value(message, window, cx));
  }

  /// Counts the changed lines again when the Git tab is shown and what is known is old.
  pub(super) fn refresh_line_counts(&mut self, cx: &mut Context<Self>) {
    let shown = self.sidebar_visible && self.sidebar_tab == SidebarTab::Git;
    let few = self.git.as_ref().is_some_and(|git| git.changes.len() <= LINE_COUNTS_LIMIT);
    if !shown || !few || self.line_counts_read.is_some_and(|read| read.elapsed() < LINE_COUNTS_INTERVAL) {
      return;
    }
    let Some(root) = self.projects.active.clone() else { return };
    if !self.line_counts_gate.request(None) {
      return;
    }
    self.line_counts_read = Some(Instant::now());
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move { ws_git::line_counts(&root) }
    });
    cx.spawn(async move |this, cx| {
      let counts = work.await;
      let _ = this.update(cx, |this, cx| {
        let again = this.line_counts_gate.finish().is_some();
        if this.projects.active.as_ref() == Some(&root) && this.line_counts != counts {
          this.line_counts = counts;
          cx.notify();
        }
        // Something asked for counts while these were read, so what they were read from may have changed since.
        if again {
          this.line_counts_gate = Default::default();
          this.line_counts_read = None;
          this.refresh_line_counts(cx);
        }
      });
    })
    .detach();
  }

  /// Reads the commits for the graph when it is open and what it holds is not of this state of the repository.
  pub(super) fn ensure_graph(&mut self, cx: &mut Context<Self>) {
    if self.git_view == GitView::Graph && self.sidebar_tab == SidebarTab::Git && !self.history_is_current() {
      self.load_history(cx);
    }
  }

  /// The branch name, which opens the branch menu, then the sync button, the list and tree switch and the other actions.
  pub(super) fn render_git_header(&self, git: &Summary, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let switching = self.switching_branch.clone();
    let branch = SharedString::from(switching.clone().map_or_else(|| git.branch.clone(), |target| trf("gitPanelSwitchingTarget", &[&target])));
    let slot = self.branch_trigger_bounds.clone();
    let open = self.branch_menu_open;
    let trigger = Button::new("branch-trigger")
      .ghost()
      .small()
      .selected(open)
      .disabled(switching.is_some())
      .tooltip(tr("gitPanelCurrentBranch"))
      .child(
        h_flex()
          .min_w_0()
          .gap_1p5()
          .items_center()
          .child(Icon::empty().path("icons/git-branch.svg").size_4().text_color(muted))
          .child(Label::new(branch).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis())
          .child(Icon::empty().path("icons/chevron-down.svg").size_3p5().text_color(muted)),
      )
      .on_click(cx.listener(move |this, _, window, cx| this.set_branch_menu(!open, window, cx)));
    // The one button that keeps the branch in step with its remote: publish, pull, push or fetch, whichever it needs. While that
    // transfer runs the same button shows how far it is and stops it, so no second button appears beside it.
    let sync = git.sync.as_ref().filter(|_| git.operation == ws_git::Operation::Idle).map(|sync| {
      let (icon, title, count) = if !sync.upstream {
        ("icons/upload.svg", tr("gitPanelPublishBranch").to_string(), 0)
      } else if sync.behind > 0 {
        ("icons/arrow-down.svg", trf("gitPanelPull", &[&sync.remote]), sync.behind)
      } else if sync.ahead > 0 {
        ("icons/arrow-up.svg", trf("gitPanelPush", &[&sync.remote]), sync.ahead)
      } else {
        ("icons/rotate-cw.svg", trf("gitPanelFetch", &[&sync.remote]), 0)
      };
      // Counts that could not be refreshed are marked, so they are not read as current.
      let stale = self.remote_info_stale();
      let title = if stale { format!("{title} — {}", Self::stale_note()) } else { title };
      let work = self.remote_work_here();
      let cancel = work.map(|work| work.cancel.clone());
      let tooltip = match work {
        Some(work) => trf("gitPanelClickToCancel", &[&(work.progress.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))]),
        None => title,
      };
      // A ring around a cross: the ring is the progress git reports, and turns on its own until the first percentage arrives.
      let mark = match work {
        Some(work) => {
          let done = work.fraction.load(Ordering::Relaxed) as f32 / 10.;
          crate::components::ThinRing::new("sync-progress", done, done == 0., Icon::new(IconName::Close).size_2p5().text_color(muted))
            .into_any_element()
        }
        None if stale => {
          div().id("git-remote-stale").test_support().child(Icon::empty().path(icon).size_4().text_color(cx.theme().warning)).into_any_element()
        }
        None => Icon::empty().path(icon).size_4().text_color(muted).into_any_element(),
      };
      Button::new("sync-remote")
        .ghost()
        .small()
        // A running transfer keeps the button enabled: it is the way to stop it.
        .disabled(cancel.is_none() && (!sync.has_commits || !self.remote_sync_ready()))
        .when(cancel.is_some(), |button| button.accessibility_label(tr("gitPanelCancelTransfer")))
        .tooltip(tooltip)
        .child(h_flex().gap_1().items_center().child(mark).when(count > 0, |row| row.child(Label::new(count.to_string()).text_size(FONT_SIZE_SM))))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| match &cancel {
          // The second click of a double click on "Push" lands on the running transfer and must not stop it.
          Some(cancel) if event.click_count() < 2 => cancel.cancel(),
          Some(_) => {}
          None => this.sync_remote(window, cx),
        }))
    });
    let more = self.git_more_button(git, cx);
    // The branch, and the sync, layout and more buttons at its right.
    h_flex()
      .flex_none()
      .h_10()
      .px_2()
      .gap_1()
      .items_center()
      .child(div().min_w_0().child(trigger).on_children_prepainted(move |bounds, _, _| {
        if let Some(bounds) = bounds.first() {
          slot.set(*bounds)
        }
      }))
      .child(div().flex_1())
      .children(sync)
      .child(more)
  }

  /// The "⋯" menu: the remote actions, a pull request, the other views of the changes, and where the branch stands.
  fn git_more_button(&self, git: &Summary, cx: &mut Context<Self>) -> impl IntoElement {
    let workspace = cx.entity().downgrade();
    let sync = git.sync.clone().filter(|sync| sync.has_commits);
    let ready = self.remote_sync_ready();
    let stale = self.remote_info_stale();
    let hosted = self.hosted_remote(cx).is_some();
    let branch = git.branch.clone();
    let (changed, all_changes) = (git.changed(), self.all_changes_open);
    let busy = self.committing || self.discarding;
    Button::new("git-more").ghost().small().icon(IconName::Ellipsis).tooltip(tr("gitPanelMoreGitActions")).native_dropdown_menu_with_anchor(
      Anchor::TopRight,
      move |mut menu: crate::menu::Menu, _, _| {
        let item = |label: String, icon: &'static str, run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
          let workspace = workspace.clone();
          PopupMenuItem::new(label).icon(Icon::empty().path(icon)).on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |this, cx| run(this, window, cx));
          })
        };
        if let Some(sync) = &sync {
          let remote = &sync.remote;
          let publish = if sync.upstream { trf("gitPanelPushRemote", &[&remote]) } else { tr("gitPanelPublishBranch").to_string() };
          menu = menu.item(item(publish, "icons/arrow-up.svg", |this, window, cx| this.sync_remote(window, cx)).disabled(!ready));
          if sync.upstream {
            menu = menu
              .item(
                item(trf("gitPanelPullRemote", &[&remote]), "icons/arrow-down.svg", |this, window, cx| this.pull_remote(window, cx)).disabled(!ready),
              )
              .item(
                item(trf("gitPanelFetchRemote", &[&remote]), "icons/rotate-cw.svg", |this, window, cx| this.fetch_remote(window, cx))
                  .disabled(!ready),
              );
          }
        }
        if hosted {
          menu = menu.item(item(tr("commonCreatePull").into(), "icons/plus.svg", |this, window, cx| this.open_pull_request_form(window, cx)));
        }
        let all = if all_changes { tr("gitPanelCloseAll") } else { tr("gitPanelShowAllChanges") };
        menu = menu
          .separator()
          .item(
            item(all.into(), "icons/layout-list.svg", |_, window, cx| window.dispatch_action(Box::new(ToggleAllChanges), cx))
              .disabled(changed == 0 && !all_changes),
          )
          .item(
            item(tr("gitPanelDiscardAll").into(), "icons/trash.svg", |this, window, cx| {
              if let Some(git) = &this.git {
                let files = git.changes.iter().map(|change| change.path.clone()).collect();
                this.confirm_discard_changes(files, window, cx);
              }
            })
            .disabled(changed == 0 || busy),
          );
        if let Some(sync) = sync.as_ref().filter(|sync| sync.upstream) {
          menu = menu
            .separator()
            .item(PopupMenuItem::new(trf("gitPanelBranch", &[&branch, &sync.remote])).disabled(true))
            .item(PopupMenuItem::new(trf("gitPanelAheadBehind", &[&sync.ahead, &sync.behind])).disabled(true));
          // The counts above are from before a refresh that failed or a push whose result is unknown.
          if stale {
            menu = menu.item(PopupMenuItem::new(Self::stale_note()).disabled(true));
          }
        }
        menu
      },
    )
  }

  /// The buttons of a merge, rebase or cherry-pick that is waiting.
  fn render_git_operation(&self, git: &Summary, cx: &mut Context<Self>) -> Option<AnyElement> {
    let operation = git.operation;
    if operation == ws_git::Operation::Idle {
      return None;
    }
    let busy = self.merge_task.is_some();
    let button = |id: &'static str, label: &'static str| Button::new(id).small().disabled(busy).label(label);
    Some(
      h_flex()
        .flex_none()
        .flex_wrap()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .child(Label::new(trf("commonInProgress", &[&operation.label()])))
        .when(operation == ws_git::Operation::Merge || operation.can_resume(), |row| {
          let label = if operation == ws_git::Operation::Merge { tr("commonResolve") } else { tr("commonContinue") };
          row.child(
            button("continue-git-operation", label).on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ContinueGitOperation), cx)),
          )
        })
        .when(operation.can_resume(), |row| {
          row
            .child(
              button("skip-git-operation", tr("commonSkip")).on_click(|_, window, cx| window.dispatch_action(Box::new(crate::SkipGitOperation), cx)),
            )
            .child(
              button("abort-git-operation", tr("commonAbort"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::AbortGitOperation), cx)),
            )
        })
        .when(!operation.can_resume() && operation != ws_git::Operation::Merge, |row| {
          row.child(Label::new(tr("gitPanelFinishTerminal")).text_color(cx.theme().muted_foreground))
        })
        .into_any_element(),
    )
  }

  /// A running clone: what it is doing, its step, and how far it is.
  fn render_git_progress(&self, cx: &App) -> Option<AnyElement> {
    let step = |text: &Mutex<String>| text.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    // Only a clone takes room in the panel: a push, pull or fetch is told by a notification when it starts, and the toolbar's button shows
    // its step as a tooltip and stops it.
    let work = self.clone_work.as_ref().filter(|work| self.projects.active.as_ref() == Some(&work.root))?;
    let (title, detail, fraction) = (SharedString::from(tr("commonCloningRepository")), step(&work.progress), &work.fraction);
    let palette = colors(cx);
    let done = fraction.load(Ordering::Relaxed) as f32 / 1000.;
    Some(
      div()
        .relative()
        .flex_none()
        .overflow_hidden()
        .child(div().absolute().left_0().top_0().bottom_0().w(relative(done)).bg(cx.theme().primary.opacity(0.15)))
        .child(
          v_flex()
            .px_3()
            .py_1()
            .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
            .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(palette.text_secondary).overflow_hidden().text_ellipsis()),
        )
        .into_any_element(),
    )
  }

  /// The one thing to do next with the branch once nothing is left to commit.
  fn next_step(&self, git: &Summary) -> Option<NextStep> {
    let sync = git.sync.as_ref().filter(|sync| sync.has_commits && git.operation == ws_git::Operation::Idle)?;
    if !sync.upstream {
      Some(NextStep::Publish)
    } else if sync.behind > 0 {
      Some(NextStep::Pull(sync.behind))
    } else if sync.ahead > 0 {
      Some(NextStep::Push(sync.ahead))
    } else {
      None
    }
  }

  /// The one button that keeps a clean branch in step with its remote: publish, pull or push. A pull request is opened from the
  /// "⋯" menu only.
  fn render_next_step(&self, git: &Summary, cx: &mut Context<Self>) -> Option<AnyElement> {
    let step = self.next_step(git)?;
    let (icon, label) = match step {
      NextStep::Publish => ("icons/upload.svg", tr("gitPanelPublishBranch").to_string()),
      NextStep::Pull(count) => ("icons/arrow-down.svg", trn(count, "gitPanelPullCommit", "gitPanelPullCommits")),
      NextStep::Push(count) => ("icons/arrow-up.svg", trn(count, "gitPanelPushCommit", "gitPanelPushCommits")),
    };
    Some(
      Button::new("git-next-step")
        .primary()
        .w_full()
        .cursor_pointer()
        .icon(Icon::empty().path(icon))
        .label(label)
        // A commit that pushes is still at work when the status already shows its commit, so the button keeps its loader.
        .loading(self.committing || self.remote_work_here().is_some())
        .disabled(self.committing || !self.remote_sync_ready())
        .on_click(cx.listener(|this, _, window, cx| this.sync_remote(window, cx)))
        .into_any_element(),
    )
  }

  /// Under the changed files, at the bottom of the panel: the message and the one main button, which commits (and pushes, where
  /// there is a remote), with the other ways to commit behind its arrow. With nothing to commit it is the next step of the branch
  /// instead, and nothing when none is due.
  fn render_commit_box(&self, git: &Summary, cx: &mut Context<Self>) -> Option<AnyElement> {
    let palette = colors(cx);
    // The box keeps the Kit's regular sizes and even room around it: smaller ones read as squeezed against the window's corner.
    let area = v_flex().flex_none().p_3().gap_2().border_t_1().border_color(palette.border);
    if git.changed() == 0 {
      return self.render_next_step(git, cx).map(|button| area.child(button).into_any_element());
    }
    let chosen = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).count();
    let staged = git.changes.iter().filter(|change| change.staged).count();
    let partial = git.changes.iter().any(|change| change.staged && change.unstaged);
    let busy =
      self.stage_task.is_some() || self.committing || self.discarding || git.operation != ws_git::Operation::Idle || self.merge_task.is_some();
    // The message is the user's to write: nothing commits while the box is empty.
    let written = !self.commit_parts(cx).0.is_empty();
    let ready = chosen > 0 && !busy && written;
    let (can_push, can_request) = (git.sync.is_some(), git.sync.is_some() && self.hosted_remote(cx).is_some());
    let files = trn(chosen, "commonFile2", "commonFiles");
    let label = if can_push { trf("gitPanelCommitPush", &[&files]) } else { trf("gitPanelCommitFiles", &[&files]) };
    // Filled only while it can act (or is acting): a washed-out fill reads worse than a plain button, and the arrow beside it follows.
    let filled = ready || self.committing;
    // Unfilled, the button and its arrow take the line of the message box over them: the Kit's is darker, and fainter on a button
    // that is off, so the three did not match.
    let commit = Button::new("commit")
      .when(filled, |button| button.primary())
      .when(!filled, |button| button.border_color(palette.border))
      .flex_1()
      .cursor_pointer()
      .icon(IconName::Check)
      .label(label)
      .tooltip(if written { trf("gitPanelCommitFilesTo", &[&files, &git.branch]) } else { tr("gitPanelWriteCommit").to_string() })
      .loading(self.committing)
      .disabled(!ready)
      .on_click(cx.listener(move |this, _, window, cx| this.commit_then(if can_push { AfterCommit::Push } else { AfterCommit::Stay }, window, cx)));
    let workspace = cx.entity();
    let authors = self.recent_authors.clone();
    let undoable = git.status().1;
    let caret = Button::new("commit-split-more")
      .when(filled, |button| button.primary())
      .when(!filled, |button| button.border_color(palette.border))
      .dropdown_caret(true)
      .accessibility_label(tr("gitPanelOtherWays"))
      .tooltip(tr("gitPanelOtherWays"))
      // The arrow is at the bottom of the window, so its menu opens over it.
      .native_dropdown_menu_with_anchor(Anchor::BottomRight, move |menu: crate::menu::Menu, window, cx| {
        let item = |label: String, icon: &'static str, run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
          let workspace = workspace.clone();
          PopupMenuItem::new(label)
            .icon(Icon::empty().path(icon))
            .on_click(move |_, window, cx| workspace.update(cx, |this, cx| run(this, window, cx)))
        };
        let author_workspace = workspace.clone();
        let authors = authors.clone();
        menu
          .item(item(tr("gitPanelCommitOnly").into(), "icons/check.svg", |this, window, cx| this.commit_changes(window, cx)).disabled(!ready))
          .item(
            item(tr("gitPanelCommitPushCreate").into(), "icons/git-pull-request.svg", |this, window, cx| {
              this.commit_then(AfterCommit::PullRequest, window, cx)
            })
            .disabled(!ready || !can_request),
          )
          .when(partial, |menu| {
            menu.item(
              item(trf("gitPanelCommitStaged", &[&staged]), "icons/check.svg", |_, window, cx| {
                window.dispatch_action(Box::new(crate::CommitStagedChanges), cx)
              })
              .disabled(busy || !written),
            )
          })
          .separator()
          .item(item(tr("gitPanelAmendLast").into(), "icons/file-pen-line.svg", |this, window, cx| this.amend_commit(window, cx)).disabled(busy))
          .item(
            item(tr("gitPanelUndoLastCommit").into(), "icons/undo-2.svg", |this, window, cx| this.undo_last_commit(window, cx))
              .disabled(busy || !undoable),
          )
          .submenu(tr("gitPanelAddCoAuthor"), window, cx, move |submenu, _, _| {
            if authors.is_empty() {
              return submenu.item(PopupMenuItem::new(tr("gitPanelNoOtherAuthors")).disabled(true));
            }
            authors.clone().into_iter().fold(submenu, |submenu, (name, email)| {
              let (workspace, label) = (author_workspace.clone(), trf("commonNameEmail", &[&name, &email]));
              submenu.item(
                PopupMenuItem::new(label)
                  .on_click(move |_, window, cx| workspace.update(cx, |this, cx| this.add_co_author(&name, &email, window, cx))),
              )
            })
          })
      });
    Some(
      area
        .id("commit-box")
        .test_support()
        .child(
          div()
            .relative()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(palette.border)
            // One line until the message has more; the room on the right is the generator's.
            .child(gpui_kit::component::input::Textarea::new(&self.commit_message).appearance(false).pr_8())
            .children(self.commit_generate_control(chosen, cx)),
        )
        .child(h_flex().w_full().gap_1().child(commit).child(caret))
        .into_any_element(),
    )
  }

  /// The filter, then the heading of the files with the box that includes them all, and the rows.
  fn render_changed_files(&self, git: &Summary, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    if git.changed() == 0 && self.switching_branch.is_none() {
      let (icon, text) = match &git.status_error {
        Some(error) => (IconName::TriangleAlert, SharedString::from(error.clone())),
        None => (IconName::Check, SharedString::from(tr("gitPanelWorkingTree"))),
      };
      return v_flex()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap_2()
        .p_3()
        .child(Icon::new(icon).text_color(muted))
        .child(Label::new(text).font_weight(FontWeight::SEMIBOLD))
        .into_any_element();
    }
    let chosen = git.changes.iter().filter(|change| !self.excluded.contains(&change.path)).count();
    let title = match (git.changed(), git.status_error.is_some()) {
      (count, true) => trf("gitPanelCountChanged", &[&count]),
      (1, false) => tr("gitPanel1ChangedFile").to_string(),
      (count, false) => trf("gitPanelCountChangedFiles", &[&count]),
    };
    // Only the rows in view are built: a project can have thousands of changed files.
    let query = self.changes_filter.read(cx).value().trim().to_lowercase();
    let shown = self.change_rows(&query).len();
    let height = self.change_row_height(window.rem_size());
    // Keep rows visible during discard and commit so the current changes stay readable until status is refreshed.
    let waiting = self.switching_branch.is_some() || self.settling.is_some();
    let list = v_virtual_list(cx.entity(), "git-changes", self.change_sizes(shown, height), move |this, range, _, cx| {
      let query = this.changes_filter.read(cx).value().trim().to_lowercase();
      let all = this.change_rows(&query);
      let total = all.len();
      let first = range.start;
      // The rows are copied so that building them may borrow the workspace again.
      let rows: Vec<Result<ws_git::Change, String>> = all
        .get(range)
        .map(|rows| {
          rows
            .iter()
            .map(|row| match row {
              ChangeRow::File(change) => Ok((*change).clone()),
              ChangeRow::Folder(folder) => Err(folder.clone()),
            })
            .collect()
        })
        .unwrap_or_default();
      let width = this.changes_scroll.bounds().size.width;
      rows
        .into_iter()
        .enumerate()
        .map(|(offset, row)| match row {
          Ok(change) => this.change_row(&change, width, height, first + offset + 1 == total, cx).into_any_element(),
          Err(folder) => h_flex()
            .w(width)
            .h(height)
            .px_3()
            .gap_2()
            .items_center()
            .child(Icon::new(IconName::FolderOpen).size_4().text_color(cx.theme().muted_foreground))
            .child(Label::new(folder).text_size(FONT_SIZE_SM).overflow_hidden().whitespace_nowrap().text_ellipsis())
            .into_any_element(),
        })
        .collect()
    })
    .track_scroll(&self.changes_scroll);
    v_flex()
      .flex_1()
      .min_h_0()
      .when(git.changed() > FILTER_AFTER, |files| {
        // Drawn as the search of the conversations: no box of its own, set off by a line above and below.
        files.child(
          h_flex()
            .flex_none()
            .h_10()
            .px_3()
            .gap_1()
            .items_center()
            .border_y_1()
            .border_color(colors(cx).border)
            .child(Icon::new(IconName::Search).size_3p5().flex_none().text_color(cx.theme().muted_foreground))
            .child(div().flex_1().min_w_0().child(gpui_kit::component::input::Input::new(&self.changes_filter).appearance(false))),
        )
      })
      .child(
        // The select-all box at the left and the list or tree switch at the right, with a line under them that sets them off the files.
        h_flex()
          .id("changes-header")
          .flex_none()
          .h_8()
          .px_3()
          .items_center()
          .justify_between()
          .border_b_1()
          .border_color(colors(cx).border)
          .child(
            Checkbox::new("include-all-changes")
              // One step under the usual box, as the rows' are, so a long column of them stays quiet.
              .small()
              .label(title)
              .checked(chosen == git.changed())
              .indeterminate(chosen > 0 && chosen < git.changed())
              .on_click(cx.listener(|this, checked: &bool, _, cx| {
                if let Some(git) = &this.git {
                  for change in &git.changes {
                    if *checked {
                      this.excluded.remove(&change.path);
                    } else {
                      this.excluded.insert(change.path.clone());
                    }
                  }
                  cx.notify();
                }
              })),
          )
          .child(
            Button::new("changes-layout")
              .ghost()
              .small()
              .selected(self.git_tree)
              .icon(Icon::empty().path("icons/layout-list.svg").size_4())
              .tooltip(if self.git_tree { tr("gitPanelShowAsAList") } else { tr("gitPanelShowAsATree") })
              .on_click(cx.listener(|this, _, _, cx| {
                this.git_tree = !this.git_tree;
                cx.notify();
              })),
          ),
      )
      .child(
        div()
          .relative()
          .flex_1()
          .min_h_0()
          .key_context("ChangesList")
          // Tab reaches the list, so that the arrow keys work without a first click. The list draws no focus ring: the highlighted
          // row already shows where the arrow keys are.
          .track_focus(&self.changes_focus.clone().tab_index(0).tab_stop(true))
          .when(waiting, |area| area.child(crate::components::skeleton_list(8)))
          .when(!waiting, |area| {
            area.child(v_flex().size_full().child(crate::components::scrolling_row(list, &self.changes_scroll, "changes-scrollbar", cx)))
          }),
      )
      .into_any_element()
  }

  /// The graph of the branch's commits, which fills the tab.
  fn render_graph(&self, cx: &mut Context<Self>) -> AnyElement {
    let body = if self.history_loading {
      crate::components::skeleton_list(6)
    } else if let Some(error) = self.history_error.clone().filter(|_| self.history.is_empty()) {
      Label::new(error).px_3().text_color(cx.theme().muted_foreground).into_any_element()
    } else {
      self.graph_list(cx)
    };
    v_flex().flex_1().min_h_0().child(body).into_any_element()
  }

  /// The comparison with another branch: the branches to choose from, or the chosen one above the commits of both sides.
  fn render_branch_comparison(&self, cx: &mut Context<Self>) -> AnyElement {
    let body = match &self.compare {
      Some(view) if !self.compare_open => {
        v_flex().flex_1().min_h_0().gap_2().child(self.render_compare_target(view, cx)).child(self.render_compare(view, cx)).into_any_element()
      }
      _ => {
        let current = self.git.as_ref().map(|git| git.branch.clone()).unwrap_or_default();
        v_flex()
          .flex_1()
          .min_h_0()
          .child(self.render_compare_field(cx))
          // What choosing a row of the list does.
          .child(
            Label::new(trf("gitPanelCompareWith", &[&current]))
              .flex_none()
              .px_3()
              .pt_2()
              .text_size(FONT_SIZE_SM)
              .text_color(cx.theme().muted_foreground),
          )
          .child(v_flex().flex_1().min_h_0().child(self.render_compare_choices(cx)))
          .into_any_element()
      }
    };
    v_flex().flex_1().min_h_0().child(body).into_any_element()
  }

  /// The whole Git tab; `None` without a repository.
  pub(super) fn render_git(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    self.projects.active.as_ref()?;
    // A pending clone has no branch or summary yet: only its progress is shown.
    let Some(git) = self.git.as_ref() else {
      return self.render_git_progress(cx).map(|progress| v_flex().size_full().child(progress));
    };
    let view = self.git_view;
    let switch = h_flex()
      .id("git-view-header")
      .test_support()
      .flex_none()
      // Narrower sides than the rows below, so that three named tabs fit the sidebar at its narrowest.
      .px_2()
      .py_2()
      // The segmented control of the diff's Unified and Split, in the Kit's regular size: the small one read as squeezed here.
      // The names stay small, or the three would not fit the narrowest sidebar.
      .child(
        TabBar::new("git-view-switch")
          .segmented()
          // As wide as the row and never wider, so the track cannot run past the sidebar's edge.
          .flex_1()
          .min_w_0()
          .bg(crate::theme::raised(colors(cx).surface_alt, cx))
          .selected_index(match view {
            GitView::Changes => 0,
            GitView::History => 1,
            GitView::Graph => 2,
          })
          .on_click(cx.listener(|this, index: &usize, _, cx| {
            if *index == 0 {
              this.set_git_view(GitView::Changes, cx);
              this.ensure_graph(cx);
            } else if *index == 2 {
              // The commits are read when the view opens, not before.
              this.set_git_view(GitView::Graph, cx);
              this.ensure_graph(cx);
            } else {
              this.set_git_view(GitView::History, cx);
            }
          }))
          // Names only: with an icon on each tab the three did not fit the narrowest sidebar, above all in longer languages.
          .children([tr("commonChanges"), tr("gitPanelBranches"), tr("commonHistory")].map(|name| {
            // As wide as its name plus an equal share of the room left.
            Tab::new().cursor_pointer().flex_auto().aria_label(name).child(h_flex().justify_center().text_size(FONT_SIZE_SM).child(name))
          })),
      );
    let body = match view {
      GitView::Changes => {
        v_flex().flex_1().min_h_0().child(self.render_changed_files(git, window, cx)).children(self.render_commit_box(git, cx)).into_any_element()
      }
      GitView::History => self.render_branch_comparison(cx),
      GitView::Graph => self.render_graph(cx),
    };
    Some(
      v_flex()
        .size_full()
        // The branch name stays here; the buttons after it are in the title band once the sidebar's edge is known.
        .child(self.render_git_header(git, cx))
        .children(self.render_git_progress(cx))
        .children(self.render_git_operation(git, cx))
        // The three views are one segmented control under the header; the graph is no longer a row at the bottom.
        .child(switch)
        .child(body),
    )
  }
}
