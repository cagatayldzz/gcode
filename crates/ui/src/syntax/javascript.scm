; JavaScript uses the same color roles as TypeScript for runtime syntax.
(comment) @comment
(hash_bang_line) @comment
(meta_property "meta" @constant)
(template_substitution "${" @string "}" @string) @embedded
(template_substitution (call_expression arguments: (arguments ["(" ")"] @string)))
[(string) (template_string) (regex)] @string
(regex ["/"] @string)
(regex_flags) @keyword
(escape_sequence) @keyword
[(number) (true) (false) (null) (undefined) (this) (super)] @constant
(method_definition name: (property_identifier) @keyword (#eq? @keyword "constructor"))
[
  (function_declaration name: (identifier) @function)
  (function_expression name: (identifier) @function)
  (generator_function_declaration name: (identifier) @function)
  (generator_function name: (identifier) @function)
  (method_definition name: [(property_identifier) (private_property_identifier)] @function)
  (call_expression function: (identifier) @function)
  (call_expression function: (member_expression property: (property_identifier) @function))
  (new_expression constructor: (identifier) @function)
  (new_expression constructor: (member_expression property: (property_identifier) @function))
  (variable_declarator name: (identifier) @function value: [(arrow_function) (function_expression)])
  (pair key: (property_identifier) @function value: [(arrow_function) (function_expression)])
]
[
  (class_declaration name: (identifier) @constructor)
  (class name: (identifier) @constructor)
  (field_definition property: [(property_identifier) (private_property_identifier)] @constructor)
  (formal_parameters (identifier) @constructor)
  (formal_parameters (assignment_pattern left: (identifier) @constructor))
  (formal_parameters (object_pattern (shorthand_property_identifier_pattern) @constructor))
  (formal_parameters (rest_pattern (identifier) @constructor))
  (arrow_function parameter: (identifier) @constructor)
]
(lexical_declaration kind: "const" (variable_declarator name: (identifier) @constant))
(lexical_declaration kind: "const" (variable_declarator name: (array_pattern (identifier) @constant)))
(lexical_declaration kind: "const" (variable_declarator name: (object_pattern (shorthand_property_identifier_pattern) @constant)))
((identifier) @constant
 (#match? @constant "^[A-Z][A-Z0-9]*(_[A-Z0-9]+)+$|^[A-Z]{2,}$|^(Array|BigInt|Boolean|Date|Infinity|JSON|Map|Math|NaN|Number|Object|Promise|Reflect|RegExp|Set|String|Symbol|WeakMap|WeakSet)$"))
((member_expression property: (property_identifier) @constant) (#any-of? @constant "length" "prototype"))
(ternary_expression ":" @keyword)
[
  "=" "=>" "..." "+" "-" "*" "/" "%" "**" "++" "--" "+=" "-=" "*=" "/=" "%=" "**="
  "!" "~" "&" "|" "^" "&&" "||" "??" "&=" "|=" "^=" "&&=" "||=" "??="
  "==" "!=" "===" "!==" "<" ">" "<=" ">=" "<<" ">>" ">>>" "<<=" ">>=" ">>>=" "?"
  "as" "async" "await" "break" "case" "catch" "class" "const" "continue" "debugger"
  "default" "delete" "do" "else" "export" "extends" "finally" "for" "from" "function"
  "get" "if" "import" "in" "instanceof" "let" "new" "of" "return" "set" "static" "switch"
  "throw" "try" "typeof" "var" "void" "while" "with" "yield"
] @keyword
