#!/bin/sh
# Stands in for an assistant that writes a long reply and then goes on only when the test says so: each file named `more` in its
# folder adds to the reply and a file named `finish` ends the turn.

# Writes `$1` paragraphs of the reply.
say() {
  count=0
  text=''
  while [ "$count" -lt "$1" ]; do
    text="${text}A line of the reply.\\n\\n"
    count=$((count + 1))
  done
  printf '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"%s"}}}\n' "$text"
}

while read -r line; do
  case "$line" in
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      say 80
      while [ ! -e finish ]; do
        if [ -e more ]; then
          rm more
          say 10
        fi
        sleep 0.02
      done
      rm finish
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
  esac
done
