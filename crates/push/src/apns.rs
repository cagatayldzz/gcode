//! Apple's push service: the signed token that proves who sends, and the request for one delivery. Only the sender uses it.

use crate::{sender::Delivery, Environment, Failure};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::{
  rand::SystemRandom,
  signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde_json::json;
use std::{
  io,
  sync::{Mutex, PoisonError},
  time::Duration,
};

/// Apple accepts a signed token for an hour and objects to new ones made too often.
const TOKEN_AGE: u64 = 40 * 60;

/// The signing key of the team with its names. It stays in the sender's process.
pub struct Signer {
  key: EcdsaKeyPair,
  key_id: String,
  team_id: String,
  cached: Mutex<Option<(u64, String)>>,
}

// Signing.
impl Signer {
  /// Reads a `.p8` key file as Apple hands it out.
  pub fn new(pem: &str, key_id: String, team_id: String) -> io::Result<Self> {
    let body: String = pem.lines().filter(|line| !line.starts_with("-----")).map(str::trim).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(body).map_err(io::Error::other)?;
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &SystemRandom::new())
      .map_err(|_| io::Error::other("not an Apple push key"))?;
    Ok(Self { key, key_id, team_id, cached: Mutex::new(None) })
  }

  /// The token for requests made now.
  pub fn token(&self, now: u64) -> io::Result<String> {
    let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, token)) = cached.as_ref().filter(|(made, _)| now.saturating_sub(*made) < TOKEN_AGE) {
      return Ok(token.clone());
    }
    let header = json!({ "alg": "ES256", "kid": self.key_id }).to_string();
    let claims = json!({ "iss": self.team_id, "iat": now }).to_string();
    let signed = format!("{}.{}", URL_SAFE_NO_PAD.encode(header), URL_SAFE_NO_PAD.encode(claims));
    let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).map_err(|_| io::Error::other("could not sign"))?;
    let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature));
    *cached = Some((now, token.clone()));
    Ok(token)
  }
}

/// Hands one delivery to Apple.
pub struct Apns {
  client: reqwest::blocking::Client,
  signer: Signer,
  /// The bundle identifier of the app.
  topic: String,
}

// Delivering.
impl Apns {
  /// A client for this app, signing with this key.
  pub fn new(signer: Signer, topic: String) -> io::Result<Self> {
    let client = reqwest::blocking::Client::builder().http2_prior_knowledge().timeout(Duration::from_secs(10)).build().map_err(io::Error::other)?;
    Ok(Self { client, signer, topic })
  }

  /// Sends it. Neither the token nor the payload is written to a log.
  pub fn send(&self, delivery: &Delivery, now: u64) -> Result<(), Failure> {
    let host = match delivery.environment {
      Environment::Sandbox => "api.sandbox.push.apple.com",
      Environment::Production => "api.push.apple.com",
    };
    let topic = match delivery.push_type {
      "liveactivity" => format!("{}.push-type.liveactivity", self.topic),
      _ => self.topic.clone(),
    };
    let bearer = self.signer.token(now).map_err(|error| Failure::Temporary(error.to_string()))?;
    let mut request = self
      .client
      .post(format!("https://{host}/3/device/{}", delivery.token))
      .header("authorization", format!("bearer {bearer}"))
      .header("apns-topic", topic)
      .header("apns-push-type", delivery.push_type)
      .header("apns-priority", delivery.priority.to_string())
      .header("apns-expiration", delivery.expiration.to_string())
      .body(delivery.payload.to_string());
    if let Some(collapse) = &delivery.collapse {
      request = request.header("apns-collapse-id", collapse);
    }
    let answer = request.send().map_err(|error| Failure::Temporary(error.without_url().to_string()))?;
    let status = answer.status().as_u16();
    failure(status, &answer.text().unwrap_or_default())
  }
}

/// What Apple's answer means. A token it does not know is as good as unregistered.
pub fn failure(status: u16, body: &str) -> Result<(), Failure> {
  match status {
    200 => Ok(()),
    410 => Err(Failure::Gone),
    400 if body.contains("BadDeviceToken") => Err(Failure::Gone),
    429 | 500..=599 => Err(Failure::Temporary(format!("Apple answered {status}."))),
    _ => Err(Failure::Refused(format!("Apple answered {status}."))),
  }
}
