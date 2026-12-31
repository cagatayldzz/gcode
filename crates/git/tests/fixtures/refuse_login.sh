#!/bin/sh
# Stands in for the program that receives pushes on a server that turns the login down.
echo asked >> "$0.ran"
echo "fatal: Authentication failed for 'origin'" >&2
exit 1
