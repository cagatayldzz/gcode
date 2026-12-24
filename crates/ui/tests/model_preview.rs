//! Checks GLB loading and rendered previews using model data constructed in the test.

// The included files ask the interface's language layer for their texts.
#[allow(unused_imports)]
mod strings {
  pub use ws_ui::strings::{tr, trf, trn};
}

#[path = "../src/model_preview.rs"]
mod model_preview;

use serde_json::json;

fn triangle_model() -> Vec<u8> {
  let vertices = [[-1_f32, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.5]];
  let geometry: Vec<_> = vertices.into_iter().flatten().flat_map(f32::to_le_bytes).collect();
  let mut document = serde_json::to_vec(&json!({
    "asset": { "version": "2.0" },
    "scene": 0,
    "scenes": [{ "nodes": [0] }],
    "nodes": [{ "mesh": 0, "translation": [2, 0, 0] }],
    "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "material": 0 }] }],
    "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [1, 0, 0, 1] } }],
    "buffers": [{ "byteLength": geometry.len() }],
    "bufferViews": [{ "buffer": 0, "byteLength": geometry.len() }],
    "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0.5] }]
  }))
  .unwrap();
  document.resize(document.len().next_multiple_of(4), b' ');
  let mut bytes = b"glTF".to_vec();
  bytes.extend(2_u32.to_le_bytes());
  bytes.extend((28 + document.len() as u32 + geometry.len() as u32).to_le_bytes());
  bytes.extend((document.len() as u32).to_le_bytes());
  bytes.extend(b"JSON");
  bytes.extend(document);
  bytes.extend((geometry.len() as u32).to_le_bytes());
  bytes.extend(b"BIN\0");
  bytes.extend(geometry);
  bytes
}

#[test]
fn binary_gltf_renders_colored_geometry_from_each_view() {
  let model = model_preview::Model::parse(triangle_model()).unwrap();
  let views: Vec<_> = model_preview::ANGLES.iter().map(|(_, yaw)| model.render(384, 384, *yaw, model_preview::DEFAULT_PITCH, 1.0).unwrap()).collect();
  assert_eq!(views.len(), model_preview::ANGLES.len());
  for view in &views {
    let pixels = view.as_bytes(0).unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255 && pixel[2] > 0 && pixel[1] == 0 && pixel[0] == 0));
    assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
  }
  assert_ne!(views[0].as_bytes(0), views[1].as_bytes(0));
}

#[test]
fn tilting_and_zooming_change_the_picture() {
  let model = model_preview::Model::parse(triangle_model()).unwrap();
  let flat = model.render(384, 384, 0.0, 0.0, 1.0).unwrap();
  assert_ne!(flat.as_bytes(0), model.render(384, 384, 0.0, 60.0, 1.0).unwrap().as_bytes(0));
  assert_ne!(flat.as_bytes(0), model.render(384, 384, 0.0, 0.0, 2.0).unwrap().as_bytes(0));
}

#[test]
fn invalid_binary_gltf_returns_an_error() {
  assert!(model_preview::Model::parse(b"glTF".to_vec()).is_err());
}

#[test]
fn the_picture_has_the_size_asked_for_and_a_wide_one_is_not_cut_to_a_square() {
  let model = model_preview::Model::parse(triangle_model()).unwrap();
  let wide = model.render(640, 320, 0.0, 0.0, 1.0).unwrap();
  assert_eq!(wide.size(0).width.0, 640);
  assert_eq!(wide.size(0).height.0, 320);
  // Zoomed in far, the model is cut at the edges of the picture and still covers the middle.
  let near = model.render(640, 320, 0.0, 0.0, 6.0).unwrap();
  let pixels = near.as_bytes(0).unwrap();
  let middle = (160 * 640 + 320) * 4;
  assert_eq!(pixels[middle + 3], 255);
}
