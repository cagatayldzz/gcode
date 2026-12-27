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

The directory gets `machine.txt` (commit, uncommitted files, hardware, power, toolchain, workload, warmup), `results.csv` (every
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
