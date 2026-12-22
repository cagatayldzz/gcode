#!/bin/sh
# Fake emulator: lists one device and, when started, stays up for a while.
if [ "$1" = -list-avds ]; then echo Pixel_API_35; else exec sleep 5; fi
