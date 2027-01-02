#!/bin/sh
# Stands in for Claude Code asked for `/usage`: the share used is in the file `used` beside this script.
# Asked who is signed in, it says nobody when the file `signed_out` is there.
if [ "$1" = auth ] && [ -e "$(dirname "$0")/signed_out" ]; then
  echo '{"loggedIn":false}'
  exit 0
fi
used=$(cat "$(dirname "$0")/used")
echo "{\"result\":\"Current session: $used% used\"}"
