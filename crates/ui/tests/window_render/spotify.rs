//! The Spotify button of the activity bar.

use super::*;

/// Stands for the Spotify extension, which is only a switch with this id.
struct Switch;

impl ws_extensions::Extension for Switch {
  fn info(&self) -> &ws_extensions::Info {
    const INFO: ws_extensions::Info = ws_extensions::Info::new("spotify", "Spotify", "", "test", "0.0.0", "icons/music.svg");
    &INFO
  }
}

#[gpui_kit::test]
fn the_button_opens_the_player_card_and_closes_it_again(cx: &mut TestAppContext) {
  let data = scratch_data_dir();
  enable_extensions(&data, &["spotify"]);
  cx.update(|cx| {
    gpui_kit::init(cx);
    let registry = ws_extensions::Registry::new([std::sync::Arc::new(Switch) as std::sync::Arc<dyn ws_extensions::Extension>]);
    ws_ui::use_extensions(registry, cx);
    ws_ui::init(cx);
    ws_ui::open_window(Profile::default_profile(), cx);
  });
  draw_every_window(cx);

  // Nothing runs between the presses, so the test never reaches the Keychain of the computer.
  cx.update_window(cx.windows()[0], |_, window, cx| {
    window.render_frame(cx);
    assert!(window.try_find("spotify-card").is_none());
    window.click("spotify-toggle", cx);
    window.render_frame(cx);
    assert!(window.try_find("spotify-card").is_some(), "the card opened");
    window.click("spotify-toggle", cx);
    window.render_frame(cx);
    assert!(window.try_find("spotify-card").is_none(), "the card closed");
  })
  .unwrap();
}
