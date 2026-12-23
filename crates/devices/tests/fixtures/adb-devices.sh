#!/bin/sh
# Fake adb: one booted emulator, named after the file `name` beside it, until it is told to end.
folder="$(dirname "$0")"
case "$*" in
  devices) [ -f "$folder/name" ] && [ ! -f "$folder/killed" ] && printf 'emulator-5554\tdevice\n';;
  '-s emulator-5554 emu avd name') cat "$folder/name";;
  '-s emulator-5554 shell getprop sys.boot_completed') echo 1;;
  '-s emulator-5554 emu kill') touch "$folder/killed";;
esac
exit 0
