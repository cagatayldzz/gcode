//! The design format: making and saving documents, finding and changing nodes, and drawing boards.

use serde_json::json;
use ws_design::{create, designs, render::Renderer, svg, Document, Target};

/// A document with one board holding a rectangle, and a group with a turned text inside.
fn sample() -> Document {
  Document::parse(
    &json!({
      "pages": [{ "id": "p", "name": "P" }],
      "boards": [{ "id": "b", "page": "p", "x": 0, "y": 0, "w": 100, "h": 100, "fill": "#102030", "nodes": [
        { "type": "rect", "x": 10, "y": 10, "w": 50, "h": 50, "fill": "#ff0000" },
        { "type": "group", "x": 20, "y": 60, "w": 60, "h": 30, "children": [
          { "type": "text", "x": 5, "y": 5, "w": 40, "h": 20, "text": "<a & b>", "size": 12 }
        ] }
      ] }]
    })
    .to_string(),
  )
  .expect("a design")
}

/// A target of the sample's board.
fn at(path: &[usize]) -> Target {
  Target { board: "b".into(), path: path.to_vec() }
}

/// A new design is listed under a free name and read back.
#[test]
fn new_designs_get_free_names() {
  let project = tempfile::tempdir().expect("a folder");
  let first = create(project.path()).expect("a design");
  let second = create(project.path()).expect("a design");
  assert_eq!(designs(project.path()), [first.clone(), second]);
  assert_eq!(Document::load(&first).expect("a design").pages().len(), 1);
}

/// A point finds the deepest node under it, and the board where there is none.
#[test]
fn points_find_the_topmost_node() {
  let document = sample();
  assert_eq!(document.hit("b", 15., 15.), Some(at(&[0])));
  assert_eq!(document.hit("b", 30., 70.), Some(at(&[1, 0])));
  assert_eq!(document.hit("b", 95., 5.), Some(at(&[])));
  assert_eq!(document.bounds(&at(&[1, 0])).expect("bounds").x, 25.);
}

/// Copying, reordering and removing keep the tree and say where the node went.
#[test]
fn nodes_are_copied_reordered_and_removed() {
  let mut document = sample();
  assert_eq!(document.duplicate(&at(&[0])), Some(at(&[1])));
  assert_eq!(document.reorder(&at(&[0]), true), Some(at(&[2])));
  document.remove(&at(&[2]));
  assert_eq!(document.board("b").expect("a board")["nodes"].as_array().expect("nodes").len(), 2);
}

/// Text is escaped, and a board is drawn at the asked size with its ground color.
#[test]
fn boards_are_drawn() {
  let document = sample();
  let board = document.board("b").expect("a board");
  assert!(svg::svg(board).contains("&lt;a &amp; b&gt;"));
  let project = tempfile::tempdir().expect("a folder");
  let picture = Renderer::new(&project.path().join("x.design")).draw(board, 0.5).expect("a picture");
  assert_eq!((picture.width, picture.height), (50, 50));
  assert_eq!(&picture.rgba[..4], &[16, 32, 48, 255]);
}

#[test]
fn outline_follows_turned_groups() {
  let document = ws_design::Document::parse(
    r#"{"pages":[{"id":"a","name":"A"}],"boards":[{"id":"b","page":"a","w":200,"h":200,"nodes":[
      {"type":"group","x":10,"y":10,"w":100,"h":100,"rotate":90,"children":[{"type":"rect","x":0,"y":0,"w":40,"h":20}]}]}]}"#,
  )
  .unwrap();
  let target = ws_design::Target { board: "b".to_string(), path: vec![0, 0] };
  assert_eq!(document.turn(&target), 90.);
  let seen = document.outline(&target).unwrap();
  assert_eq!((seen.x.round(), seen.y.round(), seen.w.round(), seen.h.round()), (90., 10., 20., 40.));
}
