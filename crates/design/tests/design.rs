//! The design format: making and saving documents, finding and changing nodes, and drawing boards.

use serde_json::json;
use ws_design::{
  branches::{self, Merge, Side},
  create, designs, export,
  render::Renderer,
  svg, Document, Target,
};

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
  let picture = Renderer::new(&project.path().join("x.design"), &Default::default()).draw(board, 0.5).expect("a picture");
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

/// A picture named as a file is taken into the design, drawn from there, and read back without the file.
#[test]
fn pictures_are_carried_in_the_file() {
  let project = tempfile::tempdir().expect("a folder");
  let file = project.path().join("x.design");
  std::fs::create_dir_all(project.path().join("x.assets")).expect("a folder");
  let picture = project.path().join("x.assets/dot.png");
  image::RgbImage::from_pixel(2, 2, image::Rgb([255, 0, 0])).save(&picture).expect("a picture");
  let mut document = Document::parse(
    r#"{"pages":[{"id":"p","name":"P"}],"boards":[{"id":"b","page":"p","x":0,"y":0,"w":4,"h":4,"nodes":[
      {"type":"group","x":0,"y":0,"w":4,"h":4,"children":[{"type":"image","x":0,"y":0,"w":4,"h":4,"src":"x.assets/dot.png"}]}]}]}"#,
  )
  .expect("a design");
  assert!(document.embed(&file));
  assert!(!document.embed(&file));
  document.save(&file).expect("saved");
  std::fs::remove_file(picture).expect("removed");

  let read = Document::load(&file).expect("a design");
  assert_eq!(read, document);
  assert_eq!(read.images(), ["dot.png"]);
  assert!(read.value.get("assets").is_none());
  let drawn = Renderer::new(&file, &read.assets).draw(read.board("b").expect("a board"), 1.).expect("a picture");
  assert_eq!(&drawn.rgba[..4], &[255, 0, 0, 255]);
}

/// A rewrite that drops an asset still in use gets it back.
#[test]
fn dropped_assets_come_back() {
  let mut document = sample();
  let node = serde_json::json!({ "type": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": "asset:a.png" });
  document.add_node("b", node);
  let earlier = [("a.png".to_string(), "data:image/png;base64,AA==".to_string())].into_iter().collect();
  assert!(document.keep_assets(&earlier));
  assert_eq!(document.images(), ["a.png"]);
}

/// A branch leaves main alone until it is merged; what only one side changed is taken, and what both changed is asked about.
#[test]
fn branches_merge_into_main() {
  let project = tempfile::tempdir().expect("a folder");
  let main = project.path().join("a.design");
  sample().save(&main).expect("saved");
  let branch = branches::create(&main, &sample(), "idea").expect("a branch");
  assert_eq!(branches::list(&main), ["idea"]);
  assert_eq!(branches::main_of(&branch), main);

  // Each side adds a board under the same id, and both change the first board.
  let change = |file: &std::path::Path, fill: &str| {
    let mut document = Document::load(file).expect("a design");
    document.set(&at(&[]), "fill", serde_json::json!(fill));
    let added = document.add_board("p", 0., 10., 10.).expect("a board");
    document.set(&added, "title", serde_json::json!(fill));
    document.save(file).expect("saved");
  };
  change(&main, "#111111");
  change(&branch, "#222222");

  assert_eq!(branches::merge(&main, "idea", None), Ok(Merge::Conflicts(vec!["b".to_string()])));
  assert_eq!(Document::load(&main).expect("a design").boards().len(), 2);
  assert_eq!(branches::merge(&main, "idea", Some(Side::Branch)), Ok(Merge::Done));
  let merged = Document::load(&main).expect("a design");
  assert_eq!(merged.board("b").expect("a board")["fill"], "#222222");
  assert_eq!(merged.boards().len(), 3);
  assert!(branches::list(&main).is_empty());
  assert!(!branch.exists());
}

/// Several boards and pictures are saved into one archive, under names that neither collide nor leave its folder.
#[test]
fn several_things_are_saved_into_one_archive() {
  let folder = tempfile::tempdir().expect("a folder");
  let mut document = sample();
  let assets = std::sync::Arc::make_mut(&mut document.assets);
  assets.insert("../dot.png".into(), "data:image/png;base64,aGVsbG8=".into());
  assets.insert("app-B.png".into(), "data:image/png;base64,aGVsbG8=".into());
  let renderer = Renderer::new(&folder.path().join("app.design"), &document.assets);
  let to = folder.path().join("app.zip");
  let images = ["../dot.png".to_string(), "app-B.png".to_string()];
  assert_eq!(export::save_zip(&renderer, &document.assets, "app", document.boards(), &images, &to), Ok(3));

  let mut archive = zip::ZipArchive::new(std::fs::File::open(&to).expect("the file")).expect("an archive");
  let mut names: Vec<String> = archive.file_names().map(|name| name.expect("a name").into_owned()).collect();
  names.sort();
  assert_eq!(names, ["-dot.png", "app-B-2.png", "app-b.png"]);
  let mut picture = Vec::new();
  std::io::Read::read_to_end(&mut archive.by_name("-dot.png").expect("the picture"), &mut picture).expect("its bytes");
  assert_eq!(picture, b"hello");
  assert!(std::fs::read_dir(folder.path()).unwrap().all(|entry| !entry.unwrap().path().to_string_lossy().ends_with(".partial")));
}
