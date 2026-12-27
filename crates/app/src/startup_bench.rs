//! The startup benchmark without its processes: the scratch profiles it launches the app on, what one trace of a launch means, the
//! statistics over many launches and the comparison with an earlier report. `src/bin/startup-bench.rs` runs the app.

use std::{
  collections::BTreeMap,
  fmt::Write as _,
  fs,
  path::{Path, PathBuf},
  process::Command,
};
use ws_conversation::{Conversation, Item, ThreadDraft};
use ws_storage::{Preferences, ProjectList};

/// The conversations of the profile with extensive history.
pub const HISTORY_CONVERSATIONS: usize = 500;

/// The entries of each of those conversations.
pub const HISTORY_ITEMS: usize = 40;

/// The files of the restored project.
const PROJECT_FILES: usize = 200;

/// A change smaller than this is noise of the screen's refresh rate, whatever percentage of a short phase it is.
const NOISE: f64 = 20.;

/// The phases of a launch that follow one another on the interface thread, each between two marks. The first starts when the
/// process is asked for, which has no mark.
const PHASES: [(&str, &str, &str); 7] = [
  ("launch", "", "main"),
  ("prepare", "main", "app_run"),
  ("setup", "app_run", "app_ready"),
  ("construct", "workspace_begin", "workspace_end"),
  ("first_draw", "workspace_end", "window_open"),
  ("present", "window_open", "first_frame"),
  ("input", "first_frame", "input_accepted"),
];

/// What the profile of a launch holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
  /// Nothing: the first launch of a new user.
  Empty,
  /// One open project with a repository and an unsent message.
  Project,
  /// The project with many saved conversations.
  History,
}

// Naming scenarios and building their profiles.
impl Scenario {
  /// Every scenario, in the order they are measured.
  pub const ALL: [Scenario; 3] = [Scenario::Empty, Scenario::Project, Scenario::History];

  /// The name used on the command line and in reports.
  pub fn name(self) -> &'static str {
    match self {
      Scenario::Empty => "empty",
      Scenario::Project => "project",
      Scenario::History => "history",
    }
  }

  /// The scenario with this name.
  pub fn named(name: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|scenario| scenario.name() == name)
  }

  /// Fills `root` with this scenario's profile and returns the data directory to start the app with.
  pub fn seed(self, root: &Path) -> Result<PathBuf, String> {
    let data = root.join("data");
    fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    if self == Scenario::Empty {
      return Ok(data);
    }
    let project = root.join("project");
    create_project(&project)?;
    // Someone who has a project has seen the welcome screen.
    let preferences = Preferences { welcome_shown: true, ..Preferences::default() };
    preferences.save(&data.join("preferences.json")).map_err(|error| error.to_string())?;
    let mut projects = ProjectList::default();
    projects.add(project.clone());
    projects.save(&data.join("projects.json")).map_err(|error| error.to_string())?;
    let mut draft = ThreadDraft::new();
    draft.project = project.clone();
    draft.text = "An unsent message that the next launch restores.".to_string();
    ws_conversation::save_draft(&data.join("drafts"), &draft)?;
    if self == Scenario::History {
      for number in 0..HISTORY_CONVERSATIONS {
        ws_conversation::save(&data.join("conversations"), &conversation(&project, number))?;
      }
    }
    Ok(data)
  }
}

/// A finished conversation with replies long enough to cost something to read.
fn conversation(project: &Path, number: usize) -> Conversation {
  let mut conversation = Conversation::new(project.to_path_buf(), project.to_path_buf(), "claude");
  // The clock alone can give two of them the same id when they are made this fast.
  conversation.id = format!("{}-{number}", conversation.id);
  conversation.items = (0..HISTORY_ITEMS)
    .map(|item| match item % 2 {
      0 => Item::User { text: format!("Request {item} of conversation {number}"), at: conversation.updated },
      _ => Item::Reply { text: "A line of the answer, as long as they usually are.\n".repeat(20), at: conversation.updated },
    })
    .collect::<Vec<_>>()
    .into();
  conversation
}

/// A repository with one commit of many small files.
fn create_project(project: &Path) -> Result<(), String> {
  for number in 0..PROJECT_FILES {
    let folder = project.join(format!("module-{}", number / 20));
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    fs::write(folder.join(format!("file-{number}.rs")), "pub fn value() -> u32 {\n  1\n}\n".repeat(20)).map_err(|error| error.to_string())?;
  }
  let identity = ["-c", "user.name=Benchmark", "-c", "user.email=benchmark@localhost", "-c", "commit.gpgsign=false"];
  for arguments in [&["init", "--quiet"][..], &["add", "."], &["commit", "--quiet", "--message", "Add the files"]] {
    let status = Command::new("git").args(identity).args(arguments).current_dir(project).status().map_err(|error| error.to_string())?;
    if !status.success() {
      return Err(format!("git {} failed", arguments.join(" ")));
    }
  }
  Ok(())
}

/// The measures of one launch, by metric: `at/<mark>` is the time from the start of the process to the mark and `phase/<name>` the
/// time a phase took, both in milliseconds. `started` is when the process was asked for, in microseconds since the epoch.
pub fn measures(trace: &str, started: u128) -> Result<BTreeMap<String, f64>, String> {
  let mut marks = BTreeMap::new();
  for line in trace.lines() {
    let (name, micros) = line.split_once(',').ok_or_else(|| format!("unreadable mark: {line}"))?;
    let micros: u128 = micros.parse().map_err(|_| format!("unreadable mark: {line}"))?;
    marks.insert(name, micros.saturating_sub(started) as f64 / 1_000.);
  }
  let mut measures: BTreeMap<String, f64> = marks.iter().map(|(name, at)| (format!("at/{name}"), *at)).collect();
  for (phase, from, to) in PHASES {
    let from = if from.is_empty() { Some(&0.) } else { marks.get(from) };
    let (Some(from), Some(to)) = (from, marks.get(to)) else { return Err(format!("the launch did not finish its {phase} phase")) };
    measures.insert(format!("phase/{phase}"), to - from);
  }
  if !marks.contains_key(ws_ui::startup::BACKGROUND_READY) {
    return Err("the background reads did not finish".to_string());
  }
  Ok(measures)
}

/// The median and the 95th percentile (nearest rank) of at least one sample, as the benchmark suite counts them.
pub fn median_and_p95(samples: &[f64]) -> (f64, f64) {
  let mut samples = samples.to_vec();
  samples.sort_by(f64::total_cmp);
  let middle = samples.len() / 2;
  let median = (samples[(samples.len() - 1) / 2] + samples[middle]) / 2.;
  (median, samples[(samples.len() * 95).div_ceil(100) - 1])
}

/// One line of a report: a metric of one scenario and kind of launch over all its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
  /// `<scenario>,<launch>,<metric>`, which identifies the line across reports.
  pub key: String,
  pub samples: usize,
  pub median: f64,
  pub p95: f64,
}

/// The rows of the samples of one scenario and kind of launch.
pub fn rows(scenario: &str, launch: &str, samples: &[BTreeMap<String, f64>]) -> Vec<Row> {
  let mut metrics: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
  for sample in samples {
    for (metric, value) in sample {
      metrics.entry(metric).or_default().push(*value);
    }
  }
  metrics
    .into_iter()
    .map(|(metric, values)| {
      let (median, p95) = median_and_p95(&values);
      Row { key: format!("{scenario},{launch},{metric}"), samples: values.len(), median, p95 }
    })
    .collect()
}

/// The report as CSV. Lines that start with `#` say how it was measured and are not compared.
pub fn report(conditions: &[String], rows: &[Row]) -> String {
  let mut report = String::new();
  for condition in conditions {
    let _ = writeln!(report, "# {condition}");
  }
  report.push_str("scenario,launch,metric,samples,median,p95\n");
  for row in rows {
    let _ = writeln!(report, "{},{},{:.1},{:.1}", row.key, row.samples, row.median, row.p95);
  }
  report
}

/// What became slower or larger than in the report `baseline`: a p95 above the earlier one by more than `tolerance` percent and by
/// more than the noise. Only the scenarios measured now are compared, and a metric that has disappeared counts.
pub fn regressions(baseline: &str, current: &[Row], tolerance: f64) -> Vec<String> {
  let mut found = Vec::new();
  for line in baseline.lines().filter(|line| !line.starts_with('#') && !line.starts_with("scenario,")) {
    let fields: Vec<&str> = line.split(',').collect();
    let [scenario, launch, metric, _, _, p95] = fields[..] else {
      found.push(format!("unreadable baseline line: {line}"));
      continue;
    };
    let Ok(before) = p95.parse::<f64>() else {
      found.push(format!("unreadable baseline line: {line}"));
      continue;
    };
    let measured = format!("{scenario},{launch},");
    if !current.iter().any(|row| row.key.starts_with(&measured)) {
      continue;
    }
    let key = format!("{measured}{metric}");
    match current.iter().find(|row| row.key == key) {
      None => found.push(format!("{key} was not measured")),
      Some(row) if row.p95 > before * (1. + tolerance / 100.) && row.p95 > before + NOISE => {
        found.push(format!("{key}: p95 {:.1}, was {before:.1}", row.p95));
      }
      Some(_) => {}
    }
  }
  found
}
