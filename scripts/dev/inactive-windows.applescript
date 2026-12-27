-- The window moves of measure-inactive.sh, on the process with the given id only, so that an installed copy of the app is
-- never touched. Needs the Accessibility permission for the terminal that runs it.
--   open PID PROFILE   opens the window of a profile from the Profiles menu
--   arrange PID        brings the app forward with its windows side by side, so that each shows
--   terminal PID       opens a terminal in every window
--   minimize PID       minimizes every window
--   restore PID        brings the windows back
--   count PID          prints how many windows there are
on run arguments
  set verb to item 1 of arguments
  set target to (item 2 of arguments) as integer
  tell application "System Events"
    set app_process to first process whose unix id is target
    if verb is "open" then
      set frontmost of app_process to true
      delay 0.5
      click menu item (item 3 of arguments) of menu 1 of menu bar item "Profiles" of menu bar 1 of app_process
    else if verb is "arrange" then
      set frontmost of app_process to true
      -- Offsets that keep a part of each window uncovered on a laptop display, at the smallest size a window takes.
      set places to {{0, 40}, {712, 40}, {356, 480}}
      set slot to 1
      repeat with app_window in windows of app_process
        set size of app_window to {800, 500}
        set position of app_window to item slot of places
        set slot to slot + 1
        if slot > (count places) then set slot to 1
      end repeat
    else if verb is "terminal" then
      set frontmost of app_process to true
      -- Each window gets one idle shell, the child process most windows have.
      repeat with app_window in windows of app_process
        perform action "AXRaise" of app_window
        delay 0.5
        -- A keystroke goes to whatever is in front, so nothing is typed unless that is the measured app.
        if frontmost of app_process then keystroke "t" using command down
        delay 1
      end repeat
    else if verb is "minimize" then
      repeat with app_window in windows of app_process
        set value of attribute "AXMinimized" of app_window to true
      end repeat
    else if verb is "restore" then
      repeat with app_window in windows of app_process
        set value of attribute "AXMinimized" of app_window to false
      end repeat
      set frontmost of app_process to true
    else if verb is "count" then
      return count of windows of app_process
    end if
  end tell
end run
