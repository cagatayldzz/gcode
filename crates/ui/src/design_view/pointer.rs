//! What the mouse does on the canvas: selecting, moving, sizing, drawing and looking around.

use super::*;

/// The distance in pixels a press may travel and still be a click.
const CLICK: f32 = 4.;

/// A press that has not been let go.
pub(super) enum Drag {
  /// The canvas is being pulled.
  Pan { from: Point<Pixels>, camera: Camera },
  /// A node or board is being moved. `moved` turns true once it leaves the click distance.
  Move { target: Target, start: Frame, from: Point<Pixels>, turn: f64, moved: bool, select: Target },
  /// A corner of the selection is being pulled; the corner is given by which sides move.
  Resize { target: Target, start: Frame, from: Point<Pixels>, left: bool, top: bool, moved: bool },
  /// A new shape, text, note or frame is being spanned, in canvas units.
  Span { from: (f64, f64), to: (f64, f64) },
  /// A free line is being drawn, as canvas points.
  Line { board: String, points: Vec<(f64, f64)> },
}

impl DesignView {
  /// The canvas point under a place of the window.
  fn canvas_point(&self, at: Point<Pixels>) -> (f64, f64) {
    let at = at - self.area.get().origin;
    (self.camera.x + f64::from(f32::from(at.x)) / self.camera.zoom, self.camera.y + f64::from(f32::from(at.y)) / self.camera.zoom)
  }

  /// The board under a canvas point; a later one lies over an earlier one.
  fn board_at(&self, x: f64, y: f64) -> Option<(String, Frame)> {
    let boards: Vec<&Value> = self.boards().collect();
    boards.into_iter().rev().find_map(|board| {
      let own = frame(board);
      let inside = (own.x..=own.x + own.w).contains(&x) && (own.y..=own.y + own.h).contains(&y);
      inside.then(|| Some((board["id"].as_str()?.to_string(), own)))?
    })
  }

  /// What a press at a place selects: first the outermost node there, and with each further click one level deeper.
  fn choose(&self, deepest: &Target) -> Target {
    let depth = match &self.selection {
      // Beside or above the selection, the same level is taken.
      Some(selected) if selected.board == deepest.board && !selected.path.is_empty() => {
        let shared = selected.path.len() - 1;
        match deepest.path.starts_with(&selected.path[..shared]) {
          true => selected.path.len(),
          false => 1,
        }
      }
      _ => 1,
    };
    Target { board: deepest.board.clone(), path: deepest.path[..depth.min(deepest.path.len())].to_vec() }
  }

  /// The left button goes down on the canvas.
  pub(super) fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    self.writing = None;
    self.focus.focus(window, cx);
    // Without this the view would take the keyboard again after the press, from a field that a double click has just opened.
    window.prevent_default();
    let (x, y) = self.canvas_point(event.position);
    let from = event.position;
    let pan = Drag::Pan { from, camera: self.camera };
    let board = self.board_at(x, y);
    // With the shift key a click marks boards for downloading; any other press with the select tool drops the marks.
    if self.tool == Tool::Select && event.button == MouseButton::Left {
      match &board {
        Some((id, _)) if event.modifiers.shift => return self.mark(id.clone(), window, cx),
        _ => self.marked.clear(),
      }
    }
    self.drag = match self.tool {
      _ if event.button == MouseButton::Middle => Some(pan),
      Tool::Hand => Some(pan),
      Tool::Select => {
        let deepest = board.and_then(|(id, own)| self.document.as_ref()?.hit(&id, x - own.x, y - own.y));
        match deepest {
          Some(deepest) if !deepest.path.is_empty() => {
            if event.click_count > 1 {
              self.select(Some(deepest.clone()), window, cx);
              self.write(deepest, window, cx);
              None
            } else {
              // What is selected already is dragged as a whole; a click without a drag goes one level deeper.
              let within = self
                .selection
                .clone()
                .filter(|selected| !selected.path.is_empty() && selected.board == deepest.board && deepest.path.starts_with(&selected.path));
              let held = within.clone().unwrap_or_else(|| self.choose(&deepest));
              let next = match &within {
                Some(selected) if selected.path.len() < deepest.path.len() => {
                  Target { board: deepest.board.clone(), path: deepest.path[..selected.path.len() + 1].to_vec() }
                }
                _ => held.clone(),
              };
              self.select(Some(held.clone()), window, cx);
              let turn = self.document.as_ref().map(|document| document.turn(&held)).unwrap_or_default();
              let start = self.document.as_ref().and_then(|document| document.get(&held)).map(frame);
              start.map(|start| Drag::Move { target: held, start, from, turn, moved: false, select: next })
            }
          }
          // The ground of a board selects the board, and pulling on it moves the view.
          Some(board) => {
            self.select(Some(board), window, cx);
            Some(pan)
          }
          None => {
            self.select(None, window, cx);
            Some(pan)
          }
        }
      }
      Tool::Pencil => board.map(|(board, _)| Drag::Line { board, points: vec![(x, y)] }),
      _ => Some(Drag::Span { from: (x, y), to: (x, y) }),
    };
    cx.notify();
  }

  /// A press on the title of a board takes the board itself.
  pub(super) fn press_title(&mut self, board: String, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let target = Target { board, path: Vec::new() };
    self.focus.focus(window, cx);
    if event.modifiers.shift {
      return self.mark(target.board, window, cx);
    }
    self.marked.clear();
    self.select(Some(target.clone()), window, cx);
    let start = self.document.as_ref().and_then(|document| document.get(&target)).map(frame);
    self.drag = start.map(|start| Drag::Move { target: target.clone(), start, from: event.position, turn: 0., moved: false, select: target });
  }

  /// A press on a corner of the selection sizes it.
  pub(super) fn press_corner(&mut self, left: bool, top: bool, event: &MouseDownEvent, cx: &mut Context<Self>) {
    let start = self.selected().map(frame);
    let Some((target, start)) = self.selection.clone().zip(start) else { return };
    self.drag = Some(Drag::Resize { target, start, from: event.position, left, top, moved: false });
    cx.notify();
  }

  /// The mouse moves with a button down.
  pub(super) fn pull(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
    if self.drag.is_none() {
      return;
    }
    // A button let go outside the window ends the drag here.
    if event.pressed_button.is_none() {
      return self.release(window, cx);
    }
    let zoom = self.camera.zoom;
    let here = self.canvas_point(event.position);
    let travel = |from: Point<Pixels>| {
      let by = event.position - from;
      (f32::from(by.x), f32::from(by.y))
    };
    let Some(mut drag) = self.drag.take() else { return };
    match &mut drag {
      Drag::Pan { from, camera } => {
        let (x, y) = travel(*from);
        self.camera = Camera { x: camera.x - f64::from(x) / zoom, y: camera.y - f64::from(y) / zoom, zoom };
        self.redraw(window, cx);
      }
      Drag::Move { target, start, from, turn, moved, .. } => {
        let (x, y) = travel(*from);
        if *moved || x.hypot(y) > CLICK {
          if !std::mem::replace(moved, true) {
            self.remember();
          }
          // Inside a turned group the movement is turned back, so that the node follows the mouse.
          let (sin, cos) = (-*turn).to_radians().sin_cos();
          let (x, y) = (f64::from(x) / zoom, f64::from(y) / zoom);
          let to = Frame { x: start.x + x * cos - y * sin, y: start.y + x * sin + y * cos, ..*start };
          if let Some(document) = &mut self.document {
            document.place(target, to);
          }
          self.changed(window, cx);
        }
      }
      Drag::Resize { target, start, from, left, top, moved } => {
        let (x, y) = travel(*from);
        if !std::mem::replace(moved, true) {
          self.remember();
        }
        let (x, y) = (f64::from(x) / zoom, f64::from(y) / zoom);
        let mut to = *start;
        if *left {
          to.x += x.min(start.w - 1.);
          to.w -= x;
        } else {
          to.w += x;
        }
        if *top {
          to.y += y.min(start.h - 1.);
          to.h -= y;
        } else {
          to.h += y;
        }
        if let Some(document) = &mut self.document {
          document.place(target, to);
        }
        self.changed(window, cx);
      }
      Drag::Span { to, .. } => *to = here,
      Drag::Line { points, .. } => points.push(here),
    }
    self.drag = Some(drag);
    cx.notify();
  }

  /// The button is let go.
  pub(super) fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    match self.drag.take() {
      Some(Drag::Move { moved: false, select, .. }) => self.select(Some(select), window, cx),
      Some(Drag::Span { from, to }) => self.add(from, to, window, cx),
      Some(Drag::Line { board, points }) => self.add_line(board, &points, window, cx),
      _ => {}
    }
    cx.notify();
  }

  /// Makes what the tool makes, over the span that was pulled or at the size it usually has.
  fn add(&mut self, from: (f64, f64), to: (f64, f64), window: &mut Window, cx: &mut Context<Self>) {
    let tool = std::mem::replace(&mut self.tool, Tool::Select);
    let (x, y) = (from.0.min(to.0), from.1.min(to.1));
    let (w, h) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
    let spanned = w * self.camera.zoom > f64::from(CLICK) && h * self.camera.zoom > f64::from(CLICK);
    if tool == Tool::Frame {
      let (w, h) = if spanned { (w.round(), h.round()) } else { (1179., 2556.) };
      let page = self.page.clone();
      self.edit(window, cx, |document, _| {
        let target = document.add_board(&page, y.round(), w, h)?;
        document.set(&target, "x", json!(x.round()));
        Some(target)
      });
      return;
    }
    let Some((board, own)) = self.board_at(from.0, from.1) else { return };
    // The usual sizes follow the board, so that they are as large on a phone screen as on a tablet one.
    let unit = own.w / 24.;
    let (usual_w, usual_h) = match tool {
      Tool::Text => (unit * 10., unit * 2.4),
      Tool::Note => (unit * 7., unit * 5.),
      _ => (unit * 6., unit * 4.),
    };
    let (w, h) = if spanned { (w, h) } else { (usual_w, usual_h) };
    let whole = |value: f64| value.round() as i64;
    let mut node = json!({ "x": whole(x - own.x), "y": whole(y - own.y), "w": whole(w), "h": whole(h) });
    let text = |x: i64, y: i64, w: i64, h: i64, fill: &str| json!({ "type": "text", "x": x, "y": y, "w": w, "h": h, "text": tr("designText"), "font": "Inter", "size": whole(unit), "weight": 600, "fill": fill });
    match tool {
      Tool::Text => node = text(whole(x - own.x), whole(y - own.y), whole(w), whole(h), "#ffffff"),
      Tool::Note => {
        let pad = whole(unit / 2.);
        node["type"] = json!("group");
        node["fill"] = json!("#fde68a");
        node["radius"] = json!(pad);
        node["children"] = json!([text(pad, pad, whole(w) - pad * 2, whole(h) - pad * 2, "#3f2d00")]);
      }
      Tool::Ellipse => {
        node["type"] = json!("ellipse");
        node["fill"] = json!("#3cc8e8");
      }
      _ => {
        node["type"] = json!("rect");
        node["fill"] = json!("#3cc8e8");
        node["radius"] = json!(whole(unit / 2.));
      }
    }
    self.edit(window, cx, |document, _| document.add_node(&board, node));
    // A new text is written at once.
    if tool == Tool::Text {
      if let Some(target) = self.selection.clone() {
        self.write(target, window, cx);
      }
    }
  }

  /// Keeps a free line as a path of the board it started on.
  fn add_line(&mut self, board: String, points: &[(f64, f64)], window: &mut Window, cx: &mut Context<Self>) {
    let Some(own) = self.document.as_ref().and_then(|document| document.board(&board)).map(frame) else { return };
    if points.len() < 2 {
      return;
    }
    let (left, top) = points.iter().fold((f64::MAX, f64::MAX), |(x, y), point| (x.min(point.0), y.min(point.1)));
    let (right, bottom) = points.iter().fold((f64::MIN, f64::MIN), |(x, y), point| (x.max(point.0), y.max(point.1)));
    let line: Vec<String> = points.iter().map(|(x, y)| format!("{:.1} {:.1}", x - left, y - top)).collect();
    let node = json!({
      "type": "path",
      "x": (left - own.x).round(), "y": (top - own.y).round(),
      "w": (right - left).max(1.).round(), "h": (bottom - top).max(1.).round(),
      "d": format!("M{}", line.join("L")),
      "stroke": { "color": "#3cc8e8", "width": (own.w / 160.).max(2.).round() },
    });
    self.edit(window, cx, |document, _| document.add_node(&board, node));
  }

  /// The wheel or two fingers: with the command key they zoom, without it they move the view.
  pub(super) fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
    let by = event.delta.pixel_delta(window.line_height());
    if event.modifiers.platform || event.modifiers.control {
      let factor = (f64::from(f32::from(by.y)) / 200.).exp();
      return self.zoom(factor, Some(event.position), window, cx);
    }
    self.camera.x -= f64::from(f32::from(by.x)) / self.camera.zoom;
    self.camera.y -= f64::from(f32::from(by.y)) / self.camera.zoom;
    self.redraw(window, cx);
    cx.notify();
  }
}
