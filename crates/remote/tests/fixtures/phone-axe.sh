#!/bin/sh
# Stands in for AXe: a screen of 400 by 800 points, no live picture, and a session that records each command with its device.
folder=$(dirname "$0")
case "$*" in
  *" displays "*) echo '{"data":{"result":{"activeScreen":{"width":400,"height":800,"scale":3}}}}' ;;
  "serve --udid "*)
    echo '{"didError":false}'
    while read -r line; do
      echo "$3 $line" >> "$folder/axe.log"
      echo '{"didError":false}'
    done
    ;;
esac
exit 0
