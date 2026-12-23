#!/bin/sh
# Fake emulator: lists one device and, when started, says why it cannot start.
if [ "$1" = -list-avds ]; then echo Broken_Device; exit 0; fi
echo 'ERROR   | The disk image is missing.' >&2
exit 1
