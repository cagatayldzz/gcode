# Writes to both channels, prints its first argument, its directory and one variable, and exits with the code in its second argument.
echo "out:$1"
echo "err:$1" >&2
echo "dir:$(pwd -P)"
echo "env:$PROCESS_FIXTURE"
exit "${2:-0}"
