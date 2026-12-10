-- Prints "x, y, width, height" of the first window of the process named @PROCESS@ (filled in by `bounds_script`).
tell application "System Events" to tell process "@PROCESS@"
  set {x, y} to position of window 1
  set {w, h} to size of window 1
  return (x as text) & ", " & (y as text) & ", " & (w as text) & ", " & (h as text)
end tell
