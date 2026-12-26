# Native frame delivery

Headless benchmarks do not present anything, so they cannot show GPU or display stalls. The frame profile opens a real window on
scratch data and records how frames and input are delivered while an assistant streams, a terminal prints a build log and text is
typed and scrolled. It is built only with the `frame-profile` feature of `ws-ui`; the app is never built with it.

## Running

```sh
bash scripts/dev/profile-frames.sh <directory outside the repository> [--gpu] [--seconds N]
```

It runs every layout with every load, one process each, and writes the traces to the directory. A window opens for each run and
must stay in front; a run whose window is inactive is rejected. `--gpu` repeats each run under Instruments' *Metal System Trace* and
keeps only the GPU figures of the profiled process. Use a quiet machine: each summary records the load average it started with.

One run on its own:

```sh
cargo run --release -p ws-ui --features frame-profile --bin frame-profile -- --layout editor --load all --out <directory>
```

| Layout | What is drawn | Where typing and scrolling go |
| --- | --- | --- |
| `editor` | a 3,000 line Rust file with the terminal under it; the conversation goes on out of sight | the editor |
| `chat` | the conversation with the terminal drawer under it | the message box and the transcript |

| Load | Assistant | Terminal | Typing and scrolling |
| --- | --- | --- | --- |
| `idle` | | | |
| `assistant` | 1,000 numbered words, about 40 a second, and 6 permission requests | | |
| `terminal` | | 6,000 coloured lines in bursts of 5 | |
| `input` | | | one every 25 ms, typing words and scrolling in turns of 2 s |
| `all` | yes | yes | yes |

The assistant and the build are shell scripts (`crates/ui/src/frame_profile/`), so every run replays the same bytes. Their pace
follows the machine, their content does not. A layout is only compared with its own controls.

## What is recorded

| File | Contents |
| --- | --- |
| `machine.txt` | commit, chip, memory, macOS, display, power source, load |
| `<layout>-<load>.summary.txt` | percentiles, late frames, main thread use, and what arrived of what was sent |
| `<layout>-<load>.frames.csv` | each presented frame: draw with its phases, submission, work, budget, missed refreshes |
| `<layout>-<load>.inputs.csv` | each input: how long it waited for the main thread and until a frame with it was submitted |
| `<layout>-<load>.gpu.txt` | with `--gpu`: GPU execution, wait for the GPU, and how long surfaces stayed on screen |

A CPU delay and a GPU stall show in different columns:

- **CPU:** *draw* is the time the main thread spends building a frame. *Input queue delay* is how long an input waited because
  the main thread was doing something else. *Main thread busy* is its processor time over the measured window.
- **GPU or display:** *submit* is the time spent handing a frame over, which grows when the window waits for a free drawable.
  *GPU execution* and *CPU to GPU start* come from the Metal trace.
- **Late frame:** the work from the frame signal to submission took longer than one refresh. *Missed refreshes* counts how many.

A run fails when a keystroke is missing from the saved file or the message box, a numbered word from the transcript, a numbered
line from the terminal's history, or a permission request is not answered.

## Limits

- Input is made inside the process, so the time the system takes to deliver a real key press is not included, and neither is the
  time from submission to light on the display.
- A permission request is allowed by the profile through the same call the **Allow** button makes; the click is not measured.
- *Surface on screen* is long whenever nothing changed, so it is only telling while the content moves all the time.
- The refresh rate is the one the display reports. A ProMotion display adapts it; a fixed 60 Hz run needs the display set to 60 Hz
  in System Settings, or a 60 Hz display.

## Results

Recorded on 2026-12-26 at commit `3d526b53` with only the profile added, in a release build: Apple M1 Pro (10 cores, 32 GiB),
macOS 27.2.1, the built-in Liquid Retina XDR display at **120 Hz**, on AC power, one 20 second window per run, load average
2.3–3.9. Times are milliseconds as p50 / p95 / p99. The traces are in [frame-delivery/2026-12-26](./frame-delivery/2026-12-26/).

| Layout, load | Frames | Late / missed | Main thread | Draw | Submit | GPU | Input queue | Input to frame |
| --- | ---: | ---: | ---: | --- | --- | --- | --- | --- |
| editor, idle | 39 | 13 / 16 | 2.2 % | 7.5 / 18.2 / 22.9 | 0.4 / 0.9 / 0.9 | 0.5 / 0.8 / 1.4 | – | – |
| editor, assistant | 745 | 0 / 0 | 17.6 % | 3.8 / 6.9 / 8.0 | 0.4 / 0.4 / 0.5 | 0.3 / 0.8 / 1.7 | – | – |
| editor, terminal | 685 | 21 / 21 | 19.0 % | 4.4 / 7.2 / 10.2 | 0.4 / 0.4 / 0.5 | 0.5 / 0.8 / 1.0 | – | – |
| editor, input | 831 | 312 / 312 | 42.3 % | 8.2 / 8.6 / 8.8 | 0.3 / 0.4 / 0.4 | 0.7 / 1.3 / 1.3 | 0.0 / 0.0 / 1.3 | 11.0 / 13.5 / 13.9 |
| editor, all | 1527 | 3 / 3 | 66.4 % | 7.3 / 7.8 / 8.1 | 0.4 / 0.4 / 0.4 | 0.7 / 1.0 / 1.3 | 0.0 / 5.8 / 7.5 | 13.4 / 17.9 / 19.5 |
| chat, idle | 39 | 2 / 2 | 1.2 % | 3.9 / 9.3 / 9.9 | 0.2 / 0.3 / 0.4 | 0.2 / 0.4 / 0.9 | – | – |
| chat, assistant | 1446 | 0 / 0 | 30.8 % | 3.9 / 4.3 / 4.5 | 0.1 / 0.2 / 0.2 | 0.3 / 0.5 / 1.1 | – | – |
| chat, terminal | 680 | 3 / 3 | 18.7 % | 5.0 / 5.8 / 6.2 | 0.1 / 0.2 / 0.2 | 0.2 / 0.4 / 0.5 | – | – |
| chat, input | 856 | 1 / 1 | 31.6 % | 7.1 / 7.7 / 8.0 | 0.1 / 0.2 / 0.2 | 0.2 / 0.4 / 0.6 | 0.0 / 0.0 / 0.9 | 11.2 / 13.6 / 15.6 |
| chat, all | 1893 | 0 / 0 | 61.6 % | 6.0 / 7.2 / 7.8 | 0.1 / 0.2 / 0.2 | 0.2 / 0.6 / 1.0 | 0.7 / 4.2 / 5.5 | 10.9 / 15.4 / 17.2 |

Every run received all it was sent: 334 typed letters where text was typed, 1,000 assistant words and 6 permission requests
where the assistant ran, and 6,000 terminal lines where the build ran.

What they show, for this machine and these loads:

- **The GPU and the display are not the constraint.** GPU execution stayed under 2 ms and submission under 1 ms at p99 in
  every run, so there was no stall to separate from the CPU's work.
- **Drawing the editor is the main cost, and it is at the limit.** With typing and scrolling a frame takes about 7–8 ms of the
  8.3 ms a 120 Hz refresh allows, more than half of it painting. Because it sits at the limit, the count of late frames swings
  between runs: the editor with input alone had 312 of 831 late with a median draw of 8.2 ms here, and 6 of 826 with a median
  of 7.3 ms in an earlier pass whose typing had no spaces. Compare the draw times, not that count.
- **All three together cost no extra frames.** With all loads the editor layout had 3 late frames and the chat layout none,
  while an input waited up to about 6 ms (p95) for the main thread. That these did better than input alone suggests the
  processor runs at a higher clock when busier; this was not verified.
- **The idle runs have late frames** among their few (mostly the blinking cursor's). A slower clock on an idle processor would
  explain it; this was not verified either.
- **A very long unbroken word makes the message box slow.** An earlier version of the profile typed without spaces: preparing a
  frame grew from 2 ms to 8.5 ms as the word reached about 400 characters, and most frames were late from about 160 characters
  on. With spaces between words this does not happen. The traces of that version were not kept.

**Not measured:** a 60 Hz display (only the 120 Hz one was available), an external display, a battery run, and a real
assistant or compiler.
