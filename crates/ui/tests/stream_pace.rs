//! A recorded stream replayed at several rates: fewer redraws, the first text at once, nothing held past a frame and the same
//! transcript as without pacing.

use serde_json::{json, Value};
use ws_conversation::{Conversation, Event, Request};
use ws_ui::stream_pace::{StreamPace, FRAME};

/// A conversation that has just sent its message.
fn conversation() -> Conversation {
  let saved = json!({ "id": "1", "project": "/p", "folder": "/p", "title": "Replay", "assistant": "claude", "status": "done", "items": [] });
  let mut conversation: Conversation = serde_json::from_value(saved).unwrap();
  conversation.said("go");
  conversation
}

/// Thinking, an answer, a question between its pieces, and the end of the turn.
fn recorded() -> Vec<Event> {
  let request = Request { id: "r".into(), tool: "Bash".into(), summary: "ls".into(), input: json!({}), suggestions: json!([]) };
  let mut events: Vec<Event> = (0..50).map(|at| Event::Pondering(format!("t{at} "))).collect();
  events.extend((0..200).map(|at| Event::Delta(format!("a{at} "))));
  events.push(Event::Permission(request));
  events.extend((0..200).map(|at| Event::Delta(format!("b{at} "))));
  events.push(Event::Finished { error: None, milliseconds: 1, window: None, cost: None });
  events
}

/// What a replay drew.
#[derive(Default)]
struct Drawn {
  redraws: usize,
  /// The longest a piece of text waited to be drawn, in milliseconds.
  longest_wait: u128,
}

/// Replays the events `apart` milliseconds from each other, ending frames as the app's timer does.
fn replay(apart: u128) -> (Drawn, Conversation) {
  let (mut pace, mut conversation, mut drawn) = (StreamPace::default(), conversation(), Drawn::default());
  // When the running frame ends, and since when text waits for it.
  let (mut frame_end, mut waiting): (Option<u128>, Option<u128>) = (None, None);
  for (index, event) in recorded().into_iter().enumerate() {
    let now = index as u128 * apart;
    while let Some(end) = frame_end.filter(|end| *end <= now) {
      if pace.frame_ended() {
        drawn.redraws += 1;
        drawn.longest_wait = drawn.longest_wait.max(end - waiting.take().unwrap());
        frame_end = Some(end + FRAME.as_millis());
      } else {
        frame_end = None;
      }
    }
    let streamed = matches!(event, Event::Delta(_) | Event::Pondering(_));
    conversation.apply(event);
    if !streamed {
      pace.reset();
      (frame_end, waiting) = (None, None);
      drawn.redraws += 1;
    } else if pace.text() {
      frame_end = Some(now + FRAME.as_millis());
      drawn.redraws += 1;
    } else {
      waiting.get_or_insert(now);
    }
  }
  assert!(waiting.is_none(), "the end of the turn draws what waited");
  (drawn, conversation)
}

/// The transcript without the times of its messages: every replay stamps its own, and two replays can fall in different seconds.
fn transcript(conversation: &Conversation) -> Value {
  let mut items = serde_json::to_value(&conversation.items).unwrap();
  for item in items.as_array_mut().unwrap() {
    item.as_object_mut().unwrap().remove("at");
  }
  items
}

/// Bursts share redraws, a slow stream is drawn piece by piece, and the transcript is the same at every rate.
#[test]
fn a_replayed_stream_is_drawn_at_most_once_a_frame() {
  let mut plain = conversation();
  recorded().into_iter().for_each(|event| plain.apply(event));
  let events = recorded().len();
  for apart in [0, 1, 5, 20] {
    let (drawn, conversation) = replay(apart);
    assert_eq!(transcript(&conversation), transcript(&plain));
    assert!(drawn.longest_wait <= FRAME.as_millis(), "{apart} ms: waited {} ms", drawn.longest_wait);
    let frames = (events as u128 * apart / FRAME.as_millis()) as usize;
    if apart >= 20 {
      assert_eq!(drawn.redraws, events);
    } else {
      assert!(drawn.redraws <= frames + 8, "{apart} ms: {} redraws", drawn.redraws);
    }
    println!("{apart} ms apart: {events} events, {} redraws, longest wait {} ms", drawn.redraws, drawn.longest_wait);
  }
}

/// The first text is drawn at once, also the first after something else was drawn.
#[test]
fn the_first_text_is_drawn_at_once() {
  let mut pace = StreamPace::default();
  assert!(pace.text());
  assert!(!pace.text());
  pace.reset();
  assert!(pace.text());
  assert!(!pace.frame_ended(), "nothing was held");
  assert!(pace.text());
}
