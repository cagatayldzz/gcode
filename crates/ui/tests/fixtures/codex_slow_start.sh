#!/bin/sh
# Stands in for an app server that is slow to answer, so that a test can press Stop in between. Every line it is given is noted in
# `received`. It opens its thread once the file `open` is there, and names a turn it was given once `begin` is there. The files
# `die` and `lose` end it once, before the thread is opened and after a turn was accepted but not answered. A turn whose message
# says `cutoff` is reported as interrupted without having been asked to stop, once `cut` is there. Asked for its history, it has the
# message of the last turn it was given if `kept` is there, and none otherwise.

# Waits until the test creates the file.
await() {
  while [ ! -f "$1" ]; do sleep 0.05; done
}

while read -r line; do
  printf '%s\n' "$line" >> received
  case "$line" in
    *'"method":"thread/start"'* | *'"method":"thread/resume"'*)
      await open
      if [ -f die ]; then
        rm die
        exit 1
      fi
      echo '{"id":"thread","result":{"thread":{"id":"th1"},"model":"m1"}}'
      touch opened
      ;;
    *'"method":"thread/turns/list"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"lookup-\([^"]*\)".*/\1/')
      items=''
      if [ -f kept ]; then
        items='{"type":"userMessage","clientId":"'$id'"}'
      fi
      echo '{"id":"lookup-'$id'","result":{"data":[{"id":"tu0","items":['$items']}]}}'
      ;;
    *'"method":"turn/start"'*)
      if [ -f lose ]; then
        await drop
        rm lose
        exit 1
      fi
      await begin
      echo '{"method":"turn/started","params":{"turn":{"id":"tu1"}}}'
      case "$line" in
        *cutoff*)
          await cut
          echo '{"method":"turn/completed","params":{"turn":{"status":"interrupted"}}}'
          ;;
      esac
      ;;
    *'"method":"turn/interrupt"'*)
      echo '{"method":"turn/completed","params":{"turn":{"status":"interrupted"}}}'
      ;;
  esac
done
