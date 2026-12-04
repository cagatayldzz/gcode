; Resolve keys before the general scalar patterns, including quoted and flow keys.
[
  (block_mapping_pair key: (flow_node [(double_quote_scalar) (single_quote_scalar) (plain_scalar)] @tag))
  (flow_pair key: (flow_node [(double_quote_scalar) (single_quote_scalar) (plain_scalar)] @tag))
]
(escape_sequence) @keyword
(block_scalar [">" "|"] @keyword)
["*" "&"] @keyword
[(tag) (directive_name)] @keyword
[(boolean_scalar) (null_scalar) (integer_scalar) (float_scalar) (timestamp_scalar) (yaml_version) "---" "..."] @constant
[(double_quote_scalar) (single_quote_scalar) (block_scalar) (string_scalar)] @string
(comment) @comment
