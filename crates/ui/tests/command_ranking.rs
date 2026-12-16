//! Checks which palette commands a query finds and in what order.

#[path = "../src/command_ranking.rs"]
mod command_ranking;

use command_ranking::{rank, ranked};

/// The titles a query finds, best first.
fn found(query: &str) -> Vec<&'static str> {
  let commands: [(&str, &[&str]); 4] =
    [("Git: Show Reflog", &["history", "recover"]), ("Go to File", &["open", "quick"]), ("Git: Bisect", &["regression"]), ("Settings", &["theme"])];
  ranked(&commands, |(title, keywords)| rank(query, title, title, keywords)).into_iter().map(|index| commands[index].0).collect()
}

#[test]
fn titles_beat_keywords_and_a_prefix_beats_scattered_letters() {
  assert_eq!(found("go to")[0], "Go to File");
  assert_eq!(found("bis"), ["Git: Bisect"]);
  assert_eq!(found("theme"), ["Settings"]);
  assert_eq!(found("gsr")[0], "Git: Show Reflog");
  assert_eq!(found("").len(), 4);
  assert!(found("zzz").is_empty());
}
