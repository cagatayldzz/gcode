//! Short texts for numbers: how long ago, how big. No interface in here, so they are tested alone.

use crate::strings::{tr, trf};

/// How long ago `time` was, for a label: "just now", "5m ago", "3h ago", "2d ago".
pub(crate) fn time_ago(time: std::time::SystemTime) -> String {
  let seconds = time.elapsed().map_or(0, |elapsed| elapsed.as_secs());
  match seconds {
    0..=59 => tr("commonJustNow").to_string(),
    60..=3599 => trf("commonMAgo", &[&(seconds / 60)]),
    3600..=86399 => trf("commonHAgo", &[&(seconds / 3600)]),
    _ => trf("commonDAgo", &[&(seconds / 86400)]),
  }
}

/// A size for a label: "812 B", "3.4 KB", "12.1 MB", "1.2 GB".
pub(crate) fn size_label(bytes: u64) -> String {
  const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
  if bytes < 1024 {
    return format!("{bytes} B");
  }
  let mut value = bytes as f64 / 1024.;
  let mut unit = 0;
  while value >= 1024. && unit + 1 < UNITS.len() {
    value /= 1024.;
    unit += 1;
  }
  format!("{value:.1} {}", UNITS[unit])
}

/// The name a tab shows: the file name, and when another open file has the same name, as many folders above it as it takes to
/// tell them apart ("mod.rs · ui").
pub(crate) fn tab_name<'a>(path: &std::path::Path, open: impl Iterator<Item = &'a std::path::Path>) -> String {
  let Some(name) = path.file_name() else { return path.display().to_string() };
  let name = name.to_string_lossy().into_owned();
  let twins: Vec<&std::path::Path> = open.filter(|other| *other != path && other.file_name() == path.file_name()).collect();
  if twins.is_empty() {
    return name;
  }
  // The folders of a path, nearest first.
  let folders = |path: &std::path::Path| -> Vec<String> {
    path.parent().into_iter().flat_map(|parent| parent.components().rev()).map(|part| part.as_os_str().to_string_lossy().into_owned()).collect()
  };
  let own = folders(path);
  let others: Vec<Vec<String>> = twins.into_iter().map(folders).collect();
  let depth = (1..=own.len()).find(|&depth| others.iter().all(|other| other.get(..depth) != Some(&own[..depth]))).unwrap_or(own.len());
  let mut shown: Vec<&str> = own[..depth].iter().map(String::as_str).collect();
  shown.reverse();
  format!("{name} · {}", shown.join("/"))
}
