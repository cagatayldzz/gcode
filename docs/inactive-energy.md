# Cost of inactive windows

What the app costs while nobody is working in it: with its windows visible, unfocused, occluded or minimized. It extends the
[performance baseline](./performance-baseline.md) with real windows, and with what a headless run cannot see: wakeups, energy, and
the work macOS itself holds back for a window that is out of sight.

## Native windows

```sh
bash scripts/build/app.sh release --build
bash scripts/dev/measure-inactive.sh "dist/<name>.app/Contents/MacOS/<name>" <directory outside the repository>
```

With the defaults this takes about 35 minutes. It opens windows, moves and minimizes them, covers the screen, and types ⌘T into the
app it started, so **do not touch the computer while it runs**. It needs the Accessibility permission for the terminal that runs it.
It uses scratch data and stops only what it started; an installed copy of the app is left alone. Use the same Mac and the same
power source and power mode for runs that are compared.

| Part | Values |
| --- | --- |
| windows | 1 and 3, each a profile with a project of its own (2,000 files, one changed) and one idle terminal |
| saved conversations | 200, in the database as an installed app keeps them |
| states | visible (app in front, windows side by side), unfocused (another program has the keyboard), occluded (an opaque window over the screen), minimized |
| each measurement | 15 s to settle, then 45 s; three repeats (`--seconds`, `--repeats`, `--windows`) |

| File | Contents |
| --- | --- |
| `rows.csv` | one row per measurement: processor time, wakeups, energy and memory, apart for the app and for the processes it started |
| `returns.csv` | the time from bringing a window back to the first new read of the repository being shown |
| `sample-*.txt` | stacks of the app in each state (first repeat), for telling what woke it; they hold local paths |
| `machine.txt` | chip, macOS, power source and mode, load |

- **Only rows whose `disturbed` column is `no` count.** `input` means someone used the computer during the interval, `front` that
  another window came in front of the one the state needs.
- `app_energy_impact` is the *Energy Impact* column of Activity Monitor, read with `top`. The energy in millijoules and the wakeups
  are what the kernel counted for each process.
- A process that starts and ends inside an interval (`git`, `ps`, `lsof`) shows only as the processor time the app collected from
  it (`app_collected_children_cpu_ms`).
- When the built commit is not the checked out one, name it in `MEASURED_COMMIT`.
- The return times come from the app itself, which writes them only when `<prefix>_RETURN_TRACE` names a file.

**No native results are recorded yet.** Trial runs showed that the script works, but the computer was in use during them.

## What runs on a timer

Read from the source, not measured. Only the repository read looks at whether the window is in front.

| Work | How often | For each | While the window is not in front |
| --- | --- | --- | --- |
| Repository and folder read | 2 s; while file events cover the project, tree and refs every 30 s and the status every 2 min | window | every 10 s, or 30 s |
| File events collected | 0.3 s | window | unchanged |
| Saved conversations looked at | 1 s | window | unchanged |
| Line counts of listed conversations | 3 s, while one has unmerged work | window | unchanged |
| Local servers looked for | 3 s | window | unchanged |
| What a terminal runs | 0.25 s | shell | unchanged |
| Wait for a hosted terminal's output | 20 ms, growing to 200 ms while silent | terminal | unchanged |
| Keep the computer awake | 3 s | app | unchanged |
| Usage, backup, automations, inbox | 1 to 5 minutes | window or app | unchanged |

None of the rows marked unchanged is deferred by window state: that waits for native figures which show what each costs. macOS
may already delay the timers of an app it considers hidden (App Nap), which the native runs would show.

## Idle terminals in the session host

The host's thread for each terminal woke every 20 ms to look at its program, whether or not the program said anything. The wait now
doubles each time it runs out, up to 200 ms, and returns to 20 ms after anything ends it early. Output ends a wait at once, so it is
not delayed. What can be noticed up to 200 ms late is another program taking the terminal without printing, and the exit of a
program whose terminal something else still holds.

```sh
cargo test --release -p ws-runtime --test idle_cost -- --ignored --nocapture
```

It holds four silent terminals for 30 s and opens no window. Measured on an Apple M1 Pro, macOS 27.2.1, on AC power, on a computer
in use, at commit `b5ad761f` before and after only this change:

| Run | Context switches | CPU time | Energy impact |
| --- | ---: | ---: | ---: |
| before | 7182, 6512, 6758 | 0.42, 0.40, 0.39 s | 1.1, 1.0, 0.8 |
| after | 785, 1235, 849 | 0.07, 0.04, 0.05 s | 0.1, 0.0, 0.1 |

A session host outlives the app, so one that is already running keeps the old wait until it ends.
