//! Checks SSH profiles: parsing, the command line they produce, and the file.

use ws_storage::{SshProfile, SshProfiles};

#[test]
fn a_connection_text_becomes_a_profile_and_a_command() {
  let profile = SshProfile::parse("deploy@build.example.com:2222").unwrap();
  assert_eq!((profile.user.as_deref(), profile.host.as_str(), profile.port), (Some("deploy"), "build.example.com", 2222));
  let (program, args) = profile.command().unwrap();
  assert_eq!(program, "ssh");
  assert_eq!(args, ["-p", "2222", "--", "deploy@build.example.com"]);
  let plain = SshProfile::parse("example.com").unwrap().command().unwrap();
  assert_eq!(plain.1, ["--", "example.com"]);
}

#[test]
fn text_that_ssh_would_read_as_an_option_is_refused() {
  for bad in ["-oProxyCommand=touch /tmp/x", "host;rm -rf", "user@-host", "host:99999", "host:0", "", "a b"] {
    assert!(SshProfile::parse(bad).is_err(), "{bad:?} should be refused");
  }
  let mut profile = SshProfile::parse("example.com").unwrap();
  profile.identity_file = Some("-oProxyCommand=x".into());
  assert!(profile.command().is_err());
}

#[test]
fn profiles_survive_a_save_and_a_hand_edited_bad_one_is_skipped() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("ssh_profiles.json");
  let mut saved = SshProfiles::default();
  saved.upsert(SshProfile::parse("me@a.example").unwrap());
  let mut again = SshProfile::parse("me@a.example:2200").unwrap();
  again.identity_file = Some("/keys/id_ed25519".into());
  saved.upsert(again);
  saved.save(&path).unwrap();
  let loaded = SshProfiles::load(&path);
  assert_eq!(loaded.profiles.len(), 1);
  assert_eq!((loaded.profiles[0].port, loaded.profiles[0].identity_file.as_deref()), (2200, Some("/keys/id_ed25519")));

  std::fs::write(&path, r#"{"schema_version":1,"profiles":[{"name":"x","host":"-oEvil"},{"name":"ok","host":"ok.example"}]}"#).unwrap();
  let loaded = SshProfiles::load(&path);
  assert_eq!(loaded.profiles.len(), 1);
  assert_eq!(loaded.profiles[0].name, "ok");
  let mut loaded = loaded;
  assert!(loaded.remove("ok") && !loaded.remove("ok"));
}
