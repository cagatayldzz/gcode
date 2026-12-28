//! The application's end of a phone's language requests. Here is decided whether a folder may run a language server at all (its
//! project is listed and trusted, and the server is switched on) and whether an edit may be written; `ws_remote` does the work
//! off the interface thread with servers of its own.

use crate::{
  editor::problems::server_settings,
  host,
  strings::{tr, trf},
  workspace::Workspace,
};
use gpui_kit::*;
use std::{
  path::{Path, PathBuf},
  sync::Arc,
};
use ws_remote::{Cancel, LanguageContext, LanguageError, Languages, Method, Place};

/// The phone's language servers, kept from the first request until mobile access is switched off.
#[derive(Default)]
struct PhoneLanguages(Arc<Languages>);

impl Global for PhoneLanguages {}

/// The words for why there is no answer.
fn words(error: LanguageError) -> String {
  match error {
    LanguageError::Unreadable(ws_remote::BrowseError::Binary) => tr("remoteNotText"),
    LanguageError::Unreadable(_) => tr("remoteNoFile"),
    LanguageError::TooLarge => tr("remoteLanguageTooLarge"),
    LanguageError::Stale => tr("remoteLanguageStale"),
    LanguageError::Unsupported => tr("remoteLanguageUnsupported"),
    LanguageError::Disabled => tr("remoteLanguageDisabled"),
    LanguageError::NoServer => tr("remoteLanguageNoServer"),
    LanguageError::Stopped => tr("remoteLanguageStopped"),
    LanguageError::Silent | LanguageError::Canceled => tr("remoteLanguageSilent"),
    LanguageError::NoRename => tr("remoteLanguageNoRename"),
    LanguageError::TooMuch => tr("remoteLanguageTooMuch"),
    LanguageError::Expired => tr("remoteLanguageExpired"),
    LanguageError::Failed(sentence) => return sentence,
  }
  .to_string()
}

/// Work done off the interface thread.
type Job = Box<dyn FnOnce() -> Result<serde_json::Value, String> + Send>;

/// The work for a language request; `None` for every other request.
pub(crate) fn job(method: &Method, cancel: &Cancel, cx: &mut App) -> Option<Result<Job, String>> {
  match method {
    Method::Language { place, path, version, action } => Some(context(place, cx).map(|context| {
      let languages = cx.default_global::<PhoneLanguages>().0.clone();
      let (path, version, action, cancel) = (path.clone(), version.clone(), action.clone(), cancel.clone());
      Box::new(move || languages.ask(&context, &path, &version, &action, &cancel).map_err(words)) as Job
    })),
    Method::ApplyEdit { plan } => Some(apply(plan, cx)),
    _ => None,
  }
}

/// The folder a request is about with the server choices of a window that lists it and trusts it.
fn context(place: &Place, cx: &App) -> Result<LanguageContext, String> {
  let folder = crate::remote_views::root(place, cx)?;
  let folder = folder.canonicalize().map_err(|_| tr("remoteNoFile").to_string())?;
  approved(folder, cx)
}

/// What the computer allows in a canonical folder. Trust is read now, so that taking it back stops the next request.
fn approved(folder: PathBuf, cx: &App) -> Result<LanguageContext, String> {
  let workspaces: Vec<Entity<Workspace>> = host::windows(cx).into_iter().map(|(_, workspace)| workspace).collect();
  let trusting = workspaces.iter().find(|workspace| workspace.read(cx).project_trusted(&folder, cx));
  let workspace = trusting.ok_or_else(|| tr("remoteLanguageUntrusted").to_string())?.read(cx);
  Ok(LanguageContext { folder, settings: server_settings(workspace.remote_preferences(cx)) })
}

/// The work that writes a previewed edit, after what only the interface knows was checked: trust, and unsaved text.
fn apply(plan: &str, cx: &mut App) -> Result<Job, String> {
  let languages = cx.default_global::<PhoneLanguages>().0.clone();
  let planned = languages.planned(plan).ok_or_else(|| words(LanguageError::Expired))?;
  let context = approved(planned.folder.clone(), cx)?;
  // An editor's unsaved text was made from the file as it is; writing under it would leave the two to fight over it.
  let unsaved: Option<PathBuf> = host::windows(cx).into_iter().find_map(|(_, workspace)| workspace.read(cx).remote_unsaved_among(&planned.files, cx));
  if let Some(path) = unsaved {
    let name = path.strip_prefix(&planned.folder).unwrap_or(&path).display().to_string();
    return Err(trf("remoteLanguageUnsaved", &[&name]));
  }
  let plan = plan.to_string();
  Ok(Box::new(move || languages.apply(&plan, &context.settings).map_err(words)))
}

/// Stops what phones run below a folder that is no longer trusted.
pub(crate) fn revoke(folder: &Path, cx: &App) {
  if let Some(languages) = cx.try_global::<PhoneLanguages>() {
    languages.0.stop_under(folder);
  }
}

/// Stops every server a phone started, as switching mobile access off does.
pub(crate) fn stop(cx: &mut App) {
  if cx.has_global::<PhoneLanguages>() {
    cx.remove_global::<PhoneLanguages>();
  }
}
