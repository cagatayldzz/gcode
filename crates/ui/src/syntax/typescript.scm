; Keep the template's delimiters in its string color and resolve nested expressions independently.
(template_substitution "${" @string "}" @string) @embedded
[
  (string)
  (template_string)
  (regex)
] @string
(escape_sequence) @keyword
(regex ["/"] @string)
(regex_flags) @keyword
(template_substitution (member_expression "." @string))
(template_substitution (call_expression function: (member_expression "." @string)))
(template_substitution (call_expression arguments: (arguments ["(" ")"] @string)))
(comment) @comment
[(number) (true) (false) (null) (undefined) (this) (super) (this_type) (predefined_type)] @constant

; Constructor declarations, predicates and index signatures have explicit syntactic roles.
((method_definition name: (property_identifier) @keyword) (#eq? @keyword "constructor"))
(index_signature name: (identifier) @constructor ":" @keyword)
(type_predicate_annotation ":" @keyword)
(asserts_annotation ":" @keyword)
(asserts "asserts" @keyword)
(asserts (identifier) @constructor)
(type_predicate name: (identifier) @constructor "is" @keyword)

; Labels are entity names, and a namespace wildcard is an import operand.
(statement_identifier) @constructor
(namespace_import "*" @constant)

; Calls and declarations use the function color including methods and arrow-valued bindings.
[
  (function_declaration name: (identifier) @function)
  (function_expression name: (identifier) @function)
  (generator_function_declaration name: (identifier) @function)
  (generator_function name: (identifier) @function)
  (method_definition name: [(property_identifier) (private_property_identifier)] @function)
  (method_signature name: (property_identifier) @function)
  (abstract_method_signature name: (property_identifier) @function)
  (required_parameter pattern: (identifier) @function type: (type_annotation (function_type)))
  (optional_parameter pattern: (identifier) @function type: (type_annotation (function_type)))
  (property_signature name: (property_identifier) @function type: (type_annotation (function_type)))
  (call_expression function: (identifier) @function)
  (new_expression constructor: (identifier) @function)
  (new_expression constructor: (member_expression property: (property_identifier) @function))
  (call_expression function: (member_expression property: (property_identifier) @function))
  (optional_chain) @punctuation
  (variable_declarator name: (identifier) @function value: [(arrow_function) (function_expression)])
  (pair key: (property_identifier) @function value: [(arrow_function) (function_expression)])
]

; Type names and parameter declarations share the theme's entity-name color.
(type_identifier) @constructor
; Default exports inherit the entity color for an empty parameter list and qualified return type.
(export_statement "default" declaration: (function_declaration
  parameters: (formal_parameters . "(" ")" .) @constructor))
(export_statement "default" declaration: (function_declaration
  return_type: (type_annotation (nested_type_identifier "." @constructor))))

; VS Code recognizes React's built-in HTML attribute types in qualified references.
((nested_type_identifier name: (type_identifier) @constant)
 (#match? @constant "^[A-Z][A-Za-z]*HTMLAttributes$"))
(nested_type_identifier module: [(identifier) (nested_identifier)] @constructor)
(enum_declaration name: (identifier) @constructor)
(public_field_definition name: [(property_identifier) (private_property_identifier)] @constructor)
(property_signature name: (property_identifier) @constructor)
(required_parameter (identifier) @constructor)
(optional_parameter (identifier) @constructor)
(arrow_function parameter: (identifier) @constructor)
[
  (required_parameter pattern: (object_pattern (shorthand_property_identifier_pattern) @constructor))
  (optional_parameter pattern: (object_pattern (shorthand_property_identifier_pattern) @constructor))
  (required_parameter pattern: (object_pattern (object_assignment_pattern left: (shorthand_property_identifier_pattern) @constructor)))
  (required_parameter pattern: (object_pattern (rest_pattern (identifier) @constructor)))
  (required_parameter pattern: (rest_pattern (identifier) @constructor))
]
(lexical_declaration kind: "const" (variable_declarator name: (identifier) @constant))
(lexical_declaration kind: "const" (variable_declarator name: (array_pattern (identifier) @constant)))
(lexical_declaration kind: "const" (variable_declarator name: (object_pattern (shorthand_property_identifier_pattern) @constant)))
; Tree-sitter stores a for-of binding directly on the loop rather than in a declarator.
(for_in_statement kind: "const" left: (identifier) @constant)
(for_in_statement kind: "const" left: (array_pattern (identifier) @constant))
(for_in_statement kind: "const" left: (object_pattern (shorthand_property_identifier_pattern) @constant))
(enum_assignment name: (property_identifier) @constant)
(enum_body name: (property_identifier) @constant)

; Conventional constants and standard support symbols have the same blue as literals.
((identifier) @constant
 (#match? @constant "^[A-Z][A-Z0-9]*(_[A-Z0-9]+)+$|^[A-Z]{2,}$|^(Array|BigInt|Boolean|Date|Infinity|JSON|Map|Math|NaN|Number|Object|Promise|Reflect|RegExp|Set|String|Symbol|WeakMap|WeakSet)$"))
((member_expression property: (property_identifier) @constant)
 (#any-of? @constant "length" "prototype"))

; Operators and type separators are red, while JSX and generic angle brackets are foreground.
[
  "=" "=>" "..." "+" "-" "*" "/" "%" "**" "++" "--" "+=" "-=" "*=" "/=" "%=" "**="
  "!" "~" "&" "|" "^" "&&" "||" "??" "&=" "|=" "^=" "&&=" "||=" "??="
  "==" "!=" "===" "!==" "<" ">" "<=" ">=" "<<" ">>" ">>>" "<<=" ">>=" ">>>="
  "?"
] @keyword
(ternary_expression ":" @keyword)
(type_annotation ":" @keyword)
(opting_type_annotation "?:" @keyword)
(adding_type_annotation "+?:" @keyword)
(omitting_type_annotation "-?:" @keyword)
(conditional_type ":" @keyword)
(type_arguments ["<" ">"] @punctuation)
(type_parameters ["<" ">"] @punctuation)

; Contextual tokens such as JSX's type attribute receive their own capture above.
[
  "abstract" "as" "async" "await" "break" "case" "catch" "class" "const" "continue"
  "debugger" "declare" "default" "delete" "do" "else" "enum" "export" "extends"
  "finally" "for" "from" "function" "get" "if" "implements" "import" "in" "infer"
  "instanceof" "interface" "keyof" "let" "module" "namespace" "new" "of" "override"
  "private" "protected" "public" "readonly" "return" "satisfies" "set" "static"
  "switch" "throw" "try" "type" "typeof" "var" "void" "while" "with" "yield"
] @keyword
