#!/bin/sh
# Stands in for Codex's app server where the cost of a conversation is checked: it opens a thread and completes every turn.

case "$*" in
  app-server*) ;;
  *) exit 0 ;;
esac

while IFS= read -r line; do
  case "$line" in
    *'"method":"thread/start"'* | *'"method":"thread/resume"'*) echo '{"id":"thread","result":{"thread":{"id":"th1"},"model":"m1"}}' ;;
    *'"method":"turn/start"'*)
      echo '{"method":"turn/started","params":{"turn":{"id":"tu1"}}}'
      echo '{"method":"turn/completed","params":{"turn":{"status":"completed"}}}'
      ;;
  esac
done
