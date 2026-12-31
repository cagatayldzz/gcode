#!/bin/sh
# Stands in for an assistant whose turns end as the message asks, so that a test can steer them through the message and through files
# in the folder. Each message it is given is noted, whole in `received` and its text alone in `sent.log`:
# `long` answers with a tall reply, `snippet` with a code block, `longreply` with a taller one that goes on once `go` is there, `fail` ends in an error, `refuse`
# and `gated` wait for `go` and then fail or complete, `describe` runs a command that says what it is for,
# `listgroups` names two groups of issues, `nearlimit` reports an account close to its 5-hour limit and runs until stopped,
# `slowwrite` runs a command that writes `slow.txt` and lasts until `go` is there, `quick` runs one that changes nothing,
# `behind` leaves a command running after its turn and, once `go` is there, begins a turn by itself that ends once `done` is there, `change` writes `notes.txt`, `permit` asks to run a command and notes the answer, `hold` and `holdon` run until stopped, `deaf` stops reading, and anything else
# completes after a short wait, which leaves the test time to queue a message or to scroll. Asked for a title, it notes that in
# `titles.log` and answers one.

# A run that only asks for a title of the conversation: it is noted and answered.
case "$*" in
  *"Write a title"*)
    echo title >> titles.log
    echo 'Named by the assistant'
    exit 0
    ;;
esac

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

# The first paragraphs of a reply, as many as asked for.
paragraphs() {
  text=""
  for number in $(seq 1 "$1"); do text="${text}paragraph $number\\n\\n"; done
}

while read -r line; do
  case "$line" in
    # An interrupted turn that reports success, so that the app cannot rely on an error to tell it was stopped.
    *'"subtype":"interrupt"'*) result false ;;
    *'"subtype":"initialize"'*)
      # One per conversation process; the program is also run once to name the conversation.
      echo started >> starts.log
      # The process, so that a test can tell whether it is still there.
      echo $$ >> pids.log
      # Asked to by a file in the folder, it stops reading but stays alive, so that the next write to it fails.
      if [ -f deafen ]; then
        exec 0<&-
        touch deaf
        sleep 5
      fi
      ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" >> received
      printf '%s\n' "$line" | sed 's/.*"content":"\([^"]*\)".*/\1/' >> sent.log
      echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
      case "$line" in
        # A run that groups issues: it names two groups.
        *listgroups*)
          reply 'Title: Group the issues\n\nIssue group: #2, #3 — Fix two\nIssue group: #5 — Fix the gated five'
          result false
          ;;
        *longreply*)
          paragraphs 60
          reply "$text"
          await go
          reply "$text the end"
          result false
          ;;
        *long*)
          paragraphs 30
          reply "$text"
          result false
          ;;
        *snippet*)
          reply 'run this:\n\n```bash\nenv | grep TOKEN\n```'
          result false
          ;;
        # Reports a nearly used up account and then runs until it is stopped.
        *nearlimit*) echo '{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.94}}}}' ;;
        # Runs until it is stopped.
        *hold*) ;;
        *refuse*) await go; result true ;;
        *behind*)
          echo '{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b1","description":"Build the release","start_time":1000}]}'
          reply 'started'
          result false
          await go
          echo '{"type":"system","subtype":"background_tasks_changed","tasks":[]}'
          echo '{"type":"system","subtype":"init","session_id":"s1","model":"m1"}'
          await done
          reply 'the build is uploaded'
          result false
          ;;
        *describe*)
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls","description":"Look around"}}]}}'
          await go
          result false
          ;;
        *gated*) await go; result false ;;
        *deaf*)
          # Nothing more can be written to it from here on, as with an assistant that hung up.
          exec 0<&-
          touch deaf
          sleep 20
          ;;
        *fail*) sleep 1; result true ;;
        *permit*)
          echo '{"type":"control_request","request_id":"ask1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"make"}}}'
          # The turn goes on only with the answer, which is noted as it came.
          read -r answer
          printf '%s\n' "$answer" >> answers
          result false
          ;;
        *script*)
          # A command changes the file, so that no writing tool names it. Like a real one, it takes a moment to start, by which time
          # the folder has been looked at.
          sleep 1
          printf 'after\nmore\n' > notes.txt
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"s1","name":"Bash","input":{"command":"./edit"}}]}}'
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","content":"ok"}]}}'
          sleep 1
          reply 'done'
          result false
          ;;
        *rebuild*)
          # One command leaves a file out and writes many others, and the next one puts that file back as it was.
          sleep 1
          rm kept.txt
          i=10
          while [ "$i" -lt 50 ]; do echo line > "made-$i.txt"; i=$((i + 1)); done
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"r1","name":"Bash","input":{"command":"./clean"}}]}}'
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"r1","content":"ok"}]}}'
          sleep 1
          echo kept > kept.txt
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"r2","name":"Bash","input":{"command":"./write"}}]}}'
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"r2","content":"ok"}]}}'
          sleep 1
          reply 'done'
          result false
          ;;
        # A command that has written its file and is still running until `go` is there.
        *slowwrite*)
          sleep 1
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"l1","name":"Bash","input":{"command":"./slow"}}]}}'
          echo slow > slow.txt
          await go
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"l1","content":"ok"}]}}'
          reply 'done'
          result false
          ;;
        # A command that changes nothing.
        *quick*)
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"q1","name":"Bash","input":{"command":"ls"}}]}}'
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"q1","content":"ok"}]}}'
          reply 'looked around'
          result false
          ;;
        *change*)
          echo after > notes.txt
          echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"w1","name":"Write","input":{"file_path":"notes.txt"}}]}}'
          echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"w1","content":"written"}]}}'
          result false
          ;;
        *)
          sleep 1
          reply 'done\n\nand more\n\nand more'
          result false
          ;;
      esac
      ;;
  esac
done
