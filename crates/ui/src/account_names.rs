//! Whose sign-in an agent account is: the person's name from the files the agent keeps, and the masked form shown on screen.

use crate::strings::{tr, trf};
use gpui_kit::{App, Global};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ws_storage::AgentPreferences;

/// What stands in for the hidden letters. Its length is fixed, so that it does not tell how long the word is.
const HIDDEN: &str = "***";

/// The full name behind each sign-in that says it, by the agent's id and the id of an added account. A global, so that the
/// workspace which reads them and the conversations which show them name an account the same way.
#[derive(Default)]
pub(crate) struct AccountNames(pub(crate) HashMap<(String, Option<String>), String>);

// One set of names serves every window: the sign-ins are the same in all of them.
impl Global for AccountNames {}

/// What each sign-in of an assistant is called, its own first. People are shown by their masked name, so that neither a name nor
/// an email can be read off a shared screen; an account whose person is not known keeps its label.
pub(crate) fn labels(agents: &AgentPreferences, agent: &str, cx: &App) -> Vec<(Option<String>, String)> {
  let names = cx.try_global::<AccountNames>();
  let added = agents.accounts.iter().filter(|account| account.agent == agent);
  let accounts = std::iter::once((None, tr("commonBuiltIn"))).chain(added.map(|account| (Some(account.id.clone()), account.name.as_str())));
  let (ids, labels): (Vec<_>, Vec<_>) = accounts
    .map(|(id, label)| {
      let person = names.and_then(|names| names.0.get(&(agent.to_string(), id.clone())));
      (id, person.map_or_else(|| masked_label(label), |person| masked(person)))
    })
    .unzip();
  ids.into_iter().zip(told_apart(labels)).collect()
}

/// The file an agent describes its sign-in in; `folder` is that of an added account, `None` the agent's own sign-in.
pub(crate) fn sign_in_file(agent: &str, folder: Option<PathBuf>) -> Option<PathBuf> {
  ws_conversation::provider(agent)?.sign_in_file(folder, &|name| std::env::var_os(name))
}

/// The full name of the person signed in, read from the agent's own file; `None` when the file does not say. Reads the disk, so
/// call it off the interface thread.
pub(crate) fn read_name(agent: &str, file: &Path) -> Option<String> {
  let kept: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
  ws_conversation::provider(agent)?.person_name(&kept)
}

/// The email and the plan of the person signed in, from the agent's own file, for an agent whose status command does not say
/// them. Reads the disk, so call it off the interface thread.
pub(crate) fn read_email_and_plan(agent: &str, file: &Path) -> (Option<String>, Option<String>) {
  let read = || {
    let kept: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    Some(ws_conversation::provider(agent)?.email_and_plan(&kept))
  };
  read().unwrap_or_default()
}

/// Hides all but the first two letters of each word: `Ada Lovelace` becomes `Ad*** Lo***`. At least one letter of a longer word
/// stays hidden.
pub(crate) fn masked(name: &str) -> String {
  let mask = |word: &str| {
    let shown = word.chars().count().saturating_sub(1).clamp(1, 2);
    word.chars().take(shown).chain(HIDDEN.chars()).collect::<String>()
  };
  name.split_whitespace().map(mask).collect::<Vec<_>>().join(" ")
}

/// The label of an account whose person is not known: an email is masked without its host, any other label is not personal.
pub(crate) fn masked_label(label: &str) -> String {
  label.split_once('@').map_or_else(|| label.to_owned(), |(user, _)| masked(user))
}

/// Numbers the labels that repeat, since two sign-ins of one person would otherwise look the same.
pub(crate) fn told_apart(labels: Vec<String>) -> Vec<String> {
  labels
    .iter()
    .enumerate()
    .map(|(at, label)| match labels[..at].iter().filter(|earlier| *earlier == label).count() {
      0 => label.clone(),
      earlier => trf("accountNamesLabel", &[&label, &(earlier + 1)]),
    })
    .collect()
}
