#!/bin/sh
# Stands in for the Android emulator program, of which only the list of virtual devices is asked.
[ "$1" = "-list-avds" ] && echo Pixel_9
exit 0
