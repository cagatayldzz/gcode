//! The items of the list of messages are kept between frames: only the turns a change can reach are built again, and the result
//! is what building the whole list again would give.

use proptest::prelude::*;
use stats_alloc::{Region, StatsAlloc, INSTRUMENTED_SYSTEM};
use std::{alloc::System, collections::HashSet, hint::black_box, time::Instant};
use ws_conversation::{Conversation, Event, Item};
use ws_ui::chat_rows::{Part, RowModel, State, Visited};

/// Counts the allocations, for the measurement.
#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// A conversation with its list, and what the user folded.
#[derive(Default)]
struct Chat {
  conversation: Conversation,
  model: RowModel,
  open: HashSet<usize>,
  expanded: bool,
  /// What the list on screen would hold: the identity of each item, as the splices leave it.
  shown: Vec<Option<(usize, Part)>>,
}

impl Chat {
  /// A conversation of `turns` finished turns of four entries each, already in the list.
  fn of(turns: usize) -> Self {
    let mut chat = Self::default();
    for turn in 0..turns {
      chat.turn(turn);
      chat.finish();
    }
    chat.sync();
    chat
  }

  /// A message, a tool that ran and a reply.
  fn turn(&mut self, turn: usize) {
    self.conversation.said(&format!("Question {turn}"));
    self.apply(Event::Tool { id: format!("t{turn}"), name: "Read".into(), summary: "a.rs".into() });
    self.output(turn);
    self.apply(Event::Reply("Done".into()));
  }

  fn apply(&mut self, event: Event) {
    self.conversation.apply(event);
  }

  fn output(&mut self, tool: usize) {
    self.apply(Event::Output { id: format!("t{tool}"), text: String::new(), failed: false });
  }

  fn finish(&mut self) {
    self.apply(Event::Finished { milliseconds: 1000, window: None, error: None, cost: None });
  }

  fn fold(&mut self, turn: usize) {
    if !self.open.insert(turn) {
      self.open.remove(&turn);
    }
    self.model.refold(turn);
  }

  fn state(&self) -> State {
    State { working: self.conversation.working, writing: !self.conversation.writing.is_empty(), expanded: self.expanded }
  }

  /// Syncs the list as a frame does, and checks that items the splices left in place are still the ones the model has there.
  fn sync(&mut self) -> Visited {
    let state = self.state();
    for splice in self.model.sync(&mut self.conversation.items, state, &self.open) {
      self.shown.splice(splice.replaced, std::iter::repeat_n(None, splice.count));
    }
    let rows = self.model.rows();
    assert_eq!(self.shown.len(), rows.len(), "the list has as many items as the model");
    for (shown, row) in self.shown.iter_mut().zip(rows) {
      let identity = (row.start, row.part);
      assert_eq!(*shown.get_or_insert(identity), identity, "an item the list kept is another one now");
    }
    self.model.visited()
  }

  /// The list built from nothing.
  fn rebuilt(&self) -> RowModel {
    let mut model = RowModel::default();
    // A copy has not been seen, so it is read whole.
    model.sync(&mut self.conversation.items.clone(), self.state(), &self.open);
    model
  }

  fn assert_like_rebuilt(&self) {
    let rebuilt = self.rebuilt();
    assert_eq!(self.model.rows(), rebuilt.rows());
    assert_eq!(self.model.asked(), rebuilt.asked());
  }
}

/// Typing changes nothing of the transcript, so nothing of it is read.
#[test]
fn a_frame_without_a_change_reads_nothing() {
  let mut chat = Chat::of(50);
  assert_eq!(chat.sync(), Visited::default());
}

/// Whatever happens in the running turn, the completed ones before it are not read.
#[test]
fn a_change_at_the_end_reads_the_last_turns_alone() {
  for turns in [10, 500] {
    let mut chat = Chat::of(turns);
    let steps: [fn(&mut Chat); 7] = [
      |chat| chat.conversation.said("More"),
      |chat| chat.apply(Event::Delta("Arriving".into())),
      |chat| chat.apply(Event::Reply("Arrived".into())),
      |chat| chat.apply(Event::Tool { id: "last".into(), name: "Bash".into(), summary: "ls".into() }),
      |chat| chat.apply(Event::Output { id: "last".into(), text: String::new(), failed: false }),
      |chat| chat.finish(),
      |chat| {
        chat.conversation.said("Never mind");
        chat.conversation.withdraw();
      },
    ];
    for step in steps {
      step(&mut chat);
      let visited = chat.sync();
      // The new turn and the one before it, whose end it may be.
      assert!(visited.items <= 14 && visited.rows <= 12, "{turns} turns: {visited:?}");
      chat.assert_like_rebuilt();
    }
    // More of the same text changes no item at all.
    chat.conversation.said("Again");
    chat.apply(Event::Delta("One".into()));
    chat.sync();
    chat.apply(Event::Delta(" two".into()));
    assert_eq!(chat.sync(), Visited::default());
  }
}

/// Folding a turn builds that turn again and no other.
#[test]
fn folding_reads_the_folded_turn_alone() {
  let mut chat = Chat::of(500);
  let turn = chat.model.asked()[3];
  for _ in 0..2 {
    chat.fold(turn);
    let visited = chat.sync();
    assert_eq!(visited.items, 4, "{visited:?}");
    chat.assert_like_rebuilt();
  }
}

/// A change far back, a transcript that replaced the one shown and the preference all end up as a full rebuild would.
#[test]
fn changes_further_back_match_a_full_rebuild() {
  let mut chat = Chat::of(20);
  let at = chat.model.asked()[2] + 1;
  *chat.conversation.items.modify(at).unwrap() = Item::Notice { text: "Changed".into() };
  chat.sync();
  chat.assert_like_rebuilt();
  chat.conversation = chat.conversation.clone();
  chat.conversation.items.truncate(at);
  chat.sync();
  chat.assert_like_rebuilt();
  chat.expanded = true;
  chat.sync();
  chat.assert_like_rebuilt();
}

proptest! {
  /// After any events in any order, with any frames between them, the kept list is the one built from nothing.
  #[test]
  fn any_history_matches_a_full_rebuild(steps in prop::collection::vec((0usize..13, any::<bool>()), 1..80)) {
    let mut chat = Chat::default();
    let mut tools = 0;
    for (step, frame) in steps {
      match step {
        0 => chat.conversation.said("Ask"),
        1 => chat.apply(Event::Delta("text".into())),
        2 => chat.apply(Event::Reply("reply".into())),
        3 => chat.apply(Event::Thought("thought".into())),
        4 => {
          tools += 1;
          chat.apply(Event::Tool { id: format!("t{tools}"), name: "Read".into(), summary: "a.rs".into() });
        }
        5 => chat.output(tools),
        6 => chat.finish(),
        7 => drop(chat.conversation.withdraw()),
        8 => {
          if let Some(&turn) = chat.model.asked().first() {
            chat.fold(turn);
          }
        }
        9 => {
          if let Some(&turn) = chat.model.asked().last() {
            chat.fold(turn);
          }
        }
        10 => chat.expanded = !chat.expanded,
        11 => {
          let mut other = Chat::of(2).conversation;
          chat.conversation.absorb(&mut other);
        }
        _ => chat.conversation.working = !chat.conversation.working,
      }
      if frame {
        chat.sync();
        chat.assert_like_rebuilt();
      }
    }
    chat.sync();
    chat.assert_like_rebuilt();
  }
}

/// Prints what a frame reads, allocates and takes while typing, streaming, folding and changing an earlier turn, beside what
/// building the whole list costs. Run with `cargo test --release -p ws-ui --test chat_rows -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_work_of_a_frame() {
  const FRAMES: usize = 100;
  for turns in [10, 500, 5000] {
    let mut chat = Chat::of(turns);
    // The one before last can be folded while the last one runs.
    let earlier = chat.model.asked()[turns - 2];
    let measure = |name: &str, chat: &mut Chat, change: &mut dyn FnMut(&mut Chat, usize)| {
      let (mut times, mut visited, mut allocations) = (Vec::new(), Visited::default(), 0);
      for frame in 0..FRAMES {
        change(chat, frame);
        let state = chat.state();
        let region = Region::new(ALLOCATOR);
        let started = Instant::now();
        black_box(chat.model.sync(&mut chat.conversation.items, state, &chat.open));
        let took = started.elapsed();
        let counted = region.change();
        allocations = allocations.max(counted.allocations + counted.reallocations);
        times.push(took);
        let now = chat.model.visited();
        (visited.items, visited.rows) = (visited.items.max(now.items), visited.rows.max(now.rows));
      }
      times.sort();
      println!(
        "{turns:>5} turns, {name:<22} at most {:>6} entries, {:>6} items, {allocations:>3} allocations; p95 {:.1?}",
        visited.items,
        visited.rows,
        times[FRAMES * 95 / 100 - 1]
      );
    };
    measure("typing", &mut chat, &mut |_, _| {});
    measure("folding", &mut chat, &mut |chat, _| chat.fold(earlier));
    chat.conversation.said("Stream");
    measure("streaming text", &mut chat, &mut |chat, _| chat.apply(Event::Delta("word ".into())));
    measure("streaming tools", &mut chat, &mut |chat, frame| {
      chat.apply(Event::Tool { id: format!("s{frame}"), name: "Read".into(), summary: "a.rs".into() })
    });
    // Sending an earlier message again with changes adds a turn at the end.
    measure("editing a prior turn", &mut chat, &mut |chat, _| {
      chat.finish();
      chat.conversation.said("Question, changed");
    });
    measure("full reconstruction", &mut chat, &mut |chat, _| {
      chat.model = RowModel::default();
      chat.conversation = chat.conversation.clone();
    });
  }
}
