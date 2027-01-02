# Devices

The Simulator extension's device list and device panes. Part of the [window layout](../window-layout.md).

**Devices.** The device list is a page of the Simulator extension (`extensions/simulator`): the iOS simulators and the Android
emulators as rows of a card, each with icon buttons to start or show it, to turn a running iOS device off and to delete it (after a
question). Where Google's Android CLI is installed, the Android card starts with **Run an APK**, which hands a chosen file to the
CLI's experimental `apksim` (`apksim.rs`); the first run downloads it in a dialog, with the CLI's percentage as progress and a
question it asks (a license) shown in full and answered only by the user. In a trusted project the row also runs the newest `.apk` found
under a `build` or `dist` folder, and while an app runs it offers **Stop**, which ends the tool's process group. Long jobs (the Android setup, `apksim`, AXe) list
their steps, with the one at work showing its progress and latest output.

Starting a device says what it is doing and can be cancelled, which ends only an emulator that start launched; an Android device that
runs already is used as it is. A failed start tells the emulator's own reason. Running devices can be restarted or turned off, and the
devices the user made are never reconfigured on their own.

**Default device.** A row's star makes that device the default, one for the machine (`simulator/default-device` in the data
directory). It leads its platform's card, and opening the device pane shows it (which starts it) unless a screen is already up.

**Creating and configuring** (`extensions/simulator/src/manage.rs` over `ws-devices` `manage.rs`). The page's **New device** and
**Runtimes** buttons, and each row's rename and wipe buttons, open screens in the place of the list. Simulators go through `simctl`
(`create`, `rename`, `erase`, `runtime delete`) and runtimes are downloaded by `xcodebuild -downloadPlatform iOS`; virtual devices go
through `avdmanager` and images through `sdkmanager`, after the user agrees to the licenses. Wiping an Android device removes its data
and snapshot files and keeps its definition. Downloads are dialog jobs with progress; everything else runs on the panel's background
thread.

A device is shown in the pane itself (`device_screen.rs` over `ws-devices` `Device`), and two can stand side by side, each with
its buttons above the screen rather than at its right. The tab of the pane
carries the names of the devices on screen. The screen's log button follows the device log (`logcat`, or `log stream` on a simulator)
in a terminal tab, and the list reads the devices again when a screen starts or turns one off.

- **Android** runs without a window, sound, boot animation, cameras or metrics, drawn by the Mac's GPU, with its screen made 720
  pixels wide (same size in dots; `-skin` and a density property, nothing written to the virtual device) and its own quick-start
  snapshot. Pictures arrive as raw pixels from the emulator's own gRPC service, which also takes the touches (`live.rs`; a
  windowless emulator offers it only when started with a port and its token, as the app does). Where there is no service (an emulator
  started elsewhere without it), screenshots and touches go over the emulator's console, one connection for each (`console.rs`), at a
  fraction of the speed.
- **iOS** is booted headless. Clicks and drags need [AXe](https://github.com/cameroncooke/AXe), installed from the screen's **Set
  up** button. The size of the screen is asked of AXe until it answers, as a simulator that has just started may not. AXe takes one
  input command at a time, so touches go through one `axe serve` session; the picture is AXe's raw pixel
  stream at half size (`stream.rs`), without it `simctl` screenshots about twice a second. The finger goes down when the pointer does
  and follows it while it is held (`finger.rs`, which sends only the newest of the moves that gathered). A simulator shown here has search, Siri,
  media analysis and similar background services stopped until it is turned off (`slim_services.txt`). Rotate uses the Simulator
  application's menu, which asks once for the Accessibility permission.

The screen also records video (`simctl io recordVideo`, or `screenrecord` on the Android device, which ends it after three minutes),
and its **More** menu installs an app (a simulator `.app` or an `.apk`, which is opened afterwards when its identifier can be read)
and opens a deep link (`tools.rs`).

A device row whose button is at work (starting, turning off, deleting) fades under a moving bar that says what is being done.
