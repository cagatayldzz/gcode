#!/bin/sh
# Fake emulator: marks that it was started and stays up.
touch "$0.started"
exec sleep 30
