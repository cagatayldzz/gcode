#!/bin/sh
# Stands in for an app server that is slow to answer, so that a test can press Stop in between. Every line it is given is noted in
# `received`. It opens its thread once the file `open` is there, and names a turn it was given once `begin` is there.

# Waits until the test creates the file.
await() {
  while [ ! -f "$1" ]; do sleep 0.05; done
}

while read -r line; do
  printf '%s\n' "$line" >> received
  case "$line" in
    *'"method":"thread/start"'*)
      await open
      echo '{"id":"thread","result":{"thread":{"id":"th1"},"model":"m1"}}'
      touch opened
      ;;
    *'"method":"turn/start"'*)
      await begin
      echo '{"method":"turn/started","params":{"turn":{"id":"tu1"}}}'
      ;;
    *'"method":"turn/interrupt"'*)
      echo '{"method":"turn/completed","params":{"turn":{"status":"interrupted"}}}'
      ;;
  esac
done
