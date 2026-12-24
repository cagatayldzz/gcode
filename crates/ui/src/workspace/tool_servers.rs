//! The tool servers and instruction files of a project: what is listed in its settings, approving a server and what an assistant
//! is started with.

use super::*;
use crate::strings::trf;
use ws_storage::{project_tool_servers, tool_servers_in, ToolServer, PROJECT_TOOL_FILE};

/// The files that tell assistants how to work in a project.
pub(crate) const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// What a new file of the profile's servers holds.
const EMPTY_SERVERS: &str = "{\n  \"mcpServers\": {}\n}\n";

/// One server as the settings of a project list it.
#[derive(Clone)]
pub(crate) struct ListedServer {
  pub server: ToolServer,
  /// It comes from the project's own file rather than the profile's.
  pub from_project: bool,
  pub approved: bool,
}

/// What a start of an assistant says about tool servers.
#[derive(Default)]
pub(crate) struct ToolChoice {
  /// Project servers that must not start.
  pub blocked: Vec<String>,
  /// Allowed servers the assistant has to be given: the profile's, and the project's for a program that does not read its file.
  pub added: serde_json::Map<String, serde_json::Value>,
}

impl Workspace {
  /// Where the profile's servers are written.
  fn profile_servers_file(&self, cx: &App) -> PathBuf {
    self.settings.read(cx).profile.dir().join("tool_servers.json")
  }

  /// The servers of the profile and of the project files `folder` sees, each with whether `project` allows it.
  pub(crate) fn listed_servers(&self, project: &Path, folder: &Path, cx: &App) -> Vec<ListedServer> {
    let settings = self.settings.read(cx);
    let key = crate::trust_gate::key(project);
    let listed = |server: ToolServer, from_project: bool| {
      let approved = settings.trust.tool_approved(&key, &server.name, &server.signature());
      ListedServer { server, from_project, approved }
    };
    let profile = tool_servers_in(&self.profile_servers_file(cx));
    let own = project_tool_servers(folder).into_iter().map(|server| listed(server, true));
    own.chain(profile.into_iter().map(|server| listed(server, false))).collect()
  }

  /// What an assistant of `project` working in `folder` is told: nothing of the project's file runs unless it was allowed.
  pub(super) fn tool_choice(&self, project: &Path, folder: &Path, reads_project: bool, cx: &App) -> ToolChoice {
    let mut choice = ToolChoice::default();
    for listed in self.listed_servers(project, folder, cx) {
      let ListedServer { server, from_project, approved } = listed;
      match (from_project, approved) {
        // Blocked by name, so one definition that was not allowed blocks every server of that name.
        (true, false) => choice.blocked.push(server.name),
        // The project's definition is kept over the profile's of the same name.
        (from_project, true) if !from_project || !reads_project => {
          choice.added.entry(server.name).or_insert(server.definition);
        }
        _ => {}
      }
    }
    choice
  }

  /// Allows one definition of a server in `project`, or takes that back; the next start of an assistant follows it.
  pub(crate) fn set_server_approved(&mut self, project: &Path, server: &ToolServer, approved: bool, window: &mut Window, cx: &mut Context<Self>) {
    let key = crate::trust_gate::key(project);
    let (name, signature) = (server.name.clone(), server.signature());
    let saved = self.settings.update(cx, |model, cx| model.change_trust(|trust| trust.set_tool_approved(&key, &name, &signature, approved), cx));
    if let Err(error) = saved {
      window.push_notification(crate::failure(trf("toolServersTheApprovalWasNotSavedError", &[&error])), cx);
    }
  }

  /// Opens a file of the settings in the editor, writing `start` into it when it is not there.
  fn edit_settings_file(&mut self, path: PathBuf, start: &str, window: &mut Window, cx: &mut Context<Self>) {
    if !path.exists() {
      if let Err(error) = std::fs::write(&path, start) {
        window.push_notification(crate::failure(trf("toolServersCouldNotBeMadeError", &[&path.display(), &error])), cx);
        return;
      }
    }
    self.open_file(path, window, cx);
  }

  /// Opens one of the instruction files of `project`.
  pub(crate) fn edit_instructions(&mut self, project: PathBuf, name: &str, window: &mut Window, cx: &mut Context<Self>) {
    let path = project.join(name);
    if self.projects.active.as_ref() != Some(&project) {
      self.focus_handle.focus(window, cx);
      self.switch_project(window, cx, move |projects| projects.add(project));
    }
    self.edit_settings_file(path, "", window, cx);
  }

  /// Opens the profile's server file, or the project's.
  pub(crate) fn edit_servers(&mut self, project: PathBuf, profile: bool, window: &mut Window, cx: &mut Context<Self>) {
    match profile {
      true => {
        let path = self.profile_servers_file(cx);
        self.edit_settings_file(path, EMPTY_SERVERS, window, cx);
      }
      false => {
        self.edit_instructions(project, PROJECT_TOOL_FILE, window, cx);
      }
    }
  }
}
