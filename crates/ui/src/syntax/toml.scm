; Even Better TOML uses the same property color for keys and table names.
[
  (bare_key)
  (quoted_key)
] @property

; Dates and times share the GitHub literal color with numbers and booleans.
[
  (integer)
  (float)
  (offset_date_time)
  (local_date_time)
  (local_date)
  (local_time)
] @number

(boolean) @boolean

; Basic string escapes use the GitHub keyword color. Quoted keys stay a single color.
(string (escape_sequence) @keyword)
(string) @string

; Directives use the default foreground, as do brackets and assignment punctuation.
((comment) @punctuation
  (#match? @punctuation "^#:"))
(comment) @comment
