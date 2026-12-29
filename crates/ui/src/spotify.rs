//! The Spotify player: signing in, the hidden page that plays the music, the card at the foot of the side column and the full page.
//! The entity outlives the card, so hiding the card leaves the music playing.

pub(crate) mod page;
mod view;
mod web;

use crate::settings::SettingsModel;
use crate::strings::{tr, trf};
use futures::{channel::mpsc, StreamExt as _};
use gpui_kit::{component::input::InputState, *};
use std::{
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
  },
  time::{Duration, Instant},
};
use ws_hosting::{KeychainStore, TokenStore as _};
use ws_spotify_client::{authorize_url, is_client_id, spotify_link, wait_for_code, Api, Credentials, Message, Pkce, Repeat, Session, Track};

/// The id of the extension that switches the player on.
pub(crate) const EXTENSION: &str = "spotify";

/// The Keychain key of the sign-in.
const KEY: &str = "spotify";

/// The volume of a new player, in percent.
const VOLUME: u8 = 80;

/// How much one press of a volume button changes.
const VOLUME_STEP: u8 = 10;

/// Where the sign-in stands.
enum Account {
  /// The Keychain was not read yet.
  Unread,
  Reading,
  SignedOut,
  /// The browser is open; setting the flag gives up.
  SigningIn(Arc<AtomicBool>),
  SignedIn(Arc<Mutex<Session>>),
}

/// The player of one window.
pub(crate) struct Spotify {
  keychain: KeychainStore,
  account: Account,
  web: Option<web::View>,
  /// The id of this player among the account's devices, once it is one.
  device: Option<String>,
  /// The track, and when it was reported, which the position counts on from.
  track: Option<(Track, Instant)>,
  /// The address of the cover and its picture once read.
  cover: (String, Option<Arc<Image>>),
  volume: u8,
  /// Whether the card shows the volume, the link field and signing out.
  expanded: bool,
  error: Option<SharedString>,
  /// Counts the sign-ins, so that the full page reads the lists again after one.
  signed_in: u32,
  client_id: Entity<InputState>,
  link: Entity<InputState>,
  /// Receives what the page reports, for as long as the page lives.
  messages: Task<()>,
  /// Moves the progress bars for as long as the page lives.
  tick: Task<()>,
}

/// The player's card at the foot of a list column beside the rail, while the extension is on and the card was not hidden.
pub(crate) fn mini_player(player: &Entity<Spotify>, settings: &Entity<SettingsModel>, cx: &App) -> Option<AnyElement> {
  let shown = crate::extensions::is_active(EXTENSION, cx) && settings.read(cx).preferences.spotify_card;
  shown.then(|| div().flex_none().w_full().p_2().child(player.clone()).into_any_element())
}

/// The address of the player page, served once for the whole app.
fn page() -> Result<String, String> {
  static PAGE: OnceLock<Result<String, String>> = OnceLock::new();
  PAGE.get_or_init(|| ws_spotify_client::serve().map_err(|error| error.to_string())).clone()
}

/// An access token, storing the sign-in again when Spotify replaced its refresh token. Runs off the interface thread.
fn token(session: &Mutex<Session>, keychain: &KeychainStore) -> Result<String, String> {
  let mut session = session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
  let before = session.credentials().refresh_token.clone();
  let token = session.access_token()?;
  if session.credentials().refresh_token != before {
    store(keychain, session.credentials())?;
  }
  Ok(token)
}

/// Writes the sign-in to the Keychain.
fn store(keychain: &KeychainStore, credentials: &Credentials) -> Result<(), String> {
  let text = serde_json::to_string(credentials).map_err(|error| error.to_string())?;
  keychain.set(KEY, &text)
}

impl Spotify {
  /// A player that has read nothing and made no view yet.
  pub(crate) fn new(keychain: KeychainStore, window: &mut Window, cx: &mut Context<Self>) -> Self {
    Self {
      keychain,
      account: Account::Unread,
      web: None,
      device: None,
      track: None,
      cover: Default::default(),
      volume: VOLUME,
      expanded: false,
      error: None,
      signed_in: 0,
      client_id: cx.new(|cx| InputState::new(window, cx).placeholder(tr("spotifyClientId"))),
      link: cx.new(|cx| InputState::new(window, cx).placeholder(tr("spotifyPasteLink"))),
      messages: Task::ready(()),
      tick: Task::ready(()),
    }
  }

  /// Starts what a card or page on screen needs: reading the stored sign-in, then the player. A page that failed to start is left
  /// alone, so that drawing does not try it over and over.
  pub(crate) fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    match &self.account {
      Account::Unread => self.read_account(window, cx),
      Account::SignedIn(_) if self.web.is_none() && self.error.is_none() => self.start_player(window, cx),
      _ => {}
    }
  }

  /// Forgets the last failure and loads again.
  pub(crate) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.error = None;
    self.load(window, cx);
  }

  /// Whether [`Self::load`] has something to do.
  fn needs_load(&self) -> bool {
    matches!(self.account, Account::Unread) || (matches!(self.account, Account::SignedIn(_)) && self.web.is_none() && self.error.is_none())
  }

  /// What the full page reads the account's lists with, once signed in, and the number of the sign-in it belongs to.
  fn web_api(&self) -> Option<(u32, Arc<Mutex<Session>>, KeychainStore)> {
    match &self.account {
      Account::SignedIn(session) => Some((self.signed_in, session.clone(), self.keychain.clone())),
      _ => None,
    }
  }

  /// Signs in again with the same app, which asks for the permissions added since the last sign-in.
  fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Account::SignedIn(session) = &self.account else { return };
    let client_id = session.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).credentials().client_id.clone();
    self.client_id.update(cx, |input, cx| input.set_value(client_id, window, cx));
    self.stop(cx);
    self.sign_in(window, cx);
  }

  /// Reads the stored sign-in off the interface thread.
  fn read_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.account = Account::Reading;
    let keychain = self.keychain.clone();
    cx.spawn_in(window, async move |this, cx| {
      let stored = cx.background_spawn(async move { keychain.get(KEY) }).await;
      let _ = this.update_in(cx, |this, window, cx| {
        match stored.and_then(|text| serde_json::from_str::<Credentials>(&text).ok()) {
          Some(credentials) => {
            this.account = Account::SignedIn(Arc::new(Mutex::new(Session::new(credentials))));
            this.start_player(window, cx);
          }
          None => this.account = Account::SignedOut,
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// Makes the hidden page and listens to it.
  fn start_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (sender, mut receiver) = mpsc::unbounded::<String>();
    match page().and_then(|page| web::View::build(&page, sender, window)) {
      Ok(web) => {
        self.web = Some(web);
        self.error = None;
        // The player under the list of threads is on screen while the card is closed, so the position moves whenever music plays.
        self.tick = cx.spawn(async move |this, cx| loop {
          cx.background_executor().timer(Duration::from_secs(1)).await;
          let alive = this.update(cx, |this, cx| {
            if this.playing() {
              cx.notify()
            }
          });
          if alive.is_err() {
            break;
          }
        });
        self.messages = cx.spawn(async move |this, cx| {
          while let Some(text) = receiver.next().await {
            if this.update(cx, |this, cx| this.receive(&text, cx)).is_err() {
              break;
            }
          }
        });
      }
      Err(error) => self.fail(trf("spotifyPlayerFailed", &[&error]), cx),
    }
  }

  /// Shows a failure on the card.
  fn fail(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
    let message = message.into();
    ws_activity::error("spotify", || message.to_string());
    self.error = Some(message);
    cx.notify();
  }

  /// Runs a script in the page, when there is one.
  fn script(&self, script: &str) {
    if let Some(web) = &self.web {
      web.run(script);
    }
  }

  /// Acts on one report of the page.
  fn receive(&mut self, text: &str, cx: &mut Context<Self>) {
    let Ok(message) = serde_json::from_str::<Message>(text) else { return };
    match message {
      Message::Loaded => {
        let name = serde_json::Value::from(ws_product::NAME);
        self.script(&format!("window.start({name}, {})", self.volume));
      }
      Message::Token => self.supply_token(cx),
      Message::Ready { device } => {
        self.device = Some(device);
        self.error = None;
      }
      Message::Offline => self.device = None,
      Message::State(track) => {
        self.read_cover(&track.cover, cx);
        self.track = Some((track, Instant::now()));
      }
      Message::Idle => self.track = None,
      Message::Error { code, message } => {
        let shown: SharedString = match code.as_str() {
          "account_error" => tr("spotifyNeedsPremium").to_string().into(),
          "load_error" => tr("spotifyOffline").to_string().into(),
          "autoplay_failed" => tr("spotifyPressPlay").to_string().into(),
          _ => trf("spotifyPlayerFailed", &[&message]).into(),
        };
        self.fail(shown, cx);
      }
    }
    cx.notify();
  }

  /// Answers the page's request for an access token.
  fn supply_token(&mut self, cx: &mut Context<Self>) {
    let Account::SignedIn(session) = &self.account else { return };
    let (session, keychain) = (session.clone(), self.keychain.clone());
    cx.spawn(async move |this, cx| {
      let token = cx.background_spawn(async move { token(&session, &keychain) }).await;
      let _ = this.update(cx, |this, cx| match token {
        Ok(token) => this.script(&format!("window.supplyToken({})", serde_json::Value::from(token))),
        Err(error) => this.fail(trf("spotifySignInFailed", &[&error]), cx),
      });
    })
    .detach();
  }

  /// Reads a new cover off the interface thread.
  fn read_cover(&mut self, address: &str, cx: &mut Context<Self>) {
    if self.cover.0 == address {
      return;
    }
    self.cover = (address.to_string(), None);
    // Spotify's pictures come from its own servers over HTTPS; nothing else is fetched.
    if !address.starts_with("https://") {
      return;
    }
    let address = address.to_string();
    cx.spawn(async move |this, cx| {
      let asked = address.clone();
      let bytes = cx.background_spawn(async move { ws_spotify_client::picture(&asked) }).await;
      let _ = this.update(cx, |this, cx| {
        // A newer track may have taken its place meanwhile.
        if this.cover.0 == address {
          this.cover.1 = bytes.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)));
          cx.notify();
        }
      });
    })
    .detach();
  }

  /// Whether something is playing here.
  pub(crate) fn playing(&self) -> bool {
    self.track.as_ref().is_some_and(|(track, _)| track.playing)
  }

  /// Where the track is now: the reported position and the time that passed since.
  fn position_ms(&self) -> u64 {
    let Some((track, read)) = &self.track else { return 0 };
    let passed = if track.playing { read.elapsed().as_millis() as u64 } else { 0 };
    (track.position_ms + passed).min(track.duration_ms)
  }

  /// Sends a button of the card to the page.
  fn control(&mut self, action: &str) {
    self.script(&format!("window.control('{action}')"));
  }

  /// Turns the volume one step up or down.
  fn change_volume(&mut self, up: bool, cx: &mut Context<Self>) {
    self.set_volume(if up { (self.volume + VOLUME_STEP).min(100) } else { self.volume.saturating_sub(VOLUME_STEP) }, cx);
  }

  /// Sets the volume, in percent.
  fn set_volume(&mut self, volume: u8, cx: &mut Context<Self>) {
    self.volume = volume.min(100);
    self.script(&format!("window.control('volume', {})", self.volume));
    cx.notify();
  }

  /// Makes a Web API call for this device off the interface thread.
  fn call(&mut self, call: impl FnOnce(&Api) -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
    let (Account::SignedIn(session), Some(device)) = (&self.account, &self.device) else {
      return self.fail(tr("spotifyNotReady"), cx);
    };
    let (session, keychain, device) = (session.clone(), self.keychain.clone(), device.clone());
    self.error = None;
    cx.spawn(async move |this, cx| {
      let done = cx.background_spawn(async move { call(&Api::new(token(&session, &keychain)?, device)) }).await;
      if let Err(error) = done {
        let _ = this.update(cx, |this, cx| this.fail(error, cx));
      }
    })
    .detach();
  }

  /// Switches shuffling; the page reports the new state.
  fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
    let on = !self.track.as_ref().is_some_and(|(track, _)| track.shuffle);
    self.call(move |api| api.shuffle(on), cx);
  }

  /// Moves to the next way of starting over.
  fn cycle_repeat(&mut self, cx: &mut Context<Self>) {
    let now = match self.track.as_ref().map_or(0, |(track, _)| track.repeat) {
      1 => Repeat::All,
      2 => Repeat::One,
      _ => Repeat::Off,
    };
    self.call(move |api| api.repeat(now.next()), cx);
  }

  /// Plays the pasted link here.
  fn play_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(link) = spotify_link(&self.link.read(cx).value()) else { return self.fail(tr("spotifyNotALink"), cx) };
    self.link.update(cx, |input, cx| input.set_value("", window, cx));
    self.call(move |api| api.play(&link), cx);
  }

  /// Opens Spotify's page in the browser and waits for the answer.
  fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let client_id = self.client_id.read(cx).value().trim().to_string();
    if !is_client_id(&client_id) {
      return self.fail(tr("spotifyBadClientId"), cx);
    }
    let pkce = match Pkce::new() {
      Ok(pkce) => pkce,
      Err(error) => return self.fail(trf("spotifySignInFailed", &[&error]), cx),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    self.account = Account::SigningIn(cancel.clone());
    self.error = None;
    cx.open_url(&authorize_url(&client_id, &pkce));
    let done_page = tr("spotifySignedInPage").to_string();
    let keychain = self.keychain.clone();
    let waiting = cancel.clone();
    let signed_in = cx.background_spawn(async move {
      let code = wait_for_code(&pkce.state, &done_page, &waiting)?;
      let session = Session::sign_in(&client_id, &code, &pkce)?;
      store(&keychain, session.credentials())?;
      Ok::<_, String>(session)
    });
    cx.spawn_in(window, async move |this, cx| {
      let result = signed_in.await;
      let _ = this.update_in(cx, |this, window, cx| {
        // A cancelled sign-in already left this state.
        if cancel.load(Ordering::Relaxed) {
          return;
        }
        match result {
          // The player starts at once, also when the card was closed while the browser was in front.
          Ok(session) => {
            this.signed_in += 1;
            this.account = Account::SignedIn(Arc::new(Mutex::new(session)));
            this.start_player(window, cx);
          }
          Err(error) => {
            this.account = Account::SignedOut;
            this.fail(trf("spotifySignInFailed", &[&error]), cx);
          }
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  /// Gives up a sign-in that waits for the browser.
  fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
    if let Account::SigningIn(cancel) = &self.account {
      cancel.store(true, Ordering::Relaxed);
      self.account = Account::SignedOut;
      cx.notify();
    }
  }

  /// Stops the player and forgets the sign-in.
  fn sign_out(&mut self, cx: &mut Context<Self>) {
    self.web = None;
    self.messages = Task::ready(());
    self.tick = Task::ready(());
    self.device = None;
    self.track = None;
    self.cover = Default::default();
    self.expanded = false;
    self.error = None;
    self.account = Account::SignedOut;
    let keychain = self.keychain.clone();
    cx.background_spawn(async move { keychain.delete(KEY) }).detach();
    cx.notify();
  }

  /// Stops the sound when the extension is switched off; the sign-in stays for the next time.
  pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
    if self.web.is_none() {
      return;
    }
    self.web = None;
    self.messages = Task::ready(());
    self.tick = Task::ready(());
    self.device = None;
    self.track = None;
    cx.notify();
  }
}
