#!/bin/sh
# A receive hook that notes the push and then takes its time, so that the push can be stopped while it runs.
echo push >> "$0.ran"
exec sleep 30
