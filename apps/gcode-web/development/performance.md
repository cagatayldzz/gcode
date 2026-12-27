# Performance

Speed is a feature. This page is the toolbox: a benchmark suite for operations, and recipes for responsiveness, CPU, memory and battery.

## Rules of thumb

- **Measure before optimizing**: time the step, then the frames after it.
- Never block the interface thread on slow work.
- Keep dependencies optimized in the dev profile (`opt-level = 3`); the highlighter is ~10× slower without it.
- Compare runs on the **same Mac**, same power source, battery mode, window size, theme and workload; close other apps and let the Mac cool.
  Record the commit, macOS version and machine model with the results.

## Benchmark suite

```sh
cargo bench --locked -p ws-ui --bench performance | tee /tmp/baseline.csv
GCODE_BENCH_SAMPLES=50 cargo bench --locked -p ws-ui --bench performance -- minimap/
cargo test --locked -p ws-ui --bench performance -- --verify
```

The benchmark reports **median and 95th-percentile wall time in microseconds**. It warms each case up three times and runs 20 samples by
default (`GCODE_BENCH_SAMPLES`). It uses a generated project and local Git history; fixture creation and resetting files between samples stay
outside the timed sections.

| Group | Covers |
| --- | --- |
| folder tree | loading the Explorer rows |
| search | literal and regex search, replacement planning and writing |
| minimap | sampling |
| Git | summary, file history and diff |
| files | copy and rename |
| preferences | load/save |

`--verify` exercises every case once without recording timings. Regular project checks **compile** the suite without running timings.

## Recorded baselines

Recorded on 2026-12-17 at `f6282bf` plus the work of the Architecture and Quality milestone, which does not touch these paths. Reference
hardware: an Apple silicon laptop on mains power, macOS, the optimized `bench` profile, 20 samples, nothing else running. Times are
microseconds. `scripts/ci/benchmark-budgets.csv` allows four times the p95 because shared CI runners are slower and noisier.

| Case | Median | p95 |
| --- | ---: | ---: |
| `explorer/collapsed` | 353 | 366 |
| `explorer/expanded` | 4,257 | 4,482 |
| `search/literal` | 9,627 | 10,061 |
| `search/regex_filtered` | 2,445 | 2,693 |
| `search/replacement_plan` | 4,155 | 4,372 |
| `search/replacement_write` | 477 | 532 |
| `project/switch` | 7,543 | 8,493 |
| `git/large_file_diff` | 3,025 | 3,194 |
| `minimap/short_buffer` | 15,288 | 15,545 |
| `highlight/dotenv_classify_16k_lines` | 2,867 | 2,900 |
| `highlight/dotenv_draw_one_screenful` | 3 | 3 |
| `minimap/24k_lines` | 74,097 | 75,061 |
| `git/working_tree_summary` | 2,698 | 2,855 |
| `git/file_history` | 8,280 | 9,351 |
| `git/file_diff` | 542 | 559 |
| `files/copy_large_file` | 503 | 530 |
| `files/rename` | 59 | 63 |
| `settings/save_and_load` | 5,142 | 5,474 |

Calibrating: after a change that moves a case on purpose, run `bun run benchmark | tee results.csv` on the reference machine, then
`bash scripts/ci/calibrate-budgets.sh results.csv > scripts/ci/benchmark-budgets.csv`, and review the diff. A case that grew without a
reason is a regression: find it before changing the budget.

### Startup, CPU, memory and battery

The benchmark suite times operations. What a running app costs is recorded by one command on the reference machine (it starts the app, so
nothing runs it for you; it uses a scratch data folder and never names the machine):

```sh
bash scripts/build/app.sh release --build
bash scripts/dev/record-baseline.sh path/to/the/built/executable 120
```

It prints one CSV row (also the memory of the app's children and, on a Mac, its idle wakeups; headless workloads are in
[Performance baseline](../../../docs/performance-baseline.md)): the commit, system, how long the launch took to settle (startup, without the 3 s the app waits before it counts a
launch as finished), average and peak idle CPU, peak resident memory, and on a Mac the battery percentage before and after. Run it on
battery for the battery columns to mean anything, and compare only rows from the same machine. Add the row to the table below with the
date; a row is a baseline, not a limit.

| Date | Commit | System | Startup (ms) | Idle CPU avg / peak (%) | RSS peak (MiB) | Children RSS (MiB) | Wakeups/s | Battery (120 s) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| _none recorded yet: run the command above on the reference machine_ | | | | | | | | |

A start that does something slow on the interface thread also fails the headless test
`a_window_with_a_project_starts_and_draws_within_the_startup_budget` (20 s, many times what a laptop needs); it prints the time.

### Startup by phase

`startup-bench` launches a release build again and again on scratch profiles and reports where the time of a launch goes. It opens
windows, so nothing runs it for you. Keep the windows visible, the machine idle and on mains power.

```sh
bash scripts/build/app.sh release --build
cargo run --release -p ws-app --bin startup-bench -- path/to/the/built/executable > /tmp/startup.csv
# Later, on the same machine: exits with 1 and names what became slower or larger.
cargo run --release -p ws-app --bin startup-bench -- path/to/the/built/executable --baseline /tmp/startup.csv > /tmp/now.csv
```

| Scenario | Profile |
| --- | --- |
| `empty` | nothing, as for a new user |
| `project` | an open project of 200 files with a repository, and an unsent message |
| `history` | the same with 500 saved conversations of 40 entries |

Each scenario is measured twice, 20 samples each (`--samples`): `first` starts on a profile nothing has launched, so it includes the
one-time setup; `warm` relaunches a profile that has been launched once and quit, so it restores what was saved. The report gives the
median and p95 in milliseconds, and the peak resident memory of the app's own process (assistants and shells are not counted).

The system's file cache is warm unless `--purge` is given, which empties it before every `first` launch (run `sudo -v` just before;
a long run may outlast that permission). The report states which it was. The assistants and tools installed for your user are found
as usual, so compare reports of one machine only.

| Metric | What it covers |
| --- | --- |
| `phase/launch` | from asking for the process to the app's first line |
| `phase/prepare` | the data folder, the launch guard and the start of the window system |
| `phase/setup` | the toolkit, the key bindings and the extensions |
| `phase/construct` | building the window, on the interface thread |
| `phase/first_draw`, `phase/present` | the first frame: drawing it and handing it to the screen |
| `phase/input` | until the focused window has taken a keystroke that the app sends to itself |
| `at/chats`, `at/drafts`, `at/recovery`, `at/repository`, `at/index` | when each background read was done, from the start |
| `at/background_ready` | when all of them were done |

`phase/input` does not include the delay of the keyboard and the operating system, and `at/first_frame` is exact to about a screen
refresh. A change under 20 ms is never reported as a regression; `--tolerance` sets the percentage above that (25).

The app writes these marks, then quits, when `GCODE_STARTUP_TRACE` names a file (`crates/ui/src/startup.rs`).

### Stress fixtures

| Fixture | Where | What it stresses |
| --- | --- | --- |
| A generated project with a 24,000-line file and local Git history | `cargo bench -p ws-ui --bench performance -- --fixture` | search, minimap, Explorer, project switch |
| 3,000 files and 300 commits | `crates/git/tests/large_repository.rs` | status, file history, 500 branches, a thousand changed files, commit search |
| Two projects with open tabs and unsaved edits | the window tests (`crates/ui/tests/window_render/`) | switching projects, search that outlives a switch |

## Editor responsiveness, CPU, memory and battery

Generate a scratch fixture; the command prints the directory containing `project` and `other-project`:

```sh
cargo bench --locked -p ws-ui --bench performance -- --fixture
```

Run an optimized gCode build with a scratch `GCODE_DATA_DIR`, add both fixture projects, find gCode's PID in Activity Monitor and record one
trace per scenario. Keep the CSVs and Instruments traces **outside the repository**.

```sh
bash scripts/dev/profile-app.sh PID 90 > /tmp/idle.csv
```

The sampler records the CPU percentage reported by `ps` and resident memory in KiB once per second. Note initial, peak and settled memory, and
whether it grows after repeating the same work. Check Energy in Activity Monitor as a separate, relative comparison.

| Scenario | What to measure |
| --- | --- |
| Idle with Explorer visible, then minimized | 90 s in each state; periodic CPU spikes; Energy Impact |
| Explorer and file opening | expand/collapse, hover between folders, open and reopen the first file; CPU while scrolling; does the revealed file appear immediately |
| Editor and minimap | open `large.rs`, type steadily, scroll, drag the minimap top to bottom; first open vs cached reopen; stalls; peak memory |
| Tabs and settings | alternate preview and pinned tabs, bulk close, switch projects, change the Explorer font size repeatedly; delayed redraws, memory growth |
| Search and replace | search `benchmark_marker`, then regex and a folder filter; change queries quickly (cancellation); time to results, peak memory |
| Git and file commands | open Changes and Timeline for `timeline.rs`; reveal, copy, rename and trash a disposable file |
| Terminal | a repeatable output burst; CPU and Energy while output flows and after idle |

Use Instruments **Time Profiler** for CPU spikes and **Allocations** for retained memory. For input latency, mark when the action starts
and inspect the following frames, including those spent waiting for the first visible update.

## A short history of what made things fast

| Problem | Fix |
| --- | --- |
| First open of a file stalled while the highlighter compiled | hover prefetch, language warm-up, editor cache |
| A repository with thousands of changed files made the Changes list crawl | virtualized rows with a fixed height |
| Project switching | each project's views, tabs and shells are put away and brought back, never rebuilt |
| Go to File over big projects | a saved index, validated with one `stat` per folder, and ranking on a background thread |

See [Editor & performance](../../../docs/editor.md).
