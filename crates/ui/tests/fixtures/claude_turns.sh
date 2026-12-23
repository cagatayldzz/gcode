#!/bin/sh
# Stands in for an assistant whose turns end as the message asks, and notes each message it is given in `sent.log`:
# `long` answers with a tall reply, `fail` ends in an error, `hold` waits to be stopped, `deaf` stops reading, anything else
# completes.
# A short wait before the end leaves the test time to queue a message or to scroll.
while read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*)
      # One per conversation process; the program is also run once to name the conversation.
      echo started >> starts.log
      ;;
    *'"subtype":"interrupt"'*)
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" | sed 's/.*"content":"\([^"]*\)".*/\1/' >> sent.log
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      case "$line" in
        *long*)
          text=''
          for number in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
            text="$text paragraph $number\\n\\n"
          done
          printf '{"type":"assistant","message":{"content":[{"type":"text","text":"%s"}]}}\n' "$text"
          echo '{"type":"result","duration_ms":5,"is_error":false}'
          ;;
        *hold*) ;;
        *deaf*)
          # Nothing more can be written to it from here on, as with an assistant that hung up.
          exec <&-
          touch deaf
          sleep 20
          ;;
        *fail*)
          sleep 1
          echo '{"type":"result","duration_ms":5,"is_error":true,"result":"usage limit reached"}'
          ;;
        *)
          sleep 1
          echo '{"type":"assistant","message":{"content":[{"type":"text","text":"done\n\nand more\n\nand more"}]}}'
          echo '{"type":"result","duration_ms":5,"is_error":false}'
          ;;
      esac
      ;;
  esac
done
