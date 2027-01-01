# Mobile performance under load

How the mobile app (`docs/mobile.md`) is measured, what was measured and what it may cost.

## The load computer

`remote-load` (`crates/remote/src/bin`) is the real server and protocol with made-up content, so that a run does not depend on an
assistant or on anyone's conversations. It serves a list of 200 conversations, three of which matter, each with 150 entries:

| Conversation | While it is watched |
| --- | --- |
| `long` | nothing happens: an idle transcript of Markdown, code and tool steps |
| `stream` | a reply grows by a word every 50 ms and starts again after 600 words |
| `output` | the 1,500 characters of a tool step's output, the most that is sent, change continuously |

The phone's connection goes through a relay in the same program, which counts the bytes (`--stats`) and can cut every connection
(`--cut-every`).

## Without a device

```bash
scripts/dev/measure-mobile.sh
```

Runs the app's `Core` (connection, session, feed) in a release build against the load computer over loopback, in about four
minutes. It draws nothing: CPU and memory are those of a macOS test process, not of the app.

It fails when anything is still sent after a conversation was left, which is what the screens do when the app goes to the back.

### Baseline

Commit `11f5f7e7` plus the load computer, macOS 27.2.1, Apple M1 Pro with 32 GB, loopback. Bytes include TLS.

| Scenario | Measured | Budget |
| --- | --- | --- |
| connect, greet and list (30 new connections), p95 | 5.0 ms | 20 ms |
| list on screen, unchanged, each look every 3 s | 134 B | 250 B |
| long transcript, whole | 75 kB, p95 2.0 ms | 90 kB, 40 ms |
| `long` watched for 30 s | 79 kB (the transcript and pings), CPU 0.0% | 100 kB, 1% |
| `stream` watched for 30 s | 4.4 kB/s, CPU 0.5% | 6 kB/s, 2% |
| delay of a word, median / p95 | 53 / 100 ms | p95 150 ms |
| `output` watched for 30 s | 20 kB/s, CPU 0.4% | 25 kB/s, 2% |
| memory: at the start / most / after everything was closed | 7.0 / 9.8 / 9.7 MB | 10 MB over the start |
| sent in the 17 s after leaving a conversation | 0 B | 0 B |

Times on loopback vary with what else the computer does; a second tree with other work in it gave 21 ms for the long
transcript's p95.

The memory does not go back to its start within two seconds of closing. A test process keeps freed pages, so this says nothing
about a leak; that is read on a device with Allocations.

### Reconnecting

`stream` followed for 35 s with the network cut every 10 s. Before, the phone waited two seconds after any lost subscription;
now it waits 200 ms after one that had held for five seconds.

| | before | after |
| --- | --- | --- |
| longest delay of a word | 2135 ms | 286 ms |
| delay of a word, p95 | 1546 ms | 106 ms |
| bytes in 35 s | 374 kB | 380 kB |

Budget: 600 ms. A cut within five seconds of subscribing still waits two seconds.

## Gates in CI

`scripts/ci/test-mobile.sh` fails when an unchanged list costs more than 250 B a look or when anything is sent in the 17 s after
a conversation is left (`EndToEndTests.swift`). Both are counts, so they hold on any machine. Times, CPU and memory above are not
gated, and nothing measured in CI or a simulator stands for a phone.

## On a device

Not measured yet: there are no baselines and no budgets for launch of the app, scrolling, frame hitches, energy, wakeups or
memory on a phone. A simulator does not stand in for these.

1. Note the phone's model, iOS version, battery level and the network. Unplug it for energy runs, and keep brightness fixed.
2. On the computer, `cargo run --release -p ws-remote --bin remote-load`, and paste the printed link into the app's pairing
   screen. Add `--cut-every 30` for reconnecting.
3. In Xcode, **Product → Profile** (a release build) and record each scenario below three times.
4. Repeat on Wi-Fi, over Tailscale on cellular, and with Network Link Conditioner's 3G profile.

| Scenario | How long | Instrument | Read |
| --- | --- | --- | --- |
| launch, cold, paired | until the list shows | App Launch | time to first frame and to the list |
| idle list, then idle `long` | 5 min each | Power Profiler, Network | energy impact, wakeups, bytes |
| open `long`, scroll to the top and back | 1 min | Animation Hitches | hitch time ratio, p95 of tap to transcript |
| `stream`, then `output` | 5 min each | Animation Hitches, Time Profiler | hitches, CPU, main thread's longest block |
| type in the message field during `stream` | 1 min | Animation Hitches | p95 of key to character |
| open and leave all three, five times | 3 min | Allocations, Leaks | memory after leaving compared with before |
| go to the back during `stream` | 2 min | Network, Time Profiler | no bytes and no CPU after a second |

For terminals that print while the phone follows, use the desktop app instead of the load computer: the load is then the
computer's, and what counts is the delay and hitches of the phone compared with a quiet computer.

One thing to look at first: `MarkdownText` (`ItemViews.swift`) parses the whole reply again on every change, up to ten times a
second, which the runs without a device do not draw.

Set each budget from the median of the three runs with room for their spread, and add the figures here.
