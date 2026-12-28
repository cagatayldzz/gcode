//! What the video player is served: the ranges of bytes it asks for and the kind of each file.

use std::path::Path;
use ws_ui::video_player::{media_type, piece, span, Piece};

/// The forms of a `Range` header, and those that do not fit the file.
#[test]
fn ranges_are_read_and_cut_to_the_file() {
  assert_eq!(span(None, 10), Some((0, 9)));
  assert_eq!(span(Some("bytes=0-1"), 10), Some((0, 1)));
  assert_eq!(span(Some("bytes=4-"), 10), Some((4, 9)));
  assert_eq!(span(Some("bytes=-3"), 10), Some((7, 9)));
  assert_eq!(span(Some("bytes=8-99"), 10), Some((8, 9)));
  assert_eq!(span(Some("bytes=10-"), 10), None);
  assert_eq!(span(Some("items=0-1"), 10), None);
  assert_eq!(span(None, 0), None);
}

/// A long file is given in pieces.
#[test]
fn one_answer_is_no_longer_than_a_chunk() {
  let (start, end) = span(Some("bytes=100-"), 1 << 40).unwrap_or_default();
  assert_eq!((start, end - start + 1), (100, 4 * 1024 * 1024));
}

/// The bytes of a range come from the file, with the length of the whole.
#[test]
fn a_piece_is_read_from_the_file() -> std::io::Result<()> {
  let folder = tempfile::tempdir()?;
  let video = folder.path().join("clip.mp4");
  std::fs::write(&video, b"0123456789")?;
  assert_eq!(piece(&video, Some("bytes=2-4"))?, Some(Piece { bytes: b"234".to_vec(), start: 2, total: 10 }));
  assert_eq!(piece(&video, Some("bytes=20-"))?, None);
  Ok(())
}

/// The extension names the kind, whatever its case.
#[test]
fn the_kind_follows_the_extension() {
  assert_eq!(media_type(Path::new("Screen Recording.MOV")), "video/quicktime");
  assert_eq!(media_type(Path::new("clip.mp4")), "video/mp4");
  assert_eq!(media_type(Path::new("clip.webm")), "video/webm");
}
