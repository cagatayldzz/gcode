"""Hold a file lock while running a command that should observe it as busy."""

import fcntl
import subprocess
import sys

with open(sys.argv[1], "ab") as lock:
  fcntl.flock(lock, fcntl.LOCK_EX)
  subprocess.run(sys.argv[2:], check=True)
