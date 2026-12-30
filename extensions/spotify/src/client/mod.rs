//! Spotify without its desktop app: signing in with the user's own Spotify app registration (PKCE), the few Web API calls the player
//! needs, and the page that plays the music inside a web view.

mod api;
mod auth;
mod library;
mod link;
mod message;
mod page;

pub use api::{picture, Api, Repeat};
pub use auth::{authorize_url, code_from_request, is_client_id, wait_for_code, Credentials, Pkce, Session, REDIRECT_URI, SCOPES};
pub use library::{entries, history, lacks_permission, Entry, History, Library, Profile, Span};
pub use link::{spotify_link, web_address};
pub use message::{Message, Track};
pub use page::{answer, serve};
