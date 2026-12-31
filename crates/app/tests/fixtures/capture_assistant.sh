#!/bin/sh
# Stands in for an assistant in the screen capture, so a conversation can be pictured in its live states. The message chooses the
# state: `permit` asks to run a command, `question` asks a question, `plan` offers a plan, `work` stays at work, `limit` reports an
# account close to its limit, `fail` ends in an error, and anything else gets a reply with some formatting.

case "$*" in
  *"--input-format stream-json"*) ;;
  *) exit 0 ;;
esac

# Writes one line of the protocol.
say() {
  printf '%s\n' "$1"
}

# Ends the turn; `true` makes it a failed one.
result() {
  say "{\"type\":\"result\",\"duration_ms\":48000,\"is_error\":$1,\"result\":\"The service did not answer. Try again.\"}"
}

# Reads a file of the sample project, as a finished step of the turn.
read_step() {
  say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"src/components/Cart.tsx"}}]}}'
  say '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}'
}

while read -r line; do
  case "$line" in
    *'"subtype":"interrupt"'*) result false ;;
    *'"type":"user"'*)
      say '{"type":"system","subtype":"init","session_id":"s1","model":"stand-in"}'
      case "$line" in
        *permit*)
          read_step
          say '{"type":"control_request","request_id":"a1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"bun run test","description":"Run the tests"}}}'
          ;;
        *question*)
          say '{"type":"control_request","request_id":"a2","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"How should prices be stored?","header":"Prices","multiSelect":false,"options":[{"label":"Whole cents","description":"No rounding errors."},{"label":"Decimal text","description":"Keeps the current API."}]}]}}}'
          ;;
        *plan*)
          say '{"type":"control_request","request_id":"a3","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"## Plan\n\n1. Add prices as whole cents.\n2. Convert once when the total is shown.\n3. Cover rounding with a test."}}}'
          ;;
        *work*)
          read_step
          say '{"type":"assistant","message":{"content":[{"type":"text","text":"The total adds floating-point prices. I will change it to whole cents."}]}}'
          say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"bun run test","description":"Run the tests"}}]}}'
          ;;
        *limit*)
          say '{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.94},"seven_day":{"utilization":0.61}}}}'
          ;;
        *fail*) result true ;;
        *)
          read_step
          say '{"type":"assistant","message":{"content":[{"type":"text","text":"## Cart total\n\nPrices are added as **whole cents**:\n\n```ts\nconst total = sum(items.map(cents)) / 100;\n```\n\n| Case | Before | After |\n| --- | --- | --- |\n| 0.1 + 0.2 | 0.30000000000000004 | 0.3 |"}]}}'
          result false
          ;;
      esac
      ;;
  esac
done
