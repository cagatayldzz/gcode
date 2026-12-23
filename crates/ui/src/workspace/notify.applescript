-- Shows a system notification. Arguments: the message, then the title.
on run argv
  display notification (item 1 of argv) with title (item 2 of argv)
end run
