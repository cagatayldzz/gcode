# Prints each of the given programs that is found on the PATH, one a line.
for program in "$@"; do
  if command -v "$program" >/dev/null 2>&1; then
    printf '%s\n' "$program"
  fi
done
