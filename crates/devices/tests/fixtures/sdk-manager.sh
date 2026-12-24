#!/bin/sh
# A stand-in for `sdkmanager` and `avdmanager`: it records its arguments in a file at the root of its SDK and answers listings.
root=$(dirname "$0")/../../..
echo "$(basename "$0") $*" >> "$root/log"
case "$*" in
  *--list*)
    printf 'Loading...\r\nInstalled packages:\n  Path | Version\n  system-images;android-36;google_apis;arm64-v8a | 7\n  system-images;android-36;google_apis;x86_64 | 7\n\nAvailable Packages:\n  system-images;android-36;google_apis;arm64-v8a | 7\n  system-images;android-35;default;arm64-v8a | 2\n  system-images;android-35;default;x86_64 | 2\n  platforms;android-35 | 2\n\nAvailable Updates:\n  system-images;android-34;default;arm64-v8a | 2\n'
    ;;
  "list device -c") printf '[====] 100%% Fetching\npixel_7\nNexus 5X\n' ;;
esac
exit 0
