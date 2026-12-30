//! What a paired phone does with the tool servers of a listed project. The files, the approvals and the trust are the ones the
//! project's settings on the computer use; what is shown, and what a change may do, is decided by `ws-remote`.

use crate::{host, remote::RemoteAccess, strings::tr, trust_gate, workspace::Workspace};
use gpui_kit::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ws_remote::{ToolChange, ToolPlace, ToolRefusal};

/// What the window that lists a project knows about its servers.
struct Listing {
  workspace: Entity<Workspace>,
  profile_file: PathBuf,
  project: PathBuf,
  key: PathBuf,
  trust: ws_storage::Trust,
  trusted: bool,
}

// Naming the place for `ws-remote`.
impl Listing {
  /// The files and the trust a request is judged against.
  fn place(&self) -> ToolPlace<'_> {
    ToolPlace { profile_file: &self.profile_file, project: &self.project, key: &self.key, trusted: self.trusted }
  }
}

/// The words for why a change is refused.
fn words(refusal: ToolRefusal) -> String {
  match refusal {
    ToolRefusal::Untrusted => tr("remoteMergeUntrusted"),
    ToolRefusal::Stale => tr("remoteToolServersStale"),
    ToolRefusal::Gone => tr("remoteToolServersGone"),
    ToolRefusal::Hidden => tr("remoteToolServersHidden"),
    ToolRefusal::ReadOnly => tr("remoteToolServersReadOnly"),
    ToolRefusal::Exists => tr("remoteToolServersExists"),
    ToolRefusal::Name => tr("remoteToolServersName"),
    ToolRefusal::Draft => tr("remoteToolServersDraft"),
  }
  .to_string()
}

/// Finds the window that lists the project and reads its trust as it is on disk now.
fn listing(project: &str, cx: &App) -> Result<Listing, String> {
  let lists = |workspace: &Entity<Workspace>| workspace.read(cx).remote_projects().iter().any(|(path, _)| path == project);
  let (_, workspace) = host::windows(cx).into_iter().find(|(_, workspace)| lists(workspace)).ok_or_else(|| tr("remoteNoProject").to_string())?;
  let project = Path::new(project).to_path_buf();
  let settings = workspace.read(cx).remote_settings().read(cx);
  let trust = settings.trust_from_disk();
  let profile_file = settings.profile.dir().join("tool_servers.json");
  let trusted = trust_gate::trusted(&trust, &project);
  Ok(Listing { key: trust_gate::key(&project), workspace, profile_file, project, trust, trusted })
}

/// The servers of a project, and whether this computer lets phones change them.
pub(crate) fn list(project: &str, cx: &App) -> Result<Value, String> {
  let listing = listing(project, cx)?;
  let mut told = ws_remote::list_tool_servers(&listing.place(), &listing.trust);
  told["manageable"] = json!(cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::tool_servers_allowed));
  Ok(told)
}

/// Makes one change a phone asked for. Nothing is started by it: an assistant that starts later follows the files and approvals.
pub(crate) fn change(project: &str, revision: &str, change: &ToolChange, cx: &mut App) -> Result<Value, String> {
  if !cx.try_global::<RemoteAccess>().is_some_and(RemoteAccess::tool_servers_allowed) {
    return Err(tr("remoteToolServersOff").to_string());
  }
  let listing = listing(project, cx)?;
  let plan = ws_remote::plan_tool_change(&listing.place(), &listing.trust, revision, change).map_err(words)?;
  // The error of a file can quote it, so only the plain sentence reaches the phone.
  let failed = |_: std::io::Error| tr("remoteToolServersFailed").to_string();
  if plan.changes_trust() {
    let model = listing.workspace.read(cx).remote_settings().clone();
    model.update(cx, |model, cx| model.change_trust(|trust| plan.apply(trust), cx)).map_err(failed)?;
  }
  if let Some((file, name, definition)) = &plan.write {
    ws_storage::set_tool_server(file, name, definition.clone()).map_err(failed)?;
  }
  // The connector list and the project's settings show the files and approvals.
  cx.refresh_windows();
  Ok(json!({}))
}
