//! What the list of messages is made of: an item for each block of a turn, such as the message, a group of steps or the answer.
//! An assistant at work for long makes one turn of hundreds of steps, so the list builds those in sight instead of whole turns.

use super::*;

/// What one item of the list shows of its turn. Those there can be several of are told apart by the position of their first entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
  /// The message of the user that began the turn.
  Asked,
  /// The line over the work, which unfolds it when `folds` says there is some.
  Work { folds: bool },
  /// Tools and the thoughts between them, on one line.
  Steps(usize),
  /// Something the assistant wrote on the way.
  Said(usize),
  /// The text that is arriving.
  Writing,
  /// The assistant is at work with nothing to show for it yet.
  Thinking,
  /// The answer, the card of the files the turn changed and the actions on the answer.
  Answer,
  /// That card for a turn without an answer to hold it; empty when it changed none.
  Changes,
  /// After the last turn, the requests and notes that wait on the user.
  Waiting,
}

/// One item of the list: a part of the turn whose entries are `start..end`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
  pub start: usize,
  pub end: usize,
  pub part: Part,
}

impl Row {
  /// Tells whether two rows show the same thing. The end of the turn is left out, since it moves while the turn grows.
  fn same(&self, other: &Self) -> bool {
    (self.start, self.part) == (other.start, other.part)
  }

  /// Whether it is a quiet line of the work, which stands close under another one.
  pub fn is_line(&self) -> bool {
    matches!(self.part, Part::Steps(_) | Part::Thinking)
  }
}

/// The position of the tool that runs now in a turn at work.
pub(super) fn running_tool(items: &[Item], start: usize) -> Option<usize> {
  items.iter().rposition(|item| matches!(item, Item::Tool { output: None, .. })).map(|offset| start + offset)
}

impl Chat {
  /// The items of the list as the transcript is now. Only positions are noted and nothing is copied, since this runs on every frame.
  fn rows(&self, cx: &App) -> Vec<Row> {
    let items = &self.conversation.items;
    let mut rows = Vec::new();
    let mut start = 0;
    while start < items.len() {
      // A turn runs up to the next message of the user.
      let end = items[start + 1..].iter().position(|item| matches!(item, Item::User { .. })).map_or(items.len(), |next| start + 1 + next);
      self.turn_rows(start, end, self.turn_is_open(start, cx), &mut rows);
      start = end;
    }
    rows.push(Row { start: items.len(), end: items.len(), part: Part::Waiting });
    rows
  }

  /// Adds the items of the turn `start..end`: the message, the work under its own line, the answer and what changed.
  fn turn_rows(&self, start: usize, end: usize, unfolded: bool, rows: &mut Vec<Row>) {
    let items = &self.conversation.items[start..end];
    let working = end == self.conversation.items.len() && self.conversation.working;
    let row = |part| Row { start, end, part };
    if matches!(items.first(), Some(Item::User { .. })) {
      rows.push(row(Part::Asked));
    }
    // Once the turn is over, its last reply is the answer and stays; everything before it folds under "Worked for".
    let answer_at = (!working).then(|| items.iter().rposition(|item| matches!(item, Item::Reply { .. }))).flatten();
    let open = working || unfolded;
    let mut work = Vec::new();
    // The first entry of the group of steps being gathered, and whether a tool is among them: thoughts alone say nothing.
    let (mut group, mut tools) = (None, false);
    let (mut notices, mut took) = (false, false);
    for (offset, item) in items.iter().enumerate() {
      let at = start + offset;
      // Anything that is said ends a group. A thought does not, so that commands with thinking between them stay one line.
      match item {
        Item::Tool { .. } | Item::Thought { .. } => {
          group.get_or_insert(at);
          tools |= matches!(item, Item::Tool { .. });
        }
        Item::Worked { .. } => took = true,
        _ => {
          if let Some(first) = group.take().filter(|_| std::mem::take(&mut tools)) {
            work.push(Part::Steps(first));
          }
          match item {
            Item::Reply { .. } if answer_at != Some(offset) => work.push(Part::Said(at)),
            Item::Notice { .. } => notices = true,
            _ => {}
          }
        }
      }
    }
    if let Some(first) = group.filter(|_| tools) {
      work.push(Part::Steps(first));
    }
    if working && !self.conversation.writing.is_empty() {
      work.push(Part::Writing);
    }
    // With nothing running and nothing arriving, the assistant is thinking.
    if working && self.conversation.writing.is_empty() && running_tool(items, start).is_none() {
      work.push(Part::Thinking);
    }
    if working || took || !work.is_empty() {
      rows.push(row(Part::Work { folds: !work.is_empty() }));
    }
    if open {
      rows.extend(work.into_iter().map(row));
    }
    // What the turn changed is shown once it is over, within the answer if there is one. Finding the files takes a while, so that is
    // left to the item, built only in sight.
    if answer_at.is_some() || notices {
      rows.push(row(Part::Answer));
    } else if !working {
      rows.push(row(Part::Changes));
    }
  }

  /// Brings the list in step with the transcript. Only the items that differ are replaced, so that the list keeps what it knows
  /// about the others and the view stays where it is.
  pub(super) fn sync_list(&mut self, cx: &App) {
    let rows = self.rows(cx);
    let old = &self.rows;
    let prefix = old.iter().zip(&rows).take_while(|(old, new)| old.same(new)).count();
    let suffix = old[prefix..].iter().rev().zip(rows[prefix..].iter().rev()).take_while(|(old, new)| old.same(new)).count();
    let (replaced, count) = (prefix..old.len() - suffix, rows.len() - prefix - suffix);
    if !replaced.is_empty() || count > 0 {
      // A reader inside what is replaced, such as text that was arriving or work that folds as its turn ends, stays as far into the
      // list as they were. The list alone would move them to the start of the replaced items.
      let top = self.list.logical_scroll_top();
      let reading = !self.list.is_following_tail() && replaced.contains(&top.item_ix) && top.item_ix < rows.len();
      self.list.splice(replaced, count);
      // The item before the change may look different with what now follows it.
      self.list.remeasure_items(prefix.saturating_sub(1)..prefix);
      if reading {
        self.list.scroll_to(top);
      }
    }
    self.rows = rows;
  }
}
