#!/bin/sh
# Stands in for the program that serves fetches on a remote that cannot be reached: notes that it was asked and fails.
echo asked >> "$0.ran"
echo "fatal: unable to reach the remote" >&2
exit 1
