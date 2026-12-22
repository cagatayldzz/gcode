//! Checks that pictures are taken out of a stream however it arrives in pieces.

use ws_devices::next_picture;

#[test]
fn a_picture_is_taken_whole_without_the_headers_around_it() {
  let mut held = b"--frame\r\n\xff\xd8one".to_vec();
  assert_eq!(next_picture(&mut held), None);
  held.extend_from_slice(b"\xff\xd9\r\n--frame\r\n\xff\xd8two\xff\xd9");
  assert_eq!(next_picture(&mut held), Some(b"\xff\xd8one\xff\xd9".to_vec()));
  assert_eq!(next_picture(&mut held), Some(b"\xff\xd8two\xff\xd9".to_vec()));
  assert_eq!(next_picture(&mut held), None);
}
