#!/bin/sh
# A stand-in for `adb`: it records its arguments beside itself and answers like the real tool for installing, links and recording.
folder=$(dirname "$0")
echo "$@" >> "$folder/log"
case "$*" in
  *"am start"*unknown*) echo "Error: Activity not started, unable to resolve Intent" ;;
  *" pull "*)
    for last; do :; done
    printf 'video' > "$last"
    ;;
esac
exit 0
