//! Sets up the Android emulator without Android Studio: an isolated JDK when the machine has none, Google's command-line tools, the
//! emulator, platform tools and one system image, and a phone-sized virtual device. The user sees every step in the setup dialog and
//! agrees to Google's licenses together before anything that needs them is installed.

use crate::android;
use sha2::{Digest as _, Sha256};
use std::{
  fs,
  io::{PipeReader, Read as _, Write as _},
  path::{Path, PathBuf},
  process::{ChildStdin, Command, Stdio},
  sync::mpsc,
  time::Duration,
};
use ws_extensions::{Task, TaskIo};

/// The name of the virtual device that setup creates when the SDK has none by this name.
pub(crate) const DEVICE_NAME: &str = "Android_API_36";

/// The system image the virtual device runs.
const IMAGE_PREFIX: &str = "system-images;android-36;google_apis;";

/// The version of the isolated JDK, as its release and folder are named.
const JDK_FOLDER: &str = "jdk-21.0.10+7";

/// The oldest Java a machine's own installation may have for the SDK tools to use it.
const MIN_JAVA: u32 = 17;

/// The packages, checksums and architecture names of one kind of Mac, as Google and Adoptium publish them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
  /// The command-line tools archive.
  pub archive: &'static str,
  pub checksum: &'static str,
  /// The processor family of the system image.
  pub abi: &'static str,
  /// The processor family in the name of the JDK archive.
  pub jdk_arch: &'static str,
  pub jdk_checksum: &'static str,
}

/// The packages for a processor (`aarch64` or `x86_64`, as `std::env::consts::ARCH` names them); `None` for any other.
pub fn platform_for(arch: &str) -> Option<Platform> {
  match arch {
    "aarch64" => Some(Platform {
      archive: "commandlinetools-mac_arm64-15859902_latest.zip",
      checksum: "835b62a26162b229b441d1f6d4680383815a270809eb33522c0d480fa5002c4e",
      abi: "arm64-v8a",
      jdk_arch: "aarch64",
      jdk_checksum: "01ca390455216ca27bdddf8cfad51aaedb4f90e1e23aad9bfd9e90caaa2c5f1b",
    }),
    "x86_64" => Some(Platform {
      archive: "commandlinetools-mac_x86_64-15859902_latest.zip",
      checksum: "c5a6378ab5cf7e0d5701921405115befff13e9ff7417fb588389338f8bd050f3",
      abi: "x86_64",
      jdk_arch: "x64",
      jdk_checksum: "7484d5d4cdb02fc17a842ab86ddac2524a0365066659c46b2e258c64152379cd",
    }),
    _ => None,
  }
}

/// Where and what setup installs.
#[derive(Clone, Debug)]
pub struct Plan {
  pub sdk_root: PathBuf,
  /// Verified archives that are already here are used instead of downloaded again.
  pub cache_dir: PathBuf,
  pub platform: Platform,
}

impl Plan {
  /// The plan for this Mac: the SDK in `ANDROID_HOME`, `ANDROID_SDK_ROOT` or the folder Android Studio uses.
  pub fn detect() -> Result<Self, String> {
    let platform = platform_for(std::env::consts::ARCH).ok_or("This Mac processor is not supported by this setup.")?;
    let sdk_root = std::env::var_os("ANDROID_HOME")
      .or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
      .or_else(android::default_sdk)
      .map(PathBuf::from)
      .ok_or("Could not decide where to install the Android SDK. Set ANDROID_HOME.")?;
    Ok(Self { sdk_root, cache_dir: ws_storage::data_dir().join("simulator").join("downloads"), platform })
  }
}

/// The dialog job that sets up the Android emulator.
pub struct AndroidSetup;

impl Task for AndroidSetup {
  /// The title of the dialog.
  fn title(&self) -> String {
    "Set up Android Emulator".into()
  }

  /// What agreeing to the setup means.
  fn intro(&self) -> String {
    "This setup downloads Android SDK tools and a system image (several GB).".into()
  }

  /// Google's terms, which the user may read first.
  fn terms(&self) -> Option<(String, String)> {
    Some(("Read Google’s Android SDK terms".into(), "https://developer.android.com/studio/terms".into()))
  }

  /// What happens, in the order [`install`] does it.
  fn steps(&self) -> Vec<(String, String)> {
    let folder = Plan::detect().map_or_else(|_| "the Android SDK folder".to_owned(), |plan| plan.sdk_root.display().to_string());
    [
      ("Java", "Uses the installed Java, or downloads Eclipse Temurin JDK 21 into the SDK folder.".to_owned()),
      ("Command-line tools", format!("Downloads sdkmanager and avdmanager from Google into {folder}.")),
      ("Licenses", "Shows the Android SDK licenses; nothing is accepted before you agree.".to_owned()),
      ("Emulator and system image", "Installs the emulator, platform tools and the Android 16 (API 36) image.".to_owned()),
      ("Virtual device", format!("Creates the phone {DEVICE_NAME} (Pixel 7 profile). An existing one is kept.")),
    ]
    .map(|(name, detail)| (name.to_owned(), detail))
    .to_vec()
  }

  /// Runs the setup for this Mac.
  fn run(&self, io: &mut dyn TaskIo) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
      return Err("Android setup is currently available on macOS only.".into());
    }
    install(&Plan::detect()?, system_java_major(), io)
  }
}

/// Runs the setup. `java_major` is the version of the Java the machine has, if any; an older one or none gets an isolated JDK.
pub fn install(plan: &Plan, java_major: Option<u32>, io: &mut dyn TaskIo) -> Result<(), String> {
  let scratch = tempfile::tempdir().map_err(|error| format!("Could not prepare Android setup: {error}"))?;
  io.step(0);
  let java_home = if java_major.is_some_and(|major| major >= MIN_JAVA) { None } else { Some(ensure_jdk(plan, scratch.path(), io)?) };
  let tools = plan.sdk_root.join("cmdline-tools/latest");
  let sdk = Sdk { root: plan.sdk_root.clone(), java_home, manager: tools.join("bin/sdkmanager"), avd: tools.join("bin/avdmanager") };
  io.step(1);
  ensure_tools(plan, &tools, &sdk.manager, scratch.path(), io)?;
  io.step(2);
  accept_licenses(&sdk, io)?;
  io.step(3);
  let image = format!("{IMAGE_PREFIX}{}", plan.platform.abi);
  io.progress(None, "Installing the emulator, platform tools, and Android system image…");
  let status = sdk.run(
    sdk.command(&sdk.manager).args([
      format!("--sdk_root={}", sdk.root.display()),
      "--install".into(),
      "platform-tools".into(),
      "emulator".into(),
      image.clone(),
    ]),
    None,
    io,
  )?;
  if !status.0 {
    return Err("Installing the Android packages did not finish.".into());
  }
  io.step(4);
  create_device(&sdk, &image, io)?;
  io.progress(Some(100.), "Setup complete.");
  Ok(())
}

/// The SDK being set up, with the tools and the Java they run on.
pub(crate) struct Sdk {
  pub(crate) root: PathBuf,
  /// The isolated JDK, when the machine has no suitable Java.
  pub(crate) java_home: Option<PathBuf>,
  pub(crate) manager: PathBuf,
  pub(crate) avd: PathBuf,
}

/// What feeds the standard input of a tool: a function that writes answers until it is done or the tool stops reading.
pub(crate) type Answers = Box<dyn FnOnce(ChildStdin) + Send>;

impl Sdk {
  /// A command for one of the SDK tools, with the environment they need.
  pub(crate) fn command(&self, program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env("ANDROID_HOME", &self.root).env("LC_ALL", "C");
    if let Some(home) = &self.java_home {
      let path = std::env::var_os("PATH").unwrap_or_default();
      let paths = std::iter::once(home.join("bin")).chain(std::env::split_paths(&path));
      command.env("JAVA_HOME", home).env("PATH", std::env::join_paths(paths).unwrap_or(path));
    }
    command
  }

  /// Runs a tool of the SDK; see [`run_command`].
  pub(crate) fn run(&self, command: &mut Command, answers: Option<Answers>, io: &mut dyn TaskIo) -> Result<(bool, String), String> {
    run_command(command, answers, io)
  }
}

/// The major version of the `java` on the PATH, or `None` when there is none.
fn system_java_major() -> Option<u32> {
  let output = ws_process::run(&ws_process::Invocation::new("java").args(["-version"]).timeout(std::time::Duration::from_secs(10)), None).ok()?;
  java_major(&output.stderr)
}

/// The major version in the first line of what `java -version` prints (`openjdk version "21.0.10"`).
pub fn java_major(text: &str) -> Option<u32> {
  let version = text.lines().next()?.split('"').nth(1)?;
  version.split('.').next()?.parse().ok()
}

/// Makes sure the isolated JDK is in the SDK folder and returns its home. An existing folder that is not complete is left alone.
fn ensure_jdk(plan: &Plan, scratch: &Path, io: &mut dyn TaskIo) -> Result<PathBuf, String> {
  let root = plan.sdk_root.join(".runtime/temurin-21");
  let home = root.join("Contents/Home");
  if home.join("bin/java").is_file() {
    return Ok(home);
  }
  if root.exists() {
    return Err(format!("The existing JDK directory is incomplete: {}", root.display()));
  }
  let archive = format!("OpenJDK21U-jdk_{}_mac_hotspot_21.0.10_7.tar.gz", plan.platform.jdk_arch);
  io.log("Downloading Eclipse Temurin JDK 21…");
  let url = format!("https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.10%2B7/{archive}");
  download(plan, scratch, &archive, &url, plan.platform.jdk_checksum, io)?;
  let unpacked = scratch.join("jdk");
  fs::create_dir_all(&unpacked)
    .and_then(|()| fs::create_dir_all(plan.sdk_root.join(".runtime")))
    .map_err(|error| format!("Could not install the JDK: {error}"))?;
  let status = Command::new("tar")
    .arg("-xzf")
    .arg(scratch.join(&archive))
    .arg("-C")
    .arg(&unpacked)
    .status()
    .map_err(|error| format!("Could not unpack the JDK: {error}"))?;
  if !status.success() {
    return Err("Could not unpack the JDK.".into());
  }
  fs::rename(unpacked.join(JDK_FOLDER), &root).map_err(|error| format!("Could not install the JDK: {error}"))?;
  if home.join("bin/java").is_file() {
    Ok(home)
  } else {
    Err("Could not install the required JDK.".into())
  }
}

/// Makes sure Google's command-line tools are in the SDK folder. An existing folder that is not complete is left alone, so another SDK
/// installation is never overwritten.
fn ensure_tools(plan: &Plan, tools: &Path, manager: &Path, scratch: &Path, io: &mut dyn TaskIo) -> Result<(), String> {
  if manager.is_file() {
    return Ok(());
  }
  if tools.exists() {
    return Err(format!(
      "The existing SDK tools directory is incomplete: {}\nRepair it or select another SDK directory before trying again.",
      tools.display()
    ));
  }
  io.log("Downloading Android command-line tools…");
  let archive = plan.platform.archive;
  let url = format!("https://dl.google.com/android/repository/{archive}");
  let file = download(plan, scratch, archive, &url, plan.platform.checksum, io)?;
  let unpacked = scratch.join("unpacked");
  let status =
    Command::new("unzip").arg("-q").arg(&file).arg("-d").arg(&unpacked).status().map_err(|error| format!("Could not unpack the tools: {error}"))?;
  if !status.success() {
    return Err("Could not unpack the Android command-line tools.".into());
  }
  fs::create_dir_all(tools.parent().unwrap_or(tools))
    .and_then(|()| fs::rename(unpacked.join("cmdline-tools"), tools))
    .map_err(|error| format!("Could not install the Android command-line tools: {error}"))?;
  if manager.is_file() {
    Ok(())
  } else {
    Err("Could not install Android command-line tools.".into())
  }
}

/// Collects the licenses that are not accepted yet by answering "no" to each, shows them together, and accepts them all only when the
/// user agrees.
pub(crate) fn accept_licenses(sdk: &Sdk, io: &mut dyn TaskIo) -> Result<(), String> {
  io.progress(None, "Reading the Android SDK licenses…");
  let root = format!("--sdk_root={}", sdk.root.display());
  // The first answer opens the review, the others decline each license, so that nothing is accepted before the user has read it.
  let (_, transcript) = sdk.run(
    sdk.command(&sdk.manager).arg(&root).arg("--licenses"),
    Some(Box::new(|mut input| {
      let _ = input.write_all(b"y\n");
      while input.write_all(b"n\n").is_ok() {}
    })),
    io,
  )?;
  if transcript.contains("Accept? (y/N)") {
    if !io.review("Accept all displayed Android SDK licenses?", transcript.trim()) {
      return Err("Setup cancelled.".into());
    }
    io.progress(None, "Accepting the Android SDK licenses…");
    let (accepted, _) =
      sdk.run(sdk.command(&sdk.manager).arg(&root).arg("--licenses"), Some(Box::new(|mut input| while input.write_all(b"y\n").is_ok() {})), io)?;
    if !accepted {
      return Err("The Android SDK licenses were not accepted.".into());
    }
  } else if !transcript.contains("All SDK package licenses accepted") {
    return Err(format!("Could not read Android SDK licenses.\n{}", transcript.trim()));
  }
  Ok(())
}

/// Creates the phone-sized virtual device, unless the SDK already has one by that name: an existing device keeps its data.
fn create_device(sdk: &Sdk, image: &str, io: &mut dyn TaskIo) -> Result<(), String> {
  let (_, listing) = sdk.run(sdk.command(&sdk.avd).args(["list", "avd", "-c"]), None, io)?;
  if listing.lines().any(|line| line.trim() == DEVICE_NAME) {
    return Ok(());
  }
  io.progress(None, "Creating the virtual device…");
  // A phone profile makes the emulator render at native phone resolution on high-density displays. The answer declines a custom profile.
  let (created, _) = sdk.run(
    sdk.command(&sdk.avd).args(["create", "avd", "--name", DEVICE_NAME, "--package", image, "--device", "pixel_7"]),
    Some(Box::new(|mut input| {
      let _ = input.write_all(b"no\n");
    })),
    io,
  )?;
  if created {
    // This device is the app's own, so it gets the virtual keyboard that the emulator's Back, Home and Overview buttons need. The
    // devices the user made are never changed. A keyboard that cannot be switched on does not fail the setup.
    if let Some(home) = android::avd_home() {
      let _ = android::enable_keyboard(&home, DEVICE_NAME);
    }
    Ok(())
  } else {
    Err("Could not create the Android virtual device.".into())
  }
}

/// Puts a verified copy of the archive in `scratch`: the one in the cache when there is one, otherwise a download from the vendor.
fn download(plan: &Plan, scratch: &Path, file: &str, url: &str, expected: &str, io: &mut dyn TaskIo) -> Result<PathBuf, String> {
  let target = scratch.join(file);
  let cached = plan.cache_dir.join(file);
  if cached.is_file() {
    fs::copy(&cached, &target).map_err(|error| format!("Could not read {file}: {error}"))?;
  } else {
    fetch(url, &target, file, io)?;
  }
  if checksum(&target)? != expected {
    return Err(format!("{file} does not match its published checksum."));
  }
  Ok(target)
}

/// Downloads `url` into `target`, reporting how far it is. Only addresses that use TLS are fetched.
fn fetch(url: &str, target: &Path, name: &str, io: &mut dyn TaskIo) -> Result<(), String> {
  if !url.starts_with("https://") {
    return Err("Only secure downloads are allowed.".into());
  }
  let mut response = ureq::get(url).call().map_err(|error| format!("Could not download {name}: {error}"))?;
  let total = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|value| value.parse::<u64>().ok());
  let mut reader = response.body_mut().as_reader();
  let mut file = fs::File::create(target).map_err(|error| format!("Could not save {name}: {error}"))?;
  let (mut buffer, mut done) = (vec![0u8; 256 * 1024], 0u64);
  loop {
    if io.cancelled() {
      return Err("Setup cancelled.".into());
    }
    let read = reader.read(&mut buffer).map_err(|error| format!("Could not download {name}: {error}"))?;
    if read == 0 {
      return Ok(());
    }
    file.write_all(&buffer[..read]).map_err(|error| format!("Could not save {name}: {error}"))?;
    done += read as u64;
    io.progress(total.map(|total| done as f32 * 100. / total.max(1) as f32), &format!("Downloading {name}"));
  }
}

/// The SHA-256 of a file, as lowercase hex.
fn checksum(path: &Path) -> Result<String, String> {
  let mut file = fs::File::open(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
  let (mut hasher, mut buffer) = (Sha256::new(), vec![0u8; 256 * 1024]);
  loop {
    let read = file.read(&mut buffer).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    if read == 0 {
      return Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
    }
    hasher.update(&buffer[..read]);
  }
}

/// The percentage and the step in a progress line of the SDK tools (`[=====   ] 25% Downloading emulator…`).
pub fn progress(line: &str) -> Option<(f32, &str)> {
  let (_, text) = line.split_once(']')?;
  let (percentage, step) = text.trim().split_once('%')?;
  Some((percentage.trim().parse::<f32>().ok()?, step.trim()))
}

/// Runs a tool with its output (standard output and error together) reported line by line, and returns whether it succeeded and
/// everything it printed. A cancelled setup stops the tool. `answers` writes to the tool's standard input; with none the tool reads nothing.
pub(crate) fn run_command(command: &mut Command, answers: Option<Answers>, io: &mut dyn TaskIo) -> Result<(bool, String), String> {
  let (reader, writer): (PipeReader, _) = std::io::pipe().map_err(|error| format!("Could not run a setup step: {error}"))?;
  command
    .stdin(if answers.is_some() { Stdio::piped() } else { Stdio::null() })
    .stdout(writer.try_clone().map_err(|error| format!("Could not run a setup step: {error}"))?)
    .stderr(writer);
  let mut child = command.spawn().map_err(|error| format!("Could not run {}: {error}", command.get_program().to_string_lossy()))?;
  // The command holds the write ends of the pipe; they must close here for the reader to see the end of the output.
  command.stdout(Stdio::null()).stderr(Stdio::null());
  if let (Some(answers), Some(input)) = (answers, child.stdin.take()) {
    std::thread::spawn(move || answers(input));
  }
  let (sender, receiver) = mpsc::channel::<Vec<u8>>();
  std::thread::spawn(move || {
    let (mut reader, mut buffer) = (reader, [0u8; 4096]);
    while let Ok(read) = reader.read(&mut buffer) {
      if read == 0 || sender.send(buffer[..read].to_vec()).is_err() {
        break;
      }
    }
  });
  let (mut transcript, mut pending) = (String::new(), String::new());
  loop {
    match receiver.recv_timeout(Duration::from_millis(100)) {
      Ok(chunk) => {
        let text = String::from_utf8_lossy(&chunk);
        transcript.push_str(&text.replace('\r', "\n"));
        pending.push_str(&text);
        // Progress bars redraw one line with a carriage return, so both characters end a line here.
        while let Some(end) = pending.find(['\n', '\r']) {
          let line: String = pending.drain(..=end).collect();
          report(line.trim(), io);
        }
      }
      Err(mpsc::RecvTimeoutError::Timeout) => {}
      Err(mpsc::RecvTimeoutError::Disconnected) => break,
    }
    if io.cancelled() {
      let _ = child.kill();
      let _ = child.wait();
      return Err("Setup cancelled.".into());
    }
  }
  report(pending.trim(), io);
  let status = child.wait().map_err(|error| format!("Could not wait for a setup step: {error}"))?;
  Ok((status.success(), transcript))
}

/// Reports one line of a tool's output: as progress when it is a progress bar, otherwise as a line of the details.
fn report(line: &str, io: &mut dyn TaskIo) {
  if line.is_empty() {
    return;
  }
  match progress(line) {
    Some((percent, step)) => io.progress(Some(percent), step),
    None => io.log(line),
  }
}
