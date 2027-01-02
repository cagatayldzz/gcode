//! A design: a JSON document of pages and boards, each board a tree of nodes. Unknown fields are kept as they are, so an
//! assistant or a later version may add its own. `render` draws a board; `readme.md` describes the format.

use serde_json::{json, Value};
use std::{
  path::{Path, PathBuf},
  sync::Arc,
};

/// The pictures and fonts a design carries in itself.
pub mod assets;
pub use assets::Assets;

/// Copies of a design that are changed beside it and merged back.
pub mod branches;

/// Saving several boards and pictures into one zip file.
pub mod export;

/// Drawing a board into pixels.
pub mod render;

/// A board written as SVG.
pub mod svg;

/// The note that explains the format, written beside the first design of a project.
const README: &str = include_str!("readme.md");

/// The folder of a project that holds its designs.
pub const FOLDER: &str = "designs";

/// The extension of a design file.
pub const EXTENSION: &str = "design";

/// The designs of the project at `root`, by path.
pub fn designs(root: &Path) -> Vec<PathBuf> {
  let mut found: Vec<PathBuf> = std::fs::read_dir(root.join(FOLDER))
    .into_iter()
    .flatten()
    .flatten()
    .map(|entry| entry.path())
    .filter(|path| path.extension().is_some_and(|extension| extension == EXTENSION) && path.is_file())
    .collect();
  found.sort();
  found
}

/// Makes an empty design in the project, under the first free name, and gives its file.
pub fn create(root: &Path) -> Result<PathBuf, String> {
  let folder = root.join(FOLDER);
  std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
  let readme = folder.join("README.md");
  if !readme.exists() {
    std::fs::write(readme, README).map_err(|error| error.to_string())?;
  }
  let file =
    (1..).map(|number| folder.join(format!("design-{number}.{EXTENSION}"))).find(|file| !file.exists()).ok_or_else(|| "No free name.".to_string())?;
  let title = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
  let value = json!({ "format": 1, "title": title, "pages": [{ "id": "page-1", "name": "Page 1" }], "notes": [], "boards": [] });
  let document = Document { value, assets: Arc::default() };
  document.save(&file)?;
  Ok(file)
}

/// Where a node is: the board it is on and its place in the tree of that board. An empty path is the board itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
  /// The id of the board.
  pub board: String,
  /// The index at each level of the tree.
  pub path: Vec<usize>,
}

/// A rectangle in the coordinates of a board or of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
  /// The left edge.
  pub x: f64,
  /// The top edge.
  pub y: f64,
  /// The width.
  pub w: f64,
  /// The height.
  pub h: f64,
}

/// The rectangle a board or a node names.
pub fn frame(value: &Value) -> Frame {
  let number = |key: &str| value[key].as_f64().unwrap_or_default();
  Frame { x: number("x"), y: number("y"), w: number("w"), h: number("h") }
}

/// One design document.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
  /// The document as written, without its assets.
  pub value: Value,
  /// The `assets` of the file. They are large and seldom change, so they stay apart from `value` and copies share them.
  pub assets: Arc<Assets>,
}

impl Document {
  /// Reads a design file.
  pub fn load(file: &Path) -> Result<Self, String> {
    let text = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
    Self::parse(&text)
  }

  /// Reads a design from its text.
  pub fn parse(text: &str) -> Result<Self, String> {
    let mut value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let assets = Arc::new(assets::take(&mut value));
    match value["boards"].is_array() && value["pages"].as_array().is_some_and(|pages| !pages.is_empty()) {
      true => Ok(Self { value, assets }),
      false => Err("A design needs `pages` and `boards`.".to_string()),
    }
  }

  /// Writes the design beside the file and moves it over, so that a failure cannot leave half of it.
  pub fn save(&self, file: &Path) -> Result<(), String> {
    let text = self.text()?;
    let partial = file.with_extension("design.partial");
    std::fs::write(&partial, text + "\n").map_err(|error| error.to_string())?;
    std::fs::rename(partial, file).map_err(|error| error.to_string())
  }

  /// The file's text. The assets come last, so that whoever reads the file meets what it draws before the long lines.
  fn text(&self) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(&self.value).map_err(|error| error.to_string())?;
    if self.assets.is_empty() {
      return Ok(text);
    }
    let assets = serde_json::to_string_pretty(self.assets.as_ref()).map_err(|error| error.to_string())?;
    // The document is an object with pages and boards, so it ends in a brace after at least one field.
    text.truncate(text.trim_end_matches('}').trim_end().len());
    text.push_str(",\n  \"assets\": ");
    text.push_str(&assets.replace('\n', "\n  "));
    text.push_str("\n}");
    Ok(text)
  }

  /// The pages, each as its id and name.
  pub fn pages(&self) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    self.value["pages"].as_array().into_iter().flatten().map(|page| (text(&page["id"]), text(&page["name"]))).collect()
  }

  /// Adds an empty page and gives its id.
  pub fn add_page(&mut self) -> String {
    let pages = self.pages();
    let mut number = pages.len() + 1;
    while pages.iter().any(|(id, _)| *id == format!("page-{number}")) {
      number += 1;
    }
    let id = format!("page-{number}");
    if let Some(list) = self.value["pages"].as_array_mut() {
      list.push(json!({ "id": id, "name": format!("Page {number}") }));
    }
    id
  }

  /// Every board.
  pub fn boards(&self) -> &[Value] {
    self.value["boards"].as_array().map(Vec::as_slice).unwrap_or_default()
  }

  /// One board by its id.
  pub fn board(&self, id: &str) -> Option<&Value> {
    self.boards().iter().find(|board| board["id"] == id)
  }

  /// The node or board at a target.
  pub fn get(&self, target: &Target) -> Option<&Value> {
    let mut node = self.board(&target.board)?;
    for (depth, &at) in target.path.iter().enumerate() {
      node = node[children_key(depth)].get(at)?;
    }
    Some(node)
  }

  /// The node or board at a target, to change it.
  pub fn get_mut(&mut self, target: &Target) -> Option<&mut Value> {
    let mut node = self.value["boards"].as_array_mut()?.iter_mut().find(|board| board["id"] == target.board.as_str())?;
    for (depth, &at) in target.path.iter().enumerate() {
      node = node.get_mut(children_key(depth))?.get_mut(at)?;
    }
    Some(node)
  }

  /// The rectangle of a target in the coordinates of its board, before any turning.
  pub fn bounds(&self, target: &Target) -> Option<Frame> {
    let own = frame(self.get(target)?);
    if target.path.is_empty() {
      return Some(Frame { x: 0., y: 0., ..own });
    }
    let (mut x, mut y) = (own.x, own.y);
    for depth in 1..target.path.len() {
      let parent = frame(self.get(&Target { board: target.board.clone(), path: target.path[..depth].to_vec() })?);
      x += parent.x;
      y += parent.y;
    }
    Some(Frame { x, y, ..own })
  }

  /// The degrees the groups around a target are turned by, together.
  pub fn turn(&self, target: &Target) -> f64 {
    (1..target.path.len())
      .filter_map(|depth| self.get(&Target { board: target.board.clone(), path: target.path[..depth].to_vec() }))
      .map(|node| node["rotate"].as_f64().unwrap_or_default())
      .sum()
  }

  /// The upright rectangle around a target as it is seen on its board, with every turning applied.
  pub fn outline(&self, target: &Target) -> Option<Frame> {
    let own = frame(self.get(target)?);
    if target.path.is_empty() {
      return Some(Frame { x: 0., y: 0., ..own });
    }
    let mut corners = [(0., 0.), (own.w, 0.), (own.w, own.h), (0., own.h)];
    // From the node outwards: each level turns the corners around its middle and moves them into its parent.
    for depth in (1..=target.path.len()).rev() {
      let node = self.get(&Target { board: target.board.clone(), path: target.path[..depth].to_vec() })?;
      let at = frame(node);
      let (sin, cos) = node["rotate"].as_f64().unwrap_or_default().to_radians().sin_cos();
      for corner in &mut corners {
        let (dx, dy) = (corner.0 - at.w / 2., corner.1 - at.h / 2.);
        *corner = (at.x + at.w / 2. + dx * cos - dy * sin, at.y + at.h / 2. + dx * sin + dy * cos);
      }
    }
    let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in corners {
      (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
    }
    Some(Frame { x: left, y: top, w: right - left, h: bottom - top })
  }

  /// The topmost node under a point of a board that is not locked; the board itself when there is none.
  pub fn hit(&self, board: &str, x: f64, y: f64) -> Option<Target> {
    let value = self.board(board)?;
    let path = hit_in(value["nodes"].as_array().map(Vec::as_slice).unwrap_or_default(), x, y).unwrap_or_default();
    Some(Target { board: board.to_string(), path })
  }

  /// Sets one field of a target; `null` takes it away.
  pub fn set(&mut self, target: &Target, key: &str, value: Value) {
    let Some(node) = self.get_mut(target).and_then(Value::as_object_mut) else { return };
    match value.is_null() {
      true => drop(node.remove(key)),
      false => drop(node.insert(key.to_string(), value)),
    }
  }

  /// Moves and sizes a target; numbers are kept whole.
  pub fn place(&mut self, target: &Target, to: Frame) {
    for (key, number) in [("x", to.x), ("y", to.y), ("w", to.w.max(1.)), ("h", to.h.max(1.))] {
      self.set(target, key, json!(number.round() as i64));
    }
  }

  /// The list that holds a node, and its index there.
  fn siblings(&mut self, target: &Target) -> Option<(&mut Vec<Value>, usize)> {
    let (&at, parent) = target.path.split_last()?;
    let key = children_key(parent.len());
    let list = self.get_mut(&Target { board: target.board.clone(), path: parent.to_vec() })?.get_mut(key)?.as_array_mut()?;
    (at < list.len()).then_some((list, at))
  }

  /// Takes a node or a board away.
  pub fn remove(&mut self, target: &Target) {
    if target.path.is_empty() {
      if let Some(boards) = self.value["boards"].as_array_mut() {
        boards.retain(|board| board["id"] != target.board.as_str());
      }
    } else if let Some((list, at)) = self.siblings(target) {
      list.remove(at);
    }
  }

  /// Copies a node beside itself, or a board to the right of its row, and gives the copy.
  pub fn duplicate(&mut self, target: &Target) -> Option<Target> {
    if target.path.is_empty() {
      let mut board = self.board(&target.board)?.clone();
      let own = frame(&board);
      let id = self.free_board(&target.board);
      board["x"] = json!(self.beside(board["page"].as_str().unwrap_or_default(), own.y));
      board["id"] = json!(id);
      board["title"] = json!(format!("{} copy", board["title"].as_str().unwrap_or_default()));
      self.value["boards"].as_array_mut()?.push(board);
      return Some(Target { board: id, path: Vec::new() });
    }
    let (list, at) = self.siblings(target)?;
    let mut copy = list[at].clone();
    let own = frame(&copy);
    copy["x"] = json!(own.x + 24.);
    copy["y"] = json!(own.y + 24.);
    list.insert(at + 1, copy);
    let mut path = target.path.clone();
    *path.last_mut()? += 1;
    Some(Target { board: target.board.clone(), path })
  }

  /// Puts a node over all its siblings, or under them, and gives where it is now.
  pub fn reorder(&mut self, target: &Target, front: bool) -> Option<Target> {
    let (list, at) = self.siblings(target)?;
    let node = list.remove(at);
    let to = if front { list.len() } else { 0 };
    list.insert(to, node);
    let mut path = target.path.clone();
    *path.last_mut()? = to;
    Some(Target { board: target.board.clone(), path })
  }

  /// Adds a node over the others of a board and gives where it is.
  pub fn add_node(&mut self, board: &str, node: Value) -> Option<Target> {
    let value = self.get_mut(&Target { board: board.to_string(), path: Vec::new() })?.as_object_mut()?;
    let list = value.entry("nodes").or_insert_with(|| json!([])).as_array_mut()?;
    list.push(node);
    Some(Target { board: board.to_string(), path: vec![list.len() - 1] })
  }

  /// A board id that is not taken.
  fn free_board(&self, base: &str) -> String {
    (2..).map(|number| format!("{base}-{number}")).find(|id| self.board(id).is_none()).unwrap_or_default()
  }

  /// Where the next board of a row goes.
  fn beside(&self, page: &str, y: f64) -> f64 {
    let row = self.boards().iter().filter(|board| board["page"] == page && (frame(board).y - y).abs() < 200.);
    row.map(|board| frame(board).x + frame(board).w + 120.).fold(0., f64::max)
  }

  /// Adds an empty board of a size to a page, right of the row at `y`.
  pub fn add_board(&mut self, page: &str, y: f64, w: f64, h: f64) -> Option<Target> {
    let id = self.free_board("board");
    let x = self.beside(page, y);
    self.value["boards"].as_array_mut()?.push(json!({
      "id": id, "page": page, "title": format!("Board {w}×{h}"), "x": x, "y": y, "w": w, "h": h, "fill": "#161c27", "nodes": []
    }));
    Some(Target { board: id, path: Vec::new() })
  }
}

/// The field that holds the nodes of a level of the tree.
fn children_key(depth: usize) -> &'static str {
  if depth == 0 {
    "nodes"
  } else {
    "children"
  }
}

/// The path of the topmost node under a point, in the coordinates of the list.
fn hit_in(nodes: &[Value], x: f64, y: f64) -> Option<Vec<usize>> {
  nodes.iter().enumerate().rev().find_map(|(at, node)| {
    if node["locked"] == true {
      return None;
    }
    let own = frame(node);
    // The point is turned back around the center, as if the node had not been turned.
    let angle = -node["rotate"].as_f64().unwrap_or_default().to_radians();
    let (dx, dy) = (x - own.x - own.w / 2., y - own.y - own.h / 2.);
    let local_x = dx * angle.cos() - dy * angle.sin() + own.w / 2.;
    let local_y = dx * angle.sin() + dy * angle.cos() + own.h / 2.;
    let inside = (0. ..=own.w).contains(&local_x) && (0. ..=own.h).contains(&local_y);
    if node["type"] == "group" {
      if node["clip"] == true && !inside {
        return None;
      }
      let children = node["children"].as_array().map(Vec::as_slice).unwrap_or_default();
      if let Some(mut path) = hit_in(children, local_x, local_y) {
        path.insert(0, at);
        return Some(path);
      }
      // A group is a container: only its painted ground is taken, not the room around its children.
      return (inside && !node["fill"].is_null()).then(|| vec![at]);
    }
    inside.then(|| vec![at])
  })
}
