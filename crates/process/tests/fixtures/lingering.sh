#!/bin/sh
# Ends at once, leaving a helper behind that holds the output pipes open.
sleep 8 &
echo hi
