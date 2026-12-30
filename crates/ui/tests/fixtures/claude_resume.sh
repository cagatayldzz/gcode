#!/bin/sh
# Stands in for an assistant that is talked to as a conversation and resumed in a terminal. A run in JSON lines is
# `claude_turns.sh`. An interactive run notes its arguments in `resume.log`, says in its title that it rests, and then changes
# the title as the lines typed into it ask: `work` says that it works, `rest` that it stopped.

case "$*" in
  *stream-json*) exec "$(dirname "$0")/claude_turns.sh" "$@" ;;
esac

# The window title, as assistants set it.
title() {
  printf '\033]0;%s\007' "$1"
}

printf '%s\n' "$*" >> resume.log
title '✳ Claude Code'
echo resumed
while read -r line; do
  case "$line" in
    work) title '⠋ Claude Code' ;;
    rest) title '✳ Claude Code' ;;
  esac
done
