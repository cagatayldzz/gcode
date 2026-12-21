-- Chooses one item of the Device menu of the Simulator application, which has no command line for the hardware buttons.
-- The item's name is the one argument. The application is started out of sight when it is not running yet.
on run argv
  set itemName to item 1 of argv
  if application "Simulator" is not running then
    do shell script "open -g -j -a Simulator"
    delay 2
  end if
  tell application "System Events"
    tell process "Simulator"
      click menu item itemName of menu 1 of menu bar item "Device" of menu bar 1
    end tell
  end tell
end run
