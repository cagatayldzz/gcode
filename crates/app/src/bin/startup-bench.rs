//! Launches a built app again and again on scratch profiles and reports how long each part of its startup took, and how much memory
//! it used. It opens windows, so it runs only when someone asks for it.

use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
  process::{Command, Stdio},
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ws_app::startup_bench::{measures, regressions, report, rows, Scenario};

/// How to call the program.
const USAGE: &str =
  "Usage: startup-bench EXECUTABLE [--samples N] [--scenario empty|project|history] [--purge] [--baseline REPORT] [--tolerance PERCENT]";

/// The longest one launch may take.
const GIVE_UP: Duration = Duration::from_secs(60);

/// How often the running app's memory is read.
const SAMPLE_EVERY: Duration = Duration::from_millis(50);

/// What the command line asked for.
struct Options {
  app: PathBuf,
  samples: usize,
  scenarios: Vec<Scenario>,
  purge: bool,
  baseline: Option<PathBuf>,
  tolerance: f64,
}

/// Reads the command line.
fn options(mut arguments: impl Iterator<Item = String>) -> Result<Options, String> {
  let mut options = Options { app: PathBuf::new(), samples: 20, scenarios: Scenario::ALL.to_vec(), purge: false, baseline: None, tolerance: 25. };
  while let Some(argument) = arguments.next() {
    let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
    match argument.as_str() {
      "--samples" => {
        options.samples = value()?.parse().ok().filter(|samples| *samples > 0).ok_or("--samples needs a number above zero")?;
      }
      "--scenario" => options.scenarios = vec![Scenario::named(&value()?).ok_or("unknown scenario")?],
      "--purge" => options.purge = true,
      "--baseline" => options.baseline = Some(value()?.into()),
      "--tolerance" => options.tolerance = value()?.parse().map_err(|_| "--tolerance needs a number")?,
      _ if options.app.as_os_str().is_empty() && !argument.starts_with('-') => options.app = argument.into(),
      _ => return Err(format!("unknown argument: {argument}")),
    }
  }
  if options.app.as_os_str().is_empty() {
    return Err("name the executable to measure".to_string());
  }
  Ok(options)
}

/// The resident memory of a process in KiB, as `ps` reports it; `None` once it has ended.
fn resident_kib(process: u32) -> Option<u64> {
  let output = Command::new("ps").args(["-o", "rss=", "-p", &process.to_string()]).output().ok()?;
  String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Starts the app once on the profile in `data`, waits until it has quit by itself and returns what it measured.
fn launch(app: &Path, data: &Path) -> Result<BTreeMap<String, f64>, String> {
  let trace = data.with_file_name("trace.csv");
  let _ = fs::remove_file(&trace);
  let started = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_micros();
  let mut child = Command::new(app)
    .env(ws_product::env_name("DATA_DIR"), data)
    .env(ws_product::env_name("STARTUP_TRACE"), &trace)
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|error| format!("could not start {}: {error}", app.display()))?;
  let deadline = Instant::now() + GIVE_UP;
  let mut peak = 0;
  let status = loop {
    if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
      break status;
    }
    peak = peak.max(resident_kib(child.id()).unwrap_or(0));
    if Instant::now() > deadline {
      let _ = child.kill();
      let _ = child.wait();
      let reached = fs::read_to_string(&trace).unwrap_or_default();
      return Err(format!("the app did not finish starting within {GIVE_UP:?}. Keep its window visible. Marks reached:\n{reached}"));
    }
    std::thread::sleep(SAMPLE_EVERY);
  };
  if !status.success() {
    return Err(format!("the app ended with {status}"));
  }
  let mut measures = measures(&fs::read_to_string(&trace).map_err(|error| format!("the app wrote no trace: {error}"))?, started)?;
  measures.insert("peak_rss_mib".to_string(), peak as f64 / 1024.);
  Ok(measures)
}

/// Empties the system's file cache, so that the next launch reads from the disk. It needs `sudo` to be allowed already.
fn purge() -> Result<(), String> {
  let status = Command::new("sudo").args(["-n", "/usr/sbin/purge"]).status().map_err(|error| error.to_string())?;
  status.success().then_some(()).ok_or_else(|| "--purge needs `sudo -v` to have been run just before".to_string())
}

/// Measures every scenario and prints the report; returns the regressions against the baseline.
fn run(options: &Options) -> Result<Vec<String>, String> {
  let mut all = Vec::new();
  for &scenario in &options.scenarios {
    // First launches: a profile that no launch has touched, which includes the setup the app does only once.
    let mut first = Vec::new();
    for sample in 0..options.samples {
      eprintln!("{}: first launch {}/{}", scenario.name(), sample + 1, options.samples);
      let root = tempfile::tempdir().map_err(|error| error.to_string())?;
      let data = scenario.seed(root.path())?;
      if options.purge {
        purge()?;
      }
      first.push(launch(&options.app, &data)?);
    }
    all.extend(rows(scenario.name(), "first", &first));
    // Warm relaunches: one profile that has been launched once, so each sample restores what the one before saved.
    let root = tempfile::tempdir().map_err(|error| error.to_string())?;
    let data = scenario.seed(root.path())?;
    launch(&options.app, &data)?;
    let mut warm = Vec::new();
    for sample in 0..options.samples {
      eprintln!("{}: warm relaunch {}/{}", scenario.name(), sample + 1, options.samples);
      warm.push(launch(&options.app, &data)?);
    }
    all.extend(rows(scenario.name(), "warm", &warm));
  }
  let cache = if options.purge { "purged before each first launch, warm otherwise" } else { "warm (not purged)" };
  let conditions = [
    format!("system: {} {}", std::env::consts::OS, std::env::consts::ARCH),
    format!("file cache: {cache}"),
    format!("samples: {}", options.samples),
    "times are milliseconds, peak_rss_mib is MiB".to_string(),
  ];
  print!("{}", report(&conditions, &all));
  let Some(baseline) = &options.baseline else { return Ok(Vec::new()) };
  let baseline = fs::read_to_string(baseline).map_err(|error| format!("could not read the baseline: {error}"))?;
  Ok(regressions(&baseline, &all, options.tolerance))
}

/// Exits with 1 on a regression and 2 when the measurement could not be made.
fn main() {
  let options = match options(std::env::args().skip(1)) {
    Ok(options) => options,
    Err(error) => {
      eprintln!("{error}\n{USAGE}");
      std::process::exit(2);
    }
  };
  match run(&options) {
    Ok(found) if found.is_empty() => {}
    Ok(found) => {
      found.iter().for_each(|line| eprintln!("REGRESSION {line}"));
      std::process::exit(1);
    }
    Err(error) => {
      eprintln!("{error}");
      std::process::exit(2);
    }
  }
}
