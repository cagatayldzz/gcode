//! The changes and the code shown inside the panel at the right, apart from those of the main area, and the list of what the
//! panel can open.

use super::beside::Beside;
use super::browser_pane::surface_tab;
use super::git_publish::CommittedPush;
use super::side_panel::SideOwner;
use super::*;
use crate::components::KeyboardStop as _;
use crate::components::{surface_column, Surface};
use crate::design_view::{DesignEvent, DesignView};
use crate::explorer;
use crate::menu::MenuOnRightClick as _;
use crate::quick_open::{FileChosen, QuickOpen};
use crate::side_diff::{CommitAsk, ShowPicture, SideDiff};
use crate::strings::{tr, trf, trn};
use std::collections::hash_map::Entry;

/// Which of the panel's own views was chosen. A shell or a page chosen after it takes its place on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SideView {
  Diff,
  Code,
  Design,
}

/// The code view of one project: its folder tree in the panel, and a read-only editor beside it for the files chosen there, so
/// nothing typed here can be lost with the panel.
pub(super) struct CodeView {
  editor: Entity<EditorPanel>,
  /// The search for a file, in place of the tree while it is on.
  finder: Option<(Entity<QuickOpen>, Subscription)>,
  /// The folders that are open in the tree, and the lines it shows.
  expanded: HashSet<PathBuf>,
  rows: Rc<Vec<explorer::Row>>,
  scroll: UniformListScrollHandle,
  /// The read of the lines that runs; a later one replaces it.
  reading: Option<Task<()>>,
  _watch: Subscription,
}

/// Whose panel a view is in, and the project it shows.
type ViewKey = (SideOwner, PathBuf);

/// The panels' own views, each kept per conversation and project like its shells.
#[derive(Default)]
pub(super) struct SideViews {
  /// Each diff view, with the subscriptions that carry its requests to the workspace.
  diffs: HashMap<ViewKey, (Entity<SideDiff>, [Subscription; 3])>,
  code: HashMap<ViewKey, CodeView>,
  /// Each design canvas, with what carries its requests to the workspace.
  designs: HashMap<ViewKey, (Entity<DesignView>, Subscription)>,
}

impl SideViews {
  /// Whether a panel has the tab of a view.
  fn has(&self, key: &ViewKey, view: SideView) -> bool {
    match view {
      SideView::Diff => self.diffs.contains_key(key),
      SideView::Code => self.code.contains_key(key),
      SideView::Design => self.designs.contains_key(key),
    }
  }

  /// Releases the views of a project that was removed or moved.
  pub(super) fn forget(&mut self, root: &Path) {
    self.diffs.retain(|(_, project), _| project != root);
    self.code.retain(|(_, project), _| project != root);
    self.designs.retain(|(_, project), _| project != root);
  }

  /// Releases the views of a panel that is gone.
  pub(super) fn drop_owner(&mut self, owner: &SideOwner) {
    self.diffs.retain(|(other, _), _| other != owner);
    self.code.retain(|(other, _), _| other != owner);
    self.designs.retain(|(other, _), _| other != owner);
  }

  /// Hands the views of one panel to another name. What listens to them finds them by the panel on screen.
  pub(super) fn move_owner(&mut self, from: &SideOwner, to: &SideOwner) {
    let diffs: Vec<ViewKey> = self.diffs.keys().filter(|(owner, _)| owner == from).cloned().collect();
    for key in diffs {
      if let Some(diff) = self.diffs.remove(&key) {
        self.diffs.insert((to.clone(), key.1), diff);
      }
    }
    let code: Vec<ViewKey> = self.code.keys().filter(|(owner, _)| owner == from).cloned().collect();
    for key in code {
      if let Some(view) = self.code.remove(&key) {
        self.code.insert((to.clone(), key.1), view);
      }
    }
    let designs: Vec<ViewKey> = self.designs.keys().filter(|(owner, _)| owner == from).cloned().collect();
    for key in designs {
      if let Some(view) = self.designs.remove(&key) {
        self.designs.insert((to.clone(), key.1), view);
      }
    }
  }
}

impl Workspace {
  /// The key of the views of the panel on screen.
  fn view_key(&self, cx: &App) -> Option<ViewKey> {
    Some((self.side_owner(cx)?, self.surface_project(cx)?))
  }

  /// Brings the changes of the project in view into the panel, read anew.
  pub(super) fn open_side_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.side_root(window, cx) else { return };
    let Some(key) = self.view_key(cx) else { return };
    if !self.side_views.diffs.contains_key(&key) {
      let (settings, workspace, project) = (self.settings.clone(), cx.entity().downgrade(), root.clone());
      // A file opened from a header opens in the panel's code view, not in the main area.
      let open: crate::side_diff::OpenFile = Rc::new(move |relative, window, cx| {
        let _ = workspace.update(cx, |this, cx| match Self::changed_file_path(&project, &relative) {
          Some(path) => this.open_side_code_file(project.clone(), path, window, cx),
          None => window.push_notification(crate::failure(tr("commonLocateFileFailed")), cx),
        });
      });
      let diff = cx.new(|cx| SideDiff::new(settings, root.clone(), open, window, cx));
      // The column of the chosen file is drawn by the window, which has to hear of a choice.
      let chosen = cx.observe(&diff, |_, _, cx| cx.notify());
      let commits = cx.subscribe_in(&diff, window, |this, diff, ask: &CommitAsk, window, cx| this.side_commit(diff.clone(), ask, window, cx));
      let pictures = cx.subscribe_in(&diff, window, |this, _, picture: &ShowPicture, window, cx| this.show_image(picture.0.clone(), window, cx));
      self.side_views.diffs.insert(key, (diff, [chosen, commits, pictures]));
    }
    self.select_side_view(SideView::Diff, window, cx);
  }

  /// Whether the changes are what the panel shows now: it is open, and no shell or page was chosen over them.
  pub(super) fn side_diff_shown(&self, cx: &App) -> bool {
    let main = self.side_page(cx).is_none() && self.shown_side_shell(cx).is_none() && self.side_main_view(cx) == Some(SideView::Diff);
    self.side_open(cx) && (main || self.beside(cx) == Some(Beside::View(SideView::Diff)))
  }

  /// The column of the file chosen in the panel's changes.
  fn side_diff_column(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (diff, _) = self.side_views.diffs.get(&self.view_key(cx)?)?;
    diff.clone().update(cx, |diff, cx| diff.render_file(cx))
  }

  /// The column at the right of the panel: the diff of the file chosen in the changes, or the files open from the tree.
  pub(super) fn side_file_column(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let side = self.side(cx)?;
    if !side.open {
      return None;
    }
    // The column belongs to the view the panel shows, else to the one in the second panel.
    let covered = self.side_page(cx).is_some() || self.shown_side_shell(cx).is_some();
    let beside = match self.beside(cx) {
      Some(Beside::View(view)) => Some(view),
      _ => None,
    };
    match self.side_main_view(cx).filter(|_| !covered).or(beside)? {
      SideView::Diff => return self.side_diff_column(cx),
      // The canvas has no files beside it.
      SideView::Design => return None,
      SideView::Code => {}
    }
    let code = self.side_views.code.get(&self.view_key(cx)?)?;
    if !code.editor.read(cx).has_tabs() {
      return None;
    }
    // The surrounding split draws the divider at the file column's left edge.
    Some(div().size_full().overflow_hidden().child(code.editor.clone()).into_any_element())
  }

  /// Writes a message for the commit box of the panel's changes, or commits and pushes what it asks for.
  fn side_commit(&mut self, diff: Entity<SideDiff>, ask: &CommitAsk, window: &mut Window, cx: &mut Context<Self>) {
    // What is pushed leaves the computer, so it is confirmed first.
    let CommitAsk::Commit { root, files, push: true, .. } = ask else { return self.run_side_commit(diff, ask, window, cx) };
    let branch = ws_git::checked_out_branch(root).unwrap_or_default();
    let title = SharedString::from(trf("branchesCommitPushWork", &[&branch]));
    let description = SharedString::from(trn(files.len(), "sideDiffPushOneFile", "sideDiffPushFiles"));
    let (workspace, ask) = (cx.entity(), ask.clone());
    window.open_alert_dialog(cx, move |alert, _, _| {
      let (workspace, diff, ask) = (workspace.clone(), diff.clone(), ask.clone());
      alert.centered_modal().title(title.clone()).description(description.clone()).confirm().ok_text(tr("commonCommitPush")).on_ok(
        move |_, window, cx| {
          workspace.update(cx, |this, cx| this.run_side_commit(diff.clone(), &ask, window, cx));
          true
        },
      )
    });
  }

  /// Does what the commit box asked for, off the interface thread.
  fn run_side_commit(&mut self, diff: Entity<SideDiff>, ask: &CommitAsk, window: &mut Window, cx: &mut Context<Self>) {
    if self.committing || self.discarding || self.stage_task.is_some() || self.merge_task.is_some() {
      return;
    }
    let (root, files, message, push) = match ask {
      CommitAsk::Generate { root, files } => (root.clone(), files.clone(), None, false),
      CommitAsk::Commit { root, files, message, push } => (root.clone(), files.clone(), Some(message.clone()), *push),
    };
    // The rule is the user's own, so a message they wrote is checked before any hook runs.
    let conventional = self.settings.read(cx).preferences.conventional_commits;
    if let Some(message) = message.as_ref().filter(|message| conventional && !message.is_empty()) {
      if let Err(error) = ws_git::check_conventional(message) {
        window.push_notification(crate::failure(error), cx);
        return;
      }
    }
    let (CommitAsk::Generate { root: project, .. } | CommitAsk::Commit { root: project, .. }) = &ask;
    let writer = super::work_branches::MessageWriter::new(self.commit_generator(project, cx));
    let store = super::commit_box::commit_key_store(cx);
    let generating = message.is_none();
    self.committing = true;
    diff.update(cx, |diff, cx| diff.set_busy(true, cx));
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let typed = message.unwrap_or_default();
        // With nothing typed the message is written from the changes.
        let (summary, description) = match typed.is_empty() {
          true => writer.write(&store, &ws_git::diff_files(&root, &files)?)?,
          false => (typed, String::new()),
        };
        if generating {
          return Ok::<_, String>((Some(summary), None));
        }
        let commit = ws_git::commit(&root, &files, &summary, &description)?;
        let place = (push && commit.warning.is_none()).then(|| ws_git::push_place(&root));
        Ok((None, Some((commit, place))))
      }
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.committing = false;
        diff.update(cx, |diff, cx| diff.set_busy(false, cx));
        match result {
          Ok((Some(written), _)) => diff.update(cx, |diff, cx| diff.set_message(written, window, cx)),
          Ok((None, done)) => {
            diff.update(cx, |diff, cx| diff.set_message(String::new(), window, cx));
            if let Some((commit, place)) = done {
              if let Some(warning) = commit.warning {
                window.push_notification(crate::failure(this.say_where(&root, warning)), cx);
              }
              if let Some(place) = place {
                let push = CommittedPush { root: root.clone(), place, commit: commit.id, open_pull_request: false };
                this.push_after_commit(push, window, cx);
              }
            }
          }
          Err(error) => window.push_notification(crate::failure(this.say_where(&root, error)), cx),
        }
        this.refresh_job_status(&root, cx);
        this.reload_side_diff(cx);
        this.check_bases(cx);
        cx.notify();
      });
    })
    .detach();
  }

  /// Brings the code view of the project in view into the panel; a new one starts with the project's folder tree.
  pub(super) fn open_side_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.side_root(window, cx) else { return };
    self.ensure_side_code(&root, window, cx);
    self.select_side_view(SideView::Code, window, cx);
  }

  /// Brings the design canvas of the project in view into the panel.
  pub(super) fn open_side_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.side_root(window, cx) else { return };
    let Some(key) = self.view_key(cx) else { return };
    if let Entry::Vacant(place) = self.side_views.designs.entry(key) {
      let design = cx.new(|cx| DesignView::new(root, window, cx));
      let heard = cx.subscribe_in(&design, window, |this, design, event: &DesignEvent, window, cx| this.design_heard(design, event, window, cx));
      place.insert((design, heard));
    }
    self.select_side_view(SideView::Design, window, cx);
  }

  /// The project the panel's views belong to, once the panel is open; says why when there is none.
  fn side_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<PathBuf> {
    let Some(root) = self.surface_project(cx) else {
      window.push_notification(Notification::info(tr("sideViewsChooseProject")), cx);
      return None;
    };
    self.open_side(cx).then_some(root)
  }

  /// Puts one of the panel's views on screen, over the shells, pages and devices.
  fn select_side_view(&mut self, view: SideView, window: &mut Window, cx: &mut Context<Self>) {
    // A view in the second panel is on screen already; the panel keeps what it shows.
    let beside = self.beside(cx) == Some(Beside::View(view));
    let Some(side) = self.side_mut(cx) else { return };
    if !beside {
      (side.view, side.browser, side.shell) = (Some(view), None, None);
    }
    // The keyboard does not stay with a shell that left the screen.
    self.focus_handle.focus(window, cx);
    let Some(key) = self.view_key(cx) else { return };
    match view {
      SideView::Diff => self.reload_side_diff(cx),
      SideView::Code => {
        // Files may have come and gone since the tree was last on screen.
        self.read_side_tree(key.clone(), cx);
        if let Some((finder, _)) = self.side_views.code.get(&key).and_then(|code| code.finder.as_ref()) {
          let finder = finder.clone();
          window.defer(cx, move |window, cx| finder.update(cx, |finder, cx| finder.focus(window, cx)));
        }
      }
      // The canvas takes the keyboard, so that its keys work at once.
      SideView::Design => {
        if let Some((design, _)) = self.side_views.designs.get(&key) {
          design.read(cx).focus_handle(cx).focus(window, cx);
        }
      }
    }
    cx.notify();
  }

  /// Reads the changes again while the panel's diff is the view on screen.
  pub(super) fn reload_side_diff(&mut self, cx: &mut Context<Self>) {
    if self.side(cx).and_then(|side| side.view) != Some(SideView::Diff) && self.beside(cx) != Some(Beside::View(SideView::Diff)) {
      return;
    }
    let Some(key) = self.view_key(cx) else { return };
    if let Some((diff, _)) = self.side_views.diffs.get(&key) {
      // Beside a conversation of this project only its own files are listed; else every change is.
      let own = self.shown_chat.as_ref().map(|chat| &chat.read(cx).conversation);
      let own = own.filter(|conversation| conversation.project == key.1);
      // Work that left the folder is read from its branch instead.
      let branch = own.and_then(|conversation| conversation.open_branch()).filter(|branch| branch.aside);
      let branch = branch.map(|branch| (branch.name.clone(), branch.base.clone()));
      let own = own.map(|conversation| conversation.own_files());
      diff.update(cx, |diff, cx| {
        diff.limit(own, branch);
        diff.reload(cx);
      });
    }
  }

  /// Creates the project's code view if it has none.
  fn ensure_side_code(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(owner) = self.side_owner(cx) else { return };
    let key = (owner, root.to_path_buf());
    if self.side_views.code.contains_key(&key) {
      return;
    }
    let editor = cx.new(|cx| EditorPanel::side_preview(window, cx));
    // The column of the files is drawn by the window, which has to hear when the first one opens and the last one closes.
    let watch = cx.observe(&editor, |_, _, cx| cx.notify());
    let view = CodeView {
      editor,
      finder: None,
      expanded: HashSet::new(),
      rows: Rc::default(),
      scroll: UniformListScrollHandle::new(),
      reading: None,
      _watch: watch,
    };
    self.side_views.code.insert(key.clone(), view);
    self.read_side_tree(key, cx);
  }

  /// Reads the lines of a panel's tree again, off the interface thread.
  fn read_side_tree(&mut self, key: ViewKey, cx: &mut Context<Self>) {
    let Some(code) = self.side_views.code.get_mut(&key) else { return };
    let (root, expanded) = (key.1.clone(), code.expanded.clone());
    let work = cx.background_executor().spawn(async move { explorer::rows(&root, &expanded) });
    code.reading = Some(cx.spawn(async move |this, cx| {
      let rows = work.await;
      let _ = this.update(cx, |this, cx| {
        // The panel may have been handed to another name meanwhile; its next look reads again.
        if let Some(code) = this.side_views.code.get_mut(&key) {
          code.rows = Rc::new(rows);
          cx.notify();
        }
      });
    }));
  }

  /// A click on a line of the tree: a folder opens or closes, a file opens in the column beside the panel.
  fn choose_side_entry(&mut self, root: PathBuf, path: PathBuf, is_dir: bool, window: &mut Window, cx: &mut Context<Self>) {
    if !is_dir {
      return self.open_side_code_file(root, path, window, cx);
    }
    let Some(owner) = self.side_owner(cx) else { return };
    let key = (owner, root);
    let Some(code) = self.side_views.code.get_mut(&key) else { return };
    if !code.expanded.remove(&path) {
      code.expanded.insert(path);
    }
    self.read_side_tree(key, cx);
  }

  /// Shows the file search in the code view, or goes back to the tree.
  fn find_side_file(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let Some(owner) = self.side_owner(cx) else { return };
    let key = (owner, root.to_path_buf());
    if self.side_views.code.get_mut(&key).is_some_and(|code| code.finder.take().is_some()) {
      return cx.notify();
    }
    let finder = cx.new(|cx| QuickOpen::new(root.to_path_buf(), Vec::new(), window, cx));
    let project = root.to_path_buf();
    let chosen = cx.subscribe_in(&finder, window, move |this, _, chosen: &FileChosen, window, cx| {
      this.open_side_code_file(project.clone(), chosen.0.clone(), window, cx);
    });
    let Some(code) = self.side_views.code.get_mut(&key) else { return };
    code.finder = Some((finder.clone(), chosen));
    window.defer(cx, move |window, cx| finder.update(cx, |finder, cx| finder.focus(window, cx)));
    cx.notify();
  }

  /// Opens a file in the panel's code view.
  fn open_side_code_file(&mut self, root: PathBuf, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.ensure_side_code(&root, window, cx);
    let Some(owner) = self.side_owner(cx) else { return };
    let key = (owner, root);
    let Some(editor) = self.side_views.code.get(&key).map(|code| code.editor.clone()) else { return };
    match editor.update(cx, |editor, cx| editor.open_file(path, window, cx)) {
      Ok(()) => {
        if let Some(code) = self.side_views.code.get_mut(&key) {
          code.finder = None;
        }
        let beside = self.beside(cx) == Some(Beside::View(SideView::Code));
        if let Some(side) = self.side_mut(cx).filter(|_| !beside) {
          (side.view, side.browser, side.shell) = (Some(SideView::Code), None, None);
        }
        let focus = editor.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
      }
      Err(error) => window.push_notification(crate::failure(error), cx),
    }
  }

  /// Closes one of the panel's views; the other one comes up if it is open.
  fn close_side_view(&mut self, key: &ViewKey, view: SideView, window: &mut Window, cx: &mut Context<Self>) {
    match view {
      SideView::Diff => drop(self.side_views.diffs.remove(key)),
      SideView::Code => drop(self.side_views.code.remove(key)),
      SideView::Design => drop(self.side_views.designs.remove(key)),
    }
    // Opened again, it starts in the panel.
    if let Some(side) = self.side_panels.get_mut(&key.0).filter(|side| side.beside == Some(Beside::View(view))) {
      side.beside = None;
    }
    let next = [SideView::Code, SideView::Diff, SideView::Design].into_iter().find(|other| *other != view && self.side_views.has(key, *other));
    if let Some(side) = self.side_panels.get_mut(&key.0).filter(|side| side.view == Some(view)) {
      side.view = next;
    }
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// The tabs of the panel's views for the project in view. `active` is false while a shell or a page is on screen.
  pub(super) fn side_view_tabs(&self, active: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let Some(key) = self.view_key(cx) else { return Vec::new() };
    let shown = self.side_main_view(cx);
    let beside = self.beside(cx);
    [
      (SideView::Diff, "side-diff", "icons/file-diff.svg", tr("commonDiff"), "side-diff-close"),
      (SideView::Code, "side-code", "icons/code-xml.svg", tr("commonCode"), "side-code-close"),
      (SideView::Design, "side-design", "icons/palette.svg", tr("commonDesign"), "side-design-close"),
    ]
    .into_iter()
    .filter(|(view, ..)| self.side_views.has(&key, *view) && beside != Some(Beside::View(*view)))
    .map(|(view, id, icon, title, close_id)| {
      let closed = key.clone();
      let close = Button::new(close_id).ghost().xsmall().icon(IconName::Close).accessibility_label(tr("sideViewsCloseTheView")).on_click(
        cx.listener(move |this, _, window, cx| {
          cx.stop_propagation();
          this.close_side_view(&closed, view, window, cx);
        }),
      );
      surface_tab(id, icon, title.into(), active && shown == Some(view), close, cx)
        .on_click(cx.listener(move |this, _, window, cx| this.select_side_view(view, window, cx)))
        .native_context_menu(self.beside_menu(Beside::View(view), cx), cx)
    })
    .collect()
  }

  /// The view on screen when no shell or page is: `None` while the project has not opened the chosen one.
  pub(super) fn render_side_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    self.render_side_view_of(self.side_main_view(cx)?, cx)
  }

  /// Whether the panel on screen has the tab of a view.
  pub(super) fn has_side_view(&self, view: SideView, cx: &App) -> bool {
    self.view_key(cx).is_some_and(|key| self.side_views.has(&key, view))
  }

  /// One view of the panel, wherever it is drawn.
  pub(super) fn render_side_view_of(&self, view: SideView, cx: &mut Context<Self>) -> Option<AnyElement> {
    let key = self.view_key(cx)?;
    match view {
      SideView::Diff => self.side_views.diffs.get(&key).map(|(diff, _)| diff.clone().into_any_element()),
      SideView::Code => self.side_views.code.get(&key).map(|code| self.render_side_code(key.1.clone(), code, cx)),
      SideView::Design => self.side_views.designs.get(&key).map(|(design, _)| design.clone().into_any_element()),
    }
  }

  /// The project's name with what can be done to the tree, and under it the tree or the file search.
  fn render_side_code(&self, root: PathBuf, code: &CodeView, cx: &mut Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let name = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let action = |id: &'static str, icon: &'static str, label: &'static str| {
      Button::new(id).ghost().small().size_7().rounded_md().icon(Icon::empty().path(icon).text_color(muted)).tooltip(label).accessibility_label(label)
    };
    let (searched, refreshed, collapsed) = (root.clone(), root.clone(), root.clone());
    let header = h_flex()
      .flex_none()
      .px_2()
      .py_1()
      .gap_0p5()
      .items_center()
      .child(div().flex_1().min_w_0().truncate().px_2().font_weight(FontWeight::SEMIBOLD).child(name))
      .child(
        action("side-code-find", "icons/search.svg", tr("panelsSearchFiles"))
          .selected(code.finder.is_some())
          .on_click(cx.listener(move |this, _, window, cx| this.find_side_file(&searched, window, cx))),
      )
      .child(action("side-code-refresh", crate::components::REFRESH_ICON, tr("commonRefresh")).on_click(cx.listener(move |this, _, _, cx| {
        if let Some(owner) = this.side_owner(cx) {
          this.read_side_tree((owner, refreshed.clone()), cx);
        }
      })))
      .child(action("side-code-collapse", "icons/square-minus.svg", tr("panelsCollapseFolders")).on_click(cx.listener(move |this, _, _, cx| {
        let Some(owner) = this.side_owner(cx) else { return };
        let key = (owner, collapsed.clone());
        if let Some(code) = this.side_views.code.get_mut(&key) {
          code.expanded.clear();
          this.read_side_tree(key, cx);
        }
      })));
    let body = match &code.finder {
      Some((finder, _)) => div().size_full().p_2().child(finder.clone()).into_any_element(),
      None => self.render_side_tree(root, code, cx),
    };
    v_flex().size_full().child(header).child(div().flex_1().min_h_0().w_full().child(body)).into_any_element()
  }

  /// The lines of the tree, of which only those in view are built, under the Kit's scrollbar.
  fn render_side_tree(&self, root: PathBuf, code: &CodeView, cx: &mut Context<Self>) -> AnyElement {
    let rows = code.rows.clone();
    let open = code.expanded.clone();
    let chosen = code.editor.read(cx).active_file().map(Path::to_path_buf);
    let marks = self.explorer_changed_folders();
    let list = uniform_list(
      "side-code-rows",
      rows.len(),
      cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
        let font_size = px(this.settings.read(cx).preferences.explorer_font_size as f32);
        let shown = rows.get(range).unwrap_or_default();
        shown
          .iter()
          .map(|row| {
            let selected = chosen.as_ref() == Some(&row.path);
            this.side_tree_row(&root, row, open.contains(&row.path), selected, &marks, font_size, cx)
          })
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&code.scroll)
    .size_full();
    crate::components::scrolling_row_in_mode(list, &code.scroll, "side-code-scrollbar", gpui_kit::component::scroll::ScrollbarMode::Scrolling, cx)
      .size_full()
      .into_any_element()
  }

  /// One line of the tree, marked like the Explorer's: what changed takes the color of its change.
  #[allow(clippy::too_many_arguments)]
  fn side_tree_row(
    &self,
    root: &Path,
    row: &explorer::Row,
    open: bool,
    selected: bool,
    changed_folders: &HashSet<PathBuf>,
    font_size: Pixels,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let palette = colors(cx);
    let muted = cx.theme().muted_foreground;
    let changed = self.file_status.get(&row.path).copied();
    let mark = match row.is_dir {
      true => changed_folders.contains(&row.path).then_some(palette.modified),
      false => changed.map(|kind| crate::components::kind_color(kind, &palette)),
    };
    let dim = if row.ignored { 0.55 } else { 1. };
    let (root, path, is_dir) = (root.to_path_buf(), row.path.clone(), row.is_dir);
    h_flex()
      .id(SharedString::from(format!("side-entry-{}", row.path.display())))
      .keyboard_row(cx)
      .aria_label(row.name.clone())
      .w_full()
      .min_h_6()
      .gap_1p5()
      .px_2()
      .py_0p5()
      .pl(INDENT * row.depth as f32 + rems(0.5))
      .items_center()
      .cursor_pointer()
      .when(selected, |line| line.bg(palette.explorer_selected))
      .when(!selected, |line| line.hover(|line| line.bg(palette.hover)))
      .child(div().size_4().flex_none().when(is_dir, |chevron| {
        chevron.child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_4().text_color(muted))
      }))
      .when(is_dir, |line| line.child(Icon::empty().path("icons/folder.svg").size_4().text_color(muted).opacity(dim)))
      .when(!is_dir, |line| line.child(crate::file_icons::render(&row.path, cx).opacity(dim)))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .text_size(font_size)
          .when(row.ignored, |name| name.text_color(palette.ignored))
          .when_some(mark, |name, color| name.text_color(color))
          .child(row.name.clone()),
      )
      .when_some(mark.filter(|_| is_dir), |line, color| line.child(div().size_1p5().flex_none().rounded_full().bg(color)))
      .when_some(changed.zip(mark).filter(|_| !is_dir), |line, (kind, color)| {
        line.child(div().flex_none().text_size(crate::theme::FONT_SIZE_SM).text_color(color).child(kind.mark()))
      })
      .on_click(cx.listener(move |this, _, window, cx| this.choose_side_entry(root.clone(), path.clone(), is_dir, window, cx)))
      .test_support()
      .into_any_element()
  }

  /// What the empty panel offers, beside a running conversation or a new one.
  pub(super) fn side_picker(&self, cx: &mut Context<Self>) -> AnyElement {
    let (terminal, browser, diff, code) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());
    let design = cx.entity();
    let surfaces = vec![
      Surface {
        id: "side-surface-terminal",
        title: "Terminal",
        about: tr("sideViewsShellBeside"),
        icon: "icons/terminal.svg",
        open: Box::new(move |window, cx| terminal.update(cx, |this, cx| this.open_side_shell(window, cx))),
      },
      Surface {
        id: "side-surface-browser",
        title: tr("commonBrowser"),
        about: tr("commonPageSuchLocal"),
        icon: "icons/globe.svg",
        open: Box::new(move |window, cx| browser.update(cx, |this, cx| this.open_browser_home(window, cx))),
      },
      Surface {
        id: "side-surface-device",
        title: tr("commonDevice"),
        about: tr("commonSimulatorOr"),
        icon: "icons/smartphone.svg",
        open: Box::new(|window, cx| window.dispatch_action(Box::new(crate::ShowSimulatorPane), cx)),
      },
      Surface {
        id: "side-surface-diff",
        title: tr("commonDiff"),
        about: tr("sideViewsChangesWorking"),
        icon: "icons/file-diff.svg",
        open: Box::new(move |window, cx| diff.update(cx, |this, cx| this.open_side_diff(window, cx))),
      },
      Surface {
        id: "side-surface-code",
        title: tr("commonCode"),
        about: tr("sideViewsReadFiles"),
        icon: "icons/code-xml.svg",
        open: Box::new(move |window, cx| code.update(cx, |this, cx| this.open_side_code(window, cx))),
      },
      Surface {
        id: "side-surface-design",
        title: tr("commonDesign"),
        about: tr("sideViewsDesignCanvas"),
        icon: "icons/palette.svg",
        open: Box::new(move |window, cx| design.update(cx, |this, cx| this.open_side_design(window, cx))),
      },
    ];
    surface_column(surfaces, cx).into_any_element()
  }
}
