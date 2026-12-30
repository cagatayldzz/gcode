//! Signing in with the Authorization Code flow with PKCE: the user registers their own app at Spotify and gives only its client id, so
//! there is no secret to keep. Spotify sends the browser back to a loopback address this module listens on.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
  io::{Read as _, Write as _},
  net::TcpListener,
  sync::atomic::{AtomicBool, Ordering},
  time::{Duration, Instant},
};

/// The port Spotify sends the browser back to. It is fixed because the user writes the whole address into their Spotify app.
const PORT: u16 = 43821;

/// The redirect address the user registers. Spotify accepts plain HTTP only for a loopback IP address, not for `localhost`.
pub const REDIRECT_URI: &str = "http://127.0.0.1:43821/callback";

/// What the account is asked to allow: playing in the app (which Spotify gives only with the profile scopes), the player controls and
/// reading the lists the full page shows.
pub const SCOPES: &str = "streaming user-read-email user-read-private user-read-playback-state user-modify-playback-state \
  playlist-read-private playlist-read-collaborative user-library-read user-read-recently-played user-top-read";

/// Where codes and refresh tokens are exchanged for access tokens.
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";

/// How long the user has to finish signing in.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// An access token is renewed this long before Spotify would refuse it.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// The one-time values of a sign-in: the secret verifier, the challenge made from it and the state that ties the answer to the request.
#[derive(Clone, Debug)]
pub struct Pkce {
  pub verifier: String,
  pub challenge: String,
  pub state: String,
}

impl Pkce {
  /// Fresh random values from the system.
  pub fn new() -> Result<Self, String> {
    let random = || {
      let mut bytes = [0; 32];
      getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
      Ok::<_, String>(URL_SAFE_NO_PAD.encode(bytes))
    };
    let verifier = random()?;
    Ok(Self { challenge: Self::challenge_of(&verifier), verifier, state: random()? })
  }

  /// The S256 challenge of a verifier.
  pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
  }
}

/// Whether a text has the shape of a client id, so that a pasted secret or address is refused before it goes anywhere.
pub fn is_client_id(text: &str) -> bool {
  text.len() == 32 && text.chars().all(|letter| letter.is_ascii_alphanumeric())
}

/// Text made safe for the query of an address.
pub(crate) fn encode(text: &str) -> String {
  text
    .bytes()
    .map(|byte| match byte {
      b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(byte).to_string(),
      _ => format!("%{byte:02X}"),
    })
    .collect()
}

/// The page of Spotify where the user allows the access.
pub fn authorize_url(client_id: &str, pkce: &Pkce) -> String {
  format!(
    "https://accounts.spotify.com/authorize?response_type=code&client_id={}&scope={}&redirect_uri={}&state={}&code_challenge_method=S256&code_challenge={}",
    encode(client_id),
    encode(SCOPES),
    encode(REDIRECT_URI),
    encode(&pkce.state),
    encode(&pkce.challenge)
  )
}

/// What the browser's request says: `None` for a request that is not the answer to this sign-in (another path or another state).
pub fn code_from_request(request_line: &str, state: &str) -> Option<Result<String, String>> {
  let target = request_line.strip_prefix("GET ")?.split(' ').next()?;
  let query = target.strip_prefix("/callback?")?;
  let value = |name: &str| query.split('&').find_map(|pair| pair.split_once('=').filter(|(key, _)| *key == name).map(|(_, value)| value));
  if value("state")? != state {
    return None;
  }
  Some(match value("code") {
    Some(code) => Ok(code.to_string()),
    None => Err(value("error").unwrap_or("unknown").to_string()),
  })
}

/// Listens for the browser to come back with the code. It gives up after a while, or as soon as `cancel` is set.
pub fn wait_for_code(state: &str, done_page: &str, cancel: &AtomicBool) -> Result<String, String> {
  let listener = TcpListener::bind(("127.0.0.1", PORT)).map_err(|error| error.to_string())?;
  // Polled, so that a cancelled sign-in frees the port at once.
  listener.set_nonblocking(true).map_err(|error| error.to_string())?;
  let started = Instant::now();
  while !cancel.load(Ordering::Relaxed) && started.elapsed() < SIGN_IN_TIMEOUT {
    let Ok((mut stream, _)) = listener.accept() else {
      std::thread::sleep(Duration::from_millis(100));
      continue;
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = [0; 4096];
    let read = stream.read(&mut request).unwrap_or(0);
    let request = String::from_utf8_lossy(&request[..read]);
    let answer = code_from_request(request.lines().next().unwrap_or_default(), state);
    let (status, body) = if answer.is_some() { ("200 OK", done_page) } else { ("404 Not Found", "") };
    let _ = write!(
      stream,
      "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
      body.len()
    );
    if let Some(answer) = answer {
      return answer;
    }
  }
  Err("cancelled".into())
}

/// What is kept of a sign-in, in the system's credential store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
  pub client_id: String,
  pub refresh_token: String,
}

/// The answer of the token address.
#[derive(Deserialize)]
struct Tokens {
  access_token: String,
  expires_in: u64,
  /// Absent when the old refresh token stays valid.
  refresh_token: Option<String>,
}

/// Sends a form to the token address.
fn token_request(form: &[(&str, &str)]) -> Result<Tokens, String> {
  let mut response = super::api::agent().post(TOKEN_URL).send_form(form.iter().copied()).map_err(|error| error.to_string())?;
  let status = response.status();
  let body = response.body_mut().read_to_string().map_err(|error| error.to_string())?;
  if !status.is_success() {
    return Err(super::api::refusal(status.as_u16(), &body));
  }
  serde_json::from_str(&body).map_err(|error| error.to_string())
}

/// A signed-in account: hands out access tokens, renewing them when they run out.
pub struct Session {
  credentials: Credentials,
  access: Option<(String, Instant)>,
}

impl Session {
  /// A session from stored credentials; the first access token is fetched when it is first needed.
  pub fn new(credentials: Credentials) -> Self {
    Self { credentials, access: None }
  }

  /// Exchanges the code of a finished sign-in.
  pub fn sign_in(client_id: &str, code: &str, pkce: &Pkce) -> Result<Self, String> {
    let tokens = token_request(&[
      ("grant_type", "authorization_code"),
      ("client_id", client_id),
      ("code", code),
      ("redirect_uri", REDIRECT_URI),
      ("code_verifier", &pkce.verifier),
    ])?;
    let refresh_token = tokens.refresh_token.ok_or("Spotify sent no refresh token.")?;
    let mut session = Self::new(Credentials { client_id: client_id.into(), refresh_token });
    session.keep(tokens.access_token, tokens.expires_in);
    Ok(session)
  }

  /// What has to be stored to sign in again later.
  pub fn credentials(&self) -> &Credentials {
    &self.credentials
  }

  /// Keeps an access token until shortly before it expires.
  fn keep(&mut self, token: String, expires_in: u64) {
    let lifetime = Duration::from_secs(expires_in).saturating_sub(EXPIRY_MARGIN);
    self.access = Some((token, Instant::now() + lifetime));
  }

  /// A token Spotify accepts now. Spotify may replace the refresh token on a renewal, so the caller stores [`Self::credentials`]
  /// again when they changed.
  pub fn access_token(&mut self) -> Result<String, String> {
    if let Some((token, until)) = &self.access {
      if Instant::now() < *until {
        return Ok(token.clone());
      }
    }
    let tokens = token_request(&[
      ("grant_type", "refresh_token"),
      ("client_id", &self.credentials.client_id),
      ("refresh_token", &self.credentials.refresh_token),
    ])?;
    if let Some(refresh_token) = tokens.refresh_token {
      self.credentials.refresh_token = refresh_token;
    }
    self.keep(tokens.access_token.clone(), tokens.expires_in);
    Ok(tokens.access_token)
  }
}
