# Memory and retention

Two tests check that what is closed gives back what it owned. Each is a binary of its own, because it counts the whole process.

| Test | What it repeats | When it runs |
| --- | --- | --- |
| `crates/ui/tests/retention.rs` | opening and removing projects, opening and closing windows (macOS) | with the other tests of `ws-ui`; `WS_RETENTION_CYCLES=50` for a longer trend |
| `crates/ui/tests/soak.rs` | opening, streaming, cancelling, switching, deleting and idling conversations | only when asked for |

## Conversation soak

```sh
cargo test -p ws-ui --test soak -- --ignored --nocapture
```

It uses a temporary data directory and a simulated assistant (`crates/ui/tests/fixtures/claude_soak.sh`), so nothing is sent
anywhere. One conversation goes on through the whole run and takes a turn every cycle. Each cycle also opens another one, which
streams a reply, has its turn cancelled every other time, and is deleted. Idle assistants are ended after two seconds instead of
half an hour. `WS_SOAK_CYCLES` changes the number of measured cycles (100 by default), after 10 warmup cycles.

### What is sampled

After every cycle and an idle interval: the census of the window (`ResourceCensus`: conversations, what listens to them, running
turns, assistant processes, unfinished tasks, queued bytes), open files, threads, child processes, live bytes and resident size.
A control of 20 samples with nothing happening runs before the load and again after it.

**Live bytes and resident size answer different questions.** Live bytes are the Rust allocations that are not yet freed, counted
by the allocator, so their growth means that something is still held. The resident size also includes memory the allocator keeps
after it was freed and what C libraries allocate. It is printed for comparison and not checked.

### Tolerances

| Measure | Allowed |
| --- | --- |
| Census after each cycle | equal to the one before the load |
| Child processes after each cycle and after teardown | none |
| Entities that are newer than the load's start | no more of any type in the last cycle than in the second |
| Open files | 4 above the highest of the controls |
| Threads | 8 above the highest of the controls |
| Live bytes | 32 KiB a cycle beyond the controls, in each quarter of the run; the long conversation's new turn is part of this |
| Teardown, with every conversation deleted | no conversation, listener, running turn, process, task or queued byte |

At the end the test keeps an entity, memory, a file and a running conversation on purpose, and fails if a check does not notice.
