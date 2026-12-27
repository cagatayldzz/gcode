//! The tokens of a message box follow its text and its attachments, also where work is skipped because nothing changed.

use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, AppContext, Entity, TestAppContext, Window};
use std::path::PathBuf;
use ws_ui::attachment_tokens::{drop_deleted, sync_tokens};

/// Runs `check` on an empty message box.
fn with_box(cx: &mut TestAppContext, check: impl FnOnce(&Entity<TextareaState>, &mut Window, &mut App)) {
  cx.update(gpui_kit::init);
  cx.add_empty_window().update(|window, cx| {
    let input = cx.new(|cx| TextareaState::new(window, cx));
    check(&input, window, cx);
  });
}

/// Pictures with these names.
fn pictures(names: &[&str]) -> Vec<PathBuf> {
  names.iter().map(|name| PathBuf::from(format!("/scratch/{name}.png"))).collect()
}

/// Puts `text` into the box.
fn write(input: &Entity<TextareaState>, text: &str, window: &mut Window, cx: &mut App) {
  input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
}

/// What each token of the box stands on and names.
fn tokens(input: &Entity<TextareaState>, cx: &App) -> Vec<(String, String)> {
  input.read(cx).tokens().iter().map(|span| (span.token().text().to_string(), span.token().id().to_string())).collect()
}

/// A token whose attachment is gone, moved or replaced does not stay, although the text is the same.
#[gpui_kit::test]
fn stale_tokens_are_cleared_and_replaced(cx: &mut TestAppContext) {
  with_box(cx, |input, window, cx| {
    write(input, "bak 👋 [Image #1] ve [Image #2]", window, cx);
    sync_tokens(input, &pictures(&["a", "b"]), cx);
    let named = |mark: &str, name: &str| (mark.to_string(), format!("/scratch/{name}.png"));
    assert_eq!(tokens(input, cx), [named("[Image #1]", "a"), named("[Image #2]", "b")]);
    sync_tokens(input, &pictures(&["b", "a"]), cx);
    assert_eq!(tokens(input, cx), [named("[Image #1]", "b"), named("[Image #2]", "a")]);
    sync_tokens(input, &pictures(&["b"]), cx);
    assert_eq!(tokens(input, cx), [named("[Image #1]", "b")]);
    sync_tokens(input, &[], cx);
    assert!(tokens(input, cx).is_empty());
  });
}

/// A mark the box cannot make a token of stays plain text, and the others become tokens all the same.
#[gpui_kit::test]
fn a_refused_mark_leaves_the_others(cx: &mut TestAppContext) {
  with_box(cx, |input, window, cx| {
    // The accent joins the closing bracket, so the mark does not end between two characters.
    write(input, "[Image #1] [Image #2]\u{301} [Image #3]", window, cx);
    let attachments = pictures(&["a", "b", "c"]);
    for _ in 0..2 {
      sync_tokens(input, &attachments, cx);
      let marks: Vec<_> = tokens(input, cx).into_iter().map(|(mark, _)| mark).collect();
      assert_eq!(marks, ["[Image #1]", "[Image #3]"]);
    }
  });
}

/// Deleting a mark takes its attachment along, numbers the later ones anew and leaves the cursor where it was.
#[gpui_kit::test]
fn a_deleted_mark_renumbers_the_rest(cx: &mut TestAppContext) {
  with_box(cx, |input, window, cx| {
    let (mut attachments, mut marked) = (pictures(&["a", "b", "c"]), Vec::new());
    write(input, "ç [Image #1] [Image #2] [Image #3]", window, cx);
    drop_deleted(input, &mut attachments, &mut marked, window, cx);
    assert_eq!(marked, attachments);
    write(input, "ç [Image #1]  [Image #3]", window, cx);
    input.update(cx, |input, cx| input.set_selected_range(2..2, cx));
    drop_deleted(input, &mut attachments, &mut marked, window, cx);
    assert_eq!(attachments, pictures(&["a", "c"]));
    assert_eq!(marked, attachments);
    assert_eq!(input.read(cx).value(), "ç [Image #1]  [Image #2]");
    assert_eq!(input.read(cx).cursor(), 2);
    // With the last attachment gone by other means, what had a mark is forgotten.
    attachments.clear();
    drop_deleted(input, &mut attachments, &mut marked, window, cx);
    assert!(marked.is_empty());
  });
}
