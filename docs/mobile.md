# Mobile access

The mobile app (`apps/gcode-ios`, iOS 17 or later) follows and continues the conversations of the desktop app: it lists them by what
they ask of the user, shows a transcript as it is written, sends messages, answers permission requests, questions and plans, stops a
turn and starts a conversation in a listed project. The assistants, the files and the credentials stay on the computer.

## Pairing

Settings → Mobile switches access on and shows a QR code. The phone's camera (or the app's scanner, or the pasted link) reads
`<name in lower case>://pair?host=…&port=…&token=…&pin=…`:

| Part | Meaning |
| --- | --- |
| `host` | the computer's `.local` name, its address on the local network and, when Tailscale is up, its Tailscale address |
| `port` | 47821 (47822 for a development build) |
| `token` | the pairing secret, 256 random bits |
| `pin` | SHA-256 of the computer's certificate |

The phone keeps the pairing in its Keychain, for that device only. **Unpair all phones** makes a new secret and closes every
connection.

In the app, everything known through a pairing belongs to its `Session` (`apps/gcode-ios/Core`). Pairing again or unpairing closes
that session and its connection and rebuilds the screens, so a late answer of the old computer changes nothing.

## The connection

TCP with TLS. The certificate is self-signed and made on first use; the phone accepts exactly the pinned one. One JSON object per
line, one request at a time:

```text
→ {"id":1,"method":"hello","token":"…"}
← {"id":1,"ok":{"version":1,"name":"…"}}
→ {"id":2,"method":"thread","thread":"…","known":"<revision>"}
← {"id":2,"unchanged":true}            or {"id":2,"ok":{…},"revision":"…"}   or {"id":2,"error":"…"}
```

Methods: `overview`, `thread`, `send`, `start`, `input`, `answer`, `reply`, `stop` (`crates/remote/src/protocol.rs`, and
`apps/gcode-ios/Core` for the other end). The phone asks again every second while a turn runs and every three seconds otherwise; an
unchanged answer costs a few bytes. Connections, line length and waiting times are limited (`server.rs`).

## Approvals

A request's input is sent with the conversation up to 1,500 characters and marked `complete: false` when it is longer; `input`
returns all of it. Allow and Always (`answer`) have to name the request's `revision`, a hash of what an approval acts on, so a
request that was replaced is not agreed to (`review.rs`); the phone offers it only once the whole input is on screen. An input over
100,000 characters is marked `desktop` and allowed at the computer only. Deny needs neither. A phone that does not name a revision
can only deny.

## In the desktop app

`ws-remote` knows nothing about the interface. `ws_ui` (`remote.rs`) runs each request on the interface thread against the windows:
`chat/remote.rs` acts on a conversation as its controls would, and `workspace/remote.rs` turns conversations into data. Nothing the
phone does opens a dialog on the computer: what would need one (trusting a project, full access) is refused and said on the phone.

## Limits

- The desktop app has to run, with a window open, and the computer has to be awake.
- There are no push notifications: the phone learns of a waiting request while the app is in front.
- Away from the local network a private network such as Tailscale is needed; nothing goes through a server of ours.
- Committing, pushing and merging stay on the computer.
- When the macOS firewall is on, it asks once whether the app may accept connections.

## Building the app

```bash
brew install xcodegen
apps/gcode-ios/generate.sh            # writes Mobile.xcodeproj from project.yml and product.toml
open apps/gcode-ios/Mobile.xcodeproj  # choose your team under Signing, then run on a device or simulator
swift test --package-path apps/gcode-ios/Core
```

## TestFlight

The app is distributed through TestFlight only; it is not submitted to the App Store. Its version is the one of the desktop
release, and `scripts/release/testflight.sh` archives, signs and uploads it. The release workflow runs that after publishing, with
the run number as the build number. It needs the secrets `APPLE_TEAM_ID`, `APP_STORE_CONNECT_KEY_BASE64` (the `.p8` file of an
App Store Connect API key with the Admin role, which lets Xcode create the signing files), `APP_STORE_CONNECT_KEY_ID` and
`APP_STORE_CONNECT_ISSUER_ID`.

By hand, the account signed in to Xcode is used instead of a key, and the version is the latest release tag:

```bash
APPLE_TEAM_ID=<team> scripts/release/testflight.sh
```

The app record in App Store Connect, with the bundle identifier of `product.toml` followed by `.ios`, has to exist before the first
upload.
