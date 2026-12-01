; Map shader declarations, attributes, and expressions to the editor syntax palette.

[(line_comment) (block_comment)] @comment

[
  "fn" "struct" "type" "var" "let" "override" "enable"
  "if" "else" "switch" "case" "default" "loop" "for" "while"
  "continuing" "break" "continue" "discard" "fallthrough" "return"
] @keyword

[(address_space) (access_mode)] @keyword
[(int_literal) (float_literal)] @number
(bool_literal) @boolean

(attribute "@" @attribute (identifier) @attribute)

(struct_declaration name: (identifier) @type)
(type_alias_declaration . (identifier) @type)
(type_declaration (identifier) @type)
[
  "bool" "i32" "u32" "f32" "f16" "vec2" "vec3" "vec4"
  "mat2x2" "mat2x3" "mat2x4" "mat3x2" "mat3x3" "mat3x4" "mat4x2" "mat4x3" "mat4x4"
  "array" "ptr" "sampler" "sampler_comparison"
  "texture_1d" "texture_2d" "texture_2d_array" "texture_3d" "texture_cube" "texture_cube_array"
  "texture_depth_2d" "texture_depth_2d_array" "texture_depth_cube" "texture_depth_cube_array"
  "texture_depth_multisampled_2d" "texture_multisampled_2d"
  "texture_storage_1d" "texture_storage_2d" "texture_storage_2d_array" "texture_storage_3d"
] @type

(function_declaration name: (identifier) @function)
(type_constructor_or_function_call_expression (type_declaration (identifier) @function))

["+" "-" "*" "/" "%" "=" "==" "!=" "&" "|" "^" "&&" "||" "!" "~" "<<" ">>"] @operator
