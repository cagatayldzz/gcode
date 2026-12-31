//! Project search actions, replacement workflow, and sidebar rendering.

use super::{SidebarTab, Workspace};
use crate::components::KeyboardStop as _;
use crate::strings::{tr, trf, trn};
use crate::{
  components::CenteredModal as _,
  theme::{colors, FONT_SIZE_SM},
  OpenSearchResults, SearchProject,
};
use gpui_kit::{
  base::Selectable as _,
  component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    label::Label,
    notification::Notification,
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
  },
  prelude::FluentBuilder as _,
  TestSupportExt as _, *,
};
use std::{
  ops::Range,
  path::{Path, PathBuf},
  rc::Rc,
  sync::Arc,
  time::Duration,
};
use ws_index::search as project_search;

/// Represents either a file heading or a match in the virtualized result list.
enum SearchListRow {
  File { first: usize, count: usize },
  Match { index: usize, heading: usize },
}

/// Draws the active file heading over the same virtualized viewport as its matches.
struct StickySearchFile {
  rows: Rc<Vec<SearchListRow>>,
  workspace: Entity<Workspace>,
}

// Use the list's live scroll geometry so wheel and scrollbar movement update the heading together.
impl UniformListDecoration for StickySearchFile {
  /// Pin the heading for the topmost match and let the next file heading push it out.
  fn compute(
    &self,
    visible: Range<usize>,
    _bounds: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    row_height: Pixels,
    _item_count: usize,
    _window: &mut Window,
    cx: &mut App,
  ) -> AnyElement {
    // Also pin a heading that is partially scrolled out if its group is expanded.
    let heading = match self.rows.get(visible.start) {
      Some(SearchListRow::Match { heading, .. }) => *heading,
      Some(SearchListRow::File { .. })
        if matches!(self.rows.get(visible.start + 1), Some(SearchListRow::Match { .. })) && -scroll_offset.y > row_height * visible.start =>
      {
        visible.start
      }
      _ => return div().into_any_element(),
    };
    let SearchListRow::File { first, count } = self.rows[heading] else {
      return div().into_any_element();
    };
    // Decoration coordinates start at the scrolled content origin; compensate before applying the push-off.
    let next_top = row_height * (heading + count + 1);
    let top = (-scroll_offset.y).min(next_top - row_height);
    let header = self.workspace.update(cx, |this, cx| this.render_search_file(first, count, true, cx));
    div().relative().w_full().child(div().absolute().top(top).left_0().right_0().child(header)).into_any_element()
  }
}

impl Workspace {
  /// Open the Search sidebar and give focus to its query controls.
  pub fn search_project(&mut self, _: &SearchProject, window: &mut Window, cx: &mut Context<Self>) {
    // The search input needs its sidebar even when the title-band toggle hid it.
    self.sidebar_visible = true;
    self.sidebar_tab = SidebarTab::Search;
    if self.full_area_open() {
      self.hide_terminal(window, cx);
    }
    self.ensure_project_search(window, cx);
    if self.projects.active.is_some() {
      self.search_state.read(cx).focus_handle(cx).focus(window, cx);
    }
    cx.notify();
  }

  /// Swaps the Explorer's file tree for the project search, or back, and puts the cursor in the search field.
  pub(super) fn toggle_explorer_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.explorer_search = !self.explorer_search;
    if self.explorer_search {
      self.ensure_project_search(window, cx);
      let field = self.search_state.clone();
      // Focus once the field is on screen.
      window.defer(cx, move |window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
    }
    cx.notify();
  }

  /// Create or attach the search controls for this workspace.
  pub(super) fn ensure_project_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.search_open {
      self.search_state = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonSearch")));
      self.search_include = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonEGRsSrc")));
      self.search_exclude = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonEGLockVendor")));
      self.search_replace = cx.new(|cx| InputState::new(window, cx).placeholder(tr("commonReplace")));
      self.search_subscriptions = [&self.search_state, &self.search_include, &self.search_exclude]
        .into_iter()
        .map(|input| {
          cx.subscribe_in(input, window, |this, input, event, window, cx| match event {
            InputEvent::Change => this.run_project_search(window, cx),
            InputEvent::PressEnter { .. } if *input == this.search_state => {
              if let Some(found) = this.search_results.iter().find(|found| !this.search_collapsed.contains(&found.path)).cloned() {
                this.open_search_result(&found, window, cx);
              }
            }
            _ => {}
          })
        })
        .collect();
      self.search_open = true;
    }
  }

  /// Run a search with the captured options and cancel any superseded request.
  fn run_project_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.search_epoch += 1;
    let epoch = self.search_epoch;
    self.search_task = None;
    self.stop_search();
    self.search_results.clear();
    self.search_scroll.scroll_to_item(0, ScrollStrategy::Top);
    self.search_collapsed.clear();
    self.search_occurrences = 0;
    self.search_files = 0;
    self.search_error = None;
    self.search_options.query = self.search_state.read(cx).value().to_string();
    self.search_options.include = self.search_include.read(cx).value().to_string();
    self.search_options.exclude = self.search_exclude.read(cx).value().to_string();
    let Some(root) = self.projects.active.clone().filter(|_| !self.search_options.query.is_empty()) else {
      cx.notify();
      return;
    };
    let options = self.search_options.clone();
    let index_dir = ws_storage::index_dir();
    let roots: Vec<PathBuf> = std::iter::once(root).chain(self.added_folders().iter().cloned()).collect();
    // The board raises the flag of a search this one replaces, so a slow old search stops reading files.
    let (job, cancelled) = self.jobs.start("search", "search");
    self.search_cancellation = Some(job);
    self.search_task = Some(cx.spawn_in(window, async move |this, cx| {
      cx.background_executor().timer(Duration::from_millis(200)).await;
      let work = cx.background_executor().spawn(async move {
        project_search::search_roots(&roots, &options, cancelled.as_atomic(), Some(&index_dir)).map_err(crate::search_words::search)
      });
      let result = work.await;
      let _ = this.update(cx, |this, cx| {
        if this.search_epoch != epoch {
          return;
        }
        if let Some(job) = this.search_cancellation.take() {
          this.jobs.finish(job, result.as_ref().map(|_| ()).map_err(Clone::clone));
        }
        match result {
          Ok(results) => {
            this.search_occurrences = results.occurrences;
            this.search_files = results.files;
            this.search_results = results.matches;
          }
          Err(message) => this.search_error = Some(message.into()),
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Open the current results as a read-only report in the editor.
  pub(super) fn open_search_results(&mut self, _: &OpenSearchResults, window: &mut Window, cx: &mut Context<Self>) {
    if self.sidebar_tab != SidebarTab::Search || self.search_results.is_empty() {
      return;
    }
    use std::fmt::Write as _;
    let mut text = format!("{}\n", self.search_status());
    for group in self.search_results.chunk_by(|left, right| left.path == right.path) {
      let path = self.shown_path(&group[0].path);
      let _ = writeln!(text, "\n{}", path.display());
      for found in group {
        let _ = writeln!(text, "  {}:{}  {}", found.line + 1, found.column + 1, found.preview);
      }
    }
    self.editor_panel.update(cx, |editor, cx| editor.show_search_report(&self.search_options.query, text, window, cx));
  }

  /// Compute a replacement preview before offering to apply it.
  fn prepare_search_replacement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|_| self.search_occurrences > 0 && self.replacement_task.is_none()) else { return };
    let options = self.search_options.clone();
    let replacement = self.search_replace.read(cx).value().to_string();
    let preserve_case = self.search_preserve_case;
    let index_dir = ws_storage::index_dir();
    let epoch = self.search_epoch;
    let roots = self.window_roots();
    // The plan is a search job too, so changing or closing the search stops it from reading further.
    let (job, cancelled) = self.jobs.start("search", "replacement-plan");
    let work = cx.background_executor().spawn(async move {
      project_search::replacement_plan_roots(&roots, &options, &replacement, preserve_case, Some(&index_dir), cancelled.as_atomic())
    });
    self.replacement_task = Some(cx.spawn_in(window, async move |this, cx| {
      let result = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.replacement_task = None;
        cx.notify();
        this.jobs.finish(job, result.as_ref().map(|_| ()).map_err(|error| crate::search_words::search(error.clone())));
        // A stopped plan is dropped without a word; whoever stopped it has moved on.
        if this.projects.active.as_ref() != Some(&root)
          || this.search_epoch != epoch
          || result.as_ref().err() == Some(&project_search::SearchError::Cancelled)
        {
          return;
        }
        let edits = match result {
          Ok(edits) if !edits.is_empty() => Arc::new(edits),
          Ok(_) => {
            window.push_notification(Notification::info(tr("searchReplacementLeave")), cx);
            return;
          }
          Err(error) => {
            window.push_notification(crate::failure(crate::search_words::search(error)), cx);
            return;
          }
        };
        let title: SharedString = trf("searchReplaceMatches", &[&edits.len(), &(if edits.len() == 1 { "" } else { "s" })]).into();
        let workspace = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
          let (workspace, root, edits) = (workspace.clone(), root.clone(), edits.clone());
          alert.centered_modal().title(title.clone()).description(tr("searchWritesReplacement")).confirm().ok_text(tr("searchReplaceAll")).on_ok(
            move |_, window, cx| {
              let _ = workspace.update(cx, |this, cx| this.apply_search_replacement(root.clone(), edits.clone(), window, cx));
              true
            },
          )
        });
      });
    }));
    cx.notify();
  }

  /// Apply the reviewed plan and synchronize any affected editor buffers.
  fn apply_search_replacement(
    &mut self,
    root: PathBuf,
    edits: Arc<Vec<(PathBuf, project_search::Replacement)>>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.projects.active.as_ref() != Some(&root) || self.replacement_task.is_some() || self.file_mutation_pending() {
      return;
    }
    if edits.iter().any(|(_, edit)| self.editor_for_path(&edit.path, cx).read(cx).is_dirty(&edit.path) || self.editor_saves.contains_key(&edit.path))
    {
      window.push_notification(crate::failure(tr("searchSaveAffected")), cx);
      return;
    }
    for panel in self.editor_panels() {
      panel.update(cx, |editor, cx| editor.lock_replacement_files(edits.iter().map(|(_, edit)| edit.path.clone()), cx));
    }
    let work = cx.background_executor().spawn({
      let edits = edits.clone();
      async move { edits.iter().map(|(root, edit)| project_search::apply_replacement(root, edit)).collect::<Vec<_>>() }
    });
    self.replacement_task = Some(cx.spawn_in(window, async move |this, cx| {
      let results = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.replacement_task = None;
        let mut written = 0;
        let mut first_error = None;
        for panel in this.editor_panels() {
          panel.update(cx, |editor, cx| editor.lock_replacement_files([], cx));
        }
        for ((_, edit), result) in edits.iter().zip(results) {
          match result {
            Ok(()) => {
              written += 1;
              this.editor_for_path(&edit.path, cx).update(cx, |editor, cx| {
                editor.update_replaced_text(&edit.path, &edit.updated, window, cx);
              });
            }
            Err(error) => {
              first_error.get_or_insert_with(|| trf("searchError", &[&edit.path.display(), &crate::search_words::apply(error)]));
            }
          }
        }
        if let Some(error) = first_error {
          window.push_notification(crate::failure(trf("searchUpdatedWritten", &[&written, &edits.len(), &error])), cx);
        } else {
          window.push_notification(Notification::info(trf("searchUpdatedWrittenFile", &[&written, &(if written == 1 { "" } else { "s" })])), cx);
        }
        if this.projects.active.as_ref() == Some(&root) && this.search_open {
          this.run_project_search(window, cx);
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Every file this window holds unsaved text of or is saving, which a paired phone must not write over.
  pub(crate) fn remote_unsaved(&self, cx: &App) -> Vec<PathBuf> {
    let open = self.editor_panels().flat_map(|panel| panel.read(cx).dirty_paths().collect::<Vec<_>>());
    open.chain(self.editor_saves.keys().cloned()).collect()
  }

  /// Leave the Search sidebar and restore the appropriate workspace view.
  pub(super) fn close_project_search(&mut self, cx: &mut Context<Self>) {
    self.search_open = false;
    self.search_subscriptions.clear();
    self.search_options = project_search::Options::default();
    self.search_occurrences = 0;
    self.search_files = 0;
    self.search_error = None;
    if self.sidebar_tab == SidebarTab::Search {
      self.sidebar_tab = SidebarTab::Explorer;
    }
    self.search_task = None;
    self.stop_search();
    self.search_results.clear();
    self.search_collapsed.clear();
    self.search_epoch += 1;
    cx.notify();
  }

  /// Open the matched file and select the original match in the editor.
  pub(super) fn open_search_result(&mut self, result: &project_search::Match, window: &mut Window, cx: &mut Context<Self>) {
    self.open_file(result.path.clone(), window, cx);
    self.editor_for_path(&result.path, cx).update(cx, |editor, cx| {
      editor.reveal_search_match(&result.path, result.line, result.column..result.end_column, window, cx);
    });
  }

  /// Choose the status shown for the current query and its results.
  fn search_status(&self) -> String {
    let count = self.search_occurrences;
    let files = self.search_files;
    if self.projects.active.is_none() {
      tr("searchOpenProject").into()
    } else if self.search_cancellation.is_some() {
      tr("commonSearching").into()
    } else if self.search_options.query.is_empty() {
      String::new()
    } else if count == 0 {
      tr("searchNoMatchesFound").into()
    } else {
      let limit = if self.search_results.len() < count { trf("searchShowing", &[&self.search_results.len()]) } else { String::new() };
      trf("searchResultsFiles", &[&trn(count, "searchResult", "searchResults"), &trn(files, "commonFile2", "commonFiles"), &limit])
    }
  }

  /// Render the search and replacement controls for the active project.
  pub(super) fn render_project_search(&self, cx: &mut Context<Self>) -> AnyElement {
    self.render_project_search_with(true, cx)
  }

  /// The three switches of the search field: match case, whole word and regular expression.
  pub(super) fn search_flags(&self, cx: &mut Context<Self>) -> Div {
    let option = |label, title, selected| Button::new(title).ghost().xsmall().label(label).tooltip(title).selected(selected);
    h_flex()
      .gap_0p5()
      .child(option("Aa", tr("searchMatchCase"), self.search_options.case_sensitive).on_click(cx.listener(|this, _, window, cx| {
        this.search_options.case_sensitive = !this.search_options.case_sensitive;
        this.run_project_search(window, cx);
      })))
      .child(option("ab", tr("searchMatchWholeWord"), self.search_options.whole_word).on_click(cx.listener(|this, _, window, cx| {
        this.search_options.whole_word = !this.search_options.whole_word;
        this.run_project_search(window, cx);
      })))
      .child(option(".*", tr("searchUseRegular"), self.search_options.regex).on_click(cx.listener(|this, _, window, cx| {
        this.search_options.regex = !this.search_options.regex;
        this.run_project_search(window, cx);
      })))
  }

  /// The search page. Without `controls` only what was found is drawn (the summary and the results): the Explorer has the search field
  /// over its tree and shows the results in place of the tree while the field has text.
  pub(super) fn render_project_search_with(&self, controls_shown: bool, cx: &mut Context<Self>) -> AnyElement {
    let theme = cx.theme().clone();
    let loading = self.search_cancellation.is_some();
    let status = self.search_error.as_ref().map_or_else(|| self.search_status(), ToString::to_string);
    let option = |label, title, selected| Button::new(title).ghost().xsmall().label(label).tooltip(title).selected(selected);
    let flags = self.search_flags(cx);
    let action = |id, icon, tooltip| Button::new(id).ghost().xsmall().icon(Icon::empty().path(icon)).tooltip(tooltip);
    let caption = |text| Label::new(text).text_xs().text_color(theme.muted_foreground);
    let replace = self.search_show_replace.then(|| {
      h_flex()
        .gap_1()
        .child(crate::components::soft_input(&self.search_replace, cx).w_full().disabled(self.projects.active.is_none()).suffix(
          option("AB", tr("searchPreserveCase"), self.search_preserve_case).on_click(cx.listener(|this, _, _, cx| {
            this.search_preserve_case = !this.search_preserve_case;
            cx.notify();
          })),
        ))
        .child(
          action("search-replace-all", "icons/replace-all.svg", tr("searchReplaceAllMatches"))
            .accessibility_label(tr("searchReplaceAllMatches"))
            .disabled(self.search_occurrences == 0 || loading || self.replacement_task.is_some())
            .loading(self.replacement_task.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.prepare_search_replacement(window, cx))),
        )
    });
    let fields = v_flex()
      .flex_1()
      .min_w_0()
      .gap_1p5()
      .child(crate::components::soft_input(&self.search_state, cx).w_full().disabled(self.projects.active.is_none()).suffix(flags))
      .children(replace)
      .child(caption(tr("searchFilesToInclude")))
      .child(crate::components::soft_input(&self.search_include, cx))
      .child(caption(tr("searchFilesToExclude")))
      .child(crate::components::soft_input(&self.search_exclude, cx));
    // The arrow beside the fields brings the replacement field.
    let controls = h_flex().flex_none().items_start().gap_1().pl_1().pr_3().py_2().child(
      Button::new("toggle-search-replace")
        .ghost()
        .xsmall()
        .mt_1()
        .icon(if self.search_show_replace { IconName::ChevronDown } else { IconName::ChevronRight })
        .accessibility_label(tr("searchToggleReplace"))
        .tooltip(tr("searchToggleReplace"))
        .on_click(cx.listener(|this, _, _, cx| {
          this.search_show_replace = !this.search_show_replace;
          cx.notify();
        })),
    );
    let controls = controls.child(fields);
    // What was found, with folding all files and clearing the search.
    let summary = (!status.is_empty()).then(|| {
      let folded = !self.search_collapsed.is_empty();
      h_flex()
        .flex_none()
        .gap_2()
        .px_3()
        .py_1()
        .items_center()
        .when(loading, |row| row.child(Spinner::new().small()))
        .child(div().flex_1().min_w_0().child(Label::new(status).text_size(FONT_SIZE_SM).text_color(if self.search_error.is_some() {
          theme.danger
        } else {
          theme.muted_foreground
        })))
        .when(!self.search_results.is_empty(), |row| {
          let icon = if folded { "icons/chevrons-up-down.svg" } else { "icons/chevrons-down-up.svg" };
          row.child(action("search-collapse", icon, tr("searchCollapseOrExpand")).on_click(cx.listener(|this, _, _, cx| {
            if this.search_collapsed.is_empty() {
              this.search_collapsed.extend(this.search_results.iter().map(|found| found.path.clone()));
            } else {
              this.search_collapsed.clear();
            }
            cx.notify();
          })))
        })
        .child(action("search-clear", "icons/x.svg", tr("searchClearSearch")).on_click(cx.listener(|this, _, window, cx| {
          this.search_state.update(cx, |input, cx| input.set_value("", window, cx));
          this.search_options.query.clear();
          this.run_project_search(window, cx);
        })))
    });
    v_flex()
      .id("project-search")
      .key_context("ProjectSearch")
      .flex_1()
      .min_h_0()
      .children(controls_shown.then_some(controls))
      .children(summary)
      .child(self.render_search_results(cx))
      .into_any_element()
  }

  /// Render the current result rows and their navigation controls.
  fn render_search_results(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let mut rows = Vec::new();
    let mut first = 0;
    for group in self.search_results.chunk_by(|left, right| left.path == right.path) {
      // Store the owning heading with each match for constant-time sticky heading lookup.
      let heading = rows.len();
      rows.push(SearchListRow::File { first, count: group.len() });
      if !self.search_collapsed.contains(&group[0].path) {
        rows.extend((first..first + group.len()).map(|index| SearchListRow::Match { index, heading }));
      }
      first += group.len();
    }
    // Leave the controls on the sidebar surface until there are rows to display.
    if rows.is_empty() {
      return div();
    }
    let rows = Rc::new(rows);
    let sticky = StickySearchFile { rows: rows.clone(), workspace: cx.entity() };
    let list = uniform_list(
      "project-search-results",
      rows.len(),
      cx.processor(move |this, range: Range<usize>, _, cx| {
        rows
          .get(range)
          .unwrap_or_default()
          .iter()
          .map(|row| match *row {
            SearchListRow::File { first, count } => this.render_search_file(first, count, false, cx),
            SearchListRow::Match { index, .. } => this.render_search_match(index, cx),
          })
          .collect::<Vec<_>>()
      }),
    )
    .with_decoration(sticky)
    .track_scroll(&self.search_scroll)
    .size_full();
    // Use History's scrollbar strip to keep the thumb clear of filenames and previews.
    div().flex_1().min_h_0().child(v_flex().size_full().child(crate::components::scrolling_row(list, &self.search_scroll, "search-scrollbar", cx)))
  }

  /// Build a collapsible result heading for a matching file.
  fn render_search_file(&self, first: usize, count: usize, pinned: bool, cx: &mut Context<Self>) -> AnyElement {
    let path = self.search_results[first].path.clone();
    let relative = self.shown_path(&path);
    let filename = SharedString::from(relative.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let folder = SharedString::from(relative.parent().unwrap_or_else(|| Path::new("")).display().to_string());
    let tooltip: SharedString = trf("commonText", &[&relative.display(), &trn(count, "searchMatch", "searchMatches")]).into();
    let collapsed = self.search_collapsed.contains(&path);
    let palette = colors(cx);
    // Fill the viewport and let the folder shrink first, keeping the disclosure control and count visible.
    let id_prefix = if pinned { "search-pinned-file" } else { "search-file" };
    h_flex()
      .px_2()
      .items_center()
      .cursor_pointer()
      .id(SharedString::from(format!("{id_prefix}-{}", path.display())))
      .w_full()
      .h_7()
      .gap_1p5()
      .bg(palette.rail)
      .hover(|row| row.bg(palette.hover))
      .child(Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall().flex_none())
      .child(crate::file_icons::render(&path, cx))
      .child(
        h_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          .child(Label::new(filename).min_w_0().font_weight(FontWeight::SEMIBOLD).truncate())
          .when(!folder.is_empty(), |title| {
            title.child(Label::new(folder).flex_1().min_w_0().text_xs().text_color(palette.text_secondary).truncate())
          }),
      )
      .child(div().flex_none().rounded_md().bg(palette.selected).px_2().text_xs().text_color(palette.text).child(count.to_string()))
      .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
      .test_support()
      .on_click(cx.listener(move |this, _, _, cx| {
        if !this.search_collapsed.remove(&path) {
          this.search_collapsed.insert(path.clone());
        }
        cx.notify();
      }))
      .into_any_element()
  }

  /// Build a row around the matched text and its cursor destination.
  fn render_search_match(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
    let found = self.search_results[index].clone();
    let palette = colors(cx);
    let preview = SharedString::from(found.preview.clone());
    let tooltip = preview.clone();
    // Fill the row and clip only the preview, leaving the line number at its end.
    h_flex()
      .id(SharedString::from(format!("search-match-{}-{}-{}", found.path.display(), found.line, found.column)))
      .keyboard_row(cx)
      .aria_label(preview.clone())
      .w_full()
      .h_7()
      .gap_2()
      .pl_8()
      .pr_3()
      .items_center()
      .cursor_pointer()
      .hover(|row| row.bg(palette.hover))
      .child(div().flex_1().min_w_0().truncate().child(StyledText::new(preview).with_highlights([(
        found.highlight.clone(),
        HighlightStyle { background_color: Some(cx.theme().primary.opacity(0.28)), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() },
      )])))
      .child(Label::new((found.line + 1).to_string()).flex_none().text_xs().text_color(palette.text_secondary))
      .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
      .test_support()
      .on_click(cx.listener(move |this, _, window, cx| this.open_search_result(&found, window, cx)))
      .into_any_element()
  }

  /// Stops the running search and replacement plan, if any, so they stop reading files and their answers are not shown.
  fn stop_search(&mut self) {
    self.search_cancellation = None;
    self.jobs.cancel_owner("search");
  }
}
