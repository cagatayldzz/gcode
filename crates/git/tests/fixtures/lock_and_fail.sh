#!/bin/sh
# A smudge filter for a restore test: it takes away the right to replace files in `first`, then fails.
chmod a-w first
exit 1
