#!/bin/sh
# Stands in for an assistant in the baseline measurement (`tests/baseline.rs`): every message is answered with the same words in
# the same pieces, at a fixed pace, so that two runs stream the same bytes.

# Only a conversation reads messages from this program; every other use of it (usage figures, a title) ends at once.
case " $* " in
  *" --input-format "*) ;;
  *) exit 0 ;;
esac

WORDS=300

while read -r line; do
  case "$line" in
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","session_id":"baseline","model":"replay"}'
      number=0
      while [ "$number" -lt "$WORDS" ]; do
        number=$((number + 1))
        word="word$number "
        # A paragraph every twenty words, as a reply has.
        if [ $((number % 20)) -eq 0 ]; then word="$word\\n\\n"; fi
        printf '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"%s"}}}\n' "$word"
        sleep 0.01
      done
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
  esac
done
