#!/bin/sh
# Fake avdmanager: tells where the devices are and deletes the one it is asked to.
root="$(cd "$(dirname "$0")/../../.." && pwd)"
case "$*" in
  'list avd') printf '    Name: Pixel_API_35\n    Path: %s/Pixel_API_35.avd\n    Name: Other\n    Path: %s/Other.avd\n' "$root" "$root";;
  'delete avd --name Pixel_API_35') rmdir "$root/Pixel_API_35.avd";;
  *) exit 1;;
esac
