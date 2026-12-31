#!/bin/sh
# Stands in for the user's shell in the screen capture, so no picture shows a user name, a machine name or a history.
# The app starts assistants through the user's shell (`-l -i -c …`); that command is run without any of the user's startup files.
if [ "$3" = "-c" ]; then
  shift 3
  exec /bin/zsh -f -c "$@"
fi
printf 'storefront %% '
exec cat
