#!/bin/sh
# Fake emulator: lists one device and marks that it was started.
if [ "$1" = -list-avds ]; then echo Pixel_API_35; else touch "$0.started"; fi
