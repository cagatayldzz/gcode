#!/bin/sh
# Stands for a shell of the app that started a server: the server is one step below it.
python3 -m http.server 0 --bind 127.0.0.1 >/dev/null 2>&1 &
wait
