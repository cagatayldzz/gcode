//! Reads the default scene of a GLB once and draws it, shaded and orthographic, from any angle.

use crate::strings::tr;
use glam::{Mat4, Quat, Vec2, Vec3};
use gltf::{buffer::Source, mesh::Mode, texture::WrappingMode};
use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, ImageReader, Limits, Rgba, RgbaImage};
use std::{collections::HashMap, io::Cursor, sync::Arc};

/// The named views and the yaw of each, in degrees.
pub(crate) const ANGLES: [(&str, f32); 4] = [("Front", 0.0), ("Right", -90.0), ("Back", 180.0), ("Left", 90.0)];

/// The tilt the model is first seen with, in degrees.
pub(crate) const DEFAULT_PITCH: f32 = -15.0;

/// The side of the first picture, drawn before the size of the view is known.
pub(crate) const PREVIEW_SIZE: u32 = 384;
/// Ceiling for the geometry retained by the software preview.
const MAX_TRIANGLES: usize = 500_000;
/// Bound the amount of scene-tree traversal for a single model.
const MAX_SCENE_NODES: usize = 50_000;
/// Cap decoded texture pixels retained by the preview.
const MAX_TEXTURE_BYTES: usize = 64 * 1024 * 1024;
/// Limit the amount of per-pixel rasterization work for one frame.
const MAX_PIXEL_CHECKS: usize = 40_000_000;

/// The geometry and material information needed to draw one projected face.
struct Triangle {
  points: [Vec3; 3],
  color: [f32; 4],
  uv: [Vec2; 3],
  texture: Option<Arc<RgbaImage>>,
  wrapping: [WrappingMode; 2],
}

/// A model read from a GLB, centered and scaled to fit a unit cube; [`Model::render`] draws it.
pub(crate) struct Model {
  triangles: Vec<Triangle>,
}

impl Model {
  /// Read and normalize embedded GLB geometry for repeated camera renders.
  pub(crate) fn parse(bytes: Vec<u8>) -> Result<Self, String> {
    parse(bytes).map(|triangles| Self { triangles })
  }

  /// The model turned by `yaw` around the vertical axis and tilted by `pitch` (degrees), `zoom` times its fitted size, in a picture of
  /// `width` by `height` pixels: the model is centered, and only the edges of the picture cut it.
  pub(crate) fn render(&self, width: u32, height: u32, yaw: f32, pitch: f32, zoom: f32) -> Result<Arc<RenderImage>, String> {
    render(&self.triangles, width.max(1), height.max(1), yaw, pitch, zoom)
  }
}

/// Walk the selected scene, collect bounded triangle and texture data, and fit its bounds to the preview.
fn parse(bytes: Vec<u8>) -> Result<Vec<Triangle>, String> {
  if !bytes.starts_with(b"glTF") {
    return Err(tr("Expected a binary glTF file. If it uses Git LFS, fetch the model data first.").into());
  }
  let gltf = gltf::Gltf::from_slice(&bytes).map_err(|error| error.to_string())?;
  let buffer = gltf.blob.as_deref().ok_or(tr("The model has no embedded geometry."))?;
  validate_geometry(&gltf, buffer.len())?;
  let scene = gltf.default_scene().or_else(|| gltf.scenes().next()).ok_or(tr("The model has no scene."))?;
  let mut nodes: Vec<_> = scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
  let mut triangles = Vec::new();
  let mut visited = 0;
  let mut textures = HashMap::new();
  let mut texture_bytes = 0;
  let mut low = Vec3::splat(f32::INFINITY);
  let mut high = Vec3::splat(f32::NEG_INFINITY);

  while let Some((node, parent)) = nodes.pop() {
    visited += 1;
    if visited > MAX_SCENE_NODES {
      return Err(tr("The model has too many scene nodes to preview.").into());
    }
    let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    nodes.extend(node.children().map(|child| (child, transform)));
    let Some(mesh) = node.mesh() else { continue };
    for primitive in mesh.primitives() {
      let mode = primitive.mode();
      if !matches!(mode, Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan) {
        continue;
      }
      let position_count = primitive.get(&gltf::Semantic::Positions).map_or(0, |accessor| accessor.count());
      let index_count = primitive.indices().map_or(position_count, |accessor| accessor.count());
      if position_count > MAX_TRIANGLES * 3 || index_count > MAX_TRIANGLES * 3 {
        return Err(tr("The model has too many vertices or indices to preview.").into());
      }
      let reader = primitive.reader(|source| match source.source() {
        Source::Bin => Some(buffer),
        Source::Uri(_) => None,
      });
      let positions: Vec<_> = reader
        .read_positions()
        .ok_or(tr("The model geometry could not be read. The preview requires embedded, uncompressed geometry."))?
        .map(|point| transform.transform_point3(Vec3::from(point)))
        .collect();
      let indices: Vec<_> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None if primitive.indices().is_none() => (0..positions.len() as u32).collect(),
        None => return Err(tr("The model's triangle indices could not be read.").into()),
      };
      let material = primitive.material().pbr_metallic_roughness();
      let color = material.base_color_factor();
      let mut texture = None;
      let mut tex_coords = None;
      let mut wrapping = [WrappingMode::Repeat; 2];
      if let Some(info) = material.base_color_texture() {
        let source = info.texture();
        let sampler = source.sampler();
        wrapping = [sampler.wrap_s(), sampler.wrap_t()];
        let image = source.source();
        if matches!(image.source(), gltf::image::Source::View { .. }) {
          if let std::collections::hash_map::Entry::Vacant(entry) = textures.entry(image.index()) {
            let decoded = decode_texture(image.clone(), buffer, MAX_TEXTURE_BYTES - texture_bytes)?;
            texture_bytes += decoded.as_raw().len();
            entry.insert(Arc::new(decoded));
          }
          texture = textures.get(&image.index()).cloned();
          if let Some(accessor) = primitive.get(&gltf::Semantic::TexCoords(info.tex_coord())) {
            if accessor.count() != position_count {
              return Err(tr("The model's texture coordinates do not match its vertices.").into());
            }
            tex_coords = reader.read_tex_coords(info.tex_coord()).map(|coords| coords.into_f32().map(Vec2::from).collect::<Vec<_>>());
          }
        }
      }
      let step = if mode == Mode::Triangles { 3 } else { 1 };
      for (index, corners) in indices.windows(3).enumerate().step_by(step) {
        if triangles.len() >= MAX_TRIANGLES {
          return Err(tr("The model has too many triangles to preview.").into());
        }
        let first = if mode == Mode::TriangleFan { indices[0] } else { corners[0] };
        let point = |index: u32| positions.get(index as usize).copied().filter(|value| value.is_finite()).ok_or(tr("Invalid model vertex."));
        let mut vertex_indices = [first, corners[1], corners[2]];
        if mode == Mode::TriangleStrip && index % 2 != 0 {
          vertex_indices.swap(0, 1);
        }
        let [a, b, c] = vertex_indices;
        let points = [point(a)?, point(b)?, point(c)?];
        for point in points {
          low = low.min(point);
          high = high.max(point);
        }
        let uv = vertex_indices
          .map(|index| tex_coords.as_ref().and_then(|coords| coords.get(index as usize)).copied().filter(|uv| uv.is_finite()).unwrap_or(Vec2::ZERO));
        triangles.push(Triangle { points, color, uv, texture: texture.clone().filter(|_| tex_coords.is_some()), wrapping });
      }
    }
  }

  let center = low * 0.5 + high * 0.5;
  let radius = ((high * 0.5 - low * 0.5).abs()).max_element();
  if triangles.is_empty() || !radius.is_finite() || radius <= 0.0 {
    return Err(tr("The model has no visible triangle geometry.").into());
  }
  for triangle in &mut triangles {
    triangle.points = triangle.points.map(|point| (point - center) / radius);
  }

  Ok(triangles)
}

// The glTF iterators compute byte ranges from these fields before checking the slice.
fn validate_geometry(gltf: &gltf::Gltf, buffer_len: usize) -> Result<(), String> {
  for view in gltf.views() {
    if matches!(view.buffer().source(), Source::Bin) && view.offset().saturating_add(view.length()) > buffer_len {
      return Err(tr("The model contains a buffer view outside the embedded data.").into());
    }
  }
  for accessor in gltf.accessors() {
    let valid_range = |view: gltf::buffer::View<'_>, offset: usize, count: usize, item_size: usize| {
      let stride = view.stride().unwrap_or(item_size);
      stride >= item_size
        && count
          .checked_sub(1)
          .and_then(|steps| steps.checked_mul(stride))
          .and_then(|span| span.checked_add(item_size))
          .and_then(|length| offset.checked_add(length))
          .is_some_and(|end| end <= view.length())
    };
    let valid_base = accessor.view().is_none_or(|view| valid_range(view, accessor.offset(), accessor.count(), accessor.size()));
    let valid_sparse = accessor.sparse().is_none_or(|sparse| {
      let indices = sparse.indices();
      let values = sparse.values();
      sparse.count() <= accessor.count()
        && valid_range(indices.view(), indices.offset(), sparse.count(), indices.index_type().size())
        && valid_range(values.view(), values.offset(), sparse.count(), accessor.size())
    });
    if !valid_base || !valid_sparse {
      return Err(tr("The model contains an invalid geometry range.").into());
    }
  }
  Ok(())
}

/// Load texture pixels for a supported embedded model image.
fn decode_texture(image: gltf::Image<'_>, buffer: &[u8], budget: usize) -> Result<RgbaImage, String> {
  let gltf::image::Source::View { view, mime_type } = image.source() else { return Err(tr("Expected an embedded texture.").into()) };
  let format = match mime_type {
    "image/png" => ImageFormat::Png,
    "image/jpeg" => ImageFormat::Jpeg,
    _ => return Err(tr("The embedded texture must be PNG or JPEG.").into()),
  };
  let bytes = buffer
    .get(view.offset()..view.offset().saturating_add(view.length()))
    .filter(|_| matches!(view.buffer().source(), Source::Bin))
    .ok_or(tr("The embedded texture could not be read."))?;
  let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
  let mut limits = Limits::default();
  limits.max_image_width = Some(4096);
  limits.max_image_height = Some(4096);
  limits.max_alloc = Some(budget as u64);
  reader.limits(limits);
  let (width, height) = ImageReader::with_format(Cursor::new(bytes), format).into_dimensions().map_err(|error| error.to_string())?;
  if u64::from(width) * u64::from(height) * 4 > budget as u64 {
    return Err(tr("The embedded textures are too large to preview.").into());
  }
  reader.decode().map(|image| image.into_rgba8()).map_err(|error| error.to_string())
}

/// Render the model view into the image used by the editor preview.
fn render(triangles: &[Triangle], width: u32, height: u32, yaw: f32, pitch: f32, zoom: f32) -> Result<Arc<RenderImage>, String> {
  let rotation = Quat::from_rotation_x(pitch.to_radians()) * Quat::from_rotation_y(yaw.to_radians());
  let light = Vec3::new(-0.4, 0.7, 1.0).normalize();
  let (center_x, center_y) = (width as f32 * 0.5, height as f32 * 0.5);
  // The fitted model takes the same share of the shorter side as it did in the square picture.
  let scale = width.min(height) as f32 * 0.5 * 0.52 * zoom;
  let mut pixels = RgbaImage::new(width, height);
  let mut depth = vec![f32::NEG_INFINITY; width as usize * height as usize];
  let mut pixel_checks = 0_u64;
  // A larger picture has more pixels to check for the same model.
  let max_checks =
    (MAX_PIXEL_CHECKS as u64 * u64::from(width) * u64::from(height) / u64::from(PREVIEW_SIZE * PREVIEW_SIZE)).max(MAX_PIXEL_CHECKS as u64);
  for triangle in triangles {
    let [a, b, c] = triangle.points.map(|point| rotation * point);
    let normal = (b - a).cross(c - a);
    if normal.z.abs() < f32::EPSILON {
      continue;
    }
    let facing = normal.normalize() * normal.z.signum();
    let brightness = 0.28 + 0.72 * facing.dot(light).max(0.0);
    let shade = |texel: [u8; 4]| {
      let channel = |index: usize| (f32::from(texel[index]) * (triangle.color[index] * brightness).clamp(0.0, 1.0).sqrt()) as u8;
      // GPUI uploads render images in BGRA order.
      Rgba([channel(2), channel(1), channel(0), 255])
    };
    let flat_color = shade([255; 4]);
    let project = |point: Vec3| Vec3::new(center_x + point.x * scale, center_y - point.y * scale, point.z);
    let [a, b, c] = [project(a), project(b), project(c)];
    let edge = |a: Vec3, b: Vec3, p: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let area = edge(a, b, c);
    let bounds = |low: f32, high: f32, limit: u32| low.floor().max(0.0) as u32..high.ceil().min(limit as f32) as u32;
    let xs = bounds(a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x), width);
    let ys = bounds(a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y), height);
    pixel_checks += (xs.len() * ys.len()) as u64;
    if pixel_checks > max_checks {
      return Err(tr("The model is too complex to preview.").into());
    }
    for y in ys {
      for x in xs.clone() {
        let point = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, 0.0);
        let weights = Vec3::new(edge(b, c, point), edge(c, a, point), edge(a, b, point)) / area;
        if weights.min_element() < 0.0 {
          continue;
        }
        let z = weights.dot(Vec3::new(a.z, b.z, c.z));
        let index = (y * width + x) as usize;
        if z > depth[index] {
          depth[index] = z;
          let color = triangle.texture.as_ref().map_or(flat_color, |texture| {
            let [a, b, c] = triangle.uv;
            let uv = a * weights.x + b * weights.y + c * weights.z;
            let texel = |value: f32, extent: u32, wrapping| {
              let unit = match wrapping {
                WrappingMode::ClampToEdge => value.clamp(0.0, 1.0),
                WrappingMode::Repeat => value.rem_euclid(1.0),
                WrappingMode::MirroredRepeat => 1.0 - (value.rem_euclid(2.0) - 1.0).abs(),
              };
              ((unit * extent as f32) as u32).min(extent - 1)
            };
            shade(texture.get_pixel(texel(uv.x, texture.width(), triangle.wrapping[0]), texel(uv.y, texture.height(), triangle.wrapping[1])).0)
          });
          pixels.put_pixel(x, y, color);
        }
      }
    }
  }
  Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
}
