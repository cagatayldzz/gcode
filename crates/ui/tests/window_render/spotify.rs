//! The Spotify button of the activity bar.

use super::*;

#[gpui_kit::test]
fn the_button_opens_the_page_and_the_code_button_leaves_it(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  enable_extensions(&data, &["spotify"]);
  cx.update(|cx| {
    gpui_kit::init(cx);
    let registry = ws_extensions::Registry::new([ws_spotify::extension()]);
    ws_ui::use_extensions(registry, cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);

  // Nothing runs after the press that opens the page is handled, so the test never reaches the Keychain of the computer.
  cx.update_window(cx.windows()[0], |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("spotify-page").is_none());
    window.click("spotify-view", cx);
  })
  .unwrap();
  // The button sends an action, which arrives after the press.
  cx.update_window(cx.windows()[0], |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("spotify-page").is_some(), "the page took the main area");
    window.click("code-view", cx);
    window.render_frame(cx);
    assert!(window.try_find("spotify-page").is_none(), "the page closed");
  })
  .unwrap();
}
