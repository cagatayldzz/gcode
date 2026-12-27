//! How much memory programs hold together with everything they started.

use crate::{descendants, run, Invocation};
use std::{collections::HashMap, time::Duration};

/// The longest the look at the process table may take.
const LOOK: Duration = Duration::from_secs(4);

/// The resident bytes of each of `roots` and its descendants, in their order. Blocks while the system is asked; a process that is
/// gone, or a system without `ps`, counts as zero.
pub fn tree_memory(roots: &[u32]) -> Vec<u64> {
  let invocation = Invocation::new("ps").args(["-axo", "pid=,ppid=,rss="]).timeout(LOOK).label("Measure memory use").routine();
  let table = run(&invocation, None).map(|output| output.stdout).unwrap_or_default();
  tree_sizes(&table, roots)
}

/// The same from lines of a process, its parent and its resident size in KiB.
pub fn tree_sizes(table: &str, roots: &[u32]) -> Vec<u64> {
  // The sizes are read once, however many trees are added up.
  let sizes: HashMap<u32, u64> = table
    .lines()
    .filter_map(|line| {
      let mut words = line.split_whitespace();
      Some((words.next()?.parse().ok()?, words.nth(1)?.parse::<u64>().ok()? * 1024))
    })
    .collect();
  roots.iter().map(|root| descendants(table, *root).iter().chain([root]).filter_map(|process| sizes.get(process)).sum()).collect()
}
