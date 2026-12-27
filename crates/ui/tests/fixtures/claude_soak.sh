#!/bin/sh
# Stands in for an assistant in the soak test: every message streams a reply piece by piece. A message with `hold` in it then goes
# on until the turn is interrupted, and any other completes it. Each process notes itself in `pids.log`, and each message it was
# given in `received`, so that the test knows when to cancel and which processes must be gone.

# The end of a turn.
result() {
  echo '{"type":"result","duration_ms":5,"is_error":false}'
}

# The reply, as the pieces a model sends while it writes.
stream() {
  count=0
  while [ "$count" -lt 40 ]; do
    echo '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"A piece of the reply. "}}}'
    count=$((count + 1))
  done
}

while read -r line; do
  case "$line" in
    *'"subtype":"interrupt"'*) result ;;
    *'"subtype":"initialize"'*) echo $$ >> pids.log ;;
    *'"type":"user"'*)
      echo message >> received
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      stream
      case "$line" in
        *hold*) ;;
        *)
          echo '{"type":"assistant","message":{"content":[{"type":"text","text":"The whole reply."}]}}'
          result
          ;;
      esac
      ;;
  esac
done
