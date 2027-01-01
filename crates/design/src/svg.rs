//! A board written as SVG, which draws everything the format has: gradients, turning, blurred shadows, clipping and text.

use crate::frame;
use serde_json::Value;
use std::fmt::Write as _;

/// A color as SVG takes it: `#rrggbb` and how much of it shows.
pub fn color(text: &str) -> (String, f64) {
  let text = text.trim();
  if let Some(hex) = text.strip_prefix('#').filter(|hex| hex.is_ascii()) {
    let long: String = match hex.len() {
      3 | 4 => hex.chars().flat_map(|digit| [digit, digit]).collect(),
      _ => hex.to_string(),
    };
    let alpha = long.get(6..8).and_then(|pair| u8::from_str_radix(pair, 16).ok()).map_or(1., |value| f64::from(value) / 255.);
    if let Some(rgb) = long.get(..6).filter(|rgb| u32::from_str_radix(rgb, 16).is_ok()) {
      return (format!("#{rgb}"), alpha);
    }
  }
  if let Some((_, list)) = text.strip_suffix(')').and_then(|text| text.split_once('(')) {
    let numbers: Vec<f64> = list.split(',').filter_map(|part| part.trim().parse().ok()).collect();
    if let [r, g, b, rest @ ..] = numbers.as_slice() {
      let byte = |value: &f64| value.clamp(0., 255.).round() as u8;
      return (format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b)), rest.first().copied().unwrap_or(1.));
    }
  }
  ("#000000".to_string(), 0.)
}

/// Writes text so that it cannot end an element or an attribute.
fn escape(text: &str) -> String {
  let mut escaped = String::with_capacity(text.len());
  for letter in text.chars() {
    match letter {
      '&' => escaped.push_str("&amp;"),
      '<' => escaped.push_str("&lt;"),
      '>' => escaped.push_str("&gt;"),
      '"' => escaped.push_str("&quot;"),
      // Control characters are not allowed in XML at all.
      control if control.is_control() && control != '\n' && control != '\t' => {}
      other => escaped.push(other),
    }
  }
  escaped
}

/// The document being written: what it defines and what it draws.
#[derive(Default)]
struct Writer {
  defs: String,
  body: String,
  ids: usize,
}

impl Writer {
  /// A new id for a definition.
  fn id(&mut self) -> String {
    self.ids += 1;
    format!("d{}", self.ids)
  }

  /// The attributes that paint with each layer of `paint` over a box of `w` by `h`.
  fn paints(&mut self, paint: &Value, w: f64, h: f64) -> Vec<String> {
    match paint {
      Value::Array(layers) => layers.iter().flat_map(|layer| self.paints(layer, w, h)).collect(),
      Value::String(text) => {
        let (hex, alpha) = color(text);
        vec![format!(r#"fill="{hex}" fill-opacity="{alpha}""#)]
      }
      Value::Object(gradient) => {
        let id = self.id();
        let (open, stops, close) = if let Some(linear) = gradient.get("linear") {
          let angle = linear["angle"].as_f64().unwrap_or(180.).to_radians();
          // As in CSS: the line runs in the direction of the angle and is long enough to reach the corners.
          let (x, y) = (angle.sin(), -angle.cos());
          let half = ((w * x).abs() + (h * y).abs()) / 2.;
          let ends = [w / 2. - x * half, h / 2. - y * half, w / 2. + x * half, h / 2. + y * half];
          let [x1, y1, x2, y2] = ends;
          (format!(r#"<linearGradient id="{id}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}""#), &linear["stops"], "linearGradient")
        } else if let Some(radial) = gradient.get("radial") {
          let number = |key: &str, default: f64| radial[key].as_f64().unwrap_or(default);
          let (cx, cy, r) = (number("cx", w / 2.), number("cy", h / 2.), number("r", w.max(h) / 2.).max(1.));
          (format!(r#"<radialGradient id="{id}" cx="{cx}" cy="{cy}" r="{r}" fx="{cx}" fy="{cy}""#), &radial["stops"], "radialGradient")
        } else {
          return Vec::new();
        };
        let _ = write!(self.defs, r#"{open} gradientUnits="userSpaceOnUse">"#);
        for stop in stops.as_array().into_iter().flatten() {
          let (hex, alpha) = color(stop[1].as_str().unwrap_or_default());
          let _ = write!(self.defs, r#"<stop offset="{}" stop-color="{hex}" stop-opacity="{alpha}"/>"#, stop[0].as_f64().unwrap_or_default());
        }
        let _ = write!(self.defs, "</{close}>");
        vec![format!(r#"fill="url(#{id})""#)]
      }
      _ => Vec::new(),
    }
  }

  /// A filter that blurs by `blur`, with room for the blur around a box; `inner` are its steps.
  fn filter(&mut self, around: [f64; 4], blur: f64, inner: &str) -> String {
    let id = self.id();
    let [x, y, w, h] = around;
    let reach = blur * 2. + 4.;
    let _ = write!(
      self.defs,
      r#"<filter id="{id}" filterUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}">{inner}</filter>"#,
      x - reach,
      y - reach,
      w + reach * 2.,
      h + reach * 2.
    );
    id
  }

  /// A rectangle or an ellipse with the given paint attributes.
  fn shape(&mut self, ellipse: bool, [x, y, w, h]: [f64; 4], radius: f64, rest: &str) {
    let _ = match ellipse {
      true => write!(self.body, r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" {rest}/>"#, x + w / 2., y + h / 2., w / 2., h / 2.),
      false => write!(self.body, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{}" {rest}/>"#, radius.clamp(0., w.min(h) / 2.)),
    };
  }

  /// The blurred shapes under a box.
  fn box_shadows(&mut self, node: &Value, w: f64, h: f64, radius: f64) {
    // The first of the list is the topmost, as in CSS.
    for shadow in node["shadows"].as_array().into_iter().flatten().rev() {
      let number = |key: &str| shadow[key].as_f64().unwrap_or_default();
      let (spread, blur) = (number("spread"), number("blur"));
      let around = [number("x") - spread, number("y") - spread, w + spread * 2., h + spread * 2.];
      let (hex, alpha) = color(shadow["color"].as_str().unwrap_or_default());
      let filter = self.filter(around, blur, &format!(r#"<feGaussianBlur stdDeviation="{}"/>"#, blur / 2.));
      let radius = if radius > 0. { radius + spread } else { 0. };
      self.shape(node["type"] == "ellipse", around, radius, &format!(r#"fill="{hex}" fill-opacity="{alpha}" filter="url(#{filter})""#));
    }
  }

  /// The lines of a text node.
  fn text(&mut self, node: &Value, w: f64, h: f64) {
    let text = node["text"].as_str().unwrap_or_default();
    let size = node["size"].as_f64().unwrap_or(32.);
    let line = node["lineHeight"].as_f64().unwrap_or(size * 1.2);
    let (anchor, x) = match node["align"].as_str() {
      Some("center") => ("middle", w / 2.),
      Some("right") => ("end", w),
      _ => ("start", 0.),
    };
    let font = escape(node["font"].as_str().unwrap_or("Inter"));
    let weight = node["weight"].as_u64().unwrap_or(400);
    let style = if node["italic"] == true { "italic" } else { "normal" };
    let decoration = if node["underline"] == true { "underline" } else { "none" };
    let spacing = node["letterSpacing"].as_f64().unwrap_or_default();
    let mut paints = self.paints(&node["fill"], w, h);
    if paints.is_empty() {
      paints.push(r##"fill="#ffffff""##.to_string());
    }
    for paint in paints {
      for (at, words) in text.split('\n').enumerate() {
        // The baseline that centers the letters in their line.
        let y = line * at as f64 + line / 2. + size * 0.36;
        let _ = write!(
          self.body,
          r#"<text x="{x}" y="{y}" text-anchor="{anchor}" font-family="{font}, Inter, Helvetica" font-size="{size}" font-weight="{weight}" font-style="{style}" text-decoration="{decoration}" letter-spacing="{spacing}" xml:space="preserve" {paint}>{}</text>"#,
          escape(words)
        );
      }
    }
  }

  /// One node and what is in it.
  fn node(&mut self, node: &Value) {
    let own = frame(node);
    let (w, h) = (own.w.max(0.), own.h.max(0.));
    let kind = node["type"].as_str().unwrap_or("rect");
    let radius = node["radius"].as_f64().unwrap_or_default();
    let turn = node["rotate"].as_f64().unwrap_or_default();
    let opacity = node["opacity"].as_f64().unwrap_or(1.);
    let _ = write!(self.body, r#"<g transform="translate({} {}) rotate({turn} {} {})" opacity="{opacity}">"#, own.x, own.y, w / 2., h / 2.);
    let boxed = matches!(kind, "rect" | "ellipse" | "group") || (kind == "image" && radius >= 0.);
    // Letters and lines cast the shadow of their own shape; boxes cast that of the box.
    let mut glow = false;
    if boxed {
      self.box_shadows(node, w, h, radius);
    } else if let Some(shadows) = node["shadows"].as_array().filter(|shadows| !shadows.is_empty()) {
      let mut steps = String::new();
      let mut widest: f64 = 0.;
      for (at, shadow) in shadows.iter().enumerate() {
        let number = |key: &str| shadow[key].as_f64().unwrap_or_default();
        let (hex, alpha) = color(shadow["color"].as_str().unwrap_or_default());
        let _ = write!(
          steps,
          r#"<feDropShadow in="SourceGraphic" dx="{}" dy="{}" stdDeviation="{}" flood-color="{hex}" flood-opacity="{alpha}" result="s{at}"/>"#,
          number("x"),
          number("y"),
          number("blur") / 2.
        );
        widest = widest.max(number("blur") + number("x").abs() + number("y").abs());
      }
      steps.push_str("<feMerge>");
      (0..shadows.len()).for_each(|at| {
        let _ = write!(steps, r#"<feMergeNode in="s{at}"/>"#);
      });
      steps.push_str("</feMerge>");
      let id = self.filter([0., 0., w, h], widest, &steps);
      let _ = write!(self.body, r#"<g filter="url(#{id})">"#);
      glow = true;
    }
    let ellipse = kind == "ellipse";
    match kind {
      "rect" | "ellipse" | "group" => {
        for paint in self.paints(&node["fill"], w, h) {
          self.shape(ellipse, [0., 0., w, h], radius, &paint);
        }
      }
      "text" => self.text(node, w, h),
      "image" => {
        let clip = self.id();
        let _ = write!(self.defs, r#"<clipPath id="{clip}"><rect width="{w}" height="{h}" rx="{}"/></clipPath>"#, radius.clamp(0., w.min(h) / 2.));
        let align = if node["position"] == "top" { "xMidYMin" } else { "xMidYMid" };
        let ratio = match node["fit"].as_str() {
          Some("contain") => format!("{align} meet"),
          Some("fill") => "none".to_string(),
          _ => format!("{align} slice"),
        };
        let source = escape(node["src"].as_str().unwrap_or_default());
        let _ =
          write!(self.body, r#"<g clip-path="url(#{clip})"><image width="{w}" height="{h}" preserveAspectRatio="{ratio}" href="{source}"/></g>"#);
      }
      "path" => {
        let data = escape(node["d"].as_str().unwrap_or_default());
        let mut paints = self.paints(&node["fill"], w, h);
        if paints.is_empty() {
          paints.push(r#"fill="none""#.to_string());
        }
        let line = self.stroke(node);
        let count = paints.len();
        for (at, paint) in paints.into_iter().enumerate() {
          let line = if at + 1 == count { line.as_str() } else { "" };
          let _ = write!(self.body, r#"<path d="{data}" {paint} {line} stroke-linecap="round" stroke-linejoin="round"/>"#);
        }
      }
      _ => {}
    }
    if kind == "group" {
      let clipped = node["clip"] == true;
      if clipped {
        let clip = self.id();
        let _ = write!(self.defs, r#"<clipPath id="{clip}"><rect width="{w}" height="{h}" rx="{}"/></clipPath>"#, radius.clamp(0., w.min(h) / 2.));
        let _ = write!(self.body, r#"<g clip-path="url(#{clip})">"#);
      }
      node["children"].as_array().into_iter().flatten().for_each(|child| self.node(child));
      if clipped {
        self.body.push_str("</g>");
      }
    }
    // A border lies inside the box, over what the box holds.
    if boxed && !node["stroke"].is_null() {
      let width = node["stroke"]["width"].as_f64().unwrap_or(1.);
      let line = self.stroke(node);
      let inner = [width / 2., width / 2., (w - width).max(0.), (h - width).max(0.)];
      self.shape(ellipse, inner, (radius - width / 2.).max(0.), &format!(r#"fill="none" {line}"#));
    }
    if glow {
      self.body.push_str("</g>");
    }
    self.body.push_str("</g>");
  }

  /// The attributes of a node's line, empty when it has none.
  fn stroke(&self, node: &Value) -> String {
    let Some(text) = node["stroke"]["color"].as_str() else { return String::new() };
    let (hex, alpha) = color(text);
    format!(r#"stroke="{hex}" stroke-opacity="{alpha}" stroke-width="{}""#, node["stroke"]["width"].as_f64().unwrap_or(1.))
  }
}

/// A board as an SVG document of its own size.
pub fn svg(board: &Value) -> String {
  let own = frame(board);
  let (w, h) = (own.w.max(1.), own.h.max(1.));
  let mut writer = Writer::default();
  for paint in writer.paints(&board["fill"], w, h) {
    writer.shape(false, [0., 0., w, h], 0., &paint);
  }
  board["nodes"].as_array().into_iter().flatten().for_each(|node| writer.node(node));
  format!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs>{}</defs>{}</svg>"#,
    writer.defs, writer.body
  )
}
