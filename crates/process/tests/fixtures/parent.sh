# Starts a helper that outlives the shell unless the whole group is stopped, records its id in the file named by the first argument, and waits.
sleep 30 &
echo $! > "$1"
wait
