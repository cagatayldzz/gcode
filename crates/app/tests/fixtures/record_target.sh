#!/bin/bash
# Stands in for the cleanup script: leaves a mark in the folder it is given.
set -euo pipefail
touch "$1/cleaned"
