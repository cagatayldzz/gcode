//! Command-line entry point for sampling pixels, converting coordinates and comparing screenshots with their baselines.

use std::{env, error::Error, io, path::Path};
use ws_visual_check::{check, compare, difference_image, pixel, window_point, Tolerance, Verdict};

/// What the command prints when it is used wrongly.
const USAGE: &str = "Usage:
  ws-visual-check IMAGE.png [X Y [WINDOW_WIDTH WINDOW_HEIGHT]]
  ws-visual-check compare BASELINE.png ACTUAL.png [--channel N] [--ratio R] [--difference OUT.png]
  ws-visual-check baseline BASELINES_DIR NAME ACTUAL.png [--failures DIR] [--channel N] [--ratio R] [--update]";

/// Exit with a diagnostic when screenshot inspection fails.
fn main() {
  match run() {
    Ok(true) => {}
    Ok(false) => std::process::exit(1),
    Err(error) => {
      eprintln!("{error}");
      std::process::exit(2);
    }
  }
}

/// The value after `flag`, if the flag is there.
fn value<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, Box<dyn Error>> {
  match args.iter().position(|argument| argument == flag) {
    Some(index) => Ok(Some(args.get(index + 1).ok_or_else(|| io::Error::other(format!("{flag} needs a value")))?.as_str())),
    None => Ok(None),
  }
}

/// The tolerance the flags ask for, else the default.
fn tolerance(args: &[String]) -> Result<Tolerance, Box<dyn Error>> {
  let default = Tolerance::default();
  Ok(Tolerance {
    channel: value(args, "--channel")?.map(str::parse).transpose()?.unwrap_or(default.channel),
    ratio: value(args, "--ratio")?.map(str::parse).transpose()?.unwrap_or(default.ratio),
  })
}

/// Parse the requested operation and print its result. `false` means a screenshot did not match, which is not a failure of the tool.
fn run() -> Result<bool, Box<dyn Error>> {
  let args: Vec<_> = env::args().skip(1).collect();
  match args.first().map(String::as_str) {
    Some("compare") if args.len() >= 3 => compare_files(&args),
    Some("baseline") if args.len() >= 4 => check_baseline(&args),
    _ => inspect(&args).map(|_| true),
  }
}

/// `compare BASELINE ACTUAL`: whether two files show the same, and where they differ.
fn compare_files(args: &[String]) -> Result<bool, Box<dyn Error>> {
  let (baseline, actual) = (image::open(&args[1])?, image::open(&args[2])?);
  let tolerance = tolerance(args)?;
  let outcome = compare(&baseline, &actual, tolerance);
  if let (Some(path), Err(_)) = (value(args, "--difference")?, &outcome) {
    difference_image(&baseline, &actual, tolerance).save(path)?;
  }
  match outcome {
    Ok(difference) => {
      println!("match: {} pixels within the tolerance differ (largest channel difference {})", difference.pixels, difference.largest);
      Ok(true)
    }
    Err(mismatch) => {
      println!("different: {mismatch}");
      Ok(false)
    }
  }
}

/// `baseline DIR NAME ACTUAL`: the check CI runs against the baselines of the platform it runs on.
fn check_baseline(args: &[String]) -> Result<bool, Box<dyn Error>> {
  let actual = image::open(&args[3])?;
  let failures = value(args, "--failures")?.unwrap_or("visual-failures");
  let verdict =
    check(Path::new(&args[1]), Path::new(failures), &args[2], &actual, tolerance(args)?, args.iter().any(|argument| argument == "--update"))?;
  match &verdict {
    Verdict::Matched(difference) => println!("match: {} pixels within the tolerance differ", difference.pixels),
    Verdict::Created(path) => println!("created {}", path.display()),
    Verdict::Updated(path) => println!("updated {}", path.display()),
    Verdict::Missing(path) => println!("missing: no baseline at {}. Run again with --update on this platform and review the image.", path.display()),
    Verdict::Different { mismatch, actual, difference } => {
      println!("different: {mismatch}");
      println!("screenshot: {}", actual.display());
      if let Some(difference) = difference {
        println!("difference: {}", difference.display());
      }
    }
  }
  Ok(verdict.passed())
}

/// The original use: the size of an image, the pixel at a point and the window point it stands for.
fn inspect(args: &[String]) -> Result<(), Box<dyn Error>> {
  if args.len() != 1 && args.len() != 3 && args.len() != 5 {
    return Err(io::Error::other(USAGE).into());
  }
  let image = image::open(&args[0])?;
  println!("image: {} x {} pixels", image.width(), image.height());
  if args.len() >= 3 {
    let x = args[1].parse()?;
    let y = args[2].parse()?;
    let rgba = pixel(&image, x, y).ok_or_else(|| io::Error::other("Pixel is outside the image"))?.0;
    println!("pixel ({x}, {y}): rgba({}, {}, {}, {})", rgba[0], rgba[1], rgba[2], rgba[3]);
    if args.len() == 5 {
      let size = (args[3].parse()?, args[4].parse()?);
      let (x, y) = window_point((image.width(), image.height()), size, (x, y)).ok_or_else(|| io::Error::other("Invalid window size"))?;
      println!("window point: ({x:.2}, {y:.2})");
    }
  }
  Ok(())
}
