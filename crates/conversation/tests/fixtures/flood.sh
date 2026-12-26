#!/bin/sh
# Stands in for an assistant that reports far faster than it is read. After a message it writes numbered pieces of text, large
# replies and large tool results, asks for one permission, and ends the turn once that is answered. The argument is the number of
# rounds: each has 200 pieces, one reply and one tool result of 100 kB.
read -r _message
awk -v rounds="$1" 'BEGIN {
  filler = "x"
  while (length(filler) < 100000) filler = filler filler
  filler = substr(filler, 1, 100000)
  for (round = 0; round < rounds; round++) {
    for (piece = 0; piece < 200; piece++)
      printf "{\"type\":\"stream_event\",\"event\":{\"delta\":{\"type\":\"text_delta\",\"text\":\"%d,\"}}}\n", round * 200 + piece
    printf "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"%d %s\"}]}}\n", round, filler
    printf "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"tool_use_id\":\"%d\",\"content\":\"%s\"}]}}\n", round, filler
  }
  printf "{\"type\":\"control_request\",\"request_id\":\"p1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"input\":{\"command\":\"ls\"}}}\n"
}'
read -r _answer
printf '{"type":"result","duration_ms":1}\n'
