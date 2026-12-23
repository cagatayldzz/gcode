#!/bin/sh
# Stands in for an assistant that changes the first line of a file and ends its turn. It waits before the change, as a real one does,
# so that the app has looked at the folder by then.
while read -r line; do
  case "$line" in
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      sleep 1
      echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"a.txt"}}]}}'
      { echo 'by the assistant'; tail -n +2 a.txt; } > a.new && mv a.new a.txt
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"done"}]}}'
      echo '{"type":"result","duration_ms":5,"is_error":false}'
      ;;
  esac
done
