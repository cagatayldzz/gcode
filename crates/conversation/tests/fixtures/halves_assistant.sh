# Stands in for an assistant that writes a line in two halves, then either ends with its last output or kills its relay.
read -r message
printf '{"type":'
sleep 0.5
printf '"first"}\n'
read -r message
echo '{"type":"last"}'
case "$message" in
  *kill*) kill -9 "$PPID" ;;
esac
