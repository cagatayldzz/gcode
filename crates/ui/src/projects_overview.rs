//! All projects at once: where each repository stands, and a text search through every one of them.

use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf};
use crate::{
  project_search::{self, Match},
  theme::{FONT_SIZE, FONT_SIZE_SM},
  workspace::Workspace,
};
use gpui_kit::{
  component::{
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
  },
  prelude::FluentBuilder as _,
  TestSupportExt as _, *,
};
use std::{
  path::PathBuf,
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
  },
};

/// The most matches the list shows of one project, so that one busy project does not push the others out of sight.
const MATCHES_PER_PROJECT: usize = 50;

/// One project of the list.
struct Row {
  path: PathBuf,
  name: SharedString,
  /// Branch and changes; `None` while it is read.
  status: Option<SharedString>,
}

/// What one project answered to the search.
struct Found {
  project: PathBuf,
  name: SharedString,
  occurrences: usize,
  matches: Vec<Match>,
}

/// The content of the dialog.
pub(crate) struct ProjectsOverview {
  rows: Vec<Row>,
  query: Entity<InputState>,
  found: Vec<Found>,
  /// The text that was searched for, once a search has finished.
  searched: Option<SharedString>,
  /// Stops the search that is running.
  cancel: Option<Arc<AtomicBool>>,
  workspace: WeakEntity<Workspace>,
  _status: Task<()>,
  _search: Option<Task<()>>,
  _enter: Subscription,
}

/// Branch, changed files and distance from the remote, in words.
fn describe(summary: &ws_git::Summary) -> String {
  let mut text = summary.branch.clone();
  match summary.changed() {
    _ if !summary.is_known() => text += tr("projectsOverviewChangesCouldNotBeRead"),
    0 => text += tr("projectsOverviewClean"),
    1 => text += tr("projectsOverview1ChangedFile"),
    count => text += &trf("projectsOverviewCountChangedFiles", &[&count]),
  }
  if let Some(sync) = &summary.sync {
    if !sync.upstream && sync.has_commits {
      text += tr("projectsOverviewNotPublished");
    }
    if sync.ahead > 0 {
      text += &trf("projectsOverviewToPush", &[&sync.ahead]);
    }
    if sync.behind > 0 {
      text += &trf("projectsOverviewToPull", &[&sync.behind]);
    }
  }
  text
}

impl ProjectsOverview {
  /// Lists `projects` (path and name) and reads where each stands, one after another off the interface thread.
  pub(crate) fn new(projects: Vec<(PathBuf, String)>, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("projectsOverviewSearchAllProjectsEnter")));
    let enter = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::PressEnter { .. }) {
        this.search(cx);
      }
    });
    let paths: Vec<PathBuf> = projects.iter().map(|(path, _)| path.clone()).collect();
    let status = cx.spawn(async move |this, cx| {
      for path in paths {
        let read = path.clone();
        let text = cx
          .background_executor()
          .spawn(async move { ws_git::summary(&read).map_or_else(|| tr("commonNotAGitRepository").into(), |summary| describe(&summary)) })
          .await;
        let shown = this.update(cx, |this, cx| {
          if let Some(row) = this.rows.iter_mut().find(|row| row.path == path) {
            row.status = Some(text.into());
            cx.notify();
          }
        });
        if shown.is_err() {
          break;
        }
      }
    });
    let rows = projects.into_iter().map(|(path, name)| Row { path, name: name.into(), status: None }).collect();
    Self { rows, query, found: Vec::new(), searched: None, cancel: None, workspace, _status: status, _search: None, _enter: enter }
  }

  /// Searches every project for the text of the field, stopping the search before.
  fn search(&mut self, cx: &mut Context<Self>) {
    if let Some(cancel) = self.cancel.take() {
      cancel.store(true, Ordering::Relaxed);
    }
    self.found.clear();
    self.searched = None;
    self._search = None;
    let query = self.query.read(cx).value().to_string();
    if query.is_empty() {
      cx.notify();
      return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    self.cancel = Some(cancel.clone());
    let projects: Vec<(PathBuf, SharedString)> = self.rows.iter().map(|row| (row.path.clone(), row.name.clone())).collect();
    self._search = Some(cx.spawn(async move |this, cx| {
      // Results arrive project by project, so the first ones do not wait for the last.
      for (project, name) in projects {
        let (root, cancelled) = (project.clone(), cancel.clone());
        let options = project_search::Options { query: query.clone(), ..Default::default() };
        let result =
          cx.background_executor().spawn(async move { project_search::search(&root, &options, &cancelled, Some(&ws_storage::index_dir())) }).await;
        // A missing folder or an unreadable project is left out; the others are still searched.
        let Ok(mut results) = result else { continue };
        if results.occurrences == 0 {
          continue;
        }
        results.matches.truncate(MATCHES_PER_PROJECT);
        let found = Found { project, name, occurrences: results.occurrences, matches: results.matches };
        if this.update(cx, |this, cx| this.add(found, cx)).is_err() {
          return;
        }
      }
      let _ = this.update(cx, |this, cx| {
        this.cancel = None;
        this.searched = Some(query.into());
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Shows the matches of one more project.
  fn add(&mut self, found: Found, cx: &mut Context<Self>) {
    self.found.push(found);
    cx.notify();
  }

  /// The row of a project; choosing it opens the project.
  fn project_row(&self, row: &Row, cx: &Context<Self>) -> AnyElement {
    let (path, workspace) = (row.path.clone(), self.workspace.clone());
    let hover = cx.theme().list_hover;
    h_flex()
      .id(SharedString::from(format!("overview-project-{}", row.path.display())))
      .test_support()
      .keyboard_row(cx)
      .aria_label(row.name.clone())
      .gap_3()
      .px_2()
      .py_1()
      .rounded_md()
      .cursor_pointer()
      .hover(move |row| row.bg(hover))
      .child(Label::new(row.name.clone()).flex_1().min_w_0().truncate())
      .child(
        Label::new(row.status.clone().unwrap_or_else(|| tr("commonReading").into())).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground),
      )
      .on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let _ = workspace.update(cx, |workspace, cx| workspace.open_from_overview(path.clone(), None, window, cx));
      })
      .into_any_element()
  }

  /// The matches of one project under its name; choosing one opens the project and the file at that line.
  fn found_rows(&self, found: &Found, cx: &Context<Self>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().list_hover;
    let mono = cx.theme().mono_font_family.clone();
    v_flex()
      .child(Label::new(format!("{} · {}", found.name, found.occurrences)).pt_2().font_weight(FontWeight::SEMIBOLD))
      .children(found.matches.iter().map(|found_match| {
        let (project, result, workspace) = (found.project.clone(), found_match.clone(), self.workspace.clone());
        let relative = found_match.path.strip_prefix(&found.project).unwrap_or(&found_match.path);
        h_flex()
          .id(SharedString::from(format!("overview-match-{}-{}-{}", found_match.path.display(), found_match.line, found_match.column)))
          .keyboard_row(cx)
          .aria_label(format!("{}:{}", relative.display(), found_match.line + 1))
          .gap_2()
          .px_2()
          .rounded_md()
          .cursor_pointer()
          .hover(move |row| row.bg(hover))
          .child(Label::new(format!("{}:{}", relative.display(), found_match.line + 1)).text_size(FONT_SIZE_SM).text_color(muted))
          .child(div().flex_1().min_w_0().font_family(mono.clone()).text_size(FONT_SIZE_SM).truncate().child(found_match.preview.clone()))
          .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            let _ = workspace.update(cx, |workspace, cx| workspace.open_from_overview(project.clone(), Some(&result), window, cx));
          })
      }))
      .into_any_element()
  }
}

impl Drop for ProjectsOverview {
  /// A search left running when the dialog closes is stopped.
  fn drop(&mut self) {
    if let Some(cancel) = &self.cancel {
      cancel.store(true, Ordering::Relaxed);
    }
  }
}

impl Render for ProjectsOverview {
  /// The search field, then what it found, then where each project stands.
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let nothing = self.searched.as_ref().filter(|_| self.found.is_empty()).map(|query| trf("projectsOverviewNothingMatchesQuery", &[&query]));
    v_flex().text_size(FONT_SIZE).gap_3().child(Input::new(&self.query).small()).child(
      v_flex()
        .max_h_96()
        .overflow_y_scrollbar()
        .when(self.cancel.is_some(), |list| {
          list.child(h_flex().gap_2().items_center().child(Spinner::new().small()).child(Label::new(tr("commonSearching")).text_color(muted)))
        })
        .children(nothing.map(|text| Label::new(text).text_color(muted)))
        .children(self.found.iter().map(|found| self.found_rows(found, cx)))
        .child(Label::new(tr("commonProjects")).pt_2().font_weight(FontWeight::SEMIBOLD))
        .children(self.rows.iter().map(|row| self.project_row(row, cx))),
    )
  }
}
