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
  let views = model_preview::render_views(triangle_model()).unwrap();
  assert_eq!(views.len(), model_preview::ANGLES.len());
  for view in &views {
    let pixels = view.as_bytes(0).unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255 && pixel[2] > 0 && pixel[1] == 0 && pixel[0] == 0));
    assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
  }
  assert_ne!(views[0].as_bytes(0), views[1].as_bytes(0));
}

#[test]
fn invalid_binary_gltf_returns_an_error() {
  assert!(model_preview::render_views(b"glTF".to_vec()).is_err());
}
