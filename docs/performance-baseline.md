# Performance baseline

One baseline for comparing storage, streaming and idle-process changes: idle CPU, wakeups and memory, time to first visible text,
frame times, queue depth and database rows read. Headless and native runs are recorded apart, and their figures are never compared
with each other. A figure that cannot be taken in a kind of run is written as `unavailable`, never as 0.

## Headless

```sh
bash scripts/dev/measure-baseline.sh <directory outside the repository> [runs]
```

It builds `crates/ui/tests/baseline.rs` in the debug and the release profile and runs every workload three times, one process each.
Nothing appears on screen.

| Part of a workload | Values |
| --- | --- |
| saved conversation of each window | 10 and 500 turns (a question, a tool call and a reply each) |
| windows | 1 and 3, each a profile with its own project and conversation |
| provider | `tests/fixtures/claude_replay.sh`: the same 300 words in the same pieces for every message, one every 10 ms or more |
| warmup | 8 s after the windows are open and the conversations shown |
| idle | 20 s with nothing typed or streaming |
| stream | every window is sent a message and drawn once a frame until all replies have ended |

`BASELINE_HISTORIES`, `BASELINE_WINDOW_COUNTS`, `BASELINE_PROFILES` and `BASELINE_IDLE_SECONDS` change them. A run waits until the
load average is below the number of cores, and every row records the load it started with.

| Figure | Meaning |
| --- | --- |
| `open_history`, `open_rows_read` | opening the windows and showing their saved conversations |
| `idle_cpu` | processor time of the app process over the idle part, including the harness waking every 100 ms |
| `idle_rows_read` | database rows read while idle |
| `idle_parent_rss`, `idle_children_rss` | resident memory of the process and, apart from it, of everything it started |
| `after_stream_parent_rss`, `after_stream_children_rss` | the same after the replies ended; not a peak |
| `first_visible_text` | from Enter until the reply is in the window; the slowest window; includes starting the stand-in |
| `frame_p50`, `p95`, `p99` | main thread time to build one frame while streaming; no GPU and no presentation |
| `stream_cpu`, `stream_duration`, `stream_rows_read` | the streaming part as a whole |
| `queue_peak_events`, `queue_peak_bytes` | the deepest the queue between an assistant's reader and the app has been |
| `idle_wakeups`, `idle_children_cpu`, `presented_frame_latency` | `unavailable` headless |

The directory gets `machine.txt` (commit, uncommitted files, system and architecture, power, toolchain, workload, warmup), `results.csv` (every
figure of every run), `summary.csv` (median, lowest and highest) and `thresholds.csv`.

## Thresholds

A threshold is the largest median a later run may have: the highest value the baseline runs saw, plus three times the spread
between them, but at least a tenth of the median. A figure that did not vary keeps the tenth; one that was always 0 stays 0.
Thresholds hold only for the machine and the harness they were measured with.

```sh
bash scripts/dev/measure-baseline.sh /tmp/after
bash scripts/dev/check-baseline.sh /tmp/after/results.csv docs/performance-baseline/<date>/thresholds.csv
```

CI does not run this: shared runners vary far more than the changes to be seen. The budgets of single operations that CI does check
are in `scripts/ci/benchmark-budgets.csv`.

## Native

Native runs open windows, so they are started by hand on a quiet machine.

- Frame delivery while streaming, with presentation and GPU times: `scripts/dev/profile-frames.sh`, see
  [Native frame delivery](./frame-delivery.md).
- Startup, idle CPU, idle wakeups and the memory of the app and of its children:
  `bash scripts/dev/record-baseline.sh <built executable> 120`. Build the executable with `scripts/build/app.sh` for release; run it
  three times.

## Results

### Headless, 2026-12-28

Commit `b5ad761f` with only the harness and its two counters added. An Apple silicon laptop, macOS, AC power, rustc 1.100.1,
3 runs per workload, load average at the start of each run at most 8.7. Every figure of every run, the lowest and highest
values and the thresholds are in [performance-baseline/2026-12-28](./performance-baseline/2026-12-28/).

Release:

| Figure (median of 3) | 10 turns, 1 window | 10 turns, 3 windows | 500 turns, 1 window | 500 turns, 3 windows |
| --- | ---: | ---: | ---: | ---: |
| Open history (ms) | 95 | 178 | 122 | 280 |
| Rows read to open | 42 | 384 | 2002 | 18024 |
| Idle CPU (% of one core) | 0.24 | 0.42 | 0.26 | 0.45 |
| Idle rows read | 0 | 0 | 0 | 0 |
| Idle memory, app / children (MiB) | 62 / 0 | 73 / 0 | 68 / 0 | 80 / 0 |
| After streaming, app / children (MiB) | 65 / 2 | 78 / 7 | 71 / 2 | 87 / 7 |
| First visible text (ms) | 100 | 100 | 91 | 110 |
| Frame p50 / p95 / p99 (ms) | 1.2 / 1.5 / 1.7 | 1.1 / 1.5 / 1.8 | 1.3 / 1.5 / 2.1 | 1.2 / 1.5 / 1.7 |
| Stream CPU (% of one core) | 29 | 77 | 29 | 79 |
| Rows read while streaming | 125 | 375 | 6005 | 18015 |
| Deepest queue (events / bytes) | 2 / 884 | 2 / 884 | 2 / 884 | 2 / 884 |
| Idle wakeups, children CPU, presented frames | unavailable | unavailable | unavailable | unavailable |

Debug (dependencies optimized, the workspace's own crates not):

| Figure (median of 3) | 10 turns, 1 window | 10 turns, 3 windows | 500 turns, 1 window | 500 turns, 3 windows |
| --- | ---: | ---: | ---: | ---: |
| Open history (ms) | 111 | 220 | 183 | 447 |
| Rows read to open | 42 | 384 | 2002 | 18024 |
| Idle CPU (% of one core) | 0.33 | 0.60 | 0.35 | 0.58 |
| Idle rows read | 0 | 0 | 0 | 0 |
| Idle memory, app / children (MiB) | 78 / 0 | 89 / 0 | 83 / 0 | 96 / 0 |
| After streaming, app / children (MiB) | 81 / 2 | 95 / 7 | 86 / 2 | 104 / 7 |
| First visible text (ms) | 101 | 114 | 132 | 337 |
| Frame p50 / p95 / p99 (ms) | 1.8 / 2.2 / 2.7 | 1.6 / 2.1 / 2.6 | 1.8 / 2.1 / 2.3 | 1.6 / 2.4 / 2.7 |
| Stream CPU (% of one core) | 42 | 92 | 42 | 92 |
| Rows read while streaming | 125 | 375 | 6005 | 18015 |
| Deepest queue (events / bytes) | 2 / 884 | 2 / 884 | 2 / 884 | 2 / 994 |
| Idle wakeups, children CPU, presented frames | unavailable | unavailable | unavailable | unavailable |

Reading these figures:

- **Rows read while streaming grow with the history**, not with the reply: one 300 word answer reads 125 rows after 10 turns and
  6,005 after 500, about three times the entries of the conversation. `replace` in `ws-conversation` reads the whole conversation
  before it writes the entries that differ. This is the first candidate for a storage optimization.
- The queue never held more than 2 events, so the app kept up with a reply at this pace. A faster stream is needed to say anything
  about back pressure.
- Children memory is 0 while idle, as no program was running under the app. After a reply it is what the stand-in assistant
  left running, which says nothing about a real assistant.
- The first run after a build can be several times slower to open (412 ms against 110 ms in debug), which widens the
  `open_history` threshold of that workload.

### Native

Frame delivery of a real window was recorded on 2026-12-26 (one run of each load), see
[Native frame delivery](./frame-delivery.md#results). Native startup, idle CPU, wakeups and parent and child memory are **not yet
recorded**: they need the app to be launched on the reference machine.

