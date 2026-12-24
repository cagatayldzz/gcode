# Release profile

The release profile in `Cargo.toml` sets `strip = "debuginfo"` and nothing about link-time optimization (LTO) or code
generation units, so it has Cargo's defaults: LTO only between the units of one crate, and 16 units per crate.

**Decision: unchanged, until the measurements are complete.**

## Measurements

Recorded on 2026-12-24: a clean `cargo build --release -p ws-desktop` of the commit before this page, `rustc 1.100.1`,
`aarch64-apple-darwin`, a 10-core Mac with 32 GiB.

| Variant | `lto` | `codegen-units` | Executable (bytes) | Against default | Wall (s) | CPU (s) | Peak memory, one process (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| default | `false` | 16 | 167,541,840 | | 178 | 1502 | 4224 |
| thin | `"thin"` | 16 | 169,480,928 | +1.2 % | 310 | 1488 | 3418 |
| units-1 | `false` | 1 | 152,451,264 | −9.0 % | 399 | 1337 | 4991 |

**The times are not comparable.** Other builds ran on the machine: its one-minute load average was between 8 and 54 while these
were taken. The sizes do not depend on load. Each time is one build.

What can be said so far: thin LTO does not shrink the executable, and one code generation unit shrinks it by 9 %.

## Not measured

- `"thin"` with 1 unit, and `"fat"` with 16 and with 1 unit;
- build time on an otherwise idle machine;
- startup time, which needs the app to be launched (`scripts/dev/record-baseline.sh`);
- the editor benchmarks (`cargo bench -p ws-ui --bench performance`, which inherits the release profile).

A profile is changed only when these show that the gain is worth the longer release build.

## Measuring

```sh
bash scripts/dev/measure-release-profiles.sh <directory outside the repository>
```

It builds the six variants one after the other, each from nothing, and writes the rows and the load around each build. For the
benchmarks, set `CARGO_PROFILE_RELEASE_LTO` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS` to the variant's values for
`cargo bench`.
