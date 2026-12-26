#!/bin/sh
# Stands in for a build during a frame profile: waits for the file `go`, then prints numbered, coloured lines in small bursts.

LINES_TOTAL=6000
BURST=5

while [ ! -e go ]; do sleep 0.05; done
number=0
while [ "$number" -lt "$LINES_TOTAL" ]; do
  count=0
  while [ "$count" -lt "$BURST" ]; do
    number=$((number + 1))
    count=$((count + 1))
    printf '\033[32m   Compiling\033[0m unit-%05d v0.1.0 (step %d of %d)\n' "$number" "$number" "$LINES_TOTAL"
  done
  sleep 0.02
done
printf '%s\n' "$LINES_TOTAL" >printed
