#!/bin/bash
# Sourced by the smoke scripts. A program that does not react to being asked to quit must not hold the runner.

# stop_process <pid>: ask the background process to quit, and force it after STOP_SECONDS (10 unless set).
stop_process() {
  local pid="$1"
  kill "$pid" 2>/dev/null || true
  for _ in $(seq 1 $((${STOP_SECONDS:-10} * 5))); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  kill -9 "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}
