; XML declares encoding and version before the element tree.
(XMLDecl "xml" @tag)
(XMLDecl ["version" "encoding" "standalone"] @attribute)
(XMLDecl [(VersionNum) (EncName) "yes" "no" "\"" "'"] @string)
(PI (PITarget) @tag)
(doctypedecl "DOCTYPE" @tag (Name) @constant)
[
  (STag (Name) @tag)
  (ETag (Name) @tag)
  (EmptyElemTag (Name) @tag)
  (Attribute (Name) @attribute)
  (PseudoAtt (Name) @attribute)
]
[(AttValue) (PseudoAttValue) (PubidLiteral) (SystemLiteral)] @string
[(EntityRef) (CharRef)] @keyword
(Comment) @comment
