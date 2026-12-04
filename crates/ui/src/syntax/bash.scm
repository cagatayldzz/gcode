; Assignments, expansions and command arguments have distinct shell roles.
(comment) @comment
(function_definition name: (word) @function)
((command_name) @constant
 (#any-of? @constant "alias" "cd" "command" "echo" "exit" "printf" "read" "set" "shift" "source" "test" "trap" "type" "umask"))
((command_name) @keyword (#any-of? @keyword "break" "continue" "return"))
(command_name) @constructor
(command name: (command_name (word) @_exit) argument: (number) @constant
 (#eq? @_exit "exit"))
((command argument: (word) @constant) (#match? @constant "^--?[a-zA-Z]"))
(command argument: [(word) (number)] @string)
(c_style_for_statement initializer: (variable_assignment value: (number) @constant))
(variable_assignment value: [(word) (number)] @string)
(array [(word) (number)] @string)
(declaration_command (word) @constant (#match? @constant "^-"))
[(string) (raw_string) (ansi_c_string) (heredoc_body)] @string
; In ordinary messages named variables use foreground; positional parameters stay blue.
((expansion "${" @constant (variable_name) @constant "}" @constant) @_positional
 (#match? @_positional "^\\$\\{[0-9@#?*!-]"))
(expansion ["${" "}"] @string (variable_name) @variable)
((simple_expansion) @constant (#match? @constant "^\\$[0-9@#?*!-]"))
(simple_expansion) @variable
(expansion [":-" ":=" ":?" ":+"] @keyword . (word) @variable)
(expansion (subscript name: (variable_name) @variable index: (word) @keyword))
(arithmetic_expansion (binary_expression left: (variable_name) @constructor right: (number) @constant))
(command_substitution ["$(" ")"] @string) @embedded
(process_substitution ["<(" ">(" ")"] @string)
(file_redirect destination: (word) @string)
(file_redirect descriptor: (file_descriptor) @keyword)
(file_redirect ">&" @keyword destination: (number) @keyword)
(test_command (binary_expression right: (number) @constant))
(case_item value: (word) @string ")" @keyword)
(case_item value: (extglob_pattern) @keyword ")" @keyword)
(heredoc_redirect "<<" @keyword)
(test_operator) @keyword
[
 "case" "do" "done" "elif" "else" "esac" "export" "fi" "for" "function" "if" "in"
 "select" "then" "unset" "until" "while" "declare" "local" "readonly" "typeset"
 "=" "||" ">" ">>" "<" "|" "!" "=~" "++" "--"
] @keyword
