# Forge compiler evaluation

[Forge](https://github.com/0xtlt/forge) is a third-party code generation backend for `rustc` with a `forge` command that wraps
Cargo. It is evaluated here as an **experimental** release compiler. The production toolchain is unchanged: CI and releases build
with `cargo` and LLVM.

## Status

| Question | Answer |
| --- | --- |
| Has Forge compiled this application? | **Yes, on CI** (2026-12-24): macOS arm64, Linux x86_64 and Linux aarch64. Nothing was downloaded or run on a developer machine. |
| Is any target validated for releases? | **No.** |
| Does anything in the release path use Forge? | No. |

## Sources

Read on 2026-12-24: the README, `docs/` and the installer at commit `f1f01fa` of the upstream `main` branch, and the metadata of
release `v0.2.3` (`SHA256SUMS.txt`, `manifest.json` and their signatures, which verify against the key upstream commits in
`keys/allowed_signers`). Statements below about what Forge does are upstream's own; none was checked by running it. The pinned
release is older than the commit whose documents were read.

## Distribution

| | |
| --- | --- |
| License | MIT or Apache-2.0 |
| Release | `v0.2.3` (commit `1a743bd`), pinned with its digests in `scripts/ci/forge/pin.env` |
| Signing | OpenSSH signature per archive, GitHub attestations, immutable releases |
| Toolchains with a prebuilt backend | stable `1.100.1` and `1.99.1`, `nightly-2026-11-13` |
| Components needed | `llvm-tools` |

`rust-toolchain.toml` pins `1.100.1`, so the repository needs no toolchain change. A backend matches one exact compiler: moving the
toolchain to a release that the pinned Forge has no backend for makes Forge fall back to LLVM.

On a stable toolchain Forge sets `RUSTC_BOOTSTRAP=1` for the `rustc` calls that load its backend, so a release built with it is
not built by a stock stable compiler.

## Targets

| Release target | Forge | Compiler used |
| --- | --- | --- |
| macOS arm64 (`aarch64-apple-darwin`) | prebuilt, evaluated | standard; Forge only in the experimental workflows |
| Linux x86_64 and aarch64 (glibc) | prebuilt, evaluated | standard; Forge only in the experimental workflows |
| Windows x86_64 | experimental upstream (`FORGE_EXPERIMENTAL_WINDOWS=1`) | standard, not evaluated |

## Compatibility of this workspace

"Expected" means that the upstream documentation says so and that nothing here was compiled to confirm it.

| Part | Expectation | Open question |
| --- | --- | --- |
| Cargo workspace, `Cargo.lock`, `-p`, features | Expected: Forge runs the real Cargo | |
| `.cargo/config.toml` (`MACOSX_DEPLOYMENT_TARGET`) | Expected: Cargo reads it | the minimum system version of the produced executable |
| Build scripts (`ws-product`, GPUI's Metal shaders, …) | Compiled with LLVM by design; they run unchanged | |
| Procedural macros (GPUI, serde) | Compiled by Forge on macOS and Linux; one that fails to load goes back to LLVM | whether GPUI's macros load |
| C and C++ dependencies (`aws-lc-sys`, `ring`, `libgit2-sys`, tree-sitter grammars) | Built by the system compiler through `cc`/`cmake`, not by Forge | linking their objects with Forge's |
| Rust with inline assembly, SIMD or Objective-C messaging (GPUI, `ring`, `memchr`) | Unsupported constructs fall back to LLVM crate by crate | which crates fall back, and whether the result is correct |
| `portable-atomic` | Upstream names its 128-bit atomics as falling back | |
| `strip = "debuginfo"`, `panic = "unwind"` | Expected to work | |
| Link-time optimization | Forge replaces LLVM's: a release profile without `lto` gets Forge's own whole-program mode, `lto = false` turns it off, `"thin"` and `"fat"` both turn it on | a comparison with the same `Cargo.toml` is not the same optimization |

## Experimental build result

Run on 2026-12-24 at commit `3f26b039`. **Forge build** compiled the release executable on Linux x86_64 and aarch64; its macOS
job got no runner, but the standard and Forge builds of **Forge validate** succeeded on all three targets. No `forge: warning:`
fallback line appeared in the validation log that was read (Linux aarch64).

## Unsupported features

Upstream lists these as not implemented, with a warning from the backend: `-C control-flow-guard`, `-Z cf-protection`,
`-Z branch-protection` and `-Z sanitizer`. The release profile sets none of them. Debug information is limited to line tables
(no variable or type records). Windows is experimental and Intel macOS has no prebuilt release.

## LLVM fallback

Forge falls back one crate at a time when its backend cannot compile a crate, and prints a `forge: warning:` line naming the
crate and the reason. The whole build is LLVM's when the target is unsupported or no backend matches the toolchain.
`--llvm` forces LLVM; `--no-llvm-fallback` fails instead of falling back (build scripts and procedural macros excepted). The
workflows list every fallback line in their summary.

A fallback inside Forge still runs Forge's wrapper and shared store. To build without Forge at all, run `cargo`.

## Reproducing the experimental build

Start **Actions → Forge build** (`.github/workflows/forge-build.yml`). On macOS arm64 and both Linux targets it installs the
pinned release with `scripts/ci/forge/install.sh`, runs `forge doctor` and `forge build --locked --release -p ws-desktop`, and
lists the fallbacks. The job has no secrets and uploads only its log.

Do not run Forge on a machine with signing keys or credentials: it is unvetted third-party code.

## Benchmark

**Actions → Forge benchmark** (`.github/workflows/forge-benchmark.yml`, started by hand) compares the two tools on one commit, one
runner and one `Cargo.toml` per target:

- **cold**: an empty target directory, and for Forge an empty store;
- **warm**: what each tool's CI cache would hold (Cargo's target directory, Forge's store with a new target directory) after a
  comment was added to every workspace library, so that both compile the workspace again and reuse the dependencies.

Each is repeated (3 times by default) with the tool order alternating. The job summary has the medians of build time, CPU time,
peak memory of the largest process and executable size, every LLVM fallback, and the result of the core tests in the release
profile with each tool. The raw rows are kept as an artifact. `scripts/ci/forge/benchmark.sh` does the measuring.

### Results

Linux aarch64, commit `923d3227`, 2026-12-24, medians of 3 runs. Core tests passed with both tools.

| Tool | Cache | Wall (s) | CPU (s) | Peak memory, one process (MiB) | Executable (bytes) |
| --- | --- | ---: | ---: | ---: | ---: |
| cargo | cold | 589 | 2244 | 2765 | 204,003,408 |
| forge | cold | 288 | 998 | 3363 | 161,318,632 |
| cargo | warm | 125 | 393 | 2744 | 204,003,408 |
| forge | warm | 91 | 245 | 3179 | 161,318,632 |

Forge / Cargo: warm time 0.73, cold time 0.49, peak memory 1.22, size 0.79, all within the limits below. This is one run of the
two that the thresholds ask for. **No result yet** for Linux x86_64 and macOS arm64 (the macOS job got no runner).

## Adoption thresholds

A target can be considered only when all of these hold in two separate benchmark runs, and in the validation of the artifacts:

| Measure (median, Forge / Cargo) | Limit |
| --- | ---: |
| Warm release build time | at most 0.75 |
| Cold release build time | at most 1.10 |
| Peak memory | at most 1.25 |
| Executable size | at most 1.10 |
| Runtime benchmark, each case | at most 1.10 |

and every test passes, the application starts without a crash report, and every LLVM fallback is understood. Both tools take the
same `Cargo.toml`, but they do not apply the same link-time optimization (see Compatibility), so the runtime limit is not optional.

## Artifact validation

**Actions → Forge validate** (`.github/workflows/forge-validate.yml`, started by hand) builds the standard and the Forge artifacts
of one commit on each target and applies these gates to the Forge ones. A failed step fails the job, and a failed job blocks the
target.

| Release gate | What the workflow does |
| --- | --- |
| Tests | the release-profile tests with `forge test`: the full workspace on macOS, the core packages on Linux |
| Startup and crashes | starts the built application and requires that it stays up and writes no crash report (X11 and Wayland on Linux) |
| Native dependencies | the same dynamic libraries and macOS minimum version as the standard build (`compare-artifacts.sh`) |
| Packaging and updater | `release.sh package`, with the same file list in the archive as the standard one |
| Signing | an ad-hoc signature with the hardened runtime verifies |
| Runtime performance | every benchmark case within 1.10 of the standard build on the same runner (`compare-benchmarks.sh`) |

**Not covered:** Developer ID signing, notarization, Gatekeeper and a real self-update of a Forge-built macOS app. They need the
signing secrets, which must not be given to a job that runs an unvetted compiler. Before a macOS target can be validated, that
needs a decision: for example, a separate signing job that receives only the finished bundle. Also not covered: the Linux
interface tests (the release does not run them either) and Windows.

The archives are uploaded as `experimental-forge-*` workflow artifacts, kept for 7 days, and are never attached to a release.

### Results

Commit `3f26b039`, 2026-12-24. **No target passed.**

| Target | Passed | Failed | Not reached |
| --- | --- | --- | --- |
| Linux x86_64 | builds, libraries and archive, startup, tests | runtime benchmarks: `highlight/dotenv_draw_one_screenful` 1.38 times the standard build (limit 1.10) | signing does not apply |
| Linux aarch64 | builds | linked libraries: the Forge executable does not link `libfreetype.so.6`, the standard one does | startup, tests, benchmarks |
| macOS arm64 | builds, libraries and archive, signing, startup | tests: a dependency check that also failed without Forge (fixed since) | runtime benchmarks |

## Shared build cache

Upstream keeps every compiled unit in a content-addressed store (`~/.forge/store`), with an optional S3-compatible remote cache
behind it. The evaluation uses the local store only, kept between runs with GitHub's cache. The S3 layer is not configured: it
would add a bucket whose writers could supply compiled code.

What upstream says about integrity: every file is named by the BLAKE3 digest of its content and checked on each hit, so
corruption is a miss. **Manifests are not signed**, so whoever can write the store can supply compiled code for a matching key.

**Actions → Forge cache** (`.github/workflows/forge-cache.yml`, started by hand; run it twice on the default branch):

| Rule | How |
| --- | --- |
| Keys are isolated | `scripts/ci/forge/cache-key.sh`: Forge release, target, and a digest of the lockfile, manifest, toolchain, Cargo configuration, pin and build settings. There is no looser fallback key |
| Untrusted runs cannot write | the workflow is started by hand, has no pull request trigger, and saves only on the default branch |
| Releases are unaffected | `release.yml` never restores a Forge store; a test enforces it |
| Invalidation | a change to any keyed input starts an empty cache; to drop one by hand, delete the `forge-store-*` entries under Actions → Caches |
| Fallback | a restored store that fails `forge store verify` is removed and everything is compiled |
| Integrity check | each run damages one stored file after saving and requires that `forge store verify` reports it |

The job summary records the restored key, the build time, `forge timings` (store hits per crate) and the store's size. The
store shares the repository's 10 GB cache limit with the release and CI caches and is trimmed to 2 GB before saving.

A limit that remains: GitHub scopes caches by branch, but any workflow running on the default branch could write an entry with
this prefix. That is acceptable only because no release restores it.

### Results

Second run on 2026-12-24, restoring the store of the first:

| Target | Store hits | Build time | Damaged file |
| --- | --- | --- | --- |
| Linux x86_64 | 435 of 856 compiler calls | 2 min 56 s | reported and quarantined |
| Linux aarch64 | 432 of 848 compiler calls | 1 min 21 s | reported and quarantined |

macOS arm64 saved a store in the first run; its second job got no runner. No untrusted run can write an entry, as described above.

## Opt-in build backend

`scripts/build/executable.sh`, which `scripts/build/app.sh` builds with, has two backends:

```sh
bash scripts/build/app.sh release --build                       # cargo and LLVM, the default
BUILD_BACKEND=forge bash scripts/build/app.sh release --build   # Forge, where allowed
```

With `BUILD_BACKEND=forge` it uses Forge only when the machine's target is listed in `scripts/ci/forge/validated-targets` and the
installed `forge` is the pinned release. Otherwise, and when the Forge build fails, it builds with `cargo` and the log says
which compiler was used and why. Forge builds into `target/forge`, so the two never share a target directory.

**The list of validated targets is empty**, so today `BUILD_BACKEND=forge` always ends in a standard build. The validation
workflow sets `FORGE_VALIDATION=1`, which allows an unlisted target and fails instead of falling back. The pinned distribution is
verified by `scripts/ci/forge/install.sh` (SHA-256 and signature).

The release workflow is not changed and does not set the variable: its build job holds the signing secrets, and its
checksums, signature, provenance, updater and packaging steps stay as they are.

### Before a release candidate with Forge

1. A target passes the validation workflow and the adoption thresholds in two benchmark runs; add it to `validated-targets`.
2. Decide how Forge is kept away from signing secrets (build in a job without them, sign the finished bundle in another).
3. Add an input to the release workflow that is off by default and marks the release as a candidate (a draft or pre-release).

### Rollback

Unset `BUILD_BACKEND`, or remove the target from `validated-targets`: the next build is cargo's. A published release is never
replaced; a bad one is followed by a new standard release, which installed apps take as an ordinary update.

### Criteria for a default switch

Not before all of these: several published release candidates built with Forge without a defect traced to the compiler;
thresholds still met on the current toolchain; Developer ID signing, notarization and a self-update verified for macOS; a Forge
release for each Rust toolchain the project moves to; and a decision recorded here.
