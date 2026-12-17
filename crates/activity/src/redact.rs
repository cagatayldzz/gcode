//! Finds likely credentials in text and hides their values.
//!
//! The same rules protect three places: a diff before it is sent to an AI service, every line of the activity log, and the crash
//! reports. Detection is by shape (key prefixes, private key blocks, `password = value` assignments, sensitive file names), so it
//! is a safety net, not a guarantee. Nothing here ever returns, logs or formats a matched value: a [`Finding`] names only the
//! kind and the place.

use regex::Regex;
use std::{ops::Range, sync::LazyLock};

/// What replaces a hidden value. The kind stays, so a reader knows what was there.
fn placeholder(kind: &str) -> String {
  format!("[REDACTED:{kind}]")
}

/// Where a likely credential was found. It carries no part of the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
  /// What it looks like, such as `private key` or `API token`.
  pub kind: &'static str,
  /// The file of a diff the finding is in.
  pub file: Option<String>,
  /// The line in the new version of the file (the nearest one for a removed line); 0 when not known.
  pub line: usize,
}

/// One detection rule: a kind, a pattern and whether the value is the `value` group (else the whole match).
struct Rule {
  kind: &'static str,
  pattern: Regex,
  grouped: bool,
}

/// Compile a rule whose pattern is part of this file and therefore always valid.
fn rule(kind: &'static str, pattern: &str, grouped: bool) -> Rule {
  Rule { kind, pattern: Regex::new(pattern).expect("a built-in redaction pattern is valid"), grouped }
}

/// The rules, compiled once.
static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
  vec![
    rule("AWS access key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", false),
    rule("GitHub token", r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{20,})\b", false),
    rule("GitLab token", r"\bglpat-[A-Za-z0-9_\-]{20,}", false),
    rule("Slack token", r"\bxox[abposr]-[A-Za-z0-9\-]{10,}", false),
    rule("API key", r"\bsk-[A-Za-z0-9_\-]{20,}", false),
    rule("Google API key", r"\bAIza[0-9A-Za-z_\-]{35}\b", false),
    rule("Stripe key", r"\b[sr]k_(?:live|test)_[0-9A-Za-z]{16,}", false),
    rule("JSON web token", r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}", false),
    rule("password in a URL", r"://[^\s/:@]+:(?P<value>[^\s/@]{3,})@", true),
    rule("bearer token", r"(?i)\bbearer\s+(?P<value>[A-Za-z0-9._~+/\-]{16,}=*)", true),
    rule(
      "secret value",
      r#"(?i)[\w.\-]*(?:api[_\-]?key|secret|token|passw(?:or)?d|passwd|private[_\-]?key|access[_\-]?key|auth)[\w.\-]*["']?\s*[:=]\s*["']?(?P<value>[^\s"',;]{8,})"#,
      true,
    ),
  ]
});

/// The start of a private key block.
static KEY_BEGIN: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----").expect("a built-in redaction pattern is valid"));

/// The end of a private key block.
static KEY_END: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----").expect("a built-in redaction pattern is valid"));

/// Whether a value that follows `password =` and similar looks like a real secret, not code or a placeholder: it needs digits and
/// letters, or to be long with base64 characters, and it must not be an expression or an obvious stand-in.
fn looks_secret(value: &str) -> bool {
  let lower = value.to_ascii_lowercase();
  const STAND_INS: [&str; 10] = ["example", "changeme", "placeholder", "your", "xxxx", "****", "redacted", "undefined", "dummy", "sample"];
  if value.starts_with(['$', '{', '<', '%', '@']) || value.contains(['(', ')']) || STAND_INS.iter().any(|word| lower.contains(word)) {
    return false;
  }
  if ["process.env", "os.environ", "getenv", "secrets.", "env."].iter().any(|code| lower.contains(code)) {
    return false;
  }
  let has_digit = value.chars().any(|c| c.is_ascii_digit());
  let has_letter = value.chars().any(|c| c.is_ascii_alphabetic());
  (has_digit && has_letter) || (value.len() >= 20 && value.contains(['+', '/', '=']))
}

/// The ranges of `line` that hold a likely credential, with their kind, in order and without overlaps.
fn matches(line: &str) -> Vec<(Range<usize>, &'static str)> {
  let mut found: Vec<(Range<usize>, &'static str)> = Vec::new();
  for rule in RULES.iter() {
    for captures in rule.pattern.captures_iter(line) {
      let whole = captures.get(0).map(|found| found.range());
      let range = if rule.grouped { captures.name("value").map(|found| found.range()) } else { whole };
      let Some(range) = range else { continue };
      if rule.grouped && rule.kind == "secret value" && !looks_secret(&line[range.clone()]) {
        continue;
      }
      found.push((range, rule.kind));
    }
  }
  // The earliest and longest match wins where rules overlap, so one value is hidden once.
  found.sort_by(|a, b| a.0.start.cmp(&b.0.start).then(b.0.end.cmp(&a.0.end)));
  let mut kept: Vec<(Range<usize>, &'static str)> = Vec::new();
  for item in found {
    if kept.last().is_none_or(|last| item.0.start >= last.0.end) {
      kept.push(item);
    }
  }
  kept
}

/// `line` with every likely credential replaced.
fn redact_line(line: &str) -> String {
  let found = matches(line);
  if found.is_empty() {
    return line.to_owned();
  }
  let mut text = String::with_capacity(line.len());
  let mut at = 0;
  for (range, kind) in found {
    text.push_str(&line[at..range.start]);
    text.push_str(&placeholder(kind));
    at = range.end;
  }
  text.push_str(&line[at..]);
  text
}

/// Hides every likely credential in `text`: a log line, an error message, a report. A private key block is hidden whole, even across lines.
pub fn redact_text(text: &str) -> String {
  let mut in_key = false;
  let mut lines: Vec<String> = Vec::new();
  for line in text.split('\n') {
    lines.push(redact_key_aware(line, &mut in_key));
  }
  lines.join("\n")
}

/// A line that carries this marker is a known stand-in (a test fixture, a self-test of a scanner): `scan_diff` does not ask the user about
/// it. The value is still hidden before anything is sent, so the marker only silences the question.
pub const ALLOW_MARKER: &str = "credential:allow";

/// Whether the key header at `range` is only mentioned (inside a string, a pattern or a comment about it) and does not start a key: a real
/// PEM block has the header alone on its line, while a mention sits next to a quote or backtick.
fn is_quoted_mention(line: &str, range: &Range<usize>) -> bool {
  let before = line[..range.start].chars().next_back();
  let after = line[range.end..].chars().next();
  before.is_some_and(|c| matches!(c, '\'' | '"' | '`')) || after.is_some_and(|c| matches!(c, '\'' | '"' | '`'))
}

/// Redacts one line while following private key blocks: the begin line, the lines inside and the end line are one secret.
fn redact_key_aware(line: &str, in_key: &mut bool) -> String {
  if *in_key {
    if KEY_END.is_match(line) {
      *in_key = false;
    }
    return placeholder("private key");
  }
  // A header written inside quotes is text about a key, not a key: the line goes through the ordinary rules.
  if KEY_BEGIN.find(line).is_some_and(|found| !is_quoted_mention(line, &found.range())) {
    // A block that ends on the same line (a key on one line) is not left open.
    *in_key = !KEY_END.is_match(line);
    return placeholder("private key");
  }
  redact_line(line)
}

/// Parts of a variable name that mark a credential, compared in upper case.
const CREDENTIAL_PARTS: [&str; 9] = ["TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "API_KEY", "APIKEY", "PRIVATE_KEY", "ACCESS_KEY"];

/// Variables that give access to credentials without carrying one themselves: sockets of agents that hold keys, and cluster configuration.
const CREDENTIAL_NAMES: [&str; 5] = ["SSH_AUTH_SOCK", "SSH_AGENT_PID", "GPG_AGENT_INFO", "KUBECONFIG", "DOCKER_AUTH_CONFIG"];

/// Prefixes of the variables of cloud providers, which are credentials or choose which ones are used.
const CREDENTIAL_PREFIXES: [&str; 3] = ["AWS_", "AZURE_", "GCP_"];

/// Cloud variables that only name a region and give no access.
const HARMLESS: [&str; 3] = ["AWS_REGION", "AWS_DEFAULT_REGION", "AWS_PAGER"];

/// Whether the variable `name` holds, or gives access to, a credential.
pub fn is_credential_name(name: &str) -> bool {
  let upper = name.to_ascii_uppercase();
  if HARMLESS.contains(&upper.as_str()) {
    return false;
  }
  CREDENTIAL_NAMES.contains(&upper.as_str())
    || CREDENTIAL_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
    || CREDENTIAL_PARTS.iter().any(|part| upper.contains(part))
}

/// Whether a file name usually holds credentials: environment files, private keys, key stores.
pub fn is_sensitive_file(path: &str) -> bool {
  let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
  let template = ["example", "sample", "template", "dist"].iter().any(|word| name.ends_with(&format!(".{word}")));
  if template {
    return false;
  }
  name == ".env"
    || name.starts_with(".env.")
    || matches!(name.as_str(), "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | ".netrc" | ".pgpass" | "credentials.json" | "service-account.json")
    || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"].iter().any(|extension| name.ends_with(extension))
}

/// What a line of a unified diff is.
enum DiffLine<'a> {
  /// `diff --git a/x b/y`: a new file starts (with its path).
  File(&'a str),
  /// `@@ -a,b +c,d @@`: a hunk starts at this line of the new file.
  Hunk(usize),
  /// Other header lines (`index`, `---`, `+++`, `new file mode`).
  Header,
  /// A line of a hunk: its first character is `+`, `-` or a space.
  Body,
}

/// Tell what a diff line is. Lines before the first hunk of a file are headers, and so are `---` and `+++` there.
fn classify(line: &str, in_hunk: bool) -> DiffLine<'_> {
  if let Some(rest) = line.strip_prefix("diff --git ") {
    let path = rest.rsplit_once(" b/").map_or(rest, |(_, path)| path);
    return DiffLine::File(path);
  }
  if let Some(rest) = line.strip_prefix("@@ ") {
    let start =
      rest.split_whitespace().find_map(|part| part.strip_prefix('+')).and_then(|part| part.split(',').next()).and_then(|number| number.parse().ok());
    return DiffLine::Hunk(start.unwrap_or(0));
  }
  // An empty line is the end of the text, not a line of the hunk (a context line is at least its leading space).
  if !in_hunk || line.is_empty() {
    return DiffLine::Header;
  }
  DiffLine::Body
}

/// Walks a unified diff and calls `visit` for each body line with its file, new line number and text (without the `+`/`-`/space).
fn walk_diff(diff: &str, mut visit: impl FnMut(Option<&str>, usize, char, &str)) {
  let (mut file, mut in_hunk, mut line_number) = (None::<&str>, false, 0usize);
  for line in diff.split('\n') {
    match classify(line, in_hunk) {
      DiffLine::File(path) => {
        file = Some(path);
        in_hunk = false;
      }
      DiffLine::Hunk(start) => {
        in_hunk = true;
        line_number = start;
      }
      DiffLine::Header => {}
      DiffLine::Body => {
        let mut characters = line.chars();
        let marker = characters.next().unwrap_or(' ');
        let text = characters.as_str();
        visit(file, line_number, marker, text);
        if marker != '-' {
          line_number += 1;
        }
      }
    }
  }
}

/// The likely credentials in a unified diff: every place a value would leave the machine. Nothing of the values is kept.
pub fn scan_diff(diff: &str) -> Vec<Finding> {
  let mut findings: Vec<Finding> = Vec::new();
  let mut sensitive_reported: Vec<String> = Vec::new();
  let mut in_key = false;
  walk_diff(diff, |file, line, _, text| {
    if let Some(path) = file.filter(|path| is_sensitive_file(path)) {
      if !sensitive_reported.iter().any(|reported| reported == path) {
        sensitive_reported.push(path.to_owned());
        findings.push(Finding { kind: "sensitive file", file: Some(path.to_owned()), line: 0 });
      }
      return;
    }
    // A marked line is a known stand-in: no question for the user (its value is still hidden in what is sent).
    if !in_key && text.contains(ALLOW_MARKER) {
      return;
    }
    let was_in_key = in_key;
    let hidden = redact_key_aware(text, &mut in_key);
    if hidden == placeholder("private key") {
      // One finding for a whole block: the line it starts on.
      if !was_in_key {
        findings.push(Finding { kind: "private key", file: file.map(str::to_owned), line });
      }
      return;
    }
    for (_, kind) in matches(text) {
      findings.push(Finding { kind, file: file.map(str::to_owned), line });
    }
  });
  findings
}

/// The diff with every likely credential hidden. The content of a sensitive file is replaced whole, because such a file is a secret as a whole.
pub fn redact_diff(diff: &str) -> String {
  let (mut file, mut in_hunk, mut in_key) = (None::<String>, false, false);
  let mut out: Vec<String> = Vec::new();
  for line in diff.split('\n') {
    match classify(line, in_hunk) {
      DiffLine::File(path) => {
        file = Some(path.to_owned());
        in_hunk = false;
        out.push(line.to_owned());
      }
      DiffLine::Hunk(_) => {
        in_hunk = true;
        out.push(line.to_owned());
      }
      DiffLine::Header => out.push(line.to_owned()),
      DiffLine::Body => {
        let mut characters = line.chars();
        let marker = characters.next().unwrap_or(' ');
        let text = characters.as_str();
        if file.as_deref().is_some_and(is_sensitive_file) {
          out.push(format!("{marker}{}", placeholder("sensitive file")));
        } else {
          out.push(format!("{marker}{}", redact_key_aware(text, &mut in_key)));
        }
      }
    }
  }
  out.join("\n")
}
