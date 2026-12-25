#!/bin/sh
# Saves a picture of the window the user clicks into the file given as the first argument. Escape takes nothing.
exec screencapture -iWo -t png "$1"
