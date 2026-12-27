//! Draws an editor group: the document, its previews and the facts about the file.

use super::preview_types::{ImagePreview, PreviewFormat};
use super::{is_markdown, EditorPanel};
use crate::markdown_safety;
use crate::preview_text::PreviewText;
use crate::strings::{tr, trf, trn};
use crate::structured_view::StructuredView;
use crate::syntax::language_for;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::text::{TextView, TextViewStyle},
  component::{
    button::{Button, ButtonVariants as _},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
    input::Editor,
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
  },
  *,
};
use std::{path::Path, path::PathBuf};

impl EditorPanel {
  /// How many errors and warnings the open files have, as a button that opens the list; nothing without any.
  pub(super) fn render_problem_count(&self) -> Option<Button> {
    // Only a trusted project has a language server, so only it has problems.
    let root = self.trusted_language_root.clone()?;
    let (mut errors, mut warnings) = (0, 0);
    for problem in self.problems_under(&root).into_iter().flat_map(|file| file.problems) {
      match problem.severity {
        ws_language::Severity::Error => errors += 1,
        ws_language::Severity::Warning => warnings += 1,
        ws_language::Severity::Info | ws_language::Severity::Hint => {}
      }
    }
    (errors + warnings > 0).then(|| {
      Button::new("file-problems")
        .ghost()
        .xsmall()
        .cursor_pointer()
        .icon(IconName::TriangleAlert)
        .label(trf("viewErrorsWarnings", &[&errors, &warnings]))
        .tooltip(trf("viewErrorsErrors", &[&errors, &warnings]))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::ToggleProblems), cx))
    })
  }

  /// The row under the file in front: the cursor, which opens *Go to Line*, and the problem count at the left; the number of lines,
  /// the encoding and the line endings at the right. `None` when the tab is not a text file.
  pub(super) fn render_file_facts(&self, cx: &mut Context<Self>) -> Option<Div> {
    let facts = self.file_facts(cx)?;
    let palette = crate::theme::colors(cx);
    let lines = trn(facts.lines, "viewCountLine", "viewCountLines");
    let endings = if facts.crlf { "CRLF" } else { "LF" };
    Some(
      gpui_kit::component::h_flex()
        .flex_none()
        .w_full()
        .h_7()
        .px_2()
        .gap_3()
        .items_center()
        .border_t_1()
        .border_color(palette.border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(
          Button::new("file-position")
            .ghost()
            .xsmall()
            .cursor_pointer()
            .label(trf("viewLnCol", &[&facts.line, &facts.column]))
            .tooltip(tr("viewGoToLine"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::GoToLine), cx)),
        )
        // Errors and warnings of the open files, only while there are some.
        .children(self.render_problem_count())
        .child(div().flex_1())
        .child(div().pr_1().child(format!("{lines} \u{b7} UTF-8 \u{b7} {endings}"))),
    )
  }

  /// The switch at the end of the path row that wraps the long lines of the file in front; `None` for a file without an editor.
  pub(super) fn render_wrap_switch(&self, path: &Path, cx: &mut Context<Self>) -> Option<Div> {
    let state = self.files.get(path)?.state.clone();
    let wrapped = is_markdown(path) != self.wrap_switched.contains(path);
    let path = path.to_path_buf();
    let button = Button::new("file-wrap")
      .ghost()
      .xsmall()
      .cursor_pointer()
      .label(tr("sideDiffWrap"))
      .when(wrapped, |button| button.bg(crate::theme::colors(cx).selected))
      .on_click(cx.listener(move |this, _, window, cx| {
        if !this.wrap_switched.remove(&path) {
          this.wrap_switched.insert(path.clone());
        }
        state.update(cx, |state, cx| state.set_soft_wrap(!wrapped, window, cx));
        cx.notify();
      }));
    Some(div().flex_none().pr_2().child(button))
  }

  /// The Markdown editor with the formatted text beside the source while the Preview switch is on. The switch itself goes on the breadcrumb row.
  /// `cached` is the text the last frame drew; it is kept only if this frame draws a preview.
  pub(super) fn with_markdown_preview(
    &mut self,
    path: PathBuf,
    source: AnyElement,
    mut cached: Option<PreviewText>,
    cx: &mut Context<Self>,
  ) -> (AnyElement, AnyElement) {
    let shown = self.markdown_preview.contains(&path);
    let preview = self.files.get(&path).filter(|_| shown).map(|file| {
      let text = file.state.read(cx).text();
      if text.len() > markdown_safety::PREVIEW_LIMIT {
        let note = tr("viewDocumentTooLarge");
        return Empty::new().size_full().header(EmptyHeader::new().title(EmptyTitle::new().child(note))).into_any_element();
      }
      // Copied only when the buffer changed: a redraw or a scroll hands the renderer the same string again.
      let text = PreviewText::read(&mut cached, text);
      let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
      let opened = self.markdown_previews_opened;
      TextView::markdown(SharedString::from(format!("markdown-preview-{}", path.display())), text)
        .selectable(true)
        .scrollable(true)
        .style(TextViewStyle::default().code_block(crate::components::code_block_room()))
        .code_block_actions(crate::components::code_block_actions)
        // Images come only from the document's own folder; anything else is left unresolved rather than fetched.
        .image_source(move |uri| markdown_safety::image_source(folder.clone(), uri.to_string(), opened))
        .on_link_click(|url, _, _, cx| {
          if markdown_safety::is_safe_link(url) {
            cx.open_url(url);
          }
        })
        .into_any_element()
    });
    self.markdown_text = cached;
    let toggle =
      Button::new("toggle-markdown-preview").ghost().small().label(if shown { tr("viewHidePreview") } else { tr("commonPreview") }).on_click(
        cx.listener(move |this, _, _, cx| {
          if !this.markdown_preview.remove(&path) {
            this.markdown_preview.insert(path.clone());
            this.markdown_previews_opened += 1;
          }
          cx.notify();
        }),
      );
    let body = div()
      .flex()
      .size_full()
      .min_h_0()
      .child(div().flex_1().min_w_0().h_full().child(source))
      .children(preview.map(|preview| div().flex_1().min_w_0().h_full().border_l_1().border_color(cx.theme().border).p_3().child(preview)))
      .into_any_element();
    (body, toggle.into_any_element())
  }

  /// The JSON, CSV or TSV editor with the tree or table beside the source while the view is on. The switch goes on the breadcrumb row.
  pub(super) fn with_structured_preview(
    &self,
    path: PathBuf,
    format: ws_index::structured::Format,
    source: AnyElement,
    cx: &mut Context<Self>,
  ) -> (AnyElement, AnyElement) {
    let view = self.structured_preview.get(&path).cloned();
    let name = if format == ws_index::structured::Format::Json { tr("viewTree") } else { tr("viewTable") };
    let label = if view.is_some() { trf("viewHideName", &[&name]) } else { name.to_string() };
    let toggle = Button::new("toggle-structured-preview").ghost().small().label(label).on_click(cx.listener(move |this, _, _, cx| {
      if this.structured_preview.remove(&path).is_none() {
        if let Some(state) = this.buffer_state(&path) {
          this.structured_preview.insert(path.clone(), cx.new(|cx| StructuredView::new(state, format, cx)));
        }
      }
      cx.notify();
    }));
    let body = gpui_kit::component::h_flex()
      .size_full()
      .min_h_0()
      .items_stretch()
      .child(div().flex_1().min_w_0().relative().child(source))
      .children(view.map(|view| div().flex_1().min_w_0().border_l_1().border_color(cx.theme().border).child(view)))
      .into_any_element();
    (body, toggle.into_any_element())
  }
}

/// The name of a file's language as the path row shows it.
pub(super) fn language_label(path: &Path) -> &'static str {
  if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("jsonc")) {
    return tr("viewJsonWithComments");
  }
  match language_for(path) {
    "rust" => "Rust",
    "rhai" => "Rhai",
    "toml" => "TOML",
    "json" => "JSON",
    "gitignore" => "Git Ignore",
    "dotenv" => "Environment",
    "log" => "Log",
    "dockerfile" => "Dockerfile",
    "markdown" => "Markdown",
    "typescript" => "TypeScript",
    "tsx" => "TypeScript JSX",
    "vue" => "Vue",
    "javascript" => "JavaScript",
    "html" => "HTML",
    "xml" => "XML",
    "css" => "CSS",
    "python" => "Python",
    "bash" => "Shell",
    "yaml" => "YAML",
    "swift" => "Swift",
    "kotlin" => "Kotlin",
    "go" => "Go",
    "c" => "C",
    "agda" => "Agda",
    "cpp" => "C++",
    "csharp" => "C#",
    "ejs" => "EJS",
    "erb" => "ERB",
    "haskell" => "Haskell",
    "java" => "Java",
    "jsdoc" => "JSDoc",
    "julia" => "Julia",
    "ocaml" | "ocaml_interface" => "OCaml",
    "php" => "PHP",
    "regex" => tr("viewRegularExpression"),
    "ruby" => "Ruby",
    "scala" => "Scala",
    "verilog" => "Verilog",
    "wgsl" => "WGSL",
    _ => tr("viewPlainText"),
  }
}

impl Render for EditorPanel {
  /// Arrange the tab strip and choose the current file, report, or preview body.
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    // The shown tab may belong to a file whose editor was dropped to save memory: read it after this frame.
    if let Some(path) = self.tabs.current().filter(|path| self.evicted.contains_key(*path)).cloned() {
      cx.defer_in(window, move |this, window, cx| this.restore_evicted(path, window, cx));
    }
    // Taken out so that every frame without a Markdown preview (closed, another tab, too large) releases the copy.
    let markdown_text = self.markdown_text.take();
    // The switch of a preview (Markdown, SVG, tree or table) sits at the end of the breadcrumb row, not on a row of its own.
    let mut toggle: Option<AnyElement> = None;
    let content = if let Some((_, editor)) = self.search_report.as_ref().filter(|_| self.report_active) {
      Editor::new(editor).readonly(true).appearance(false).bordered(false).size_full().into_any_element()
    } else {
      match self.tabs.current() {
        None if self.surfaces.is_some() => self.render_surfaces(cx).into_any_element(),
        None => Empty::new()
          .size_full()
          .header(
            EmptyHeader::new()
              .media(EmptyMedia::new().with_variant(EmptyMediaVariant::Icon).child(Icon::new(IconName::File)))
              .title(EmptyTitle::new().child(tr("viewNoFileOpen")))
              .description(EmptyDescription::new().child(tr("viewChooseFileExplorer"))),
          )
          .into_any_element(),
        Some(path) => {
          let show_source = self.svg_source.contains(path);
          let body = match self.images.get(path).filter(|_| !show_source) {
            Some(ImagePreview::Ready(image)) => {
              div().absolute().inset_4().child(img(image.clone()).size_full().min_w_0().min_h_0().object_fit(ObjectFit::Contain)).into_any_element()
            }
            Some(ImagePreview::Svg(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Model(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Hex(viewer)) => viewer.clone().into_any_element(),
            Some(ImagePreview::Loading { .. }) => {
              Empty::new().size_full().header(EmptyHeader::new().title(EmptyTitle::new().child(tr("viewLoadingPreview")))).into_any_element()
            }
            Some(ImagePreview::Failed(error)) => Empty::new()
              .size_full()
              .header(
                EmptyHeader::new()
                  .title(EmptyTitle::new().child(tr("viewPreviewUnavailable")))
                  .description(EmptyDescription::new().child(error.clone())),
              )
              .into_any_element(),
            None => self.files.get(path).map_or_else(
              || div().into_any_element(),
              |file| {
                let git_path = path.clone();
                div()
                  .flex()
                  .size_full()
                  .child(
                    div()
                      .flex_1()
                      .min_w_0()
                      .h_full()
                      .relative()
                      .cursor_text()
                      .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                          this.open_gutter_change(&git_path, event.position, window, cx);
                          this.toggle_breakpoint_at(&git_path, event.position, cx);
                          this.extend_selection_to_word(&git_path, event, cx);
                        }),
                      )
                      .child(
                        Editor::new(&file.state)
                          .readonly(self.read_only || self.git_operation.is_some() || self.replacement_files.contains(path))
                          .appearance(false)
                          .bordered(false)
                          .size_full(),
                      )
                      .when_some(self.search_reveal.filter(|(id, _)| *id == file.state.entity_id()), |container, request| {
                        let state = file.state.clone();
                        let panel = cx.entity().downgrade();
                        container.on_children_prepainted(move |_, window, cx| {
                          // Use the freshly laid-out caret so newly opened files, folds and wrapped rows use the actual viewport.
                          let Some(caret) = state.read(cx).prepaint_caret_geometry() else { return };
                          let delta = f64::from(f32::from(caret.input_bounds().center().y - caret.cursor_bounds().center().y));
                          let (state, panel) = (state.clone(), panel.clone());
                          window.defer(cx, move |_, cx| {
                            let _ = panel.update(cx, |panel, cx| {
                              if panel.search_reveal != Some(request) {
                                return;
                              }
                              panel.search_reveal = None;
                              if panel.active_file().and_then(|path| panel.files.get(path)).is_some_and(|file| file.state == state) {
                                state.update(cx, |state, cx| {
                                  if state.cursor() == request.1 {
                                    state.set_scroll_y_f64(state.scroll_y_f64() + delta, cx);
                                  }
                                });
                              }
                              cx.notify();
                            });
                          });
                        })
                      })
                      .children(file.find.as_ref().map(|(bar, _)| bar.clone())),
                  )
                  // Large-file mode: a big file gets no minimap (see `large_file`); the profile can hide it for every file.
                  .children((!self.minimap_hidden(cx) && crate::large_file::features_for(file.bytes as u64).minimap).then(|| file.minimap.clone()))
                  .into_any_element()
              },
            ),
          };
          if PreviewFormat::for_path(path) == Some(PreviewFormat::Svg) {
            let path = path.clone();
            toggle = Some(
              Button::new("toggle-svg-preview")
                .ghost()
                .small()
                .label(if show_source { tr("commonPreview") } else { tr("commonSource") })
                .on_click(cx.listener(move |this, _, window, cx| {
                  if this.svg_source.remove(&path) {
                    this.load_image(path.clone(), PreviewFormat::Svg, cx);
                    cx.notify();
                  } else {
                    this.show_svg_source(&path, window, cx);
                  }
                }))
                .into_any_element(),
            );
            div().relative().size_full().child(body).into_any_element()
          } else if is_markdown(path) && self.files.contains_key(path) {
            let (view, switch) = self.with_markdown_preview(path.clone(), body, markdown_text, cx);
            toggle = Some(switch);
            view
          } else if let Some(format) = ws_index::structured::Format::for_path(path).filter(|_| self.files.contains_key(path)) {
            let (view, switch) = self.with_structured_preview(path.clone(), format, body, cx);
            toggle = Some(switch);
            view
          } else {
            body
          }
        }
      }
    };
    let active_editor = self.active_file().and_then(|path| self.files.get(path)).map(|file| &file.state);
    let hidden = self.preview.clone().filter(|state| Some(state) != active_editor).or_else(|| self.warmup.clone());
    let breadcrumb = self.tabs.current().filter(|_| !self.report_active).cloned().map(|path| {
      let controls = self.review_controls(&path, cx);
      gpui_kit::component::h_flex()
        .items_center()
        // A line under the row, like the one the tabs draw above it.
        .border_b_1()
        .border_color(crate::theme::colors(cx).border)
        .child(div().flex_1().min_w_0().child(self.render_breadcrumb(&path, cx)))
        .children(toggle.take().map(|switch| div().flex_none().px_2().child(switch)))
        .children(controls)
        .children(self.render_wrap_switch(&path, cx))
    });
    let facts = if self.report_active { None } else { self.render_file_facts(cx) };
    let git_preview = self.active_file().map(Path::to_owned).and_then(|path| self.render_git_preview(&path, cx));
    let tabs = (!self.tabs_above && (self.empty_strip || !self.tabs.items.is_empty() || self.search_report.is_some())).then(|| self.render_tabs(cx));
    v_flex()
      .track_focus(&self.focus_handle)
      .key_context("EditorGroup")
      .on_action(cx.listener(Self::run_tab_action))
      .on_action(cx.listener(Self::close_all_editor_tabs))
      .on_action(cx.listener(Self::close_saved_editor_tabs))
      .on_action(cx.listener(Self::show_opened_editors))
      .on_action(cx.listener(Self::toggle_preview_editors))
      .relative()
      .size_full()
      .children(tabs)
      .children(breadcrumb)
      .children(git_preview)
      .child(div().relative().flex_1().min_h_0().child(content))
      .children(facts)
      .when_some(hidden, |this, state| {
        this.child(
          div()
            .id(("editor-preload", state.entity_id()))
            .absolute()
            .top_0()
            .left_0()
            .w(px(1.))
            .h(px(1.))
            .overflow_hidden()
            .opacity(0.)
            .child(Editor::new(&state)),
        )
      })
  }
}
