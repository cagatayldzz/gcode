; Selectors and known values use blue, while authored names such as custom properties use orange.
(comment) @comment
(charset_statement (string_value) @variable)
(escape_sequence) @keyword
(string_value) @string
((property_name) @constructor (#match? @constructor "^--"))
((plain_value) @constructor (#match? @constructor "^--"))
(keyframes_name) @constructor
(keyframe_block [(to) (from)] @constant)
(pseudo_class_selector ":" @constant (class_name) @constant)
(pseudo_element_selector "::" @constant (tag_name) @constant)
(class_selector "." @constant)
(id_selector "#" @constant)
[(class_name) (id_name) (namespace_name) (property_name) (attribute_name) (function_name)
 (color_value) (integer_value) (float_value) (grid_value)] @constant
(tag_name) @tag
(unit) @keyword
((plain_value) @constant
 (#any-of? @constant "auto" "auto-fill" "auto-fit" "block" "bold" "center" "color" "currentColor"
  "dark" "ease" "ease-in" "ease-in-out" "ease-out" "fixed" "flex" "grid" "inherit" "initial"
  "inline" "inline-block" "none" "normal" "relative" "right" "sans-serif" "serif" "solid"
  "static" "system-ui" "transparent" "unset"))
(attribute_selector (plain_value) @string)
[(at_keyword) (important) "@charset" "@import" "@namespace" "@media" "@supports" "@keyframes"
 "and" "or" "not" "only" ">" "~" "+" "-" "*" "=" "^=" "|=" "~=" "$=" "*="] @keyword
