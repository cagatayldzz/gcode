#!/bin/sh
# Fake emulator: lists the devices whose folders are still in the SDK.
[ -d "$(dirname "$0")/../Pixel_API_35.avd" ] && echo Pixel_API_35
echo Other
