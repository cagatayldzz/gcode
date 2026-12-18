#!/bin/sh
# Stands in for a program a repository names: notes that it ran, and whether the stored login was visible to it.
# The note goes next to the script, under the name it was installed as. Input is passed through, as a filter must.
echo "token=${WS_GIT_PASSWORD:-none}" >> "$0.ran"
cat
