#!/usr/bin/env bash
# Usage: scripts/build/ico.sh OUTPUT.ico PNG...
# Packs square PNG pictures (at most 256 pixels wide) into one Windows icon file. The format takes PNG data as it is, so no
# image tool beyond the shell is needed.
set -euo pipefail

# Writes a number as little-endian bytes: value, then the count of bytes.
le() {
  local value=$1 count=$2
  while ((count-- > 0)); do
    # The format string is the escape of one byte.
    printf "\\$(printf '%03o' "$((value & 255))")"
    value=$((value >> 8))
  done
}

# The width of a PNG: the four big-endian bytes at offset 16 of its header.
width() {
  local bytes
  read -r -a bytes <<<"$(od -An -tu1 -j16 -N4 "$1")"
  echo $(((bytes[0] << 24) + (bytes[1] << 16) + (bytes[2] << 8) + bytes[3]))
}

output=$1
shift
{
  # Header: reserved, type "icon", number of pictures.
  le 0 2
  le 1 2
  le $# 2
  # One directory entry per picture; the data follows the whole directory.
  offset=$((6 + 16 * $#))
  for png in "$@"; do
    size=$(($(wc -c <"$png")))
    side=$(width "$png")
    # A width of 256 is written as 0. Then: height, no palette, reserved, one plane, 32 bits, length and position of the data.
    le $((side % 256)) 1
    le $((side % 256)) 1
    le 0 2
    le 1 2
    le 32 2
    le "$size" 4
    le "$offset" 4
    offset=$((offset + size))
  done
  cat "$@"
} >"$output"
