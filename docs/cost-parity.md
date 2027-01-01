# Cost parity with the direct program

A conversation in the app must not cost more than the same work done with the assistant program alone, unless the user asked
for what costs more. Two things check this: a gate that runs with every test run and asks no model, and a paired run that does.

## The gate

`crates/ui/tests/cost_parity.rs` drives the real window with the settings of a first start. Every run of the assistant program
goes through `tests/fixtures/parity_tap.sh`, which records its arguments, input and output. A stand-in plays the program.

| Checked | For |
| --- | --- |
| Each message reaches the program once and as written, and nothing else is sent as a message | a short turn, a paste of about 10,000 tokens, ten turns in one session |
| One process serves the session, and no other run is given a message, also after the app's timers have run | Claude Code |
| A resumed session is given the new message only, with `--resume` | Claude Code |
| No tool server of the app is given until its tools are turned on; then only theirs are added | Claude Code |
| Three windows that want an account's limits start one program to ask, with no message | Claude Code |
| A program that bills `/usage` is asked once; an unanswered question is repeated ever more rarely | Claude Code |
| A message past a token limit is not sent until the user agrees, and then once | Claude Code |
| A stopped turn is not submitted again | Claude Code |
| The thread gets only the declared settings, and the turn the typed text | Codex |

A run of the program that the test does not know fails it. A new look at the program has to be added there, after making sure that
it asks no model.

A failure is a release regression. Do not extend the expected values to make it pass without saying here what is added and why.

## What the app adds

With the settings of a first start, these are part of every conversation and are the known differences from the program alone.
The gate fails when the list grows.

| Addition | Claude Code | Codex | Why |
| --- | --- | --- | --- |
| Instructions for the shared folder (`crates/ui/assets/shared_folder.md`) | `--append-system-prompt` | `developerInstructions` | conversations share one folder, so none may switch its branch |
| The project marked as untrusted | — | `config.projects` | keeps the project's own servers and hooks off; adds nothing to the prompt |

The instructions cost input tokens, so **a cost ratio of 1.0 or less is not established**.

Tool servers cost more: their definitions are part of what the model reads with every request. The app's own (the built-in
browser on macOS, and opening conversations) are therefore off until **Settings → Conversations → Give assistants the app's
tools** is turned on (`app_tools` in `preferences.json`). Two kinds are given without it, as the user set them up on purpose:
the Chrome tools once the extension is connected, and the servers of the profile or those a project's file lists and the user
allowed. The size of the tool definitions is not gated: only the names of the servers are.

Notes about a discarded or moved turn and the transcripts of conversations the user names are added to single messages when the
user does those things. The gate does not cover them.

## What was used, and limits

Each turn's tokens are kept with the conversation (`spent`, by the time of its message), as the program reports them: Claude
Code with the turn's result, Codex with each of its requests. A turn that reported nothing is unknown, not zero. The button
under the message box lists them, with the totals of the thread and of its workflow: a thread with those its assistant opened,
or the runs of an automation in the last day. The Usage page is built from the session logs and the record of background
requests, not from these, so nothing is counted twice.

**Settings → Conversations → Token limits** sets a limit per message, thread and workflow; all are off at first. A message that
would pass one, or whose scope holds a turn of unknown use, goes back to its box and is sent only after **Send anyway**, once.
This holds for whatever sends it: the box, the queue, an automation, a phone. Turns that run are counted at what they were
planned at, so threads working side by side do not pass a limit together. At a limit, no title and no commit message after a
turn are asked for.

What the limits cannot do: a running turn is not stopped, a provider's own reasoning and tool loops are not capped, and the
estimate is not what will be billed. A commit message asked for with the button is one request the user made and is not held.
A thread that resumes after its account's limit, or takes up a queued message, is held by the same rule.

Before a message is sent, a line over the box says what else it will carry: history, joined threads, notes and named threads.

## The paired run

`crates/ui/tests/cost_parity_paired.rs` sends the same turns through the app and to the program on its own, with the same options
without the additions above, in the same folder, and compares what the provider reports. **It asks a real model and spends your
account's quota.** It never runs by itself.

```sh
cargo build -p ws-desktop   # only needed to measure the app's tools
<PREFIX>_PARITY_LIVE=1 <PREFIX>_PARITY_REPORT=/tmp/parity.json \
  cargo test -p ws-ui --test cost_parity_paired -- --ignored --nocapture
```

`<PREFIX>` is the one in `product.toml`.

| Variable | Meaning | Default | Most |
| --- | --- | --- | --- |
| `<PREFIX>_PARITY_RUNS` | times each scenario is run on each side | 1 | 5 |
| `<PREFIX>_PARITY_TURNS` | turns of the continuing conversation | 10 | 50 |
| `<PREFIX>_PARITY_MODEL` | model of both sides | `haiku` | |
| `<PREFIX>_PARITY_PROGRAM` | the program to measure | `claude` on the `PATH` | |
| `<PREFIX>_PARITY_APP_TOOLS` | `1` measures with the app's tools turned on | off | |
| `<PREFIX>_PARITY_TOOL_SERVER` | the built app that serves those tools | `ws-desktop` beside the test | |

The scenarios are a short question, a paste of about 10,000 tokens, a continuing conversation, a turn that reads a file, and a
session resumed by a second process: 15 turns per side and run with the defaults. Which side goes first alternates. To try the
harness without a model, set `<PREFIX>_PARITY_PROGRAM` to the full path of `crates/ui/tests/fixtures/claude_parity.sh`.

The report holds numbers, the program's version and model names, and no message, path or account. For each scenario and side it
gives requests, turns, correct answers, input, cache-write, cache-read and output tokens (reasoning is part of the output), the
cost the program estimates, and the times to dispatch, first output and completion; and the median, smallest and largest ratio of
cost, app over program. State the spread with any ratio, and use three runs or more before drawing a conclusion. The estimate is
not a bill, and says nothing about how a subscription's limits are counted.

Limits of the comparison:

- The baseline is the program in its JSON-lines mode, not its terminal interface.
- Only Claude Code is paired. Codex is covered by the gate alone.
- Stopping a turn, issue sessions, and commit and pull request generation are not paired. Commit generation is separate
  ([commit messages](./commit-messages.md)).
- The runs use your own sign-in and settings, which both sides read, and leave session logs in the program's folder.
- A program that carries its totals over a resume counts them twice, on both sides.

No results of a paired run are published yet.
