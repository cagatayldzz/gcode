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
line, one request at a time (a subscription, below, has a connection of its own):

```text
→ {"id":1,"method":"hello","token":"…","version":1}
← {"id":1,"ok":{"version":1,"name":"…","capabilities":["overview","thread","send",…]}}
→ {"id":2,"method":"thread","thread":"…","known":"<revision>"}
← {"id":2,"unchanged":true}            or {"id":2,"ok":{…},"revision":"…"}   or {"id":2,"error":"…"}
```

Methods: `overview`, `thread`, `watch`, `send`, `start`, `input`, `answer`, `reply`, `stop` (`crates/remote/src/protocol.rs`, and
`apps/gcode-ios/Core` for the other end). The list of conversations is asked for again every three seconds while it is on screen; an
unchanged answer costs a few bytes. Connections, line length and waiting times are limited (`server.rs`).

## Following a conversation

While a conversation is on screen the phone opens a second connection and sends `watch`. From then on only the computer writes:

```text
→ {"id":2,"method":"watch","thread":"…","known":"<cursor>"}
← {"id":2,"ok":{…},"revision":"c1"}                     or {"id":2,"unchanged":true}
← {"id":2,"change":{"from":"c1","cursor":"c2","writing":{"append":"…"}}}
← {"id":2,"ping":true}
```

- A `change` holds only what differs: text added to the reply (`append`, or `set` when it is replaced), the entries that are new or
  different (`items`, with `earlier` and `total`, so that entries taken back go too) and each other field, `queued` and `requests`
  included, as a whole (`change.rs`).
- The cursor is the conversation's revision. A phone that reconnects names it and is sent the conversation only when it changed
  meanwhile, once and whole. A change whose `from` is not the phone's cursor, or whose entries do not add up, is a gap: the phone
  drops its cursor and subscribes again. Nothing is kept on the computer for a phone that is away.
- The application raises a `Signal` when the conversation changes, or reply text arrives for one that is not being drawn; the signal holds one mark, not events. The connection
  then asks for the conversation and sends the difference, at most every 100 ms. A slow phone therefore gets fewer, larger changes
  instead of a queue.
- A quiet subscription sends a `ping` every 15 seconds and reads nothing on either side. The phone gives it up after 40 seconds of
  silence, and closes it when the screen is left or the app goes to the back. At most four are kept; the oldest gives way.
- A computer that does not list `watch` is asked with `thread` every second while a turn runs and every three seconds otherwise.

Measured on one Mac with the phone's `Client` against the server over loopback, for a conversation of 150 entries and a reply of
200 words written over ten seconds. Bytes are what crossed the network, TLS included; the delay is from a word being written to it
being in the phone's model, without drawing it.

| | `watch` | asking every second |
| --- | --- | --- |
| delay, median / 95th percentile | 61 / 108 ms | 531 / 964 ms |
| bytes for the reply | 16 kB | 1.1 MB |
| bytes for the reply, network cut in the middle | 106 kB | 978 kB |
| bytes in a quiet minute | under 200, four pings | about 260 for each request |
| reads of the conversation: during the reply / quiet | about 10 a second / none | 1 a second / 1 for each request |

## Approvals

A request's input is sent with the conversation up to 1,500 characters and marked `complete: false` when it is longer; `input`
returns all of it. Allow and Always (`answer`) have to name the request's `revision`, a hash of what an approval acts on, so a
request that was replaced is not agreed to (`review.rs`); the phone offers it only once the whole input is on screen. An input over
100,000 characters is marked `desktop` and allowed at the computer only. Deny needs neither. A phone that does not name a revision
can only deny.

## Versions and capabilities

The version is raised only when a change would break a peer that is not updated; a new method or field does not raise it.

| Peer | Treated as |
| --- | --- |
| no `version`, from either side | version 1 |
| a computer without `capabilities` | does what version 1 does (`Capability.version1`) |
| a capability the phone does not know | ignored |
| a method the computer does not list | not offered: the phone says why, and `Client` does not write it |
| a computer of a version the phone does not speak | the phone says which app to update and sends nothing after `hello` |
| a phone older than `OLDEST_PHONE_VERSION` | refused with `"code":"incompatible"` and disconnected |

A new method is added to `CAPABILITIES` (`protocol.rs`) and to `Capability` (Swift), not to `version1`. Both sides test the
handshakes in `crates/remote/tests/fixtures/handshake.json`.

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

The app is distributed through TestFlight only; it is not submitted to the App Store. It has its own versions
(`ios-v*` tags), and `scripts/release/testflight.sh` archives, signs and uploads it. The **Release** workflow runs that when `ios` is chosen, with
the number of the iOS release (1, 2, 3, …) as the build number, and tags the version once the upload is accepted. It needs the secrets `APPLE_TEAM_ID`, `APP_STORE_CONNECT_KEY_BASE64` (the `.p8` file of an
App Store Connect API key with the Admin role, which lets Xcode create the signing files), `APP_STORE_CONNECT_KEY_ID` and
`APP_STORE_CONNECT_ISSUER_ID`.

App Store Connect takes only builds made with the iOS 27 SDK or later from April 2027, so the job runs on GitHub's `xcode-27` runner
(there is no `macos-27` one). An upload by hand needs Xcode 27 as well.

By hand, the account signed in to Xcode is used instead of a key, and the version is the latest `ios-v*` tag:

```bash
APPLE_TEAM_ID=<team> scripts/release/testflight.sh
```

The app record in App Store Connect, with the bundle identifier of `product.toml` followed by `.ios`, has to exist before the first
upload.
