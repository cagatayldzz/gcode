-- Runs one command on the Spotify app, then reports what it is doing.
-- Arguments: the command and, for some commands, its value.
-- Prints "closed", or the fields below joined with the unit separator (ASCII 31):
-- state, title, artist, album, duration in ms, position in s, volume, shuffling, repeating, track URI.
on run argv
  set command to item 1 of argv

  -- Asking for the state must never start Spotify; only the commands that play or open something do.
  if command is not "open" and command is not "play-link" then
    if application "Spotify" is not running then return "closed"
  end if

  tell application "Spotify"
    if command is "open" then
      launch
    else if command is "play-pause" then
      playpause
    else if command is "next" then
      next track
    else if command is "previous" then
      previous track
    else if command is "shuffle" then
      set shuffling to not shuffling
    else if command is "repeat" then
      set repeating to not repeating
    else if command is "volume" then
      set sound volume to ((item 2 of argv) as integer)
    else if command is "play-link" then
      play track (item 2 of argv)
    end if

    -- Spotify applies a command after it returns, so the state is read a moment later.
    if command is not "status" then delay 0.3

    set stateName to player state as text
    set title to ""
    set artistName to ""
    set albumName to ""
    set lengthMs to 0
    set elapsed to 0
    set link to ""
    -- There is no current track when nothing was played yet.
    try
      set title to name of current track
      set artistName to artist of current track
      set albumName to album of current track
      set lengthMs to duration of current track
      set link to spotify url of current track
      -- A whole number, because a fraction would be written with the decimal mark of the user's region.
      set elapsed to (round (player position) rounding down)
    end try
    set fields to {stateName, title, artistName, albumName, lengthMs, elapsed, sound volume, shuffling, repeating, link}
  end tell

  set AppleScript's text item delimiters to (character id 31)
  return fields as text
end run
