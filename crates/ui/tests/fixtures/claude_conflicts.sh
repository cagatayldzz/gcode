#!/bin/sh
# Stands in for the assistant that is asked to combine a conflict: it writes the result into the copy it was given and ends its turn.
while read -r line; do
  case "$line" in
    *'"type":"user"'*)
      printf 'from the branch\nfrom main\n' > .merge-conflicts/pr-1/a.txt
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Combined both sides."}]}}'
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
  esac
done
