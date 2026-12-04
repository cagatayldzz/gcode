; Match the GitHub editor palette using the TSX grammar's syntactic roles.
; Bare references, member access, object keys and regular brackets use editor foreground.

; JSX tag names include custom components, dotted components and namespaced tags.
[
  (jsx_opening_element name: (_) @tag)
  (jsx_closing_element name: (_) @tag)
  (jsx_self_closing_element name: (_) @tag)
]
(jsx_opening_element ["<" ">"] @punctuation)
(jsx_closing_element ["</" ">"] @punctuation)
(jsx_self_closing_element ["<" "/>"] @punctuation)
(jsx_attribute . [(property_identifier) (jsx_namespace_name)] @attribute)
(jsx_attribute "=" @keyword)
(jsx_expression ["{" "}"] @keyword)
(html_character_reference) @keyword

