//! The tools an assistant opens conversations of its own with. They share the socket and the protocol of the browser tools.

use crate::protocol::{tool, Server};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The name this tool server is given to the assistant under.
pub const THREADS_SERVER_NAME: &str = "app_threads";

/// The argument that makes the executable run as this tool server.
pub const THREADS_ARGUMENT: &str = "--thread-tools";

/// Opens a conversation and sends it its first message.
pub const START_THREAD: &str = "start_thread";

/// Lists the conversations the asking one opened.
pub const LIST_THREADS: &str = "list_threads";

/// Reads how far one of them is and what it answered.
pub const READ_THREAD: &str = "read_thread";

/// What the server says about itself when the assistant connects. Opening conversations spends the user's usage, so it is asked for.
const INSTRUCTIONS: &str = "These tools open conversations of their own in the app's list, which run beside this one and which the user \
  sees there. Use them only when the user asks for new conversations or threads. A new one knows nothing of this conversation, so give it \
  everything it needs in `prompt`. They work in the same folder as you, unless `project` names another project of the app: give those that \
  share a folder parts that do not change the same files. They run on their own; look at them with `list_threads` and `read_thread`.";

/// The server of the conversation tools.
pub(crate) const THREADS: Server =
  Server { name: THREADS_SERVER_NAME, instructions: INSTRUCTIONS, tools: thread_definitions, content: crate::protocol::text_content };

/// Every tool of the conversation server.
pub fn thread_definitions() -> Vec<Value> {
  let text = |description: &str| json!({ "type": "string", "description": description });
  vec![
    tool(
      START_THREAD,
      "Open a new conversation in the app and send it its first message. It uses your assistant, model and permission mode. Returns its id.",
      json!({
        "prompt": text("The first message, complete in itself"),
        "project": text("The name or folder of another project of the app to open it in; your own folder when left out"),
      }),
      &["prompt"],
    ),
    tool(LIST_THREADS, "The conversations you opened, with their ids, states and titles.", json!({}), &[]),
    tool(READ_THREAD, "The state of a conversation you opened and its latest answer.", json!({ "id": text("The id of the conversation") }), &["id"]),
  ]
}

/// The folder of the project that `wanted` names, by its folder or its name. Only projects the app lists can be chosen, and a name
/// two of them share is refused rather than guessed; the error says what there is to choose from.
pub fn find_project<'a>(projects: &'a [(PathBuf, String)], wanted: &str) -> Result<&'a Path, String> {
  // A folder is exact, so it wins over a name.
  if let Some((path, _)) = projects.iter().find(|(path, _)| path == Path::new(wanted)) {
    return Ok(path);
  }
  let named: Vec<&Path> = projects.iter().filter(|(_, name)| name.eq_ignore_ascii_case(wanted)).map(|(path, _)| path.as_path()).collect();
  match named.as_slice() {
    [path] => Ok(path),
    [] => {
      let known: Vec<String> = projects.iter().map(|(path, name)| format!("{name} ({})", path.display())).collect();
      Err(format!("The app has no project \"{wanted}\". Its projects: {}", known.join(", ")))
    }
    _ => Err(format!("Several projects are called \"{wanted}\"; give the folder instead.")),
  }
}

/// Whether a call that came over the socket is one of the conversation tools rather than one of the browser.
pub fn is_thread_tool(name: &str) -> bool {
  [START_THREAD, LIST_THREADS, READ_THREAD].contains(&name)
}
