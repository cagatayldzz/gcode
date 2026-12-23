#!/bin/sh
# Fake emulator: says why it cannot start and ends.
echo 'INFO    | starting'
echo 'ERROR   | The disk image is missing.' >&2
exit 1
