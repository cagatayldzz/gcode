//! Counts what a message box allocates each time it changes or only notifies. One test in a binary of its own, since the counter
//! is of the whole process.

use gpui_kit::component::input::TextareaState;
use gpui_kit::{AppContext, TestAppContext};
use stats_alloc::{Region, StatsAlloc, INSTRUMENTED_SYSTEM};
use std::{alloc::System, borrow::Cow, path::PathBuf};
use ws_ui::attachment_tokens::{drop_deleted, sync_tokens};

/// Counts every allocation of this test binary.
#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// Observing a box that nothing changed in allocates nothing for plain text, and little for unchanged attachments.
#[gpui_kit::test]
fn observing_an_unchanged_box_stays_within_its_allocations(cx: &mut TestAppContext) {
  cx.update(gpui_kit::init);
  let images: Vec<PathBuf> = (1..=20).map(|number| PathBuf::from(format!("/scratch/pictures/shot-{number}.png"))).collect();
  let marks: String = (1..=20).map(|number| format!("[Image #{number}] ")).collect();
  let window = cx.add_empty_window();
  for (name, text, attachments) in [
    ("plain", "Please look at the failing build and tell me why. ".repeat(4), Vec::new()),
    ("multibyte", "Lütfen derlemeye bak, neden bozuk? こんにちは 👋 ".repeat(4), Vec::new()),
    ("20 attachments", marks, images),
  ] {
    window.update(|window, cx| {
      let input = cx.new(|cx| TextareaState::new(window, cx));
      input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
      let (mut kept, mut marked) = (attachments.clone(), Vec::new());
      // The first observation makes the tokens; the ones counted find them made.
      let first = Region::new(ALLOCATOR);
      drop_deleted(&input, &mut kept, &mut marked, window, cx);
      sync_tokens(&input, &kept, cx);
      let made = first.change();
      let region = Region::new(ALLOCATOR);
      drop_deleted(&input, &mut kept, &mut marked, window, cx);
      sync_tokens(&input, &kept, cx);
      let change = region.change();
      println!(
        "{name}: first {} allocations, {} bytes; unchanged {} allocations, {} bytes",
        made.allocations + made.reallocations,
        made.bytes_allocated,
        change.allocations + change.reallocations,
        change.bytes_allocated
      );
      assert_eq!(input.read(cx).tokens().len(), attachments.len());
      assert_eq!(kept, attachments);
      // The bounds keep the gain: plain text costs nothing, and tokens that stand are not built again.
      let most = if attachments.is_empty() { 0 } else { 10 };
      assert!(change.allocations + change.reallocations <= most, "{name}: {change:?}");
      // What saving the unsent message compares with: a copy of the text before, the text borrowed from the box now.
      let region = Region::new(ALLOCATOR);
      let copied = input.read(cx).value();
      let copy = region.change();
      let region = Region::new(ALLOCATOR);
      let borrowed = Cow::from(input.read(cx).text().slice(..));
      assert!(borrowed == text.as_str());
      let compared = region.change();
      println!(
        "{name}: copy of the text {} allocations, {} bytes; borrowed {} allocations",
        copy.allocations + copy.reallocations,
        copy.bytes_allocated,
        compared.allocations + compared.reallocations
      );
      assert_eq!(compared.allocations + compared.reallocations, 0, "{name}: {compared:?}");
      drop(copied);
      // Taking one mark out of the box: its attachment goes and the later marks are numbered anew.
      if !attachments.is_empty() {
        input.update(cx, |input, cx| input.set_value(text.replace("[Image #3] ", ""), window, cx));
        let region = Region::new(ALLOCATOR);
        drop_deleted(&input, &mut kept, &mut marked, window, cx);
        sync_tokens(&input, &kept, cx);
        let change = region.change();
        println!("one of {name} deleted: {} allocations, {} bytes", change.allocations + change.reallocations, change.bytes_allocated);
        assert_eq!((kept.len(), input.read(cx).tokens().len()), (19, 19));
      }
    });
  }
  // The queue of held messages: taking the first of a hundred moves the others and allocates nothing.
  let mut later: Vec<String> = (0..100).map(|number| format!("message {number}")).collect();
  let region = Region::new(ALLOCATOR);
  for number in 0..100 {
    let next = later.remove(0);
    assert!(next.ends_with(char::from_digit(number % 10, 10).expect("one digit")));
  }
  println!("queue of 100 drained: {} allocations", region.change().allocations);
}
