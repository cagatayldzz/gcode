#!/bin/sh
# Stands in for an assistant whose start a test looks at: each process notes in a file of its own, in the folder it runs in, the
# account folder it was given and its options, one a line. Every message of the user is answered with a finished turn.

# A run that only asks for a title of the conversation is answered and not noted.
case "$*" in
  *"Write a title"*)
    echo 'Named by the assistant'
    exit 0
    ;;
esac

# Written aside and renamed, so that the test never reads half a note.
{
  printf 'account=%s\n' "${CLAUDE_CONFIG_DIR-}"
  printf '%s\n' "$@"
} >"note.$$"
mv "note.$$" "started.$$"

# The app opens with requests of its own, which need no answer.
while IFS= read -r line; do
  case "$line" in
    *'"type":"user"'*)
      printf '%s\n' '{"type":"result","duration_ms":5,"is_error":false,"result":"done"}'
      ;;
  esac
done
