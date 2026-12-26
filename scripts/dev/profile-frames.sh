#!/bin/bash
# Record native frame delivery for every layout and load of the frame profile; see docs/frame-delivery.md.
set -euo pipefail

usage() {
  printf 'Usage: bash scripts/dev/profile-frames.sh DIRECTORY [--gpu] [--seconds N]\n' >&2
  exit 2
}

(($# >= 1)) || usage
mkdir -p "$1"
out=$(cd "$1" && pwd)
shift
gpu=false
seconds=20
while (($#)); do
  case "$1" in
    --gpu) gpu=true ;;
    --seconds)
      (($# >= 2)) || usage
      seconds=$2
      shift
      ;;
    *) usage ;;
  esac
  shift
done
[[ $(uname) == Darwin ]] || { printf 'The frame profile records macOS windows only.\n' >&2; exit 1; }

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
cargo build --release -p ws-ui --features frame-profile --bin frame-profile
# cargo writes its metadata on one line, from which the target folder is cut out.
binary=$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/release/frame-profile

# The machine the figures belong to. Its name is left out.
{
  printf 'commit: %s\n' "$(git rev-parse --short HEAD 2>/dev/null || printf 'unknown')"
  git diff --quiet HEAD -- crates 2>/dev/null || printf 'with uncommitted changes under crates/\n'
  printf 'chip: %s\n' "$(sysctl -n machdep.cpu.brand_string)"
  printf 'cores: %s, memory GiB: %s\n' "$(sysctl -n hw.ncpu)" "$(($(sysctl -n hw.memsize) / 1073741824))"
  printf 'macOS: %s\n' "$(sw_vers -productVersion)"
  system_profiler SPDisplaysDataType | grep -E 'Display Type|Resolution|Refresh' | sed 's/^ */display: /'
  printf 'power: %s\n' "$(pmset -g batt | head -1 | sed -e "s/^Now drawing from //" -e "s/'//g")"
  printf 'load average at start: %s\n' "$(sysctl -n vm.loadavg)"
} >"$out/machine.txt"

failed=0
for layout in editor chat; do
  for load in idle assistant terminal input all; do
    busy=$(sysctl -n vm.loadavg)
    "$binary" --layout "$layout" --load "$load" --seconds "$seconds" --out "$out" || failed=1
    # Other work on the machine shows in every figure, so each run says how busy it was.
    printf 'load average before the run: %s\n' "$busy" >>"$out/$layout-$load.summary.txt"
    if $gpu; then
      # A second run of its own: recording a trace slows the app, so its other figures are not kept.
      work=$(mktemp -d)
      xcrun xctrace record --template 'Metal System Trace' --output "$work/run.trace" --launch -- \
        "$binary" --layout "$layout" --load "$load" --seconds "$seconds" --out "$work" >/dev/null || failed=1
      xcrun xctrace export --input "$work/run.trace" --toc --output "$work/toc.xml"
      # Other programs of the same name may be running, so the rows are matched by the process that was launched.
      pid=$(sed -n 's/.*<process[^>]*type="launched"[^>]*pid="\([0-9]*\)".*/\1/p' "$work/toc.xml" | head -1)
      for table in metal-gpu-intervals displayed-surfaces-interval; do
        xcrun xctrace export --input "$work/run.trace" --output "$work/$table.xml" \
          --xpath "/trace-toc/run[@number=\"1\"]/data/table[@schema=\"$table\"]"
      done
      "$binary" gpu-times "$pid" "$work/toc.xml" "$work/$layout-$load.summary.txt" "$seconds" "$work/metal-gpu-intervals.xml" "$work/displayed-surfaces-interval.xml" |
        tee "$out/$layout-$load.gpu.txt"
      # The trace names other running programs, so it is not left among the results.
      rm -rf "$work"
    fi
  done
done
printf 'Traces are in %s\n' "$out"
exit "$failed"
