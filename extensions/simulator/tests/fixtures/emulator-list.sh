#!/bin/sh
# Fake emulator: lists one usable device and one whose name looks like an option.
if [ "$1" = -list-avds ]; then printf 'Pixel_API_35\n-test\n'; else exit 0; fi
