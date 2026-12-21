# Stands in for an assistant: answers the first message it reads.
read -r _message
echo 'a line a shell profile printed'
echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}}'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Hello"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}],"usage":{"input_tokens":2,"output_tokens":3}}}'
echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}'
read -r answer
case "$answer" in
  *'"behavior":"allow"'*) echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"a.txt"}]}}' ;;
esac
echo '{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.5,"resetsAt":10}}}}'
echo '{"type":"result","duration_ms":1200,"is_error":false,"modelUsage":{"m1":{"contextWindow":1000}}}'
