; The grammar uses one node for both quoted and unquoted literals.
((literal) @string
  (#match? @string "^(?i:(?:[benx]|u&)?')|^[\"$]"))

; Color each part of a qualified column separately so the dot stays punctuation.
(field
  (object_reference
    name: (identifier) @constant)
  name: (identifier) @constant)
