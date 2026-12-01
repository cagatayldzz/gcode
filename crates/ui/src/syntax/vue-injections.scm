; Match the start tag and raw content even if a diff hunk omits the closing tag.
((start_tag
    (attribute
      (attribute_name) @_lang
      [(quoted_attribute_value (attribute_value) @injection.language)
       (attribute_value) @injection.language]))
 . (raw_text) @injection.content
 (#eq? @_lang "lang"))

((start_tag (tag_name) @_name) @_tag
 . (raw_text) @injection.content
 (#match? @_name "(?i)^script$")
 (#not-match? @_tag "\\s+lang\\s*=")
 (#set! injection.language "javascript"))

((start_tag (tag_name) @_name) @_tag
 . (raw_text) @injection.content
 (#match? @_name "(?i)^style$")
 (#not-match? @_tag "\\s+lang\\s*=")
 (#set! injection.language "css"))
