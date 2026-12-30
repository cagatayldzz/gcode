//! Copies of the backups in a Cloudflare R2 bucket, through R2's S3 interface. Each backup is its own object, named with the time it
//! was made, and the same retention as in the local folder removes the old ones. The choice is in `r2.json` in the data folder; the
//! secret access key is only in the credential store. A backup file is sent as it is: its secrets are already sealed.

use crate::{
  transport::{agent, check_endpoint},
  TokenStore,
};
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::{
  fs, io,
  path::Path,
  sync::atomic::{AtomicU64, Ordering},
  time::Duration,
};
use ureq::SendBody;
use ws_storage::{auto_name, parse_auto_name, prune_plan, BackupSettings};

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

/// How far one upload has got. The thread that sends writes it and the interface reads it, so both counts are atomic.
#[derive(Debug, Default)]
pub struct Transfer {
  /// The bytes handed to the connection so far.
  sent: AtomicU64,
  /// The bytes of the whole backup; zero until the file has been read.
  total: AtomicU64,
}

// What a progress bar asks.
impl Transfer {
  /// The bytes sent and the bytes to send.
  pub fn snapshot(&self) -> (u64, u64) {
    (self.sent.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
  }
}

/// The request body of an upload: the backup's bytes, counted as the connection takes them.
struct Counted<'a> {
  rest: &'a [u8],
  transfer: &'a Transfer,
}

// Each read is one more piece on its way.
impl io::Read for Counted<'_> {
  /// Copies the next piece and adds its length to the count.
  fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
    let read = io::Read::read(&mut self.rest, buffer)?;
    self.transfer.sent.fetch_add(read as u64, Ordering::Relaxed);
    Ok(read)
  }
}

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
    let root: Value = serde_json::from_str(&fs::read_to_string(ws_storage::data_file(data_dir, FILE)).ok()?).ok()?;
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
    ws_storage::write_atomic(&ws_storage::data_file(data_dir, FILE), format!("{root:#}\n").as_bytes())
  }

  /// Forgets the choice. The object in the bucket stays.
  pub fn remove(data_dir: &Path) -> io::Result<()> {
    match fs::remove_file(ws_storage::data_file(data_dir, FILE)) {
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

  /// The bucket's page in the Cloudflare dashboard.
  pub fn dashboard_url(&self) -> String {
    // A bucket kept in one jurisdiction has it behind the account ID, and the dashboard puts it in the path instead.
    let (account, jurisdiction) = self.account_id.split_once('.').unwrap_or((&self.account_id, "default"));
    format!("https://dash.cloudflare.com/{account}/r2/{jurisdiction}/buckets/{}", self.bucket)
  }

  /// The path of the object `key`, which starts with the bucket.
  fn object_path(&self, key: &str) -> String {
    format!("/{}/{key}", self.bucket)
  }
}

/// A backup that is in the bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteBackup {
  /// The name of its object.
  pub key: String,
  /// When it was made, in seconds since 1970; `None` for the single copy that earlier versions replaced on every upload.
  pub made: Option<u64>,
}

/// The name of the single object that earlier versions kept. It is still offered for a restore and never removed.
fn single_copy_key() -> String {
  format!("{}-latest-backup", ws_product::slug())
}

/// The name a backup file has in the bucket: its own when the app named it, otherwise the name of a backup made at `now`.
fn object_key(file: &str, now: u64) -> String {
  let slug = ws_product::slug();
  let name = Path::new(file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
  // Only names of this shape are listed again, so anything else is renamed rather than lost among other files.
  if parse_auto_name(&slug, &name).is_some() {
    name
  } else {
    auto_name(&slug, now)
  }
}

/// The backups in the answer of a listing, the newest first and the single copy last. Other files of the bucket are left out, so
/// they are never offered or removed.
fn listed(xml: &str) -> Vec<RemoteBackup> {
  let slug = ws_product::slug();
  let mut found: Vec<RemoteBackup> = xml
    .split("<Key>")
    .skip(1)
    .filter_map(|rest| {
      // The names the app gives hold nothing that XML would escape.
      let key = rest.split_once("</Key>")?.0;
      let made = parse_auto_name(&slug, key);
      (made.is_some() || key == single_copy_key()).then(|| RemoteBackup { key: key.to_owned(), made })
    })
    .collect();
  found.sort_by_key(|backup| std::cmp::Reverse(backup.made));
  found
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
  /// The `Authorization` header of a request. A query in `path` has its parameters sorted by name and already encoded. `headers` are every header that is signed, named in lower case and
  /// sorted by name, and include `x-amz-content-sha256` and `x-amz-date`.
  pub fn authorization(&self, method: &str, path: &str, headers: &[(&str, String)], payload_hash: &str, date: &str) -> String {
    let canonical: String = headers.iter().map(|(name, value)| format!("{name}:{}\n", value.trim())).collect();
    let signed = headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
    // The signature covers the path and the query on their own lines.
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let request = format!("{method}\n{path}\n{query}\n{canonical}\n{signed}\n{payload_hash}");
    let day = &date[..8];
    let scope = format!("{day}/{}/s3/aws4_request", self.region);
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hex(&Sha256::digest(request.as_bytes())));
    let key =
      [day, self.region, "s3", "aws4_request"].iter().fold(format!("AWS4{}", self.secret_access_key).into_bytes(), |key, part| mac(&key, part));
    format!("AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={signed},Signature={}", self.access_key_id, hex(&mac(&key, &to_sign)))
  }
}

/// One signed request to the bucket. `path` starts with the bucket and may carry a query; `body` is what a `PUT` sends. Redirects
/// are not followed, so the signature never goes to another address. An upload counts what it has sent in `transfer`.
#[allow(clippy::too_many_arguments)]
fn request(
  config: &R2Config,
  secret: &str,
  endpoint: &str,
  method: &str,
  path: &str,
  body: Option<&[u8]>,
  now: u64,
  transfer: &Transfer,
) -> Result<Vec<u8>, String> {
  config.check()?;
  check_endpoint(endpoint)?;
  let host = endpoint.split_once("://").map_or(endpoint, |(_, host)| host).trim_end_matches('/').to_owned();
  let (date, payload_hash) = (amz_date(now), hex(&Sha256::digest(body.unwrap_or_default())));
  let headers = [("host", host), ("x-amz-content-sha256", payload_hash.clone()), ("x-amz-date", date.clone())];
  let signer = Signer { access_key_id: &config.access_key_id, secret_access_key: secret, region: "auto" };
  let authorization = signer.authorization(method, path, &headers, &payload_hash, &date);
  let url = format!("{}{path}", endpoint.trim_end_matches('/'));
  let agent = agent(TIMEOUT);
  let response = match body {
    Some(body) => {
      transfer.sent.store(0, Ordering::Relaxed);
      transfer.total.store(body.len() as u64, Ordering::Relaxed);
      // The body is read piece by piece so it can be counted. The length is named, because S3 refuses a chunked upload.
      let mut counted = Counted { rest: body, transfer };
      agent
        .put(&url)
        .header("x-amz-content-sha256", &payload_hash)
        .header("x-amz-date", &date)
        .header("authorization", &authorization)
        .header("content-length", body.len().to_string())
        .send(SendBody::from_reader(&mut counted))
    }
    None => {
      let empty = if method == "DELETE" { agent.delete(&url) } else { agent.get(&url) };
      empty.header("x-amz-content-sha256", &payload_hash).header("x-amz-date", &date).header("authorization", &authorization).call()
    }
  };
  let mut response = response.map_err(|error| format!("Could not reach R2: {error}"))?;
  match response.status().as_u16() {
    200 | 204 => {
      response.body_mut().with_config().limit(DOWNLOAD_LIMIT).read_to_vec().map_err(|error| format!("Could not read R2's answer: {error}"))
    }
    401 | 403 => Err("R2 refused the key. Check the access key and that its token may read and write this bucket.".into()),
    // A listing of a bucket that is not there also answers 404, so only a missing object means there is no backup.
    404 if method == "GET" && !path.contains('?') => Err(NO_BACKUP.into()),
    404 => Err("R2 has no bucket of that name.".into()),
    status => Err(format!("R2 answered with HTTP {status}.")),
  }
}

/// Writes `bytes` as the object `key`, counting the progress in `transfer`. `endpoint` is [`R2Config::endpoint`] except in tests.
pub fn upload(config: &R2Config, secret: &str, endpoint: &str, key: &str, bytes: &[u8], now: u64, transfer: &Transfer) -> Result<(), String> {
  request(config, secret, endpoint, "PUT", &config.object_path(key), Some(bytes), now, transfer).map(|_| ())
}

/// The bytes of the object `key`.
pub fn download(config: &R2Config, secret: &str, endpoint: &str, key: &str, now: u64) -> Result<Vec<u8>, String> {
  request(config, secret, endpoint, "GET", &config.object_path(key), None, now, &Transfer::default())
}

/// The backups in the bucket, the newest first. One answer holds 1000 names, far more than retention keeps.
pub fn list(config: &R2Config, secret: &str, endpoint: &str, now: u64) -> Result<Vec<RemoteBackup>, String> {
  let path = format!("/{}?list-type=2&prefix={}-", config.bucket, ws_product::slug());
  let answer = request(config, secret, endpoint, "GET", &path, None, now, &Transfer::default())?;
  Ok(listed(&String::from_utf8_lossy(&answer)))
}

/// Removes the backups that retention no longer keeps. The one just uploaded stays, even when another machine's clock is ahead.
pub fn prune(config: &R2Config, secret: &str, endpoint: &str, settings: &BackupSettings, uploaded: &str, now: u64) -> Result<(), String> {
  // The single copy has no time, so retention does not see it.
  let timed: Vec<(String, u64)> =
    list(config, secret, endpoint, now)?.into_iter().filter_map(|backup| backup.made.map(|made| (backup.key, made))).collect();
  let times: Vec<u64> = timed.iter().map(|(_, made)| *made).collect();
  for index in prune_plan(&times, settings) {
    let key = &timed[index].0;
    if key != uploaded {
      request(config, secret, endpoint, "DELETE", &config.object_path(key), None, now, &Transfer::default())?;
    }
  }
  Ok(())
}

/// Whether the keys open the bucket, without writing anything to it.
pub fn probe(config: &R2Config, secret: &str, endpoint: &str, now: u64) -> Result<(), String> {
  list(config, secret, endpoint, now).map(|_| ())
}

/// Uploads the backup file `newest` when R2 is set up and does not have it yet, and records the outcome. A failure waits an hour before
/// the next try unless `asked`, which also uploads a file that was sent before. `None` when there was nothing to do.
pub fn mirror(
  data_dir: &Path,
  store: &dyn TokenStore,
  newest: Option<&str>,
  now: u64,
  asked: bool,
  transfer: &Transfer,
) -> Option<Result<(), String>> {
  let mut config = R2Config::load(data_dir)?;
  let Some(newest) = newest else { return asked.then(|| Err("There is no backup yet. Back up first.".into())) };
  let done = config.uploaded.as_deref() == Some(newest);
  let waiting = config.error.is_some() && config.attempted_at.is_some_and(|tried| now.saturating_sub(tried) < RETRY_SECONDS);
  if !asked && (done || waiting) {
    return None;
  }
  let result = fs::read(newest).map_err(|error| format!("Could not read the backup {newest}: {error}")).and_then(|bytes| {
    let secret = store.get(SECRET_KEY).ok_or("The secret access key is not in the credential store. Save it again.")?;
    let (endpoint, key) = (config.endpoint(), object_key(newest, now));
    upload(&config, &secret, &endpoint, &key, &bytes, now, transfer)?;
    // The copy is safe by now, so old ones that could not be removed only go to the log and are tried after the next upload.
    if let Err(error) = prune(&config, &secret, &endpoint, &BackupSettings::load(data_dir), &key, now) {
      ws_activity::error("backup", || format!("Could not remove old backups from R2: {error}"));
    }
    Ok(())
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
