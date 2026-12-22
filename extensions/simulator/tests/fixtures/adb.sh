#!/bin/sh
# Fake adb: two connected emulators, the wanted one booted at the second probe.
case "$*" in
  devices) printf 'emulator-5554\tdevice\nemulator-5556\tdevice\n';;
  '-s emulator-5554 emu avd name') echo Another_Device;;
  '-s emulator-5556 emu avd name') echo Pixel_API_35;;
  '-s emulator-5556 shell getprop sys.boot_completed')
    if [ -f "$0.probed" ]; then
      touch "$0.ready"
      echo 1
    else
      touch "$0.probed"
      echo 0
    fi;;
esac
