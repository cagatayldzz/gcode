#!/bin/sh
# Stands in for Claude Code where the cost of a conversation is checked: every message is answered at once, with the figures the
# program reports for a turn. A message that says `hold` runs until it is interrupted. A message that asks for a word
# ("exactly the word X") or names a file to read is answered with that word, so that a paired run can be tried without a model.

turns=0

# One finished turn that says `$1`. The totals grow over the life of the process, as the program's do.
result() {
  turns=$((turns + 1))
  printf '{"type":"assistant","message":{"id":"msg_%s_%s","content":[{"type":"text","text":"%s"}]}}\n' "$$" "$turns" "$1"
  printf '{"type":"result","duration_ms":5,"is_error":false,"result":"%s","usage":{"input_tokens":10,"output_tokens":1},"total_cost_usd":%s,"modelUsage":{"stand-in":{"inputTokens":%s,"outputTokens":%s,"cacheReadInputTokens":0,"cacheCreationInputTokens":0}}}\n' \
    "$1" "$turns" "$((turns * 10))" "$turns"
}

# A version that takes `/usage` for a prompt, and charges for what the model says to it.
case "${PARITY_BILLS_USAGE-}$*" in
  1*/usage*)
    echo '{"result":"I cannot tell.","total_cost_usd":0.01,"usage":{"output_tokens":5}}'
    exit 0
    ;;
esac

# A run that answers nothing by itself, such as the look at the account's limits.
case "$*" in
  *"--input-format stream-json"*) ;;
  *) exit 0 ;;
esac

while IFS= read -r line; do
  case "$line" in
    *'"subtype":"interrupt"'*) result stopped ;;
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"stand-in"}'
      case "$line" in
        *hold*) ;;
        *"exactly the word "*) result "$(printf '%s' "$line" | sed 's/.*exactly the word \([A-Za-z0-9]*\).*/\1/')" ;;
        *"Read the file "*) result "$(cat word.txt 2>/dev/null)" ;;
        *) result done ;;
      esac
      ;;
  esac
done
