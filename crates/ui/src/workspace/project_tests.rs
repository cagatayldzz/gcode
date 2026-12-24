//! The test explorer: the tests declared in the open project, run like its scripts, and the one under the editor's cursor.

use super::project_scripts::ScriptList;
use super::*;
use crate::strings::tr;
use std::collections::HashMap;
use ws_index::test_explorer::{command, discover, find_tests, test_at, TestCase};
use ws_terminal::project_scripts::Script;

/// The most tests one list shows.
const MOST_TESTS: usize = 500;

/// The command of one test as a script, named after its file and itself. `repeated` adds the line, to tell equal names apart.
fn script(root: &Path, test: &TestCase, repeated: bool) -> Option<Script> {
  let command = command(root, test, cfg!(windows))?;
  let line = if repeated { format!(":{}", test.line + 1) } else { String::new() };
  Some(Script::shell_command("tests", format!("{} › {}{line}", test.file.display(), test.name), command))
}

impl Workspace {
  /// Reads the project's files off the interface thread and lists their tests.
  pub(super) fn show_project_tests(&mut self, _: &crate::ShowProjectTests, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone() else {
      window.push_notification(Notification::info(tr("Open a project to see its tests.")), cx);
      return;
    };
    let work = cx.background_executor().spawn({
      let root = root.clone();
      async move {
        let index = ws_index::ProjectIndex::open(&ws_storage::index_dir(), &root).index;
        let (tests, more) = discover(&root, index.paths(), MOST_TESTS);
        let mut seen = HashMap::new();
        for test in &tests {
          *seen.entry((test.file.clone(), test.name.clone())).or_insert(0) += 1;
        }
        let scripts: Vec<Script> = tests.iter().filter_map(|test| script(&root, test, seen[&(test.file.clone(), test.name.clone())] > 1)).collect();
        (scripts, more)
      }
    });
    self.scripts_discovery = Some(cx.spawn_in(window, async move |this, cx| {
      let (scripts, more) = work.await;
      let _ = this.update_in(cx, |this, window, cx| {
        this.scripts_discovery = None;
        if this.projects.active.as_ref() == Some(&root) {
          this.show_scripts(root, scripts, ScriptList::Tests { more }, window, cx);
        }
      });
    }));
  }

  /// Runs the test the cursor of the focused editor is in, in a terminal of the project.
  pub(super) fn run_test_at_cursor(&mut self, _: &crate::RunTestAtCursor, window: &mut Window, cx: &mut Context<Self>) {
    let context = self.focused_editor(window, cx).read(cx).cursor_context(cx);
    let found = context.zip(self.projects.active.clone()).and_then(|((path, line, text), root)| {
      let file = path.strip_prefix(&root).ok()?.to_path_buf();
      let tests = find_tests(&file, &text);
      let test = test_at(&tests, line)?;
      let repeated = tests.iter().filter(|other| other.name == test.name).count() > 1;
      Some((script(&root, test, repeated)?, root))
    });
    match found {
      Some((script, root)) => self.run_script(root, script, false, window, cx),
      None => window.push_notification(Notification::info(tr("Put the cursor in a test of a file of the open project.")), cx),
    }
  }
}
