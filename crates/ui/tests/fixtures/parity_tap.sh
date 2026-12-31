#!/bin/bash
# Stands between the app and an assistant program and records every run of it: its arguments (NUL separated) in `<run>.args`,
# what it was given in `<run>.in` and what it said in `<run>.out`, all in the folder `PARITY_LOG`. The program is `PARITY_PROGRAM`.
# `PARITY_SERVER_FROM` and `PARITY_SERVER_TO` replace one path inside the arguments: the tool servers the app names are run by
# the app's own executable, which in a test is the test, so a real run points them at the built app.

run=$(mktemp "$PARITY_LOG/run.XXXXXX") || exit 1
if [ $# -gt 0 ]; then
  printf '%s\0' "$@" >"$run.args"
fi

arguments=()
for argument in "$@"; do
  if [ -n "${PARITY_SERVER_FROM-}" ]; then
    argument=${argument//"$PARITY_SERVER_FROM"/"$PARITY_SERVER_TO"}
  fi
  arguments+=("$argument")
done

tee "$run.in" | "$PARITY_PROGRAM" ${arguments[@]+"${arguments[@]}"} | tee "$run.out"
exit "${PIPESTATUS[1]}"
