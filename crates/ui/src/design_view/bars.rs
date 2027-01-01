//! The canvas with what lies on it, the row over it, the tools under it and the bar of the selection.

use super::*;
use crate::labels::time_ago;
use crate::menu::{Menu, MenuButton as _};
use gpui_kit::component::{
  button::{Button, ButtonVariants as _},
  color_picker::ColorPicker,
  h_flex,
  input::{Input, Textarea},
  menu::PopupMenuItem,
  Icon, Selectable as _, Sizable as _,
};
use pointer::Drag;

/// The number of versions the history menu lists.
const LISTED: usize = 30;

/// A small button with a picture only.
fn tool_button(id: &'static str, icon: &'static str, label: &'static str) -> Button {
  Button::new(id).ghost().small().icon(Icon::empty().path(icon)).tooltip(label).accessibility_label(label)
}

/// A bar that floats over the canvas and keeps the mouse to itself.
fn floating(cx: &App) -> Div {
  let theme = cx.theme();
  h_flex()
    .occlude()
    .flex_wrap()
    .justify_center()
    .gap_0p5()
    .p_1()
    .items_center()
    .rounded_lg()
    .border_1()
    .border_color(theme.border)
    .bg(theme.popover)
    .shadow_md()
}

/// The name a file has in the menu.
fn title(file: &Path) -> String {
  file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string()
}

impl DesignView {
  /// The row over the canvas: the design, its pages, and what can be done with it as a whole.
  pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
    let view = cx.entity().downgrade();
    let files = self.files.clone();
    let open = self.file.as_deref().map(branches::main_of);
    let name = open.as_deref().map(title).unwrap_or_else(|| tr("commonDesign").to_string());
    let chooser = view.clone();
    let file_menu = Button::new("design-file").ghost().small().label(name).dropdown_caret(true).native_dropdown_menu(move |mut menu: Menu, _, _| {
      for file in &files {
        let (view, chosen) = (chooser.clone(), file.clone());
        menu = menu.item(PopupMenuItem::new(title(file)).checked(Some(file) == open.as_ref()).on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.open(chosen.clone(), window, cx));
        }));
      }
      let view = chooser.clone();
      menu.separator().item(PopupMenuItem::new(tr("designNew")).on_click(move |_, window, cx| {
        let _ = view.update(cx, |this, cx| this.create(window, cx));
      }))
    });
    let pages = self.document.as_ref().map(Document::pages).unwrap_or_default();
    let current = self.page.clone();
    let page_name = pages.iter().find(|(id, _)| *id == current).map(|(_, name)| name.clone()).unwrap_or_default();
    let count = pages.len();
    let chooser = view.clone();
    let page_menu = Button::new("design-page").ghost().small().label(format!("{count}  {page_name}")).dropdown_caret(true).native_dropdown_menu(
      move |mut menu: Menu, _, _| {
        for (id, name) in &pages {
          let (view, chosen) = (chooser.clone(), id.clone());
          menu = menu.item(PopupMenuItem::new(name.clone()).checked(*id == current).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.turn_to(chosen.clone(), window, cx));
          }));
        }
        let view = chooser.clone();
        menu.separator().item(PopupMenuItem::new(tr("designNewPage")).on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| {
            this.select(None, window, cx);
            let mut added = String::new();
            this.edit(window, cx, |document, _| {
              added = document.add_page();
              None
            });
            this.turn_to(added, window, cx);
          });
        }))
      },
    );
    h_flex()
      .flex_none()
      .h_9()
      .px_2()
      .gap_1()
      .items_center()
      .border_b_1()
      .border_color(cx.theme().border)
      .child(file_menu)
      .when(self.document.is_some(), |row| row.child(self.branch_menu(cx)))
      .when(self.document.is_some(), |row| row.child(page_menu))
      .child(div().flex_1())
      .when(self.own_window, |row| {
        row
          .child(
            Button::new("design-fit")
              .ghost()
              .small()
              .label(tr("designFit"))
              .on_click(cx.listener(|this, _, window, cx| this.zoom_to_page(false, window, cx))),
          )
          .child(
            Button::new("design-fill")
              .ghost()
              .small()
              .label(tr("designFill"))
              .on_click(cx.listener(|this, _, window, cx| this.zoom_to_page(true, window, cx))),
          )
      })
      .when(self.document.is_some(), |row| row.child(self.history_menu(cx)).child(self.download_menu(cx)))
      .when(!self.own_window, |row| {
        row.child(
          tool_button("design-enlarge", "icons/maximize-2.svg", tr("designOpenWindow")).on_click(cx.listener(|this, _, _, cx| this.enlarge(cx))),
        )
      })
      .into_any_element()
  }

  /// The earlier versions of the design; choosing one brings it back.
  fn history_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let (history, file, failed) = (self.history.clone(), self.file.clone(), self.history_error.clone());
    tool_button("design-history", "icons/clock.svg", tr("commonHistory")).native_dropdown_menu(move |mut menu: Menu, _, _| {
      if let Some(failed) = &failed {
        menu = menu.item(PopupMenuItem::new(failed.clone()).disabled(true));
      }
      // Read when the menu opens, so that it has what was kept a moment ago and what a cleanup removed.
      let versions = file.as_deref().map(|file| history.versions(file)).unwrap_or_else(|| Ok(Vec::new()));
      let versions = match versions {
        Ok(versions) => versions,
        Err(error) => return menu.item(PopupMenuItem::new(trf("designVersionNotRead", &[&error])).disabled(true)),
      };
      if versions.is_empty() {
        return menu.item(PopupMenuItem::new(tr("designNoVersions")).disabled(true));
      }
      for version in versions.into_iter().take(LISTED) {
        let when = time_ago(std::time::UNIX_EPOCH + Duration::from_millis(version.saved_at as u64));
        let by = match version.change {
          DesignChange::Hand => tr("designByHand"),
          DesignChange::File => tr("designByFile"),
          DesignChange::Restored => tr("designByRestore"),
        };
        let view = view.clone();
        menu = menu.item(PopupMenuItem::new(format!("{when} · {by}")).on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.restore(version, window, cx));
        }));
      }
      menu
    })
  }

  /// What can be saved out of the design: a board as drawn, several things together, and each picture it carries.
  fn download_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    let images = self.document.as_ref().map(Document::images).unwrap_or_default();
    tool_button("design-export", "icons/download.svg", tr("designDownload")).native_dropdown_menu(move |mut menu: Menu, _, _| {
      let board = view.clone();
      menu = menu.item(PopupMenuItem::new(tr("designExport")).on_click(move |_, window, cx| {
        let _ = board.update(cx, |this, cx| this.export(window, cx));
      }));
      let (several, all) = (view.clone(), view.clone());
      menu = menu
        .item(PopupMenuItem::new(tr("designDownloadSeveral")).on_click(move |_, window, cx| {
          let _ = several.update(cx, |this, cx| this.choose_downloads(window, cx));
        }))
        .item(PopupMenuItem::new(tr("designDownloadAll")).on_click(move |_, window, cx| {
          let _ = all.update(cx, |this, cx| this.save_picks(this.every_board(), window, cx));
        }));
      if !images.is_empty() {
        menu = menu.separator();
      }
      for name in &images {
        let (view, chosen) = (view.clone(), name.clone());
        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
          let _ = view.update(cx, |this, cx| this.save_image(chosen.clone(), window, cx));
        }));
      }
      menu
    })
  }

  /// Shows another page.
  fn turn_to(&mut self, page: String, window: &mut Window, cx: &mut Context<Self>) {
    self.page = page;
    self.select(None, window, cx);
    self.fitted = false;
    self.fit_once();
    self.redraw(window, cx);
    cx.notify();
  }

  /// What is shown without a design to draw.
  pub(super) fn empty(&self, words: SharedString, cx: &mut Context<Self>) -> AnyElement {
    v_flex()
      .size_full()
      .p_4()
      .gap_3()
      .items_center()
      .justify_center()
      .child(div().text_center().text_color(cx.theme().muted_foreground).child(words))
      .child(
        Button::new("design-create").primary().small().label(tr("designNew")).on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
      )
      .into_any_element()
  }

  /// The boards of the page, what lies over them and the bars.
  pub(super) fn canvas(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let (muted, accent, paper) = (cx.theme().muted_foreground, cx.theme().primary, cx.theme().background);
    let (area, view) = (self.area.clone(), cx.entity().downgrade());
    // Learns where the canvas is; the view is told after the frame, since painting must not change it.
    let measure = canvas(
      |_, _, _| {},
      move |bounds, _, window, cx| {
        if area.get() != bounds {
          area.set(bounds);
          let view = view.clone();
          window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
              this.fit_once();
              this.redraw(window, cx);
              cx.notify();
            });
          });
        }
      },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let cursor = match self.tool {
      Tool::Hand => CursorStyle::OpenHand,
      Tool::Select => CursorStyle::Arrow,
      _ => CursorStyle::Crosshair,
    };
    let mut surface = div()
      .id("design-canvas")
      .test_support()
      .relative()
      .size_full()
      .overflow_hidden()
      .cursor(cursor)
      .child(measure)
      .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| this.press(event, window, cx)))
      .on_mouse_down(MouseButton::Middle, cx.listener(|this, event: &MouseDownEvent, window, cx| this.press(event, window, cx)))
      .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| this.pull(event, window, cx)))
      .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.release(window, cx)))
      .on_mouse_up(MouseButton::Middle, cx.listener(|this, _, window, cx| this.release(window, cx)))
      .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.release(window, cx)))
      .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| this.scroll(event, window, cx)))
      .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| this.zoom(1. + f64::from(event.delta), Some(event.position), window, cx)));
    for board in self.boards() {
      let Some(id) = board["id"].as_str() else { continue };
      let place = self.on_screen(frame(board));
      let label = board["title"].as_str().unwrap_or(id).to_string();
      let named = id.to_string();
      surface = surface
        .child(
          div()
            .id(SharedString::from(format!("design-title-{id}")))
            .absolute()
            .left(place.origin.x)
            .top(place.origin.y - px(20.))
            .max_w(place.size.width.max(px(40.)))
            .truncate()
            .text_xs()
            .text_color(muted)
            .child(label)
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.press_title(named.clone(), event, window, cx);
              }),
            ),
        )
        .child(
          div()
            .absolute()
            .left(place.origin.x)
            .top(place.origin.y)
            .w(place.size.width)
            .h(place.size.height)
            .bg(paper)
            .when_some(self.pictures.get(id), |paper, drawn| paper.child(img(drawn.image.clone()).size_full().object_fit(ObjectFit::Fill))),
        );
    }
    let notes = self.document.as_ref().and_then(|document| document.value["notes"].as_array());
    for note in notes.into_iter().flatten().filter(|note| note["page"] == self.page.as_str()) {
      let place = self.on_screen(frame(note));
      surface = surface.child(
        div()
          .absolute()
          .left(place.origin.x)
          .top(place.origin.y)
          .max_w_64()
          .text_sm()
          .text_color(muted)
          .child(note["text"].as_str().unwrap_or_default().to_string()),
      );
    }
    // The outlines of the boards marked for downloading.
    for board in self.boards().filter(|board| board["id"].as_str().is_some_and(|id| self.marked.contains(id))) {
      let place = self.on_screen(frame(board));
      surface = surface
        .child(div().absolute().left(place.origin.x).top(place.origin.y).w(place.size.width).h(place.size.height).border_2().border_color(accent));
    }
    // The outline of the selection, with its corners.
    if let Some((target, place)) = self.selection.as_ref().and_then(|target| Some((target, self.place_of(target)?))) {
      let place = self.on_screen(place);
      surface = surface
        .child(div().absolute().left(place.origin.x).top(place.origin.y).w(place.size.width).h(place.size.height).border_2().border_color(accent));
      // A turned node and a free line are moved, not sized.
      let sizable = self.document.as_ref().is_some_and(|document| {
        let turned = |node: &Value| node["rotate"].as_f64().is_some_and(|angle| angle != 0.);
        !target.path.is_empty() && document.turn(target) == 0. && document.get(target).is_some_and(|node| !turned(node) && node["type"] != "path")
      });
      if sizable {
        for (number, (left, top)) in [(true, true), (false, true), (true, false), (false, false)].into_iter().enumerate() {
          let x = if left { place.origin.x } else { place.origin.x + place.size.width };
          let y = if top { place.origin.y } else { place.origin.y + place.size.height };
          surface = surface.child(
            div()
              .id(("design-corner", number))
              .absolute()
              .left(x - px(5.))
              .top(y - px(5.))
              .size(px(10.))
              .bg(paper)
              .border_1()
              .border_color(accent)
              .cursor(if left == top { CursorStyle::ResizeUpLeftDownRight } else { CursorStyle::ResizeUpRightDownLeft })
              .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                  cx.stop_propagation();
                  this.press_corner(left, top, event, cx);
                }),
              ),
          );
        }
      }
    }
    // What is being drawn, before it is let go.
    match &self.drag {
      Some(Drag::Span { from, to }) => {
        let place = self.on_screen(Frame { x: from.0.min(to.0), y: from.1.min(to.1), w: (from.0 - to.0).abs(), h: (from.1 - to.1).abs() });
        surface = surface
          .child(div().absolute().left(place.origin.x).top(place.origin.y).w(place.size.width).h(place.size.height).border_1().border_color(accent));
      }
      Some(Drag::Line { points, .. }) => {
        for &(x, y) in points {
          let place = self.on_screen(Frame { x, y, w: 0., h: 0. });
          surface =
            surface.child(div().absolute().left(place.origin.x - px(1.5)).top(place.origin.y - px(1.5)).size(px(3.)).rounded_full().bg(accent));
        }
      }
      _ => {}
    }
    let mut stack = div().relative().size_full().child(surface);
    if self.selection.is_some() {
      stack = stack.child(h_flex().absolute().top_2().left_0().right_0().px_2().justify_center().child(self.selection_bar(cx)));
    }
    // What can be done with the marked boards lies where the bar of the selection would.
    if !self.marked.is_empty() {
      stack = stack.child(h_flex().absolute().top_2().left_0().right_0().px_2().justify_center().child(self.marked_bar(cx)));
    }
    let mut bottom = v_flex().absolute().bottom_2().left_0().right_0().px_2().gap_1p5().items_center();
    if let Some(writing) = &self.writing {
      bottom = bottom.child(floating(cx).w_full().max_w_96().child(Textarea::new(&writing.input).w_full()));
    }
    if self.selection.is_some() {
      let send = tool_button("design-ask", "icons/arrow-up.svg", tr("designAsk")).on_click(cx.listener(|this, _, window, cx| this.ask(window, cx)));
      bottom =
        bottom.child(floating(cx).w_full().max_w_96().flex_nowrap().child(div().flex_1().min_w_0().child(Input::new(&self.ask).small())).child(send));
    }
    stack.child(bottom.child(self.tools(cx))).into_any_element()
  }

  /// How many boards are marked, and the buttons that download them or drop the marks.
  fn marked_bar(&self, cx: &mut Context<Self>) -> AnyElement {
    floating(cx)
      .child(div().px_2().text_sm().child(trf("rowsSelected", &[&self.marked.len()])))
      .child(
        tool_button("design-download-marked", "icons/download.svg", tr("designDownload"))
          .on_click(cx.listener(|this, _, window, cx| this.choose_downloads(window, cx))),
      )
      .child(tool_button("design-unmark", "icons/x.svg", tr("commonCancel")).on_click(cx.listener(|this, _, _, cx| {
        this.marked.clear();
        cx.notify();
      })))
      .into_any_element()
  }

  /// The tools, the history and the zoom.
  fn tools(&self, cx: &mut Context<Self>) -> AnyElement {
    let tools = [
      (Tool::Select, "design-select", "icons/mouse-pointer-2.svg", tr("designToolSelect")),
      (Tool::Hand, "design-hand", "icons/hand.svg", tr("designToolHand")),
      (Tool::Text, "design-text", "icons/type.svg", tr("designText")),
      (Tool::Frame, "design-frame", "icons/frame.svg", tr("designToolFrame")),
      (Tool::Note, "design-note", "icons/sticky-note.svg", tr("designToolNote")),
      (Tool::Pencil, "design-pencil", "icons/pencil.svg", tr("designToolPencil")),
      (Tool::Rectangle, "design-rectangle", "icons/square.svg", tr("designToolRectangle")),
      (Tool::Ellipse, "design-ellipse", "icons/circle.svg", tr("designToolEllipse")),
    ];
    let percent = format!("{}%", (self.camera.zoom * 100.).round());
    floating(cx)
      .children(tools.into_iter().map(|(tool, id, icon, label)| {
        tool_button(id, icon, label).selected(self.tool == tool).on_click(cx.listener(move |this, _, _, cx| {
          this.tool = tool;
          cx.notify();
        }))
      }))
      .child(
        tool_button("design-undo", "icons/undo-2.svg", tr("commonUndo")).on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
      )
      .child(
        tool_button("design-redo", "icons/redo-2.svg", tr("designRedo")).on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
      )
      .child(
        tool_button("design-out", "icons/minus.svg", tr("designZoomOut"))
          .on_click(cx.listener(|this, _, window, cx| this.zoom(0.8, None, window, cx))),
      )
      .child(
        Button::new("design-percent")
          .ghost()
          .small()
          .label(percent)
          .tooltip(tr("designFit"))
          .on_click(cx.listener(|this, _, window, cx| this.zoom_to_page(false, window, cx))),
      )
      .child(
        tool_button("design-in", "icons/plus.svg", tr("designZoomIn")).on_click(cx.listener(|this, _, window, cx| this.zoom(1.25, None, window, cx))),
      )
      .into_any_element()
  }

  /// What can be changed about the selection: its words, its color and corners, and where it lies.
  fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
    let Some((target, node)) = self.selection.as_ref().zip(self.selected()) else { return div().into_any_element() };
    let board = target.path.is_empty();
    let text = node["type"] == "text";
    let mut bar = floating(cx).child(ColorPicker::new(&self.color).small().accessibility_label(tr("designColor")));
    if text {
      let size = node["size"].as_f64().unwrap_or(16.);
      let weight = node["weight"].as_i64().unwrap_or(400);
      let italic = node["italic"] == true;
      let underline = node["underline"] == true;
      let align = node["align"].as_str().unwrap_or("left").to_string();
      let (next, mark) = match align.as_str() {
        "left" => ("center", "icons/text-align-start.svg"),
        "center" => ("right", "icons/text-align-center.svg"),
        _ => ("left", "icons/text-align-end.svg"),
      };
      let resized = move |this: &mut Self, factor: f64, window: &mut Window, cx: &mut Context<Self>| {
        // The line height goes with the size, and the box grows to hold it.
        let Some(node) = this.selected() else { return };
        let size = (node["size"].as_f64().unwrap_or(16.) * factor).round().max(4.);
        let height = frame(node).h * factor;
        let line = node["lineHeight"].as_f64().map(|line| (line * factor).round());
        this.edit(window, cx, |document, selection| {
          let target = selection?;
          document.set(&target, "size", json!(size));
          document.set(&target, "h", json!(height.round()));
          if let Some(line) = line {
            document.set(&target, "lineHeight", json!(line));
          }
          Some(target)
        });
      };
      bar = bar
        .child(
          tool_button("design-smaller", "icons/minus.svg", tr("settingsWindowSmaller"))
            .on_click(cx.listener(move |this, _, window, cx| resized(this, 1. / 1.1, window, cx))),
        )
        .child(div().px_1().text_sm().child(format!("{}", size.round())))
        .child(
          tool_button("design-larger", "icons/plus.svg", tr("settingsWindowLarger"))
            .on_click(cx.listener(move |this, _, window, cx| resized(this, 1.1, window, cx))),
        )
        .child(
          tool_button("design-bold", "icons/bold.svg", tr("designBold"))
            .selected(weight >= 700)
            .on_click(cx.listener(move |this, _, window, cx| this.set("weight", json!(if weight >= 700 { 400 } else { 800 }), window, cx))),
        )
        .child(
          tool_button("design-italic", "icons/italic.svg", tr("designItalic"))
            .selected(italic)
            .on_click(cx.listener(move |this, _, window, cx| this.set("italic", if italic { Value::Null } else { json!(true) }, window, cx))),
        )
        .child(
          tool_button("design-underline", "icons/underline.svg", tr("designUnderline"))
            .selected(underline)
            .on_click(cx.listener(move |this, _, window, cx| this.set("underline", if underline { Value::Null } else { json!(true) }, window, cx))),
        )
        .child(
          tool_button("design-align", mark, tr("designAlign"))
            .on_click(cx.listener(move |this, _, window, cx| this.set("align", json!(next), window, cx))),
        )
        .child(Button::new("design-write").ghost().small().label(tr("designWrite")).on_click(cx.listener(|this, _, window, cx| {
          if let Some(target) = this.selection.clone() {
            this.write(target, window, cx);
          }
        })));
    } else if !board {
      let radius = node["radius"].as_f64().unwrap_or_default();
      let step = (frame(node).w.min(frame(node).h) / 20.).max(2.).round();
      bar = bar
        .child(
          tool_button("design-sharper", "icons/square.svg", tr("designSharper"))
            .on_click(cx.listener(move |this, _, window, cx| this.set("radius", json!((radius - step).max(0.)), window, cx))),
        )
        .child(
          tool_button("design-rounder", "icons/circle.svg", tr("designRounder"))
            .on_click(cx.listener(move |this, _, window, cx| this.set("radius", json!(radius + step), window, cx))),
        );
    }
    let source = node["src"].as_str().and_then(|source| source.strip_prefix(ws_design::assets::REFERENCE));
    if let Some(name) = source.filter(|_| node["type"] == "image").map(str::to_string) {
      bar = bar.child(
        tool_button("design-save-image", "icons/download.svg", tr("designDownloadImage"))
          .on_click(cx.listener(move |this, _, window, cx| this.save_image(name.clone(), window, cx))),
      );
    }
    if !board {
      let locked = node["locked"] == true;
      let order = |front: bool| {
        move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
          this.edit(window, cx, move |document, selection| document.reorder(&selection?, front))
        }
      };
      let (front, back) = (order(true), order(false));
      bar = bar
        .child(
          tool_button("design-front", "icons/bring-to-front.svg", tr("designFront"))
            .on_click(cx.listener(move |this, _, window, cx| front(this, window, cx))),
        )
        .child(
          tool_button("design-back", "icons/send-to-back.svg", tr("designBack"))
            .on_click(cx.listener(move |this, _, window, cx| back(this, window, cx))),
        )
        .child(
          tool_button("design-lock", if locked { "icons/lock.svg" } else { "icons/lock-open.svg" }, tr("designLock"))
            .selected(locked)
            .on_click(cx.listener(move |this, _, window, cx| this.set("locked", if locked { Value::Null } else { json!(true) }, window, cx))),
        );
    }
    bar
      .child(
        tool_button("design-copy", "icons/copy.svg", tr("designDuplicate")).on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
      )
      .child(
        tool_button("design-delete", "icons/trash-2.svg", tr("commonDelete")).on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
      )
      .into_any_element()
  }
}
