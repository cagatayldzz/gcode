# Extensions

Features that not everyone needs are extensions. Choose **Extensions** on the rail, open one from the list and press **Enable** or
**Disable**. The page of an extension says what it adds and whether a restart is needed.

| Extension | What it adds |
| --- | --- |
| **Automations** | [Ready-made and scheduled assistant tasks](./settings.md#automations). |
| **Notes** | Notes about the open project, saved on this computer, with pinning and search. |
| **Simulator** | [iOS simulators and Android virtual devices](./devices.md). |
| **Spotify** | Plays your Spotify account inside the app, in a card beside its activity bar button. Needs Premium and your own app from the Spotify dashboard (the card shows the steps). macOS only. |

Other names marked as planned in the list, such as YouTube Music or Actions, do nothing yet.

A project can suggest extensions in [`.gcode/extensions.json`](./project-folder.md#extensionsjson). They are marked **Recommended**;
nothing is enabled for you.

## What an extension may do

An extension that needs the network, a process or the project's files gets them only in a trusted project. Its own saved data needs no
trust.

## Writing or adding extensions

All extensions are **compiled into the app**. gCode does not download or load code, and there is no marketplace. To add one, write a
crate against the versioned contract (currently 1.0) and propose it to the repository; see
[how extensions work](../../../docs/extensions.md).

Loading third-party extensions at run time, with isolation and permissions, is
[designed](../../../docs/extensions-third-party.md) but **not built**.
