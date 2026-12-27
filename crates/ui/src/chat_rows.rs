//! What the list of messages is made of: an item for each block of a turn, such as the message, a group of steps or the answer.
//! An assistant at work for long makes one turn of hundreds of steps, so the list builds those in sight instead of whole turns.
//! The items are kept from frame to frame, and only the turns that a change can reach are built again.

use std::{collections::HashSet, ops::Range};
use ws_conversation::{Item, Items};

/// What one item of the list shows of its turn. Those there can be several of are told apart by the position of their first entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
  pub start: usize,
  pub end: usize,
  pub part: Part,
}

// What the list asks of an item it shows.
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

/// The position of the tool that runs now among the entries of a turn that starts at `start`.
pub fn running_tool(items: &[Item], start: usize) -> Option<usize> {
  items.iter().rposition(|item| matches!(item, Item::Tool { output: None, .. })).map(|offset| start + offset)
}

/// What the items depend on beside the entries of the transcript.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
  /// A turn is running: the last one.
  pub working: bool,
  /// Some of its next text has arrived.
  pub writing: bool,
  /// The preference for whether the work of a finished turn shows, which a click on a turn turns around.
  pub expanded: bool,
}

/// Items of the list that are to be replaced by `count` new ones. Several are applied in their order, each to the list as the one
/// before left it.
#[derive(Debug, PartialEq, Eq)]
pub struct Splice {
  pub replaced: Range<usize>,
  pub count: usize,
}

/// How much of the transcript the last [`RowModel::sync`] went through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visited {
  /// Entries of the transcript that were read.
  pub items: usize,
  /// Items of the list that were built.
  pub rows: usize,
}

/// The items of the list as of the last frame, and what they were built from.
#[derive(Debug, Default)]
pub struct RowModel {
  rows: Vec<Row>,
  /// The positions of the messages of the user, which the outline has a line for.
  asked: Vec<usize>,
  /// How many entries the transcript had.
  length: usize,
  state: State,
  /// The turns folded or unfolded since, by the position of their first entry.
  refold: Vec<usize>,
  visited: Visited,
}

// Keeping the items in step with the transcript.
impl RowModel {
  /// The item at `ix` of the list.
  pub fn get(&self, ix: usize) -> Option<Row> {
    self.rows.get(ix).copied()
  }

  /// All items, in the order of the list.
  pub fn rows(&self) -> &[Row] {
    &self.rows
  }

  /// The positions of the messages of the user.
  pub fn asked(&self) -> &[usize] {
    &self.asked
  }

  /// What the last sync went through.
  pub fn visited(&self) -> Visited {
    self.visited
  }

  /// Notes that the turn starting at `turn` was folded or unfolded, so that the next sync builds it again.
  pub fn refold(&mut self, turn: usize) {
    self.refold.push(turn);
  }

  /// Brings the items in step with the transcript and returns what changed. Nothing is read when nothing that shapes them did, as
  /// while the user types. Otherwise the turns from the first changed entry on are built again, which while a reply arrives is
  /// the last one alone. `open` holds the turns folded or unfolded against the preference.
  pub fn sync(&mut self, items: &mut Items, state: State, open: &HashSet<usize>) -> Vec<Splice> {
    self.visited = Visited::default();
    let length = items.len();
    let unchanged = items.take_unchanged().min(self.length);
    let mut from = (unchanged < length || length != self.length).then_some(unchanged);
    // That a turn runs or that text arrives only shows in the last turn.
    if (state.working, state.writing) != (self.state.working, self.state.writing) {
      from.get_or_insert(length);
    }
    // The preference reaches every turn, and the first sync has none yet.
    if state.expanded != self.state.expanded || self.rows.is_empty() {
      from = Some(0);
    }
    (self.length, self.state) = (length, state);
    let mut splices = Vec::new();
    if let Some(from) = from {
      self.rebuild_from(from, items, open, &mut splices);
    }
    for turn in std::mem::take(&mut self.refold) {
      self.rebuild_turn(turn, items, open, &mut splices);
    }
    splices
  }

  /// Builds again every turn from the one that the entry before `from` belongs to: an entry that was added may end that turn.
  fn rebuild_from(&mut self, from: usize, items: &[Item], open: &HashSet<usize>, splices: &mut Vec<Splice>) {
    let before = self.rows.partition_point(|row| row.start <= from.saturating_sub(1));
    let first = match before {
      0 => 0,
      _ => {
        let turn = self.rows[before - 1].start;
        self.rows.partition_point(|row| row.start < turn)
      }
    };
    // Its first entry is before `from` or at the very start, so a turn still starts there.
    let mut start = self.rows.get(first).map_or(0, |row| row.start);
    self.asked.truncate(self.asked.partition_point(|&at| at < start));
    let mut rows = Vec::new();
    while start < items.len() {
      if matches!(items[start], Item::User { .. }) {
        self.asked.push(start);
      }
      start = self.build_turn(start, items, open, &mut rows);
    }
    rows.push(Row { start: items.len(), end: items.len(), part: Part::Waiting });
    self.visited.rows += rows.len();
    self.replace(first..self.rows.len(), rows, splices);
  }

  /// Builds the one turn that starts at `turn` again.
  fn rebuild_turn(&mut self, turn: usize, items: &[Item], open: &HashSet<usize>, splices: &mut Vec<Splice>) {
    let range = self.rows.partition_point(|row| row.start < turn)..self.rows.partition_point(|row| row.start <= turn);
    // The turn may be gone since it was clicked.
    if turn >= items.len() || range.is_empty() {
      return;
    }
    let mut rows = Vec::new();
    self.build_turn(turn, items, open, &mut rows);
    self.visited.rows += rows.len();
    self.replace(range, rows, splices);
  }

  /// Adds the items of the turn that starts at `start` and returns where the next one does.
  fn build_turn(&mut self, start: usize, items: &[Item], open: &HashSet<usize>, rows: &mut Vec<Row>) -> usize {
    // A turn runs up to the next message of the user.
    let end = items[start + 1..].iter().position(|item| matches!(item, Item::User { .. })).map_or(items.len(), |next| start + 1 + next);
    self.visited.items += end - start;
    turn_rows(items, start..end, self.state, self.state.expanded != open.contains(&start), rows);
    end
  }

  /// Puts `rows` in the place of those in `range`, and notes the items among them that differ, so that the list keeps what it
  /// knows about the others and the view stays where it is.
  fn replace(&mut self, range: Range<usize>, rows: Vec<Row>, splices: &mut Vec<Splice>) {
    let old = &self.rows[range.clone()];
    let prefix = old.iter().zip(&rows).take_while(|(old, new)| old.same(new)).count();
    let suffix = old[prefix..].iter().rev().zip(rows[prefix..].iter().rev()).take_while(|(old, new)| old.same(new)).count();
    let replaced = range.start + prefix..range.end - suffix;
    let count = rows.len() - prefix - suffix;
    if !replaced.is_empty() || count > 0 {
      splices.push(Splice { replaced, count });
    }
    self.rows.splice(range, rows);
  }
}

/// Adds the items of the turn at `turn`: the message, the work under its own line, the answer and what changed.
fn turn_rows(all: &[Item], turn: Range<usize>, state: State, unfolded: bool, rows: &mut Vec<Row>) {
  let Range { start, end } = turn;
  let items = &all[start..end];
  let working = end == all.len() && state.working;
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
  if working && state.writing {
    work.push(Part::Writing);
  }
  // With nothing running and nothing arriving, the assistant is thinking.
  if working && !state.writing && running_tool(items, start).is_none() {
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
