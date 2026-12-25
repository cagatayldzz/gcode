//! The changes and the code shown inside the panel at the right, apart from those of the main area, and the list of what the
//! panel can open.

use super::browser_pane::surface_tab;
use super::side_panel::SideOwner;
use super::*;
use crate::components::{surface_column, Surface};
use crate::quick_open::{FileChosen, QuickOpen};
use crate::side_diff::{NotChanged, SideDiff};
use crate::strings::{tr, trf};

/// Which of the panel's own views was chosen. A shell or a page chosen after it takes its place on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SideView {
  Diff,
  Code,
}

/// The code view of one project: a read-only editor, so nothing typed here can be lost with the panel, and the file search over it.
pub(super) struct CodeView {
  editor: Entity<EditorPanel>,
  /// The search for a file, on screen while there is one.
  finder: Option<(Entity<QuickOpen>, Subscription)>,
  _watch: Subscription,
}

/// Whose panel a view is in, and the project it shows.
type ViewKey = (SideOwner, PathBuf);

/// The panels' own views, each kept per conversation and project like its shells.
#[derive(Default)]
pub(super) struct SideViews {
  /// Each diff view, with the subscriptions that carry its requests to the workspace.
  diffs: HashMap<ViewKey, (Entity<SideDiff>, [Subscription; 2])>,
  code: HashMap<ViewKey, CodeView>,
}

impl SideViews {
  /// Whether a panel has the tab of a view.
  fn has(&self, key: &ViewKey, view: SideView) -> bool {
    match view {
      SideView::Diff => self.diffs.contains_key(key),
      SideView::Code => self.code.contains_key(key),
    }
  }

  /// Releases the views of a project that was removed or moved.
  pub(super) fn forget(&mut self, root: &Path) {
    self.diffs.retain(|(_, project), _| project != root);
    self.code.retain(|(_, project), _| project != root);
  }

  /// Releases the views of a panel that is gone.
  pub(super) fn drop_owner(&mut self, owner: &SideOwner) {
    self.diffs.retain(|(other, _), _| other != owner);
    self.code.retain(|(other, _), _| other != owner);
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
      let diff = cx.new(|_| SideDiff::new(settings, root.clone(), open));
      let staging = cx.subscribe_in(&diff, window, |this, _, request: &crate::change_view::StageRequest, window, cx| {
        this.stage_change(request, window, cx);
      });
      // A file without changes, such as one that was committed since, is still worth reading.
      let project = root.clone();
      let unchanged = cx.subscribe_in(&diff, window, move |this, _, NotChanged(file): &NotChanged, window, cx| match file.is_file() {
        true => this.open_side_code_file(project.clone(), file.clone(), window, cx),
        false => window.push_notification(crate::failure(trf("commonNotAnyMore", &[&file.display()])), cx),
      });
      self.side_views.diffs.insert(key, (diff, [staging, unchanged]));
    }
    self.select_side_view(SideView::Diff, window, cx);
  }

  /// Opens the panel's diff with `file` (absolute) chosen.
  pub(super) fn show_side_change(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    self.open_side_diff(window, cx);
    let Some(key) = self.view_key(cx) else { return };
    if let Some((diff, _)) = self.side_views.diffs.get(&key) {
      diff.update(cx, |diff, cx| diff.show(file, cx));
    }
  }

  /// Brings the code view of the project in view into the panel; a new one starts with the file search.
  pub(super) fn open_side_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.side_root(window, cx) else { return };
    self.ensure_side_code(&root, window, cx);
    self.select_side_view(SideView::Code, window, cx);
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
    let Some(side) = self.side_mut(cx) else { return };
    (side.view, side.browser, side.shell) = (Some(view), None, None);
    // The keyboard does not stay with a shell that left the screen.
    self.focus_handle.focus(window, cx);
    let Some(key) = self.view_key(cx) else { return };
    match view {
      SideView::Diff => self.reload_side_diff(cx),
      SideView::Code => {
        if let Some((finder, _)) = self.side_views.code.get(&key).and_then(|code| code.finder.as_ref()) {
          let finder = finder.clone();
          window.defer(cx, move |window, cx| finder.update(cx, |finder, cx| finder.focus(window, cx)));
        }
      }
    }
    cx.notify();
  }

  /// Reads the changes again while the panel's diff is the view on screen.
  pub(super) fn reload_side_diff(&mut self, cx: &mut Context<Self>) {
    if self.side(cx).and_then(|side| side.view) != Some(SideView::Diff) {
      return;
    }
    let Some(key) = self.view_key(cx) else { return };
    if let Some((diff, _)) = self.side_views.diffs.get(&key) {
      // Beside a conversation of this project only its own files are listed, as its card counts them; else every change is.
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
    // With its last tab closed, the view goes back to the search.
    let project = root.to_path_buf();
    let watch = cx.observe_in(&editor, window, move |this, editor, window, cx| {
      let empty = !editor.read(cx).has_tabs();
      // Only the panel on screen can lose its last tab.
      let waits = this.view_key(cx).and_then(|key| this.side_views.code.get(&key)).is_some_and(|code| code.finder.is_none());
      if empty && waits {
        this.find_side_file(&project, window, cx);
      }
      cx.notify();
    });
    self.side_views.code.insert(key, CodeView { editor, finder: None, _watch: watch });
    self.find_side_file(root, window, cx);
  }

  /// Shows the file search in the code view.
  fn find_side_file(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
    let finder = cx.new(|cx| QuickOpen::new(root.to_path_buf(), Vec::new(), window, cx));
    let project = root.to_path_buf();
    let chosen = cx.subscribe_in(&finder, window, move |this, _, chosen: &FileChosen, window, cx| {
      this.open_side_code_file(project.clone(), chosen.0.clone(), window, cx);
    });
    let Some(owner) = self.side_owner(cx) else { return };
    let Some(code) = self.side_views.code.get_mut(&(owner, root.to_path_buf())) else { return };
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
        if let Some(side) = self.side_mut(cx) {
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
    }
    let other = if view == SideView::Diff { SideView::Code } else { SideView::Diff };
    let next = self.side_views.has(key, other).then_some(other);
    if let Some(side) = self.side_panels.get_mut(&key.0).filter(|side| side.view == Some(view)) {
      side.view = next;
    }
    self.focus_handle.focus(window, cx);
    cx.notify();
  }

  /// The tabs of the panel's views for the project in view. `active` is false while a shell or a page is on screen.
  pub(super) fn side_view_tabs(&self, active: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let Some(key) = self.view_key(cx) else { return Vec::new() };
    let shown = self.side(cx).and_then(|side| side.view);
    [
      (SideView::Diff, "side-diff", "icons/file-diff.svg", tr("commonDiff"), "side-diff-close"),
      (SideView::Code, "side-code", "icons/code-xml.svg", tr("commonCode"), "side-code-close"),
    ]
    .into_iter()
    .filter(|(view, ..)| self.side_views.has(&key, *view))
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
        .into_any_element()
    })
    .collect()
  }

  /// The view on screen when no shell or page is: `None` while the project has not opened the chosen one.
  pub(super) fn render_side_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let key = self.view_key(cx)?;
    match self.side(cx)?.view? {
      SideView::Diff => self.side_views.diffs.get(&key).map(|(diff, _)| diff.clone().into_any_element()),
      SideView::Code => self.side_views.code.get(&key).map(|code| self.render_side_code(key.1.clone(), code, cx)),
    }
  }

  /// The file search, or the open files with the button that brings the search back.
  fn render_side_code(&self, root: PathBuf, code: &CodeView, cx: &mut Context<Self>) -> AnyElement {
    if let Some((finder, _)) = &code.finder {
      return div().size_full().p_2().child(finder.clone()).into_any_element();
    }
    let palette = colors(cx);
    let find = Button::new("side-code-find")
      .ghost()
      .small()
      .icon(IconName::Search)
      .label(tr("sideViewsOpenFile"))
      .on_click(cx.listener(move |this, _, window, cx| this.find_side_file(&root, window, cx)));
    v_flex()
      .size_full()
      .child(h_flex().flex_none().px_2().py_1().border_b_1().border_color(palette.border).child(find))
      .child(div().flex_1().min_h_0().w_full().child(code.editor.clone()))
      .into_any_element()
  }

  /// What the empty panel offers, beside a running conversation or a new one.
  pub(super) fn side_picker(&self, cx: &mut Context<Self>) -> AnyElement {
    let (terminal, browser, diff, code) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());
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
    ];
    surface_column(surfaces, cx).into_any_element()
  }
}
