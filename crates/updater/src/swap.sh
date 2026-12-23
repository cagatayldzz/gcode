#!/bin/bash
# The installer of an update, started by `ws_updater::install` after the app quits. Arguments: the app's process id, the installed
# app, the verified replacement, the staging folder, where the replaced app is kept, the launch marker to watch, and the new version.
# `WATCH_STEPS` (half seconds, 120 unless set) is how long the new version has to finish starting. See docs/updates.md.
pid="$1"; current="$2"; replacement="$3"; staging="$4"; previous="$5"; marker="$6"; version="$7"
steps="${WATCH_STEPS:-120}"
failed="$(dirname "$marker")/update-failed"
for _ in $(seq 1 150); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
backup="$staging/previous.app"
if ! { mv "$current" "$backup" && mv "$replacement" "$current"; }; then
  # The swap did not happen: put the old app back. The staging folder holds the download and the old app, so it goes once the app is
  # in place, and stays only when even the restore failed.
  if [ -d "$backup" ] && [ ! -d "$current" ]; then
    mv "$backup" "$current"
  fi
  [ -d "$current" ] && rm -rf "$staging"
  open "$current"
  exit 0
fi
# The replaced app becomes the previous one, in place of the one before it; the staging folder is not needed any more.
rm -rf "$previous"
mv "$backup" "$previous"
rm -rf "$staging"
# A leftover marker of an earlier launch must not pass for the new version's.
rm -f "$marker" "$failed"
open "$current"
started=0
# The app is started without arguments. The relays of running conversations are the same executable with some, and are neither
# taken for the app nor stopped with it.
app="$current/Contents/MacOS/[^ ]*$"
for _ in $(seq 1 "$steps"); do
  sleep 0.5
  if [ -e "$marker" ]; then
    started=1
  elif [ "$started" = 1 ]; then
    # The marker appeared and was removed: the window has been up, the version works.
    exit 0
  fi
  # The version started and is gone without removing the marker: it crashed.
  if [ "$started" = 1 ] && ! pgrep -f "$app" >/dev/null 2>&1; then
    break
  fi
done
# The new version did not start, or did not finish starting: bring the previous app back.
pkill -f "$app" >/dev/null 2>&1
sleep 0.5
if [ -d "$previous" ]; then
  broken="$(dirname "$current")/.broken-$$.app"
  if mv "$current" "$broken" && mv "$previous" "$current"; then
    rm -rf "$broken"
    printf '%s' "$version" > "$failed"
  elif [ ! -d "$current" ] && [ -d "$broken" ]; then
    mv "$broken" "$current"
  fi
fi
# The previous app must not start in safe mode because of the failed launch of the version that was undone.
rm -f "$marker"
open "$current"
