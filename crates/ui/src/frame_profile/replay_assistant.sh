#!/bin/sh
# Stands in for an assistant during a frame profile. It writes the same history every time, and for a message that says `stream`
# it then waits for the file `go` and streams numbered words, stopping now and then to ask for permission.

# Only a conversation reads messages from this program; every other use of it (usage figures, a title) ends at once.
case " $* " in
  *" --input-format "*) ;;
  *) exit 0 ;;
esac

WORDS=1000
PARAGRAPHS=120

# Writes `$1` as one piece of the reply.
delta() {
  printf '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"%s"}}}\n' "$1"
}

# Asks to run a command and waits for the answer to exactly this request.
ask() {
  printf '{"type":"control_request","request_id":"ask%s","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"make"}}}\n' "$1"
  while read -r answer; do
    case "$answer" in
      *"\"ask$1\""*)
        printf '%s\n' "$1" >>answered
        return
        ;;
    esac
  done
  exit 1
}

while read -r line; do
  case "$line" in
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","session_id":"profile","model":"replay"}'
      number=0
      while [ "$number" -lt "$PARAGRAPHS" ]; do
        number=$((number + 1))
        delta "History paragraph $number with **bold**, \`code\` and a [link](https://example.com).\\n\\n"
      done
      case "$line" in
        *stream*)
          while [ ! -e go ]; do sleep 0.05; done
          number=0
          while [ "$number" -lt "$WORDS" ]; do
            number=$((number + 1))
            printf -v word 'w%05d ' "$number" 2>/dev/null || word=$(printf 'w%05d ' "$number")
            if [ $((number % 20)) -eq 0 ]; then word="$word\\n\\n"; fi
            delta "$word"
            if [ $((number % 150)) -eq 0 ]; then ask "$((number / 150))"; fi
            sleep 0.02
          done
          printf '%s %s\n' "$WORDS" "$((WORDS / 150))" >sent
          ;;
      esac
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
  esac
done
