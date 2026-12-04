; Keep emphasis styling and use the GitHub roles for link text and character escapes.
(code_span) @text.code.span
((emphasis) @emphasis (#set! highlight.allow-overlap))
((strong_emphasis) @emphasis.strong (#set! highlight.allow-overlap))
((link_label "[" @variable "]" @variable) @string (#set! highlight.allow-overlap))
(link_text) @string
(link_title) @string
(image_description) @string
[
  (backslash_escape)
  (entity_reference)
  (numeric_character_reference)
] @keyword
