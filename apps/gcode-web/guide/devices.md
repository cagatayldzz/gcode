# Devices

Run an app on an iOS simulator or an Android emulator beside your code. Switch on the **Simulator** [extension](./extensions.md), then
open a device pane with **+** in the right panel or the second editor group (`⌥⌘6`).

iOS simulators need macOS and Xcode. Android needs a virtual device and the Android SDK; on macOS the panel can set them up with
**Set up Android Emulator**, without Android Studio.

## The list

Each iOS simulator and Android virtual device is a row with buttons to start or show it, turn a running iOS device off and delete it
(after a question). Starting can be cancelled.

Where Google's Android CLI is installed, **Run an APK** runs a chosen file with the CLI's experimental `apksim`. The first run
downloads it and shows any license question for you to answer. In a trusted project it also offers the newest `.apk` found under a
`build` or `dist` folder, and a running app can be stopped.

## Create and configure

**New device** makes an iOS simulator from an installed runtime and a device type, or an Android virtual device from an installed
system image and a hardware profile. A row can also be renamed and wiped; wiping erases apps, data and snapshots but keeps the
device. An Android device has to be turned off to be renamed or wiped, and so does a simulator to be wiped.

## Runtimes and system images

**Runtimes** lists what is installed and removes what you no longer need. A system image that a virtual device uses is kept.

- **iOS:** Xcode downloads the newest runtime, or the version or build you type. Xcode offers no list of the versions to choose
  from. If its license is not accepted yet, open Xcode or run `sudo xcodebuild -license` first.
- **Android:** the images for your computer's processor that Google offers can be downloaded. Licenses you have not accepted are
  shown first. This needs the Android command-line tools, which **Set up Android Emulator** installs.

Downloads show their progress and can be cancelled.

## A shown device

A started device is drawn in the pane, and two can stand side by side.

- Touch and swipe with the pointer. On iOS this needs [AXe](https://github.com/cameroncooke/AXe), which the screen's **Set up** button
  installs.
- Rotating an iOS simulator asks once for the macOS Accessibility permission.
- You can record the screen (Android ends a recording after three minutes).
- The **More** menu installs an app (a simulator `.app` or an `.apk`), opens a deep link and shows the device log in a terminal tab.

While an iOS simulator is shown, background services such as search and Siri are stopped until you turn it off.
