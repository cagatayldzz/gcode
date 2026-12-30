"""Prune excess Cargo build units and incremental caches under a target directory."""

import argparse
from collections import defaultdict
from contextlib import ExitStack
import fcntl
from pathlib import Path
import shutil
import subprocess
import time

HOUR = 60 * 60
DAY = 24 * HOUR
DEFAULT_BUILD_BUDGET_KIB = 40 * 1024 * 1024


def directories(parent):
  return (path for path in parent.iterdir() if not path.is_symlink() and path.is_dir())


def build_units(build):
  groups = defaultdict(list)
  for package in directories(build):
    for unit in directories(package):
      fingerprint = unit / "fingerprint"
      stamp = fingerprint / "invoked.timestamp"
      out = unit / "out"
      if not stamp.is_file() and not out.is_dir():
        continue
      kind = min((path.name for path in fingerprint.glob("dep-*")), default="")
      # Include unfinished units and use the latest output timestamp for idle protection.
      last_used = max(path.stat().st_mtime for path in (unit, stamp, out) if path.exists())
      groups[package.name, kind].append((last_used, unit))
  return groups


def excess_entries(groups, keep):
  return sorted(entry for group in groups.values() for entry in sorted(group, reverse=True)[keep:])


def disk_sizes(directory):
  output = subprocess.check_output(["du", "-k", "-d", "2", "."], cwd=directory, text=True)
  return {directory / path: int(size) for size, path in (line.split("\t", 1) for line in output.splitlines())}


def prune_profile(profile, keep, max_age, budget, now):
  # Use Cargo's locks for this profile. A nonblocking acquisition skips active builds
  # and holding both locks prevents new builds from racing with the cleanup.
  with ExitStack() as locks:
    for name in (".cargo-lock", ".cargo-build-lock"):
      handle = locks.enter_context((profile / name).open("ab"))
      try:
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
      except BlockingIOError:
        print(f"Skipped busy Cargo profile: {profile}")
        return 0, 0

    count = freed = 0
    build = profile / "build"
    units = [(mtime, path) for mtime, path in excess_entries(build_units(build), keep) if mtime <= now - HOUR]
    if units:
      sizes = disk_sizes(build)
      remaining = sizes[build]
      for mtime, path in units:
        if mtime > now - max_age and remaining <= budget:
          break
        size = sizes[path]
        shutil.rmtree(path)
        remaining -= size
        freed += size
        count += 1

    incremental = profile / "incremental"
    if incremental.is_dir() and not incremental.is_symlink():
      groups = defaultdict(list)
      for cache in directories(incremental):
        groups[cache.name.rsplit("-", 1)[0]].append((cache.stat().st_mtime, cache))
      caches = [path for mtime, path in excess_entries(groups, keep) if mtime <= now - HOUR]
      if caches:
        sizes = disk_sizes(incremental)
        for path in caches:
          shutil.rmtree(path)
          freed += sizes[path]
          count += 1

    return count, freed


def main():
  parser = argparse.ArgumentParser(description=__doc__)
  parser.add_argument("target", type=Path)
  parser.add_argument("keep", nargs="?", type=int, default=2)
  parser.add_argument("max_age_days", nargs="?", type=int, default=14)
  parser.add_argument("build_budget_kib", nargs="?", type=int, default=DEFAULT_BUILD_BUDGET_KIB)
  args = parser.parse_args()
  if args.keep < 1 or args.max_age_days < 0 or args.build_budget_kib < 0:
    parser.error("keep must be positive and max-age-days and build-budget-kib must be nonnegative")
  if not args.target.is_dir():
    return

  target = args.target.resolve()
  now = time.time()
  count = freed = 0
  # Cargo puts cross-compiled profiles one directory deeper than native profiles.
  for directory in directories(target):
    profiles = (directory,) if (directory / "build").is_dir() else directories(directory)
    for profile in profiles:
      build = profile / "build"
      if not build.is_dir() or build.is_symlink():
        continue
      removed, size = prune_profile(profile, args.keep, args.max_age_days * DAY, args.build_budget_kib, now)
      count += removed
      freed += size

  print(f"Pruned {count} old build folder(s), freed {freed // 1024} MiB.")


if __name__ == "__main__":
  main()
