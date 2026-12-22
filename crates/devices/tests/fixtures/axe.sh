#!/bin/sh
# Stands in for `axe serve`: says it is ready, keeps each command in a file beside itself and answers it. A command with the
# point 13 is refused, as AXe refuses what it cannot do.
log="$(dirname "$0")/commands"
echo '{"command":"serve","didError":false}'
while read -r line; do
  echo "$line" >> "$log"
  case "$line" in
    *"-x 13 "*) echo '{"didError":true,"error":"refused"}' ;;
    *) echo '{"didError":false}' ;;
  esac
done
