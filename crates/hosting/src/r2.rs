//! A copy of the newest backup in a Cloudflare R2 bucket, through R2's S3 interface. The bucket holds one object, which every upload
//! replaces. The choice is in `r2.json` in the data folder; the secret access key is only in the credential store. The backup file is
//! sent as it is: its secrets are already sealed.

use crate::{
  transport::{agent, check_endpoint},
  TokenStore,
};
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::{fs, io, path::Path, time::Duration};

/// The file of the choice, in the data folder.
const FILE: &str = "r2.json";

/// The name of the secret access key in the credential store.
pub const SECRET_KEY: &str = "r2-secret-access-key";

/// The most bytes a download may have; a backup with saved file versions stays well below.
const DOWNLOAD_LIMIT: u64 = 1024 * 1024 * 1024;

/// What a download says while nothing was uploaded to the bucket.
const NO_BACKUP: &str = "The bucket has no backup yet.";

/// How long one transfer may take.
const TIMEOUT: Duration = Duration::from_secs(120);

/// How long a failed upload waits before it is tried again on its own.
const RETRY_SECONDS: u64 = 60 * 60;

/// Where the copy goes, and what the last upload did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct R2Config {
  pub account_id: String,
  pub bucket: String,
  pub access_key_id: String,
  /// The backup file that was uploaded last.
  pub uploaded: Option<String>,
  /// When it was, in seconds since 1970.
  pub uploaded_at: Option<u64>,
  /// When an upload was last tried.
  pub attempted_at: Option<u64>,
  /// Why the last try failed.
  pub error: Option<String>,
}

// The stored choice and the addresses that follow from it.
impl R2Config {
  /// The saved choice; `None` when R2 is not set up.
  pub fn load(data_dir: &Path) -> Option<Self> {
    let root: Value = serde_json::from_str(&fs::read_to_string(data_dir.join(FILE)).ok()?).ok()?;
    let text = |key: &str| root[key].as_str().map(str::to_owned);
    let config = Self {
      account_id: text("account_id")?,
      bucket: text("bucket")?,
      access_key_id: text("access_key_id")?,
      uploaded: text("uploaded"),
      uploaded_at: root["uploaded_at"].as_u64(),
      attempted_at: root["attempted_at"].as_u64(),
      error: text("error"),
    };
    config.check().ok().map(|()| config)
  }

  /// Writes the choice.
  pub fn save(&self, data_dir: &Path) -> io::Result<()> {
    let root = json!({
      "account_id": self.account_id, "bucket": self.bucket, "access_key_id": self.access_key_id, "uploaded": self.uploaded,
      "uploaded_at": self.uploaded_at, "attempted_at": self.attempted_at, "error": self.error,
    });
    ws_storage::write_atomic(&data_dir.join(FILE), format!("{root:#}\n").as_bytes())
  }

  /// Forgets the choice. The object in the bucket stays.
  pub fn remove(data_dir: &Path) -> io::Result<()> {
    match fs::remove_file(data_dir.join(FILE)) {
      Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
      _ => Ok(()),
    }
  }

  /// Refuses values that would change the address they are put into.
  pub fn check(&self) -> Result<(), String> {
    let only = |text: &str, extra: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    if !only(&self.account_id, ".") {
      return Err("Enter the account ID: the letters and digits on the R2 overview page.".into());
    }
    if !only(&self.bucket, "-.") || self.bucket.starts_with('.') {
      return Err("Enter the bucket's name: letters, digits, dots and dashes.".into());
    }
    if !only(&self.access_key_id, "") {
      return Err("Enter the access key ID of an R2 API token.".into());
    }
    Ok(())
  }

  /// The address of the account's S3 interface.
  pub fn endpoint(&self) -> String {
    format!("https://{}.r2.cloudflarestorage.com", self.account_id)
  }

  /// The path of the one object, inside the bucket.
  fn object_path(&self) -> String {
    format!("/{}/{}-latest-backup", self.bucket, ws_product::slug())
  }
}

/// Bytes as lower-case hexadecimal.
fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// HMAC-SHA256 of `data` under `key`.
fn mac(key: &[u8], data: &str) -> Vec<u8> {
  let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
  mac.update(data.as_bytes());
  mac.finalize().into_bytes().to_vec()
}

/// A time as the signature writes it, `20130524T000000Z`.
pub fn amz_date(seconds: u64) -> String {
  // The civil date of a day number, counted in 400-year cycles that start on 1 March.
  let shifted = seconds / 86_400 + 719_468;
  let day_of_era = shifted % 146_097;
  let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
  let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
  let month_from_march = (5 * day_of_year + 2) / 153;
  let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
  let month = if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 };
  let year = year_of_era + shifted / 146_097 * 400 + u64::from(month <= 2);
  let time = seconds % 86_400;
  format!("{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z", time / 3_600, time / 60 % 60, time % 60)
}

/// What an AWS Signature Version 4 request is signed with.
pub struct Signer<'a> {
  pub access_key_id: &'a str,
  pub secret_access_key: &'a str,
  /// `auto` for R2.
  pub region: &'a str,
}

// The signature of one request.
impl Signer<'_> {
  /// The `Authorization` header of a request without a query. `headers` are every header that is signed, named in lower case and
  /// sorted by name, and include `x-amz-content-sha256` and `x-amz-date`.
  pub fn authorization(&self, method: &str, path: &str, headers: &[(&str, String)], payload_hash: &str, date: &str) -> String {
    let canonical: String = headers.iter().map(|(name, value)| format!("{name}:{}\n", value.trim())).collect();
    let signed = headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
    let request = format!("{method}\n{path}\n\n{canonical}\n{signed}\n{payload_hash}");
    let day = &date[..8];
    let scope = format!("{day}/{}/s3/aws4_request", self.region);
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hex(&Sha256::digest(request.as_bytes())));
    let key =
      [day, self.region, "s3", "aws4_request"].iter().fold(format!("AWS4{}", self.secret_access_key).into_bytes(), |key, part| mac(&key, part));
    format!("AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={signed},Signature={}", self.access_key_id, hex(&mac(&key, &to_sign)))
  }
}

/// One signed request for the object. `body` makes it an upload; without one it is a download. Redirects are not followed, so the
/// signature never goes to another address.
fn request(config: &R2Config, secret: &str, endpoint: &str, body: Option<&[u8]>, now: u64) -> Result<Vec<u8>, String> {
  config.check()?;
  check_endpoint(endpoint)?;
  let path = config.object_path();
  let host = endpoint.split_once("://").map_or(endpoint, |(_, host)| host).trim_end_matches('/').to_owned();
  let (date, payload_hash) = (amz_date(now), hex(&Sha256::digest(body.unwrap_or_default())));
  let headers = [("host", host), ("x-amz-content-sha256", payload_hash.clone()), ("x-amz-date", date.clone())];
  let signer = Signer { access_key_id: &config.access_key_id, secret_access_key: secret, region: "auto" };
  let method = if body.is_some() { "PUT" } else { "GET" };
  let authorization = signer.authorization(method, &path, &headers, &payload_hash, &date);
  let url = format!("{}{path}", endpoint.trim_end_matches('/'));
  let agent = agent(TIMEOUT);
  let response = match body {
    Some(body) => {
      agent.put(&url).header("x-amz-content-sha256", &payload_hash).header("x-amz-date", &date).header("authorization", &authorization).send(body)
    }
    None => agent.get(&url).header("x-amz-content-sha256", &payload_hash).header("x-amz-date", &date).header("authorization", &authorization).call(),
  };
  let mut response = response.map_err(|error| format!("Could not reach R2: {error}"))?;
  match response.status().as_u16() {
    200 => response.body_mut().with_config().limit(DOWNLOAD_LIMIT).read_to_vec().map_err(|error| format!("Could not read R2's answer: {error}")),
    401 | 403 => Err("R2 refused the key. Check the access key and that its token may read and write this bucket.".into()),
    404 if body.is_none() => Err(NO_BACKUP.into()),
    404 => Err("R2 has no bucket of that name.".into()),
    status => Err(format!("R2 answered with HTTP {status}.")),
  }
}

/// Replaces the object with `bytes`. `endpoint` is [`R2Config::endpoint`] except in tests.
pub fn upload(config: &R2Config, secret: &str, endpoint: &str, bytes: &[u8], now: u64) -> Result<(), String> {
  request(config, secret, endpoint, Some(bytes), now).map(|_| ())
}

/// The object's bytes.
pub fn download(config: &R2Config, secret: &str, endpoint: &str, now: u64) -> Result<Vec<u8>, String> {
  request(config, secret, endpoint, None, now)
}

/// Whether the keys open the bucket, without writing anything to it.
pub fn probe(config: &R2Config, secret: &str, endpoint: &str, now: u64) -> Result<(), String> {
  match download(config, secret, endpoint, now) {
    Err(error) if error != NO_BACKUP => Err(error),
    _ => Ok(()),
  }
}

/// Uploads the backup file `newest` when R2 is set up and does not have it yet, and records the outcome. A failure waits an hour before
/// the next try unless `asked`, which also uploads a file that was sent before. `None` when there was nothing to do.
pub fn mirror(data_dir: &Path, store: &dyn TokenStore, newest: Option<&str>, now: u64, asked: bool) -> Option<Result<(), String>> {
  let mut config = R2Config::load(data_dir)?;
  let Some(newest) = newest else { return asked.then(|| Err("There is no backup yet. Back up first.".into())) };
  let done = config.uploaded.as_deref() == Some(newest);
  let waiting = config.error.is_some() && config.attempted_at.is_some_and(|tried| now.saturating_sub(tried) < RETRY_SECONDS);
  if !asked && (done || waiting) {
    return None;
  }
  let result = fs::read(newest).map_err(|error| format!("Could not read the backup {newest}: {error}")).and_then(|bytes| {
    let secret = store.get(SECRET_KEY).ok_or("The secret access key is not in the credential store. Save it again.")?;
    upload(&config, &secret, &config.endpoint(), &bytes, now)
  });
  config.attempted_at = Some(now);
  config.error = result.as_ref().err().cloned();
  if result.is_ok() {
    (config.uploaded, config.uploaded_at) = (Some(newest.to_owned()), Some(now));
  }
  if let Err(error) = config.save(data_dir) {
    eprintln!("Could not record the R2 upload: {error}");
  }
  Some(result)
}
