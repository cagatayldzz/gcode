use gpui_kit::base::input::Rope;
use ws_ui::preview_text::PreviewText;

/// A document at the size up to which Markdown is previewed.
fn large_document() -> String {
  "# Title\n\nA paragraph with `code` and a [link](https://a.b).\n\n".repeat(ws_ui::markdown_safety::PREVIEW_LIMIT / 64)
}

#[test]
fn an_unchanged_buffer_is_not_copied_again() {
  let buffer = Rope::from(large_document().as_str());
  let mut slot = None;
  let first = PreviewText::read(&mut slot, &buffer);
  let second = PreviewText::read(&mut slot, &buffer.clone());
  assert_eq!(first.as_ptr(), second.as_ptr());
}

#[test]
fn an_edit_that_keeps_the_length_is_copied_again() {
  let text = large_document();
  let mut buffer = Rope::from(text.as_str());
  let mut slot = None;
  PreviewText::read(&mut slot, &buffer);
  let middle = text.len() / 2;
  buffer.remove(middle..middle + 1);
  buffer.insert(middle, "~");
  let edited = PreviewText::read(&mut slot, &buffer);
  assert_eq!(edited.as_str(), buffer.to_string());
  assert_ne!(edited.as_str(), text);
}

#[test]
fn a_replaced_buffer_is_copied_again() {
  let mut slot = None;
  PreviewText::read(&mut slot, &Rope::from("first"));
  assert_eq!(PreviewText::read(&mut slot, &Rope::from("other")).as_str(), "other");
}

/// Prints what a frame paid before and what it pays now. Run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_cost_of_a_frame() {
  let buffer = Rope::from(large_document().as_str());
  let mut slot = None;
  let kept = PreviewText::read(&mut slot, &buffer);
  let rounds = 1000;
  let started = std::time::Instant::now();
  for _ in 0..rounds {
    // What the preview did before: a copy, then the renderer comparing it with the text it holds.
    let copy = buffer.to_string();
    assert!(std::hint::black_box(&copy) == kept.as_str());
  }
  let copied = started.elapsed() / rounds;
  let started = std::time::Instant::now();
  for _ in 0..rounds {
    std::hint::black_box(PreviewText::read(&mut slot, std::hint::black_box(&buffer)));
  }
  println!("{} bytes: copy and compare {copied:?}, cached {:?}", kept.len(), started.elapsed() / rounds);
}
