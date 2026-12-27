#!/bin/sh
# Stands in for `xcrun simctl`: two booted iPhones whose screen is the picture kept beside this script. It records its arguments.
folder=$(dirname "$0")
echo "$@" >> "$folder/xcrun.log"
case "$*" in
  "simctl list devices available --json" | "simctl list devices booted") cat "$folder/devices.json" ;;
  "simctl list -j") echo '{}' ;;
  "simctl io "*" screenshot "*)
    for last; do :; done
    cp "$folder/ios-screen" "$last"
    ;;
  "simctl spawn "*" log show "*) echo "started with token=abcdefgh12345678" ;;
esac
exit 0
