//! GPU execution and on-screen time of one process, from tables exported out of a Metal System Trace. Only figures are reported:
//! a trace also names every other program that drew while it was recorded.

use anyhow::{Context as _, Result};
use roxmltree::{Document, Node};
use std::{collections::HashMap, ffi::OsString, path::Path};

/// One row of an exported table: each column's mnemonic with the element that holds its value.
type Row<'a, 'input> = HashMap<&'a str, Node<'a, 'input>>;

/// The rows of a table, following the references an export uses for repeated values.
fn rows<'a, 'input>(table: &'a Document<'input>) -> Vec<Row<'a, 'input>> {
  let Some(schema) = table.descendants().find(|node| node.has_tag_name("schema")) else {
    return Vec::new();
  };
  let columns: Vec<&str> = schema
    .children()
    .filter(|node| node.has_tag_name("col"))
    .map(|column| column.children().find(|node| node.has_tag_name("mnemonic")).and_then(|node| node.text()).unwrap_or_default())
    .collect();
  // A value is written out once with an id, and later rows only point at it, so the ids are collected across the whole table.
  let mut known = HashMap::new();
  table
    .descendants()
    .filter(|node| node.has_tag_name("row"))
    .map(|row| {
      for element in row.descendants() {
        if let Some(id) = element.attribute("id") {
          known.insert(id, element);
        }
      }
      columns
        .iter()
        .zip(row.children().filter(Node::is_element))
        .map(|(name, value)| (*name, value.attribute("ref").and_then(|id| known.get(id).copied()).unwrap_or(value)))
        .collect()
    })
    .collect()
}

/// The raw value in a column, or `None` for an empty or missing cell.
fn number(row: &Row, column: &str) -> Option<i128> {
  row.get(column)?.text()?.parse().ok()
}

/// Whether the display form in a column names this process.
fn names(row: &Row, column: &str, process: &str) -> bool {
  row.get(column).and_then(|node| node.attribute("fmt")).is_some_and(|text| text.contains(process))
}

/// The measured window as nanoseconds since the trace began: the trace says when it was started, the summary when it was measured.
fn window(contents: &str, summary: &str, seconds: f64) -> Result<std::ops::Range<i128>> {
  let contents = Document::parse(contents)?;
  let recorded = contents
    .descendants()
    .filter(|node| node.has_tag_name("summary"))
    .flat_map(|node| node.children())
    .find(|node| node.has_tag_name("start-date"))
    .and_then(|node| node.text())
    .context("the trace does not say when it began")?;
  let recorded: jiff::Timestamp = recorded.parse().context("the trace's start date cannot be read")?;
  let began: f64 = summary
    .lines()
    .find_map(|line| line.strip_prefix("window began (Unix seconds):"))
    .context("the summary does not say when its window began")?
    .trim()
    .parse()?;
  let first = (began * 1e9) as i128 - recorded.as_nanosecond();
  Ok(first..first + (seconds * 1e9) as i128)
}

/// One line with the median, 95th and 99th percentile and maximum, in milliseconds.
fn spread(name: &str, mut values: Vec<i128>) -> String {
  values.sort_unstable();
  let Some(&max) = values.last() else {
    return format!("{name} ms: no samples");
  };
  let milliseconds = |value: i128| value as f64 / 1e6;
  // The nearest-rank percentile.
  let at = |percent: usize| milliseconds(values[(values.len() * percent).div_ceil(100).saturating_sub(1)]);
  format!("{name} ms: p50 {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} ({} samples)", at(50), at(95), at(99), milliseconds(max), values.len())
}

/// Summarizes the exported tables for one process. Only what began inside the measured window of the run is counted.
pub fn report(pid: &str, contents: &str, summary: &str, seconds: f64, intervals: &str, surfaces: &str) -> Result<String> {
  let own = format!("({pid})");
  let window = window(contents, summary, seconds)?;

  // A submission runs as several intervals (vertex, fragment); together they are the GPU work of one frame.
  let mut work: HashMap<i128, Vec<(i128, i128)>> = HashMap::new();
  let mut waits: HashMap<i128, i128> = HashMap::new();
  let intervals = Document::parse(intervals)?;
  for row in rows(&intervals).iter().filter(|row| names(row, "process", &own)) {
    let (Some(submission), Some(start), Some(duration)) = (number(row, "gpu-submission-id"), number(row, "start"), number(row, "duration")) else {
      continue;
    };
    if !window.contains(&start) {
      continue;
    }
    work.entry(submission).or_default().push((start, start + duration));
    if let Some(wait) = number(row, "start-latency") {
      let longest = waits.entry(submission).or_default();
      *longest = wait.max(*longest);
    }
  }

  // Intervals of one submission may overlap, and the shared time is counted once.
  let busy = work
    .into_values()
    .map(|mut spans| {
      spans.sort_unstable();
      let (mut total, mut end) = (0, 0);
      for (first, last) in spans {
        total += (last - first.max(end)).max(0);
        end = end.max(last);
      }
      total
    })
    .collect();

  let surfaces = Document::parse(surfaces)?;
  let shown = rows(&surfaces)
    .iter()
    .filter(|row| names(row, "event-label", &own))
    .filter(|row| number(row, "start").is_some_and(|start| window.contains(&start)))
    .filter_map(|row| number(row, "duration"))
    .collect();

  Ok(
    [spread("GPU execution per submission", busy), spread("CPU to GPU start", waits.into_values().collect()), spread("surface on screen", shown)]
      .join("\n"),
  )
}

/// Reads the arguments `PID TOC.xml SUMMARY.txt SECONDS GPU_INTERVALS.xml DISPLAYED_SURFACES.xml` and prints the report.
pub(super) fn print(arguments: &[OsString]) -> Result<()> {
  let [pid, contents, summary, seconds, intervals, surfaces] = arguments else {
    anyhow::bail!("gpu-times takes PID TOC.xml SUMMARY.txt SECONDS GPU_INTERVALS.xml DISPLAYED_SURFACES.xml");
  };
  // Each failure names the file, since four are read.
  let read = |path: &OsString| std::fs::read_to_string(Path::new(path)).with_context(|| format!("cannot read {}", Path::new(path).display()));
  let seconds = seconds.to_string_lossy().parse().context("the window length is not a number")?;
  let report = report(&pid.to_string_lossy(), &read(contents)?, &read(summary)?, seconds, &read(intervals)?, &read(surfaces)?)?;
  println!("{report}");
  Ok(())
}
