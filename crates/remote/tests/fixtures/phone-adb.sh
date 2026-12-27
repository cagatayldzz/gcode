#!/bin/sh
# Stands in for `adb` with one running emulator, whose screen is the picture kept beside this script. It records its arguments.
folder=$(dirname "$0")
echo "$@" >> "$folder/adb.log"
case "$*" in
  devices) [ -f "$folder/stopped" ] || printf 'List of devices attached\nemulator-1\tdevice\n' ;;
  "-s emulator-1 emu avd name") printf 'Pixel_9\nOK\n' ;;
  *"getprop sys.boot_completed") echo 1 ;;
  *"emu screenrecord screenshot "*)
    for last; do :; done
    cp "$folder/android-screen" "$last/shot.png"
    ;;
  *"exec-out screencap -p") cat "$folder/android-screen" ;;
  *"emu kill") touch "$folder/stopped" ;;
  *"logcat -d "*) echo "a line of the log" ;;
esac
exit 0
