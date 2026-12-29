//! The web view that makes the sound: Spotify's player page, one point large so that it stays alive without being seen.

/// The view of the player page. Only macOS has one for now.
#[cfg(target_os = "macos")]
pub(super) use native::View;

#[cfg(not(target_os = "macos"))]
pub(super) use other::View;

/// The system's web view, through `wry`.
#[cfg(target_os = "macos")]
mod native {
  use futures::channel::mpsc::UnboundedSender;
  use gpui_kit::Window;
  use wry::{
    dpi::{LogicalPosition, LogicalSize},
    Rect, WebView, WebViewBuilder,
  };

  /// Spotify's player refuses a browser it does not know, and a bare web view does not say that it is Safari.
  const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

  /// The player page in its view.
  pub(crate) struct View {
    web: WebView,
  }

  impl View {
    /// Loads `page` over `window`; what the page reports arrives on `messages`.
    pub(crate) fn build(page: &str, messages: UnboundedSender<String>, window: &mut Window) -> Result<Self, String> {
      let address = page.to_string();
      let web = WebViewBuilder::new()
        .with_url(page)
        .with_user_agent(USER_AGENT)
        .with_bounds(Rect { position: LogicalPosition::new(0., 0.).into(), size: LogicalSize::new(1., 1.).into() })
        .with_ipc_handler(move |request| {
          let _ = messages.unbounded_send(request.into_body());
        })
        // The page stays where it is; Spotify's own frames are the only others it may load.
        .with_navigation_handler(move |url| url == address || url.starts_with("https://sdk.scdn.co/") || url.starts_with("about:"))
        // Music starts from a button of the app, which the page cannot see as a gesture of its own.
        .with_autoplay(true)
        .with_focused(false)
        .build_as_child(window)
        .map_err(|error| error.to_string())?;
      Ok(Self { web })
    }

    /// Runs a script in the page.
    pub(crate) fn run(&self, script: &str) {
      if let Err(error) = self.web.evaluate_script(script) {
        ws_activity::error("spotify", || format!("could not reach the player page: {error}"));
      }
    }
  }

  /// A player that goes away leaves the account's devices and stops its sound.
  impl Drop for View {
    fn drop(&mut self) {
      let _ = self.web.evaluate_script("window.control('disconnect')");
    }
  }
}

/// Systems whose web view cannot play protected media yet.
#[cfg(not(target_os = "macos"))]
mod other {
  use futures::channel::mpsc::UnboundedSender;
  use gpui_kit::Window;

  /// Never built.
  pub(crate) struct View;

  impl View {
    /// Says that there is no player here.
    pub(crate) fn build(_: &str, _: UnboundedSender<String>, _: &mut Window) -> Result<Self, String> {
      Err(crate::strings::tr("spotifyMacOnly").to_string())
    }

    /// Nothing to run.
    pub(crate) fn run(&self, _: &str) {}
  }
}
