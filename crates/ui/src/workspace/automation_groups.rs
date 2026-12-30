//! The conversations a run of an automation opens for its groups of issues. The run itself only groups them; each group is solved
//! in a conversation of its own, which the user reviews like any other, and the run lasts until all of them have finished.

use super::automations::now;
use super::*;
use crate::automation_claims::{group_prompt, issue_groups};
use crate::chat::Chat;
use std::collections::BTreeSet;
use ws_conversation::Item;
use ws_storage::RunOutcome;

impl Workspace {
  /// Opens a conversation for every group the latest reply of a run names. Issues that are taken by now are left out, so that
  /// asking the run again does not open the same work twice.
  pub(super) fn open_group_conversations(&mut self, run: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
    let conversation = &run.read(cx).conversation;
    // Only the run's own conversation groups, and only a turn that ended well.
    if conversation.automation.is_empty()
      || conversation.started_by.is_some()
      || matches!(conversation.items.last(), Some(Item::Notice { event: None, .. }))
    {
      return;
    }
    // A follow-up of the user after the run is over opens nothing. A ready-made automation run on the spot is not saved.
    let automations = &self.settings.read(cx).preferences.agents.automations;
    let saved = automations.iter().find(|automation| automation.id == conversation.automation);
    let going = |automation: &ws_storage::Automation| {
      automation.runs.iter().any(|run| run.conversation == conversation.id && run.outcome == RunOutcome::Running)
    };
    if saved.is_some_and(|automation| !going(automation)) {
      return;
    }
    let groups = issue_groups(&conversation.items);
    if groups.is_empty() {
      return;
    }
    let mut taken: BTreeSet<u64> = self.taken_issues(&conversation.project, Some(&conversation.id), cx);
    let mut opened = Vec::new();
    let parent = &run.read(cx).conversation;
    for group in groups {
      let numbers: Vec<u64> = group.numbers.iter().copied().filter(|number| taken.insert(*number)).collect();
      if numbers.is_empty() {
        continue;
      }
      let mut offshoot = parent.offshoot();
      offshoot.automation = parent.automation.clone();
      offshoot.title = group.title.clone();
      opened.push((offshoot, group_prompt(&numbers, &group.title)));
    }
    for (offshoot, prompt) in opened {
      self.start_quietly(offshoot, prompt, window, cx);
    }
  }

  /// The conversations the run in `root` opened that are still there and not archived, with when each began and how far it is,
  /// in the order they were opened.
  pub(crate) fn group_conversations(&self, root: &str, cx: &App) -> Vec<(String, u64, RunOutcome)> {
    let mut found: Vec<(String, u64, RunOutcome)> = self
      .chats
      .iter()
      .map(|chat| &chat.read(cx).conversation)
      .filter(|conversation| !conversation.archived && !conversation.automation.is_empty() && conversation.started_by.as_deref() == Some(root))
      .map(|conversation| {
        let outcome = match conversation.items.last() {
          _ if conversation.working || !conversation.waiting.is_empty() => RunOutcome::Running,
          Some(Item::Notice { text, event: None }) => RunOutcome::Failed(text.clone()),
          _ => RunOutcome::Succeeded,
        };
        (conversation.id.clone(), conversation.started(), outcome)
      })
      .collect();
    found.sort_by_key(|(_, started, _)| *started);
    found
  }

  /// Whether the conversation was opened by a run whose own conversation is still listed, under which it is then shown.
  pub(crate) fn in_group(&self, id: &str, cx: &App) -> bool {
    let conversation = |id: &str| self.chats.iter().map(|chat| &chat.read(cx).conversation).find(|conversation| conversation.id == id);
    conversation(id).and_then(|found| found.started_by.as_deref()).and_then(conversation).is_some_and(|root| !root.archived)
  }

  /// Records the end of the run in the conversation `root`, once none of the conversations it opened is still at work.
  pub(super) fn finish_group_run(&mut self, root: &str, cx: &mut Context<Self>) {
    let busy = self.chats.iter().map(|chat| &chat.read(cx).conversation).any(|conversation| {
      !conversation.automation.is_empty()
        && conversation.started_by.as_deref() == Some(root)
        && (conversation.working || !conversation.waiting.is_empty())
    });
    if busy {
      return;
    }
    // How the run went is what its own conversation says; a group that failed is looked at in its conversation.
    let own = self.chats.iter().find(|chat| chat.read(cx).conversation.id == root);
    let failure = own.and_then(|chat| match chat.read(cx).conversation.items.last() {
      Some(Item::Notice { text, event: None }) => Some(text.clone()),
      _ => None,
    });
    let now = now();
    self.settings.update(cx, |model, cx| {
      let automations = &mut model.preferences.agents.automations;
      if automations.iter_mut().any(|automation| automation.finish_run(now, root, failure.clone())) {
        cx.notify();
      }
    });
  }

  /// Ends the runs that wait for group conversations none of which will report any more, as after one was deleted at work.
  pub(super) fn finish_abandoned_group_runs(&mut self, cx: &mut Context<Self>) {
    let automations = &self.settings.read(cx).preferences.agents.automations;
    let going: Vec<String> = automations
      .iter()
      .filter_map(|automation| automation.runs.last().filter(|run| run.outcome == RunOutcome::Running))
      .map(|run| run.conversation.clone())
      .collect();
    for root in going {
      // Only a run that has named its groups is past its own turn for certain.
      let grouped = self.chats.iter().map(|chat| &chat.read(cx).conversation).any(|conversation| {
        conversation.id == root && !conversation.working && conversation.waiting.is_empty() && !issue_groups(&conversation.items).is_empty()
      });
      if grouped {
        self.finish_group_run(&root, cx);
      }
    }
  }
}
