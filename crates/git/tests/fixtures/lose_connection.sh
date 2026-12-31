#!/bin/sh
# A receive hook that notes the push and then ends the server side of it, so the client never hears how it went. As `pre-receive`
# nothing has been taken yet; as `reference-transaction` it waits until the branches have moved and ends it before the answer.
case "$1" in preparing | prepared | aborted) exit 0 ;; esac
echo push >> "$0.ran"
kill -9 "$PPID"
