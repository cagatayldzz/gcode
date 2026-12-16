//! The commit graph: the commits of every branch in an order where children come before parents, and for each the lane it sits
//! in and the lines that cross its row. Reading only.

use crate::history::commit_info;
use crate::CommitInfo;
use git2::{BranchType, Oid, Repository, Sort};
use std::{
  collections::{HashMap, HashSet},
  path::Path,
};

/// The most commits a graph holds.
pub const GRAPH_LIMIT: usize = 5_000;

/// A piece of a line within one row, between lanes. The upper half runs from the row's top edge to its middle, the lower half
/// from the middle to the bottom edge; a line that passes by has both in one lane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edge {
  pub from: usize,
  pub to: usize,
  pub upper: bool,
}

/// One commit of the graph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraphRow {
  pub info: CommitInfo,
  /// The branches that end at this commit, and `HEAD` when it is checked out here.
  pub refs: Vec<String>,
  /// The lane of the commit's dot.
  pub lane: usize,
  pub edges: Vec<Edge>,
}

/// Places commits, given children first with their parents, into lanes: the dot's lane and the edges of each row.
pub fn lay_out<Id: Clone + PartialEq>(commits: &[(Id, Vec<Id>)]) -> Vec<(usize, Vec<Edge>)> {
  // Each lane holds the commit its line is heading for.
  let mut lanes: Vec<Option<Id>> = Vec::new();
  commits
    .iter()
    .map(|(id, parents)| {
      let waiting: Vec<usize> = lanes.iter().enumerate().filter(|(_, next)| next.as_ref() == Some(id)).map(|(lane, _)| lane).collect();
      // A commit nothing led to (a branch tip) takes the first free lane.
      let lane = waiting.first().copied().unwrap_or_else(|| free_lane(&mut lanes));
      let mut edges = Vec::new();
      for (index, next) in lanes.iter().enumerate() {
        if next.is_some() {
          edges.push(Edge { from: index, to: if waiting.contains(&index) { lane } else { index }, upper: true });
        }
      }
      for index in waiting {
        lanes[index] = None;
      }
      // The other lines pass by in their own lanes.
      for (index, next) in lanes.iter().enumerate() {
        if next.is_some() {
          edges.push(Edge { from: index, to: index, upper: false });
        }
      }
      for (position, parent) in parents.iter().enumerate() {
        // A parent another line already heads for is joined there; the first parent otherwise stays in this lane.
        let target = lanes.iter().position(|next| next.as_ref() == Some(parent)).unwrap_or_else(|| {
          let target = if position == 0 { lane } else { free_lane(&mut lanes) };
          if target >= lanes.len() {
            lanes.resize(target + 1, None);
          }
          lanes[target] = Some(parent.clone());
          target
        });
        edges.push(Edge { from: lane, to: target, upper: false });
      }
      while lanes.last() == Some(&None) {
        lanes.pop();
      }
      (lane, edges)
    })
    .collect()
}

/// The first lane without a line, adding one when all are taken.
fn free_lane<Id>(lanes: &mut Vec<Option<Id>>) -> usize {
  lanes.iter().position(Option::is_none).unwrap_or_else(|| {
    lanes.push(None);
    lanes.len() - 1
  })
}

/// Reads at most `limit` commits reachable from HEAD and from every local and remote branch.
pub fn graph(path: &Path, limit: usize) -> Result<Vec<GraphRow>, String> {
  let message = |error: git2::Error| error.message().to_owned();
  let repository = Repository::discover(path).map_err(message)?;
  let mut walk = repository.revwalk().map_err(message)?;
  walk.set_sorting(Sort::TOPOLOGICAL | Sort::TIME).map_err(message)?;
  let mut refs: HashMap<Oid, Vec<String>> = HashMap::new();
  // HEAD comes first, so a detached HEAD is named and walked even when no branch reaches it.
  if let Some(head) = repository.head().ok().and_then(|head| head.peel_to_commit().ok()) {
    walk.push(head.id()).map_err(message)?;
    refs.entry(head.id()).or_default().push("HEAD".into());
  }
  for kind in [BranchType::Local, BranchType::Remote] {
    for (branch, _) in repository.branches(Some(kind)).map_err(message)?.flatten() {
      let (Some(name), Ok(commit)) = (branch.name().ok().flatten(), branch.get().peel_to_commit()) else { continue };
      // A remote's HEAD only repeats its default branch.
      if name.ends_with("/HEAD") {
        continue;
      }
      walk.push(commit.id()).map_err(message)?;
      refs.entry(commit.id()).or_default().push(name.to_owned());
    }
  }
  let commits: Vec<git2::Commit> =
    walk.filter_map(Result::ok).filter_map(|id| repository.find_commit(id).ok()).take(limit.min(GRAPH_LIMIT)).collect();
  let links: Vec<(Oid, Vec<Oid>)> = commits.iter().map(|commit| (commit.id(), commit.parent_ids().collect())).collect();
  let (unpushed, tags) = (HashSet::new(), HashMap::new());
  Ok(
    commits
      .iter()
      .zip(lay_out(&links))
      .map(|(commit, (lane, edges))| GraphRow {
        info: commit_info(commit, &unpushed, &tags),
        refs: refs.remove(&commit.id()).unwrap_or_default(),
        lane,
        edges,
      })
      .collect(),
  )
}
