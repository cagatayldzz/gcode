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

## A shown device

A started device is drawn in the pane, and two can stand side by side.

- Touch and swipe with the pointer. On iOS this needs [AXe](https://github.com/cameroncooke/AXe), which the screen's **Set up** button
  installs.
- Rotating an iOS simulator asks once for the macOS Accessibility permission.
- You can record the screen (Android ends a recording after three minutes).
- The **More** menu installs an app (a simulator `.app` or an `.apk`), opens a deep link and shows the device log in a terminal tab.

While an iOS simulator is shown, background services such as search and Siri are stopped until you turn it off.
