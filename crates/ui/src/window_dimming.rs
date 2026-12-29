//! Keeps a see-through window dark over bright things. The blur GPUI puts behind a window has the system's tint taken off, so a
//! white page behind it turns the whole window gray. An untouched dark material of macOS holds bright backdrops down and leaves
//! dark ones nearly as they are, so one is laid over that blur and under everything the app draws. The system does the adapting:
//! nothing reads the screen, which would need the screen recording permission.

use objc2::rc::Retained;
use objc2_app_kit::{
  NSAppearance, NSAppearanceCustomization, NSApplication, NSAutoresizingMaskOptions, NSUserInterfaceItemIdentification, NSView,
  NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_foundation::{MainThreadMarker, NSString};

/// Tells the dimming view from the blur of GPUI, which is a visual effect view too.
const IDENTIFIER: &str = "window-dimming";

/// Adds the dimming view to every window that shows the desktop through a blur, or takes it away when `dim` is off. Safe to call
/// again: a window that already is as asked is left alone.
pub(crate) fn sync(dim: bool) {
  // AppKit belongs to the main thread; headless tests run elsewhere and have no windows to change.
  let Some(main) = MainThreadMarker::new() else {
    return;
  };
  for window in NSApplication::sharedApplication(main).windows().iter() {
    let Some(content) = window.contentView() else {
      continue;
    };
    let mut blur = None;
    let mut dimming = None;
    for view in content.subviews().iter() {
      if view.downcast_ref::<NSVisualEffectView>().is_none() {
        continue;
      }
      if view.identifier().is_some_and(|identifier| identifier.to_string() == IDENTIFIER) {
        dimming = Some(view);
      } else {
        blur = Some(view);
      }
    }
    // A window without the blur is opaque, and has nothing to dim.
    match (blur.filter(|_| dim), dimming) {
      (Some(blur), None) => content.addSubview_positioned_relativeTo(&dimming_view(&blur, main), NSWindowOrderingMode::Above, Some(&blur)),
      (None, Some(dimming)) => dimming.removeFromSuperview(),
      _ => {}
    }
  }
}

/// A dark material the size of the blur, following it as the window is resized.
fn dimming_view(blur: &NSView, main: MainThreadMarker) -> Retained<NSVisualEffectView> {
  let view = NSVisualEffectView::initWithFrame(main.alloc(), blur.frame());
  view.setIdentifier(Some(&NSString::from_str(IDENTIFIER)));
  view.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
  view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
  // Also while another app is in front, which is when a bright window is likely to be behind.
  view.setState(NSVisualEffectState::Active);
  // Dark whatever the system shows: the app can be dark while the system is light. The name is spelled out because reading
  // AppKit's constant for it takes `unsafe`.
  view.setAppearance(NSAppearance::appearanceNamed(&NSString::from_str("NSAppearanceNameDarkAqua")).as_deref());
  view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
  view
}
