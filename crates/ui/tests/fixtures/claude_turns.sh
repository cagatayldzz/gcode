#!/bin/sh
# Stands in for an assistant whose turns end as the message asks, so that a test can steer them through files in the folder.

# One finished turn: `false` for success, `true` for an error.
result() {
  printf '%s\n' "{\"type\":\"result\",\"duration_ms\":5,\"is_error\":$1,\"result\":\"Usage limit reached\"}"
}

# One block of the reply.
reply() {
  printf '%s\n' "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"$1\"}]}}"
}

# Waits until the test creates the file.
await() {
  while [ ! -f "$1" ]; do sleep 0.05; done
}

while read -r line; do
  case "$line" in
    # An interrupted turn that reports success, so that the app cannot rely on an error to tell it was stopped.
    *'"subtype":"interrupt"'*) result false ;;
    # Asked to by a file in the folder, it stops reading but stays alive, so that the next write to it fails.
    *'"subtype":"initialize"'*)
      if [ -f deafen ]; then
        exec 0<&-
        touch deaf
        sleep 5
      fi
      ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" >> received
      case "$line" in
        # Runs until it is stopped.
        *holdon*) ;;
        *refuse*) await go; result true ;;
        *gated*) await go; result false ;;
        *longreply*)
          text=""
          for number in $(seq 1 60); do text="${text}paragraph $number\\n\\n"; done
          reply "$text"
          await go
          reply "$text the end"
          result false
          ;;
        *) result false ;;
      esac
      ;;
  esac
done
