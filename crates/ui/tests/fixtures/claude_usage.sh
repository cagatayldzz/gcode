#!/bin/sh
# Stands in for Claude Code asked for `/usage`: the share used is in the file `used` beside this script.
used=$(cat "$(dirname "$0")/used")
echo "{\"result\":\"Current session: $used% used\"}"
