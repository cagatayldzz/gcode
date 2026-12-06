#!/bin/bash
# Install the Android emulator without Android Studio, keeping Google's license prompts interactive.
set -euo pipefail

# The app supplies this flag only after the user confirms the download in its setup dialog.
if [ "${1:-}" != '--confirmed' ]; then
  printf 'Android Emulator setup\n\nThis downloads Android SDK tools and a system image (several GB).\n'
  printf 'Review Google’s Android SDK terms: https://developer.android.com/studio/terms\n'
  printf 'Continue with the Android SDK setup? [y/N] '
  read -r answer
  case "$answer" in y|Y|yes|YES) ;; *) printf 'Setup cancelled.\n'; exit 0 ;; esac
fi

# Select Google's published package and checksum for this Mac's processor.
case "$(uname -m)" in
  arm64) archive='commandlinetools-mac_arm64-15859902_latest.zip'; checksum='835b62a26162b229b441d1f6d4680383815a270809eb33522c0d480fa5002c4e'; abi='arm64-v8a'; jdk_arch='aarch64'; jdk_checksum='01ca390455216ca27bdddf8cfad51aaedb4f90e1e23aad9bfd9e90caaa2c5f1b' ;;
  x86_64) archive='commandlinetools-mac_x86_64-15859902_latest.zip'; checksum='c5a6378ab5cf7e0d5701921405115befff13e9ff7417fb588389338f8bd050f3'; abi='x86_64'; jdk_arch='x64'; jdk_checksum='7484d5d4cdb02fc17a842ab86ddac2524a0365066659c46b2e258c64152379cd' ;;
  *) printf 'This Mac processor is not supported by this setup.\n'; exit 1 ;;
esac
sdk_root="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
export ANDROID_HOME="$sdk_root"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/android-sdk-setup.XXXXXXXX")"
trap 'rm -rf -- "$scratch"' EXIT
cache_dir="$(cd "$(dirname "$0")" && pwd)/downloads"

# Reuse verified downloads beside the setup script when available, otherwise fetch them from the vendor.
download() {
  local file="$1" url="$2" expected="$3"
  if [ -f "$cache_dir/$file" ]; then
    cp "$cache_dir/$file" "$scratch/$file"
  else
    curl --fail --location --proto '=https' --tlsv1.2 --output "$scratch/$file" "$url"
  fi
  printf '%s  %s\n' "$expected" "$scratch/$file" | shasum -a 256 -c -
}

# Install an isolated JDK only if the machine does not already provide a suitable Java runtime.
java_major="$(java -version 2>&1 | sed -n '1s/.*version "\([0-9]*\).*/\1/p' || true)"
if [ -z "$java_major" ] || [ "$java_major" -lt 17 ]; then
  jdk_root="$sdk_root/.runtime/temurin-21"
  if [ ! -x "$jdk_root/Contents/Home/bin/java" ]; then
    if [ -e "$jdk_root" ]; then printf 'The existing JDK directory is incomplete: %s\n' "$jdk_root"; exit 1; fi
    jdk_archive="OpenJDK21U-jdk_${jdk_arch}_mac_hotspot_21.0.10_7.tar.gz"
    printf '\nDownloading Eclipse Temurin JDK 21…\n'
    download "$jdk_archive" "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.10%2B7/$jdk_archive" "$jdk_checksum"
    mkdir -p "$scratch/jdk" "$sdk_root/.runtime"
    tar -xzf "$scratch/$jdk_archive" -C "$scratch/jdk"
    mv -n "$scratch/jdk/jdk-21.0.10+7" "$jdk_root"
  fi
  export JAVA_HOME="$jdk_root/Contents/Home"
  export PATH="$JAVA_HOME/bin:$PATH"
  if [ ! -x "$JAVA_HOME/bin/java" ]; then printf 'Could not install the required JDK.\n'; exit 1; fi
fi
tools="$sdk_root/cmdline-tools/latest"
manager="$tools/bin/sdkmanager"
avdmanager="$tools/bin/avdmanager"

# Preserve an existing tools directory instead of overwriting another SDK installation.
if [ ! -x "$manager" ]; then
  if [ -e "$tools" ]; then
    printf 'The existing SDK tools directory is incomplete: %s\n' "$tools"
    printf 'Repair it or select another SDK directory before trying again.\n'
    exit 1
  fi
  printf '\nDownloading Android command-line tools…\n'
  download "$archive" "https://dl.google.com/android/repository/$archive" "$checksum"
  unzip -q "$scratch/$archive" -d "$scratch/unpacked"
  mkdir -p "$sdk_root/cmdline-tools"
  mv -n "$scratch/unpacked/cmdline-tools" "$tools"
  if [ ! -x "$manager" ]; then printf 'Could not install Android command-line tools.\n'; exit 1; fi
fi

# Collect the missing agreements with negative answers before asking the user to accept them together.
if [ "${1:-}" = '--confirmed' ] && [ -n "${2:-}" ]; then
  review="$2"
  LC_ALL=C "$manager" "--sdk_root=$sdk_root" --licenses > "$review" < <(printf 'y\n'; yes n)
  if grep -Fq 'Accept? (y/N)' "$review"; then
    printf '\nAccept all displayed Android SDK licenses? [y/N] '
    read -r answer
    if [ "$answer" != y ]; then printf 'Setup cancelled.\n'; exit 1; fi
    LC_ALL=C "$manager" "--sdk_root=$sdk_root" --licenses < <(yes y)
  elif ! grep -Fq 'All SDK package licenses accepted' "$review"; then
    cat "$review"
    printf 'Could not read Android SDK licenses.\n'
    exit 1
  fi
else
  printf '\nReview and answer the Android SDK license prompts.\n'
  "$manager" "--sdk_root=$sdk_root" --licenses
fi
image="system-images;android-35;google_apis;$abi"
printf '\nInstalling the emulator, platform tools, and Android system image…\n'
"$manager" "--sdk_root=$sdk_root" --install 'platform-tools' 'emulator' "$image"

# Avoid replacing an existing device or changing its data when setup is run again.
name='Android_API_35'
if ! "$avdmanager" list avd -c | grep -Fxq "$name"; then
  # Use a phone profile so the emulator renders at native phone resolution on high-density displays.
  printf 'no\n' | "$avdmanager" create avd --name "$name" --package "$image" --device pixel_7
fi
printf '\nSetup complete.\n'
