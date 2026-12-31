# QuakeC diagnostics

Prefix: `QCD` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

The catalogue of errors and warnings for vanilla QuakeC, with the codes the compiler, the
editor, the language server and the command line all report (`qc-diag`, P2-05). Each error
id's `qcc` can raise is listed with its message, quoted from `qcc/pr_lex.c`, `qcc/pr_comp.c`,
`qcc/qcc.c` and `qcc/cmdlib.c` in
[id-Software/Quake-Tools](https://github.com/id-Software/Quake-Tools) at commit
`c0d1b91c74eb654365ac7755bc837e497caaca73`, and the rule in [`language.md`](language.md) that
raises it. id's `qcc` has no warnings (QC-24.1); the errors this compiler adds for QC-27 and
every warning are this project's own.

To be implemented by `qc-diag` and every crate that reports a diagnostic. Until code cites
them, the statements are in [`coverage-baseline.tsv`](coverage-baseline.tsv).

## QCD-1 Codes

**Source:** this project; id's message format from `qcc/pr_lex.c`, `PR_ParseError`
(id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`).

### Behaviour

- **QCD-1.1** A code is `E` (error) or `W` (warning) and four digits. The first two digits
  are the group: `01` lexical, `02` declarations and types, `03` expressions and statements,
  `04` project, limits and fatal errors, `05` errors this compiler adds where id's `qcc` has
  undefined behaviour (QC-27). Warnings use the same groups.
- **QCD-1.2** A code is never reused for a different diagnostic. A diagnostic that no longer
  applies is withdrawn with its statement, and its code stays unassigned.
- **QCD-1.3** Every diagnostic has a primary span: the token the rule names, or, for errors
  id's `qcc` raises at its lookahead token, the construct the rule is about. id's own report
  is `<file>:<line>:<message>` with the line of QC-1.5; the vanilla profile's differential
  tests compare messages and codes, not lines.
- **QCD-1.4** For the errors id's `qcc` raises, the message is id's text, with `%s` and `%i`
  filled in as id does. The parser keeps going after an error with recovery of its own
  (LANG-2); the error limit and stop-at-first-file of QC-24 are id's behaviour, not
  requirements on this compiler.
- **QCD-1.5** **Withdrawn** 2026-11-09 (P3-40, #763): it allowed two diagnostics with one code
  and one span only for FTEF-21.6's warning, but FTEQCC gives a directive's two different
  warnings at one place (ADR-0022). Replaced by QCD-1.6.
- **QCD-1.6** The lexer, the preprocessor and the parser report a diagnostic once: no two of the
  diagnostics they give for one input have the same code and the same span, under any profile. A
  rule broken at one place is one report there, as id's `qcc` and FTEQCC, which stop at their first
  error, report it once (P2-144's double E0101 was a breach). The exceptions are FTEQCC's own,
  decided in ADR-0022: There are two kinds:
  - `W0227` (FTEF-21.6): a warning for each binary operator in the operand of a `!` or `~`, given at
    the token after the operator's right operand. In `x = ~a - ~b - c;` both `-` end at the `;`, and
    FTEQCC prints the warning twice.
  - A directive's further warning of one code at a span it has warned at in the same run, with
    another text. Examples are the second `W0115` of an `#append` that defines the macro anew
    (FTEF-14.58) and a pragma's `W0113` for each further NAME (FTEF-12.11).

  A repeat with the same text is still one report.

## QCD-2 Lexical errors

**Source:** `qcc/pr_lex.c`, `PR_LexString`, `PR_LexVector`, `PR_LexPunctuation`,
`PR_FindMacro`, `PR_LexGrab` (id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`).

### Behaviour

- **QCD-2.1** `E0101` "EOF inside quote": the file ends inside a string literal (QC-6.3).
- **QCD-2.2** `E0102` "newline inside quote": a line break inside a string literal (QC-6.3).
- **QCD-2.3** `E0103` "Unknown escape char": a backslash followed by anything but `n` or `"`
  (QC-6.2).
- **QCD-2.4** `E0104` "Bad vector": a vector literal's third component is not followed by
  `'` (QC-5.2).
- **QCD-2.5** `E0105` "Unknown punctuation": a byte that starts no token (QC-7.2).
- **QCD-2.6** `E0106` "Unknown frame macro $NAME": a `$` word that is neither a known command
  nor a frame defined earlier in the file (QC-8.5, QC-8.8).
- **QCD-2.7** `E0107` "hanging $": `$` with no word after it on its line (QC-8.1).
- **QCD-2.8** `E0119` "Name for frame macro NAME is too long": under an FTEQCC profile, a new
  frame name of 64 bytes or more, at the name, FTEQCC's error of the same text
  (`dialect-fteqcc.md`, FTEF-18.29).
- **QCD-2.9** `E0123` "Invalid UTF-8 code sequence before WORD. Lead byte was 0xNN", or "Invalid
  UTF-8 code sequence at end of line. Lead byte was 0xNN": under an FTEQCC profile, a byte that
  starts no UTF-8 sequence in a name, at the name, FTEQCC's error of the same text
  (`dialect-fteqcc.md`, FTEF-13.16).
- **QCD-2.10** `E0124` "bad suffix on number TEXT": under an FTEQCC profile, a letter, a digit, `_`
  or a byte of 0x80 or more right after a number, at the number, FTEQCC's error of the same text
  (`dialect-fteqcc.md`, FTEF-13.17).

## QCD-3 Declaration and type errors

**Source:** `qcc/pr_lex.c`, `PR_ParseName`, `PR_ParseType`, `PR_Expect`; `qcc/pr_comp.c`,
`PR_ParseDefs`, `PR_GetDef`, `PR_ParseImmediateStatements`, `PR_ParseState`
(id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`).

### Behaviour

- **QCD-3.1** `E0201` "not a name": a name was required (QC-3, QC-14.2, QC-4.5).
- **QCD-3.2** `E0202` "name too long": a name of 63 bytes or more, `LIMIT_QCC_MAX_NAME - 1`
  (QC-3.3).
- **QCD-3.3** `E0203` "\"TOKEN\" is not a type": a type was required (QC-10, QC-10.4).
- **QCD-3.4** `E0204` "expected X, found Y": the parser required the token X (QC-11.2,
  QC-14.6, QC-14.7, QC-4.2); under an FTEQCC profile also "expected ;, found [" (or `)` or `]`)
  for an index of what is no array, where FTEQCC's parser stops (FTEF-31.2).
- **QCD-3.5** `E0205` "Type mismatch on redeclaration of NAME": a name redeclared with
  another type (QC-11.5, QC-12.3, QC-13.6).
- **QCD-3.6** `E0206` "NAME redeclared": a definition initialised twice (QC-11.5).
- **QCD-3.7** `E0207` "wrong immediate type for NAME": an initialiser of the wrong type, or
  any initialiser for an entity, void or field (QC-11.3).
- **QCD-3.8** `E0208` "Fields and functions must be global": a `local` field or function
  (QC-11.9).
- **QCD-3.9** `E0209` "Bad builtin immediate": `#` not followed by an integral float literal
  (QC-13.3).
- **QCD-3.10** `E0210` "state frame must be a number": a state function's frame is not a float
  literal or frame macro reference (QC-13.6).
- **QCD-3.11** `E0211` "function NAME was not defined": reported after all files for each
  global function never defined (QC-11.8, QC-24.6).
- **QCD-3.12** `E0212` "Forwards State Cycle with backwards range": under an FTEQCC profile, a
  frame cycle whose two constant frames run against its `++` or `--`, FTEQCC's error of the
  same text (`dialect-fteqcc.md`, FTEF-18.43), over the two frames.
- **QCD-3.13** `E0213` "Cannot cast from TYPE to TYPE": under an FTEQCC profile, an initialiser
  or default value FTEQCC's implicit cast refuses, at the value (`dialect-fteqcc.md`, FTEF-19.31,
  FTEF-19.10).
- **QCD-3.14** `E0214` "initializer for 'NAME' is not constant": under an FTEQCC profile, a
  global or `static` initialised with a name that is no constant, at the name (FTEF-19.3).
- **QCD-3.15** `E0215` "Duplicate definition of NAME.": under an FTEQCC profile, a parameter
  given again, at its name (FTEF-19.1).
- **QCD-3.16** `E0216` "redeclaration of function body": under an FTEQCC profile, a body for a
  definition already initialised, at the name (FTEF-19.57).
- **QCD-3.17** `E0217` "Default value not a constant": under an FTEQCC profile, a default value
  that names no constant, at the value (FTEF-19.6).
- **QCD-3.18** `E0218` "Default value not initialized yet": under an FTEQCC profile, a default
  value naming a constant with no value yet, at the value (FTEF-19.6).
- **QCD-3.19** `E0219` "Cannot redeclare typedef NAME from TYPE to TYPE": under an FTEQCC
  profile, a typedef naming another type than the typedef of its name before it, at the name
  (FTEF-19.9).
- **QCD-3.20** `E0220` "Array sizes for redecleration of NAME do not match (A->B)": under an
  FTEQCC profile, a redeclaration of another array size, at the name; "(A -> B)" for a local
  (FTEF-19.8).
- **QCD-3.21** `E0221` "shared values may not be assigned an initial value": under an FTEQCC
  profile, a `shared` definition given a value, at the name (FTEF-19.11).
- **QCD-3.22** `E0222` "wrapper function does not wrap anything": under an FTEQCC profile, a
  `wrap` body for a function with none before it, at the name (FTEF-19.57).
- **QCD-3.23** `E0223` "Wrapper function \"NAME\" does not refer to its prior function": under
  an FTEQCC profile, a `wrap` body that does not use `prior`, at the name (FTEF-19.57).
- **QCD-3.24** `E0224` "bad combination of modifiers with typedef (defining NAME)": under an
  FTEQCC profile, a typedef with a storage qualifier, at its name (FTEF-19.9).
- **QCD-3.25** `E0225` "NAME is not a class": under an FTEQCC profile, `Scope::name` defined
  with a scope that is no class or struct, at the name (FTEF-19.15).
- **QCD-3.26** `E0226` "NAME is not part of class CLASS": under an FTEQCC profile,
  `Struct::name` defined with no definition of that name before it, at the name (FTEF-19.15).
- **QCD-3.27** `E0227` "Implicit type mismatch. Needed TYPE, got TYPE.": under an FTEQCC
  profile, an enum value or a state frame of a type that converts to no number, at the value
  (FTEF-19.10, FTEF-19.14).
- **QCD-3.28** `E0228` "enum - NAME is not a compile-time constant": under an FTEQCC profile, an
  enum value naming no constant with a value, at the name (FTEF-19.10).
- **QCD-3.29** `E0229` "values for enums of this type must be initialised": under an FTEQCC
  profile, an enum name with no value of a base type that is no number, at the name
  (FTEF-19.10).
- **QCD-3.30** `E0230` "accumulate applies only to functions, not NAME": under an FTEQCC
  profile, `accumulate` on what is no function, at the name (FTEF-19.16).
- **QCD-3.31** `E0231` "can't redefine non-static as static": under an FTEQCC profile, `static`
  on a name another file defined, at the name (FTEF-19.12).
- **QCD-3.32** `E0232` "_() intrinsic accepts only a string immediate": under an FTEQCC profile,
  a string initialised with `_()` of anything but one string literal, at the initialiser
  (FTEF-19.31).
- **QCD-3.33** `E0233` "initializer-string too long": under an FTEQCC profile, an 8-bit array
  initialised with a string of more bytes than its size, at the initialiser (FTEF-19.8).
- **QCD-3.34** `E0234` "TARGET not yet defined, cannot create NAME as an alias": under an FTEQCC
  profile, a definition whose attribute `alias(TARGET)` names no definition there, at the name
  (`dialect-fteqcc.md`, FTEF-21.9).
- **QCD-3.35** `E0235` "alias NAME may not be initialised": under an FTEQCC profile, a definition
  given the attribute `alias` and an initialiser, at the name (FTEF-21.9).
- **QCD-3.36** `E0236` "Automatic type conversions disabled. Needed TYPE, got TYPE.": under an
  FTEQCC profile with `typeexplicit` on, an enum value or a state frame not of the number type
  wanted, at the value (`dialect-fteqcc.md`, FTEF-22.3).
- **QCD-3.37** `E0237` "pointer<->string casts were disabled.": under an FTEQCC profile with
  `flag_undefwordsize` on, a string cast to a pointer, at the value (FTEF-22.4).
- **QCD-3.38** `E0238` "state type mismatch": under an FTEQCC profile, a frame of a cycle that
  `lax` left of a type that is no float, at the frame (FTEF-22.3).
- **QCD-3.39** `E0239` "extern is not supported with this target format": under an FTEQCC
  profile, an `extern` function when the output target is none of FTE's, at its definition
  (FTEF-22.5).
- **QCD-3.40** `E0240` "Parent class NAME was not yet defined": under an FTEQCC profile, a
  `class Name : Parent {` whose parent names no type, at the class's name, FTEQCC's error of the
  same text (`dialect-fteqcc.md`, FTEF-9.7). Under `-Fcaseinsens` the type is found in any case.
- **QCD-3.41** `E0241` "Parent type NAME is not a class/entity": under an FTEQCC profile, a
  `class Name : Parent {` whose parent is a type that is no class or entity, as a struct, an enum
  or `float` is, at the class's name (`dialect-fteqcc.md`, FTEF-9.7).
- **QCD-3.42** `E0242` "Parent class changed on redeclaration of NAME": under an FTEQCC profile,
  a class given its members again with another parent, at the class's name (`dialect-fteqcc.md`,
  FTEF-9.7).
- **QCD-3.43** `E0243` "struct NAME has no members": under an FTEQCC profile, a struct or union
  whose body has no member that is not `static`, at the `}` (`dialect-fteqcc.md`, FTEF-6.7).
- **QCD-3.44** `E0246` "struct NAME redeclared differently": under an FTEQCC profile, a struct
  given a body again, or whose name a sized type has, with other members (FTEF-6.10).
- **QCD-3.45** `E0247` "Parent type NAME was not yet defined": a struct whose parent names no
  type (FTEF-6.10).
- **QCD-3.46** `E0248` "Parent type NAME is not a struct": a struct whose parent is another
  kind of type (FTEF-6.10).
- **QCD-3.47** `E0249` "Redeclaration of struct with different parent type": a struct given a
  parent other than its earlier one (FTEF-6.10).
- **QCD-3.48** `E0250` "bitfields must be integer types" and "too many bits": a bitfield whose
  type is no `int`, `unsigned` or 64-bit integer, or whose width is above 64 (FTEF-6.9).
- **QCD-3.49** `E0251` "ENUM::NAME already declared": an enumerator of a named enum given again
  with another value (FTEF-19.36).
- **QCD-3.50** `E0253` "Declaration of class NAME within function": a class with a body in a
  function's body (FTEF-9.8).
- **QCD-3.51** `E0254` "Struct or union in class NAME": a class member whose type is a struct or
  union (FTEF-9.11).
- **QCD-3.52** `E0255` "type NAME not fully defined yet": a struct member whose type is the
  struct itself or one with no body so far (FTEF-6.10).
- **QCD-3.53** `E0257` "Can only initialise member functions": a class member given a value that
  is no function's, `static` or `const`, nor 0 (FTEF-9.10).
- **QCD-3.54** `E0258` "Accessor NAME cannot be based upon TYPE", "Accessor NAME basic type
  mismatch (TYPE, expected TYPE)" and "Type NAME cannot be redefined as an accessor": under an
  FTEQCC profile, an accessor whose base is none, a struct or a union, or another than its
  first, or whose name is another type's (`dialect-fteqcc.md`, FTEF-10.6).
- **QCD-3.55** `E0260` "Incompatible redeclaration of class NAME. MEMBER differs." and
  "Incompatible redeclaration of class NAME.": under an FTEQCC profile, a class given its body
  again with a member that differs in name, type or array size, or with another number of members,
  at the class's name (`dialect-fteqcc.md`, FTEF-9.13).
- **QCD-3.56** `E0262` "Value is not an integer constant": under an FTEQCC profile, a bitfield
  whose width is a literal with a fraction, a vector or a string (FTEF-6.9).
- **QCD-3.57** `E0350` "NAME defined as virtual in CLASS, but nonvirtual in PARENT": under an
  FTEQCC profile, a virtual member function a parent class has as a nonvirtual one (FTEF-9.15).
- **QCD-3.59** `E0354` "inherited structs must use designated initialisers": under an FTEQCC
  profile, a struct with a parent initialised by position (FTEF-19.47).
- **QCD-3.60** `E0355` "member U.M was already ininitialised": under an FTEQCC profile, a union
  given a second element (FTEF-19.47).
- **QCD-3.61** `E0356` "cannot cope with 0-sized arrays": under an FTEQCC profile, a struct
  member array of size 0 (FTEF-6.17).
- **QCD-3.62** Under an FTEQCC profile `E0201` is FTEQCC's text, "\"TOKEN\" - not a name" for the
  token found, or "unexpected EOF" at the end of the file (`qcc_pr_lex.c`, `QCC_PR_ParseName`:
  `if (pr_token_type == tt_eof) QCC_PR_ParseError (ERR_EOF, "unexpected EOF");` and `else if
  (strcmp(pr_token, "...")) QCC_PR_ParseError (ERR_NOTANAME, "\"%s%s%s\" - not a name",
  col_name, pr_token, col_none);`, the colours empty in the oracle's output): `x = ;` is
  "\";\" - not a name", `struct *p;` "\"*\" - not a name".
- **QCD-3.58** `E0351` "Multiple conflicting qualifiers on CLASS::TOKEN.": under an FTEQCC
  profile, a member function with more than one of `virtual`, `nonvirtual` and `static`
  (FTEF-9.16).

## QCD-4 Expression and statement errors

**Source:** `qcc/pr_comp.c`, `PR_ParseValue`, `PR_Term`, `PR_Expression`,
`PR_ParseFunctionCall` (id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`).

### Behaviour

- **QCD-4.1** `E0301` "Unknown value \"NAME\"": a name with no definition in scope (QC-12.5).
- **QCD-4.2** `E0302` "type mismatch for OP": no row of the operator table matches the
  operand types (QC-16.2, QC-16.4); `OP` is the operator's spelling. Under an FTEQCC profile
  "type mismatch for OP (A and B)", the operands' type names, when no opcode of the spelling
  takes them (FTEF-23.4), and "type mismatch for -" or "+" for a prefix `-` or `+` of a type it
  does not take (FTEF-30.4).
- **QCD-4.3** `E0303` "not a function": a call of something that is not a function
  (QC-18.8).
- **QCD-4.4** `E0304` "too many parameters": more arguments than a fixed parameter list
  (QC-18.8).
- **QCD-4.5** `E0305` "too few parameters": fewer arguments than a fixed parameter list
  (QC-18.8).
- **QCD-4.6** `E0306` "type mismatch on parm N": argument N, counting from 0, has the wrong
  type (QC-18.8).
- **QCD-4.8** **Withdrawn** (#84): it placed `E0308` at the label name of each `goto` with no
  label, replaced by QCD-4.81.
- **QCD-4.7** `E0307` "More than eight parameters": nine or more arguments to a variadic
  function (QC-18.2).
- **QCD-4.9** **Withdrawn** 2026-12-05 (L-107): it gave `E0309` only to a literal, where FTEQCC
  gives it to any next function that is no `void()`. Replaced by QCD-4.83.
- **QCD-4.10** `E0310` "Cannot use 'this' outside of an OO function": under an FTEQCC profile,
  `this` in a function that is no member function and has no definition of the name, at the
  name (FTEF-19.16).
- **QCD-4.11** `E0311` "Cannot use 'super' outside of an OO function": the same for `super`
  (FTEF-19.16).
- **QCD-4.12** `E0312` "class NAME has no super": under an FTEQCC profile, `super` in a member
  function of a class with no parent, at the name (FTEF-19.16).
- **QCD-4.13** `E0313` "NAME is not defined": under an FTEQCC profile, a name of a `using`
  statement that no definition has, at the name (FTEF-20.5).
- **QCD-4.14** `E0244` "function contains illegal breaks": under an FTEQCC profile, a `break`
  that no loop or `switch` holds (FTEF-21.19).
- **QCD-4.15** `E0245` "function contains illegal continues": a `continue` that no loop holds
  (FTEF-21.19).
- **QCD-4.16** `E0252` "multiple members found matching STRUCT.NAME": a member access that
  more than one member of the struct matches, in any case under `-Fcaseinsens` (FTEF-6.42).
- **QCD-4.17** `E0256` "not a function": a call of a name whose type is a value's (FTEF-19.40).
- **QCD-4.18** `E0259` "function contains illegal cases": under an FTEQCC profile, a `case` or
  `default` label that no `switch` holds (FTEF-21.19).
- **QCD-4.19** `E0261` "NAME is not a member of STRUCT": under an FTEQCC profile, a member access
  on a struct value that names no member of the struct or its parents (FTEF-6.42).
- **QCD-4.20** `E0314` "unsupported vector swizzle '.NAME'": under an FTEQCC profile, a member of
  a vector or a `.vector` field other than `x`, `y`, `z`, `r`, `g` and `b`, at the name
  (FTEF-24.2).
- **QCD-4.21** `E0315` "unsupported string method NAME": a member of a string other than
  `length`, at the name (FTEF-24.3).
- **QCD-4.22** `E0316` "not a constant": the `length` of a string that is no constant, at
  `length` (FTEF-24.3).
- **QCD-4.23** `E0317` "indirection in TYPE - not a struct or union": a member through a pointer
  to a type that is neither, at the member (FTEF-24.5).
- **QCD-4.24** `E0318` "NAME is not a field", on a class's value "NAME is not a field of class
  CLASS": an entity's member that names a definition that is no field, at the member
  (FTEF-24.1).
- **QCD-4.25** `E0319` "Unknown field \"NAME\" in class \"CLASS\"": under an FTEQCC profile, an
  entity's member in a body that no definition has, CLASS `entity` or the class of the base, at
  the member; not a fatal error (FTEF-24.6).
- **QCD-4.26** `E0320` "Opcode \"OP|NAME\" not valid for target. Consider the use of: #pragma
  target fte", "... #pragma target fte_6614" when only the newest FTE revision has it, and
  "Opcode \"OP|NAME\" is not supported." otherwise: under an FTEQCC profile, an opcode the target
  lacks and FTEQCC cannot emulate (FTEF-27.5), at the operator; not a fatal error.
- **QCD-4.27** `E0321` "strcmp function not defined: cannot emulate string<=>string": `<=>` of
  strings when the target lacks it and no `strcmp` is defined (FTEF-27.3); a fatal error.
- **QCD-4.28** `E0322`, with one of these texts:
  - "Assignment to post-inc result";
  - "postincrement: lhs is readonly";
  - "postdecrement: lhs is readonly";
  - "post increment operator not supported with this type";
  - "post increment operator on bitfield";
  - "not allowed to make assumptions about pointer sizes. sorry.".

  It is given under an FTEQCC profile for an assignment to a postfix `++` or `--`. It is also given
  for a postfix one of a read-only value, of a value of a type it does not step or a bitfield, or of
  a narrow pointer under `undefwordsize` (FTEF-29.1, FTEF-29.5). It is a fatal error.
- **QCD-4.29** `E0323` "Type mismatch on assignment. A OP B is not supported": a compound
  assignment with no opcode for its types (FTEF-29.2); a fatal error.
- **QCD-4.30** `E0324` "Implicit type mismatch on assignment to NAME. Needed A, got B.": a
  compound assignment's result the target cannot hold, not under `lax` (FTEF-29.4); a fatal
  error.
- **QCD-4.31** `E0325` "left operand must be an l-value (did you mean NAME[0]?)": a store to an
  array named bare (FTEF-29.3); not a fatal error.
- **QCD-4.32** `E0326` "void* maths was disabled.", "pointer* maths was disabled on this type.",
  "pointer sizes were marked as undefined." and "Making assumptions about pointer sizes was
  blocked.": pointer arithmetic under `undefwordsize` (FTEF-27.10); and "sizeof was disabled, use
  array.length instead." and "sizeof was disabled." (FTEF-30.8); not a fatal error.
- **QCD-4.33** `E0327` "incompatible pointer types": the difference of pointers of different
  types (FTEF-27.10); a fatal error.
- **QCD-4.34** `E0328` "Type mismatch: !TYPE" and "Type mismatch: ~TYPE": `!` or `~` of a type
  with no opcode for it (FTEF-30.1); a fatal error.
- **QCD-4.35** `E0329` "++ operator on read-only value", "-- operator on read-only value" and "++
  operator on unsupported type": a prefix `++` or `--` refused (FTEF-30.4); a fatal error.
- **QCD-4.36** `E0330` "Unable to dereference non-pointer type.", "attempt to dereference
  function type." and "'@' operator only functions on floats and ints. go figure.": `*` or `@` of
  a value it does not take (FTEF-30.5); a fatal error.
- **QCD-4.37** `E0332` "Ternary operator with mismatching types": arms of `?:` that `typecmp` tells
  apart and `typecmp_lax` does not (FTEF-30.3); a fatal error.
- **QCD-4.38** `E0334` "_length(string) requires an initialised constant" and "_length()
  unsupported argument type for intrinsic": `_length` of a value it does not measure
  (FTEF-30.8); a fatal error.
- **QCD-4.39** `E0331` "Address-of operator is not supported in this form without extensions.
  Consider the use of: #pragma target fte", and "... Consider the use of either '#pragma target
  fte' or '#pragma flag enable brokenarray'" for an array: the address of a definition, element
  or array on a target without `OP_GLOBALADDRESS` (FTEF-31.4); a fatal error.
- **QCD-4.40** `E0333` "(vector) array index out of bounds" and "(.vector) array index out of
  bounds": a constant index past a vector's or a `.vector` field's third component (FTEF-31.2);
  a fatal error.
- **QCD-4.41** `E0335` "Address-of temp on line FILE:LINE": `&` of a temporary (FTEF-31.4); not
  a fatal error.
- **QCD-4.42** `E0336` "ptr-to-variants must be cast to a different type before being read": a
  read through a pointer to `void` or `variant` (FTEF-31.3); a fatal error.
- **QCD-4.43** `E0337` "Type mismatch on indexed assignment of NAME: A VALUE, needed B.": a value
  of another type stored by `ArraySet` (FTEF-31.5); a fatal error.
- **QCD-4.44** `E0338` "More than 136 parameters": a call of more arguments than FTEQCC passes
  (FTEF-32.3); a fatal error.
- **QCD-4.45** `E0339` "Unable to write to read-only out argument": a read-only `out` argument
  (FTEF-32.6); not a fatal error.
- **QCD-4.46** `E0340` "_() intrinsic accepts only a string immediate", "type mismatch on parm N"
  and "Argument to used_sound intrinsic was not a string immediate.": an intrinsic's argument
  refused (FTEF-32.10); fatal but for the last.
- **QCD-4.47** `E0342` "Case statements may not use formulas": a `case` value that generates
  code (FTEF-34.5); a fatal error.
- **QCD-4.48** `E0343` "Bad switch type": a `switch` of a type no comparison takes, without
  `OP_SWITCH_*` (FTEF-34.5); a fatal error.
- **QCD-4.49** `E0344` "thinktime type mismatch": a `thinktime` of no entity or no float
  (FTEF-34.7); a fatal error.
- **QCD-4.50** `E0341` "'NAME' returned nothing, expected TYPE" and "'NAME' not supported when
  returning TYPE": `return;` and `return =` in a function returning a type larger than a vector
  (FTEF-34.8); a fatal error.
- **QCD-4.51** `E0345` "Unable to generate statements at global scope (OPNAME).": an initialiser
  of a global that needs code (FTEF-34.9); not a fatal error.
- **QCD-4.52** `E0346` "va_arg() intrinsic only works inside varadic functions" (FTEF-32.7); a
  fatal error.
- **QCD-4.53** `E0347` "the nextent builtin is not defined": `entnum` with no `nextent`
  (FTEF-32.10); a fatal error.
- **QCD-4.54** `E0348` "Accessor NAME has no get function" (FTEF-10.7); a fatal error.
- **QCD-4.55** `E0349` "Accessor has no set function" (FTEF-10.7); a fatal error.
- **QCD-4.56** `E0352` "Duplicated default case": a `switch` with a second `default`
  (FTEF-34.10); a fatal error.
- **QCD-4.57** `E0353` "ptr-to-bitfld has unsupported bit depth": a bitfield neither 8 nor 16
  bits wide read or stored through a pointer (FTEF-6.15, FTEF-6.18); a fatal error.
- **QCD-4.58** `E0357` "left operand (NAME) has a bit offset": a store through the pointer NAME
  to a bitfield that does not start its word (FTEF-6.18); not a fatal error.
- **QCD-4.59** `E0358` "QCC_PR_ExpandField: invalid field type TYPE": a field of an 8- or 16-bit
  integer read (FTEF-2.12); a fatal error.
- **QCD-4.60** `E0359` "Unable to evaluate to numeric constant": a store to a field of an 8- or
  16-bit integer (FTEF-2.12); not a fatal error.
- **QCD-4.61** **Withdrawn** 2026-12-05 (L-107): it gave `E0360` to an index alone, which an
  array's size also is. Replaced by QCD-4.82.
- **QCD-4.62** `E0361` "Cannot use addressof operator ('&') on a global. Please use the FTE
  target.": the address of a string's character (FTEF-31.11); a fatal error.
- **QCD-4.63** `E0362` "NAME was not defined yet": a member of a struct or union of size 0
  (FTEF-6.28); a fatal error.
- **QCD-4.64** `E0363` "incompatible redeclaration": a definition initialised again with a
  constant of another value (FTE-22.6); a fatal error.
- **QCD-4.65** `E0364` "static redefinition of NAME follows non-static definition.": a
  `static` local redefining a local that is not (FTEF-19.59); a fatal error.
- **QCD-4.66** `E0365` "memalloc not yet defined, cannot define __auto NAME at global scope": a
  global or `static` `__auto` with no `memalloc` or `malloc` (FTEF-19.61); a fatal error.
- **QCD-4.67** `E0366` "Array length is not a constant": an array's size that folds to no
  constant (FTEF-19.62); the declaration goes on.
- **QCD-4.68** `E0367` "autocvar default value is not constant": an `autocvar` call whose
  default is no constant (FTEF-17.17).
- **QCD-4.69** `E0368` "autocvar NAME was already initialised with another value": an
  `autocvar` call whose default differs from the cvar's earlier value (FTEF-17.17); a fatal error.
- **QCD-4.70** `E0369` "[non]virtual members must be functions": a `virtual` struct member that
  is no function (FTEF-6.29); the declaration goes on.
- **QCD-4.71** `E0370` "oversized ternary result": a conditional whose first arm is larger than a
  vector (FTEF-30.10); a fatal error.
- **QCD-4.72** `E0371` "Class \"CLASS\" is not defined, cannot access member \"NAME\"": a member
  of a class declared but never defined (FTEF-24.15); the statement goes on.
- **QCD-4.73** `E0372` "designated initialisers require all members to be initialised the same
  way": designated braces with an element that names no member (FTEF-19.64); a fatal error.
- **QCD-4.74** `E0373` "Spawn operator with undefined class: NAME": `spawn`'s class that is
  no type (FTEF-17.20).
- **QCD-4.75** `E0374` "Named field is not a field.": an argument of `spawn` after the class
  that is no field (FTEF-17.20).
- **QCD-4.76** `E0375` "Default value not specified for implicit argument N": an argument left
  empty whose parameter has no default (FTEF-32.9).
- **QCD-4.77** `E0376` "no type specified for CLASS::NAME. this is only allowed for
  constructors": a `CLASS::NAME` definition with no type that is no constructor (FTEF-19.66).
- **QCD-4.78** `E0377` "virtual accessors are not supported at this time": a class's accessor
  member marked `virtual` (FTEF-10.10).
- **QCD-4.79** `E0378` "static accessors are not supported": a class's accessor member marked
  `static` or `const` (FTEF-10.10).
- **QCD-4.80** `E0379` "virtual keyword on member that is not a function", "inline keyword on
  member that is not a function" and "inline keyword on function prototype or virtual function":
  a class member's word that only a member function takes (FTEF-9.20).
- **QCD-4.81** `E0308` "Goto statement with no matching label "NAME"": under an FTEQCC
  profile, the first `goto` generated whose label is not among those read since the last
  function's end, at the function's closing `}`, a fatal error that ends the function's checks
  (`dialect-fteqcc.md`, FTEF-34.12).
- **QCD-4.82** `E0360` "Unable to evaluate to numeric constant": a vector or string constant
  `QCC_Eval_Int` cannot read, read as an index (FTEF-31.8) or as any dimension of a definition's
  array size (FTEF-19.87); not a fatal error.
- **QCD-4.83** `E0309` "Type mismatch: TYPE, should be void()": under an FTEQCC profile, a state
  header's next function that is no `void()` and no constant 0. It may be a literal (FTEF-19.14), a
  global of another type, a field's or a variable's, or a function of another type (FTEF-19.42,
  FTEF-19.90). It is given at the next function, and is a fatal error.
- **QCD-4.84** `E0380` "QCC_StoreToPointer doesn't know how to store to that type": under an FTEQCC
  profile, on a target whose element stores go through `OP_GSTOREP_*`. It is given for a store at an
  index that is no constant, of a value no `OP_GSTOREP_*` stores: an enum, a boolean, a narrow
  integer or a bitfield (FTEF-31.45). It is a fatal error.
- **QCD-4.85** `E0381` "Unable to load type TYPE with GLOAD... oops.": under an FTEQCC profile, on a
  target whose element reads are `OP_GLOAD_*`. It is given for a read at an index that is no
  constant, of a value no `OP_GLOAD_*` loads: an enum, a boolean, a `uint` or a bitfield
  (FTEF-31.46). TYPE is its basic type's name (`basictypenames`). It is a fatal error.
- **QCD-4.86** `E0382` "Underwrote": under an FTEQCC profile, on a target whose stores through a
  pointer take an offset. It is given for a store through a pointer of a struct or union whose bits
  left after its whole words are not 16 or 8, as a struct of three 8-bit members is (FTEF-6.55). It
  is a fatal error.
- **QCD-4.87** `E0383` "need function `NAME', compiler depends on it for `__builtin_FROM'": under
  GMQCC, an intrinsic the program names whose code calls a function the program has no builtin
  of and no intrinsic is (GMQ-33.4).
- **QCD-4.88** **Withdrawn** 2026-12-09: it limited `E0384` to the intrinsic
  `__builtin_atanh`, which GMQCC reports as any function whose generation fails; replaced by
  QCD-4.92.
- **QCD-4.89** `E0385` "control reaches end of non-void function (`NAME`) via LABEL": under
  GMQCC, a function that returns a value whose end its code reaches, the warning
  `missing-return-values` an error (GMQ-34.2).
- **QCD-4.90** `E0386` "return without value": under GMQCC, `return;` in a function that returns
  a value, the warning `missing-return-values` an error (GMQ-34.6).
- **QCD-4.91** `E0387` "unreachable statement": under GMQCC, a statement no block reaches, the
  warning `unreachable-code` an error (GMQ-34.7).
- **QCD-4.92** `E0384` "failed to generate function NAME": under GMQCC, a function whose
  generation an error stopped, after which no function is generated (GMQ-34.1, GMQ-33.8).

## QCD-5 Project, limit and fatal errors

**Source:** `qcc/qcc.c`, `main`, `PR_FinishCompilation`; `qcc/pr_comp.c`,
`PR_ParseImmediateStatements`, `PrecacheSound`, `PrecacheModel`, `PrecacheFile`;
`qcc/cmdlib.c`, `SafeOpenRead` (id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`).

### Behaviour

- **QCD-5.1** `E0401` "No destination filename.  qcc -help for info.": `progs.src` has no
  tokens (QC-23.5).
- **QCD-5.2** `E0402` "Error opening PATH: REASON": `progs.src` or a listed file cannot be
  read (QC-23.5).
- **QCD-5.3** `E0403` "compilation errors": compilation ended with errors (QC-24.6). It
  summarises and never stands alone.
- **QCD-5.4** `E0404` "bad parm order": a parameter resolved to a global below the previous
  parameter's offset (QC-13.5).
- **QCD-5.5** `E0405` "PrecacheSound: numsounds == MAX_SOUNDS", "PrecacheModels: numsounds ==
  MAX_SOUNDS" or "PrecacheFile: numfiles == MAX_FILES": a precache list is full (QC-26.4).
- **QCD-5.6** `E0406` "#includelist without #endlist": a file ends inside an `#includelist`
  (PRJ-5.3). This project's own; FTEQCC's text is "eof in includelist".
- **QCD-5.7** `E0407` "too many files in the project graph": a module's file graph would hold
  more than `PRJ_MAX_FILES` entries (PRJ-6.4). This project's own.
- **QCD-5.8** `E0408` "files nested too deeply to read PATH": bringing a file in would make
  more than `PRJ_MAX_DEPTH` files being read at once (PRJ-6.3). This project's own.

## QCD-6 Errors this compiler adds

**Source:** this project, for the divergences in QC-27.

### Behaviour

- **QCD-6.1** `E0501` "unterminated comment": a `/*` with no `*/`, at the `/*` (QC-27.2).
- **QCD-6.2** `E0502` "token too long": a name, string literal or other token longer than
  `QC_MAX_TOKEN - 1` bytes (QC-27.4).
- **QCD-6.3** `E0503` "`,` or `;` in a $frame list": on a `$frame` line (QC-27.5).
- **QCD-6.4** `E0504` "too many frames": more than `LIMIT_QCC_MAX_FRAMES` frames in one file
  (QC-27.5).
- **QCD-6.5** `E0505` "more than eight parameters in a function type" (QC-27.7).
- **QCD-6.6** `E0506` "initialiser is not a constant": a declaration initialiser that is not
  a literal or frame macro reference (QC-27.8).
- **QCD-6.7** `E0507` "builtin number must be positive": `#0` or `#-n` (QC-27.9).
- **QCD-6.8** `E0508` "cannot assign to this expression": the left side of `=` is a
  literal, a call, or an operator's result (QC-27.10).
- **QCD-6.9** `E0509` "nesting too deep": statements, types or expressions nested more than
  `QC_MAX_NESTING` levels (QC-27.15).
- **QCD-6.10** `E0510` "NAME is an FTEQCC extension, not in vanilla QuakeC": a construct the FTEQCC
  dialect adds (`dialect-fteqcc-rerelease.md`, FTE-2 to FTE-16) used under the vanilla profile, at
  the construct's keyword. The FTEQCC dialect accepts it; the vanilla dialect reports this error in
  its place for the keyword constructs (`for`, `switch`, `break`, `continue`), so the profile that
  rejects each extension is observable (P2-03). The operator and declaration extensions keep their
  vanilla diagnostic, which is also a diagnostic under the vanilla profile:
  - QCD-2.5 "Unknown punctuation" for `%`, `?` and `:`;
  - QCD-3.1 "not a name" for a stray `+`/`*` of `++`/`+=`;
  - QCD-3.3 "NAME is not a type" for `const`, `var`, `nosave`, `typedef`, `enum` and a user type.
- **QCD-6.11** `E0511` "Bad op code name NAME": under an FTEQCC profile, an instruction of an
  `asm` statement whose first token is no opcode's name, at the token (FTEF-20.5).
- **QCD-6.12** `E0512` "too many globals for progs.dat: ...", "too many fields for progs.dat: ..."
  or "the TABLE table is too large for progs.dat": a program that does not fit the format it is
  written in (PROGS-22.4), whose writer would refuse it. The place depends on what does not fit:
  - A global or field definition whose slot its 16-bit offset cannot hold is reported at the
    declaration of that name. The message names it and the slot.
  - A statement whose operand its 16-bit operands cannot hold is reported at the source statement it
    was compiled from. The message names the operand.
  - A table whose count or offset its header cannot hold is reported with no place.

  Nothing is written.
- **QCD-6.13** `E0513`: under an FTEQCC profile with `acc` on, an error of reacc's syntax with
  FTEQCC's text ("Bad type", "progs crc was already specified - only one is allowed"), or a
  reacc construct this profile refuses where the pinned FTEQCC misreads it (FTEF-35), at the
  token it is found at.

## QCD-7 Warnings

**Source:** this project. Each warning flags a construct id's `qcc` compiles whose meaning
differs from what it appears to say, most of them listed by id itself in the `qcc.h`
"gotchas" and notes. A warning never changes the emitted progs.

### Behaviour

- **QCD-7.1** `W0101` "frame name longer than 15 bytes; id's qcc cannot look it up"
  (QC-27.6).
- **QCD-7.2** `W0102` "macro NAME redefined" when a `#define` changes a macro's body (QC-9.3).
- **QCD-7.3** `W0201` "local NAME is the global NAME": a `local` or parameter whose name
  resolves to an earlier global (QC-12.3).
- **QCD-7.4** `W0202` "initialiser runs once, not on each call": a `local` with an
  initialiser (QC-11.10).
- **QCD-7.5** `W0301` "assigning to constant NAME": the left side of `=` is an initialised
  definition (QC-11.6, QC-27.10).
- **QCD-7.6** `W0302` "both calls return through the same global": an expression uses the
  results of two calls before either is stored (QC-18.6).
- **QCD-7.7** `W0303` "this call overwrites earlier arguments": a call inside an argument
  after the first (QC-18.5).
- **QCD-7.8** `W0304` "`=` binds tighter than `&&` and `||`": an unparenthesised `=` operand
  of `&&` or `||` (QC-15.3).
- **QCD-7.9** `W0305` "`!` applies to the whole comparison": `!` followed by an
  unparenthesised operand with a binary operator of priority 2 to 4 (QC-15.6).
- **QCD-7.10** `W0306` "`&` and `|` bind as tightly as `*`": `&` or `|` mixed with `+`, `-`
  or a comparison without parentheses (QC-15.2).
- **QCD-7.11** `W0307` "a vector condition tests only its x component" (QC-19.3).
- **QCD-7.12** `W0308` "return type does not match": `return e;` whose type differs from the
  function's return type, `return e;` in a `void` function, or `return;` in a non-`void`
  function (QC-13.8).
- **QCD-7.13** `W0309` "expression has no effect": an expression statement with no call and
  no assignment (QC-14.9).
- **QCD-7.14** `W0310` "`&&` and `||` evaluate both sides": the right operand of `&&` or `||`
  contains a call or assignment (QC-15.10).
- **QCD-7.15** `W0401` "exceeds a limit of id's qcc: LIMIT": the program needs more of one
  of `qcc`'s tables than it has (LIMIT-7.1, LIMIT-7.3), so it would not build reliably with
  id's `qcc`. This compiler is not bound by those limits.
- **QCD-7.16** `W0402` "NAME differs in case from the file it opens, STORED": a list entry,
  `#include` or `#includelist` entry opened a file whose stored name differs in case from the
  name, so a case-sensitive file system would not open it (PRJ-7.2).
- **QCD-7.122** `W0403` "TEXT": what GMQCC says of its settings file, `FILE:LINE:0: error: TEXT`,
  which it prints and builds on (GMQ-35.3, PRJ-2.19).
- **QCD-7.126** `W0404` "the ENGINE engine does not play GAME; the OTHER engine is used instead": the
  project's target engine does not play its game, on the project file (ENGT-3.19).
- **QCD-7.17** `W0311` "NAME is builtin #N, which ENGINE does not have": a call of a builtin
  the project's target engine lacks, at the callee's name (ENGT-4.1).
- **QCD-7.18** `W0203` "Missing semicolon at end of definition": under an FTEQCC profile, a
  definition that is not a function ends without its `;`, FTEQCC's warning of the same text
  (`dialect-fteqcc-rerelease.md`, FTE-21.3). Under the vanilla profile it is "expected ;"
  (QCD-3.4).
- **QCD-7.19** `W0204` "Hanging ';'": under an FTEQCC profile, a `;` alone as a statement,
  FTEQCC's warning of the same text (`dialect-fteqcc-rerelease.md`, FTE-21.5).
- **QCD-7.20** `W0103` "#warning: TEXT": under an FTEQCC profile, a `#warning` on a taken
  side, FTEQCC's warning of the same text (`dialect-fteqcc.md`, FTEF-14.38).
- **QCD-7.21** `W0205` "missing comma in state definition": under an FTEQCC profile, a state
  header with no `,` between its frame and its next function, at the token where the `,`
  belongs, FTEQCC's warning of the same text (`dialect-fteqcc.md`, FTEF-18.3).
- **QCD-7.22** **Withdrawn** (P2-42, #429): it gave `W0312` for a label the function already
  has, but FTEQCC compares with the labels read since the last function's end, which a
  function defined inside another shares. Replaced by QCD-7.30.
- **QCD-7.23** `W0206` "incompatible redeclaration. Ignoring replacement of qc function with
  builtin.": under an FTEQCC profile, a builtin number given for a function that has a body, at
  the redeclared name, FTEQCC's warning of the same text (`dialect-fteqcc.md`, FTEF-17.9).
- **QCD-7.24** `W0104` "Case insensitive frame macro (using NAME)": under an FTEQCC profile, a
  frame macro found only by a name in another case, at the reference, FTEQCC's warning of the
  same text (`dialect-fteqcc.md`, FTEF-18.21).
- **QCD-7.25** `W0105` "Stale macro used (NAME, defined in FILE)": under an FTEQCC profile, a
  frame macro another reading of a file defined, at the use, FTEQCC's warning of the same text
  (`dialect-fteqcc.md`, FTEF-18.29).
- **QCD-7.26** `W0106` "Duplicate macro defined (NAME). Rename it.": under an FTEQCC profile, a
  frame name the same reading of a file already defined, at the name, FTEQCC's warning of the
  same text (`dialect-fteqcc.md`, FTEF-18.29).
- **QCD-7.27** `W0107` "$modelname name too long": under an FTEQCC profile, a `$modelname` of
  64 bytes or more, at the command, FTEQCC's warning of the same text (`dialect-fteqcc.md`,
  FTEF-18.29).
- **QCD-7.28** **Withdrawn** (P2-132, #569): it said a `#pragma autoproto` after the first
  definition is the warning `W0108`, but FTEQCC takes it wherever it stands and never warns while
  it parses. Replaced by QCD-7.72.
- **QCD-7.29** `W0313` "Statement does not do anything": under an FTEQCC profile, a discarded
  expression that calls, assigns and increments nothing, at the expression, FTEQCC's warning of
  the same text (`dialect-fteqcc.md`, FTEF-18.25).
- **QCD-7.30** `W0312` "Duplicate label NAME": under an FTEQCC profile, a label read since the
  end of the last function, at its name, FTEQCC's warning of the same text
  (`dialect-fteqcc.md`, FTEF-18.23).
- **QCD-7.31** `W0109` "preprocessor directive within preprocessor macro NAME": under an FTEQCC
  profile, a `#define` or `#append` whose body has a continued line that starts with `#`, at
  that `#`, when `#pragma warning enable F303` (or `on` or `toggle`) has made FTEQCC's F303 a
  warning (`dialect-fteqcc.md`, FTEF-14.46).
- **QCD-7.32** `W0207` "NAME duplicate definition ignored", or "nonstatic redeclaration of NAME
  ignored": under an FTEQCC profile, a local declared again with its type, at its name
  (`dialect-fteqcc.md`, FTEF-19.1).
- **QCD-7.33** `W0208` "Local \"NAME\" hides global with same name and type": under an FTEQCC
  profile, a new parameter or local named as a global of the same kind of type, at its name
  (FTEF-19.1).
- **QCD-7.34** `W0209` "Optional arguments differ on redeclaration of NAME. TYPE, should be
  TYPE": under an FTEQCC profile, a redeclaration that differs only in optional arguments, at
  the name (FTEF-19.7).
- **QCD-7.35** `W0210` "NAME builtin was wrongly redefined as TYPE. ignoring later definition",
  or "NAME builtin was redefined as TYPE. ignoring alternative definition": under an FTEQCC
  profile, a redeclaration FTEQCC keeps the first type of, at the name (FTEF-19.7).
- **QCD-7.36** `W0211` "Type redeclaration of TYPE NAME replaces existing variable": under an
  FTEQCC profile, a global marked unused that nothing refers to declared with another type, at
  the name (FTEF-19.7).
- **QCD-7.37** `W0212` "Redeclaration of NAME would change to const." (or "non-const."), or
  "Redeclaration of NAME changes const.": under an FTEQCC profile, a redeclaration that would
  change the constness its first declaration gave, at the name (FTEF-19.3).
- **QCD-7.38** `W0213` "Autocvar \"NAME\" defined with local scope. promoting to global.", or
  "defined as constant." or "defined as static." and "attempting to correct that for you.":
  under an FTEQCC profile, an `autocvar_` defined as a local, a constant or a static, at the name
  (FTEF-19.16).
- **QCD-7.39** `W0214` "extern keyword may only apply to qc functions.", "Conflicting storage
  classes.", "Conflicting constness." or "function modifier on non-function.": under an FTEQCC
  profile, qualifiers FTEQCC ignores, at the name (FTEF-19.11, FTEF-19.16).
- **QCD-7.40** `W0215` "typedef defines no types": under an FTEQCC profile, a `typedef` with no
  name, at the typedef (FTEF-19.9).
- **QCD-7.41** `W0216` "NAME is not part of class CLASS": under an FTEQCC profile,
  `Class::name` defined for a member the class does not declare, at the name (FTEF-19.15).
- **QCD-7.42** `W0217` "NAME already declared as a builtin": under an FTEQCC profile, a body
  replacing `anglemod`'s or `crossproduct`'s builtin, at the name (FTEF-19.57).
- **QCD-7.43** `W0218` "NAME redeclared to accumulate after initial declaration": under an
  FTEQCC profile, `accumulate` on a function initialised without it, at the name (FTEF-19.57).
- **QCD-7.44** `W0314` "Variable \"NAME\" is deprecated", followed by ": REASON" when it gives
  one: under an FTEQCC profile, a use of a `__deprecated` definition, at the use (FTEF-19.13).
- **QCD-7.45** `W0219` "initializer for NAME is not initialised yet, NAME will be treated as 0":
  under an FTEQCC profile, a constant with no value yet initialising a constant, at the name
  (FTEF-19.3).
- **QCD-7.46** `W0220` "Implicit cast from TYPE to TYPE": under an FTEQCC profile, an implicit
  cast FTEQCC makes with its warning, at the value (FTEF-19.31).
- **QCD-7.47** **Withdrawn** (P2-119, #554): it gave `W0221` only the text "- coexisting", but
  with `kce` off the warning is "- disabling". Replaced by QCD-7.67.
- **QCD-7.48** `W0222` "Parameter N of NAME is not named": under an FTEQCC profile, a parameter
  with no name of a function with a body, at the parameter (FTEF-19.1).
- **QCD-7.49** `W0223` "incompatible redeclaration. Please validate builtin numbers.
  parseentitydata is #613": under an FTEQCC profile, `parseentitydata` given another builtin
  after `#608` or `#613`, at the name (FTEF-19.58).
- **QCD-7.50** `W0224` "legacy enum base type. Use \"enum [class] [name_e]:type\" instead":
  under an FTEQCC profile, an enum's base type written before its `{` with no `:`, at the first
  name (FTEF-19.10).
- **QCD-7.51** `W0225` "enumflags - VALUE not an integer value", or "enumflags - 0xV(V) has
  multiple bits set": under an FTEQCC profile, an `enumflags` value that is no single bit, at the
  name (FTEF-19.10).
- **QCD-7.52** `W0226` "ignoring unsupported unsigned keyword, type will be signed", "long
  doubles are not supported, using double" and "ignoring unsupported const keyword": under an
  FTEQCC profile, a type FTEQCC narrows or a `const` it ignores in a type (FTEF-2.9,
  FTEF-2.11).
- **QCD-7.53** `W0110` "A leading 0 is interpreted as base-8.": under an FTEQCC profile, a number
  that starts with `0` and then a digit, at the `0`, FTEQCC's warning `octal` of the same text
  (`dialect-fteqcc.md`, FTEF-13.19).
- **QCD-7.54** `W0111` "numerical overflow", or "numerical overflow N will be rounded to F": under
  an FTEQCC profile, a number whose stored value is not the number, at the number, FTEQCC's warning
  F312 of the same text (`dialect-fteqcc.md`, FTEF-13.19).
- **QCD-7.55** `W0112` "\"/*\" inside comment": under an FTEQCC profile, a `/*` inside a `/* */`
  comment, at the `/*`, FTEQCC's warning F325 of the same text (`dialect-fteqcc.md`, FTEF-13.18).
- **QCD-7.56** `W0113` "TEXT": under an FTEQCC profile, a `#pragma` or `#if` form FTEQCC's warning
  Q120 (`WARN_BADPRAGMA`) is about, at the directive, with FTEQCC's text (`dialect-fteqcc.md`,
  FTEF-12.11).
- **QCD-7.57** `W0114` "Precompiler constant NAME was not defined": under an FTEQCC profile, an
  `#undef` of no macro, at the directive, FTEQCC's warning of the same text (`dialect-fteqcc.md`,
  FTEF-14.57).
- **QCD-7.58** `W0115` "TEXT": under an FTEQCC profile, a `#define` or `#append` FTEQCC's warning
  F315 (`WARN_DUPLICATEPRECOMPILER`) is about, at the directive, with FTEQCC's text: "Alternate
  precompiler definition of NAME (OLD -> NEW)", "different number of macro arguments in macro
  append", "arguments differ in macro append" and "EOF inside quote in define NAME"
  (`dialect-fteqcc.md`, FTEF-14.58). Under the vanilla profile a changed macro is `W0102`.
- **QCD-7.59** `W0116` "Identical precompiler definition of NAME": under an FTEQCC profile, a
  `#define` that gives a macro the body it has, at the directive, while `#pragma warning` has made
  FTEQCC's F316 a warning (`dialect-fteqcc.md`, FTEF-14.58).
- **QCD-7.60** **Withdrawn** (L-107, #1217): it placed every `W0117` at its construct and cited
  FTEF-14.68, withdrawn; the command line's are at no construct (FTEF-14.89). Replaced by
  QCD-7.117.
- **QCD-7.61** `W0118` "** is unsafe around pointers, use *^ instead.": under an FTEQCC profile
  with FTEQCC's `ssp` flag on, a `**`, FTEQCC's warning F321 of the same text (`dialect-fteqcc.md`,
  FTEF-12.12).
- **QCD-7.62** `W0119` "TEXT": under an FTEQCC profile, a string FTEQCC's warning F301
  (`WARN_NOTUTF8`) is about, while `#pragma warning` has made it a warning, with FTEQCC's text
  (`dialect-fteqcc.md`, FTEF-13.22).
- **QCD-7.63** `W0120` "2d vector": under an FTEQCC profile, a vector of two components, while
  `#pragma warning` has made FTEQCC's F311 a warning (`dialect-fteqcc.md`, FTEF-13.22).
- **QCD-7.64** `W0121` "char constant: denormal" or "denormalized immediate": under an FTEQCC
  profile with FTEQCC's `qccx` flag on, a character constant or a `%N` immediate whose float is an
  `int`'s bits, FTEQCC's F313, an error unless a `#pragma warning` makes it otherwise
  (`dialect-fteqcc.md`, FTEF-12.12).
- **QCD-7.65** `W0122` "Macro NAME expansion in string" or "Unable to expand string macro NAME":
  under an FTEQCC profile with FTEQCC's `macroinstrings` flag on, a `#NAME` in a string, FTEQCC's
  `WARN_MACROINSTRING`, which `warningnames[]` does not name and FTEQCC ignores by default, so no
  `#pragma warning` makes it reported (`dialect-fteqcc.md`, FTEF-12.12).
- **QCD-7.66** `W0123` "Hanging \\" and a CR: under an FTEQCC profile, a `\` in a string before a
  CR that no LF follows, FTEQCC's `WARN_HANGINGSLASHR`, which `warningnames[]` does not name and
  which is a warning by default (`dialect-fteqcc.md`, FTEF-13.25).
- **QCD-7.67** `W0221` "\"NAME\" keyword used as variable name - coexisting", or "- disabling"
  with `kce` off: under an FTEQCC profile, a new definition named as a keyword that is on, at
  the name (`dialect-fteqcc.md`, FTEF-20.4).
- **QCD-7.68** `W0227` "suggest parenthesis for unary operator that applies to multiple terms":
  under an FTEQCC profile, each binary operator the operand of a `!` or `~` takes, at the token
  after its right operand (`dialect-fteqcc.md`, FTEF-21.6).
- **QCD-7.69** `W0228` "Unknown attribute \"NAME\"", or "accumulating an accumulating
  accumulation": under an FTEQCC profile, an attribute FTEQCC does not know, at it, or
  `accumulate` given to a definition `accumulate` already marks, at the attribute (FTEF-21.9).
- **QCD-7.70** `W0229` "Implicit lax cast from TYPE to TYPE": under an FTEQCC profile with `lax`
  on, a cast FTEQCC refuses otherwise, at the value (`dialect-fteqcc.md`, FTEF-22.1).
- **QCD-7.71** `W0230` "Implicit type mismatch. Needed TYPE, got TYPE.": under an FTEQCC profile
  with `lax` on, an enum value or a state frame that nothing converts to the number type wanted,
  at the value (FTEF-22.3).
- **QCD-7.72** `W0108` "#pragma autoproto must appear before any definitions": under an FTEQCC
  profile, never reported, since FTEQCC gives it only when `numpr_globals` is not `RESERVED_OFS`,
  which no definition makes while it parses (FTEF-12.18); the code is the warning class a
  `#pragma warning` names (FTEF-14.63).
- **QCD-7.73** `W0231` "type mismatch for OP (A and B)": under an FTEQCC profile with `lax` on,
  an operator no opcode of whose spelling takes its operands, at the operator (FTEF-23.4).
  `WARN_LAXCAST`, so F314 names it and `-Fqccx` ignores it (FTEF-22.2).
- **QCD-7.74** `W0232` "Implicit conversion from A to B": under an FTEQCC profile, an operand of an
  operator converted to the opcode's type at a cost of 100 or more. Examples are a vector to a
  float, or a number down the ranking. It is given at the operator, first for the left operand, then
  for the right (FTEF-23.5). `WARN_IMPLICITCONVERSION`, which `warningnames[]` does not name, so no
  `#pragma warning` sets it.
- **QCD-7.75** `W0233` "Division of N by 0", "Division by constant 0", "Signed overflow on division
  by -1" and "Division by 0": under an FTEQCC profile, a constant division folding meets
  (FTEF-26.2, FTEF-26.4), at the operator. `WARN_DIVISIONBY0`, F332, ignored unless a `#pragma
  warning` or the command line turns it on.
- **QCD-7.76** `W0234` "Numerical overflow. F will be rounded to N", "Denormalized float F will be
  rounded to N. This is probably not what you want.", "Numerical truncation of A to B." and
  "Constant float operand F will be truncated to N": under an FTEQCC profile, a constant folding
  converts with a loss (FTEF-26.2, FTEF-26.3), at the operator; and "Constant int operand N will
  be truncated to M", a pointer subtraction's negated size (FTEF-27.10). `WARN_OVERFLOW`, F312.
- **QCD-7.77** `W0235` "NAME function not defined: cannot emulate WHAT", "bitshift function not
  defined: cannot emulate OP_LSHIFT_F*" (and `RSHIFT`), "the nextent builtin is not defined" and
  "qccx entity offsets are unsafe": under an FTEQCC profile, an opcode the target lacks whose
  emulation needs a helper the program does not define (FTEF-27.2, FTEF-27.3, FTEF-27.10), at the
  operator; and "OP_DIV_U emulation: assuming the high bit is not set..." (FTEF-27.7).
  Warning 0, which no name sets.
- **QCD-7.78** `W0236` "OP_ADD_SF: string+float may be unsafe" and "OP_ADD_SI: string+int may be
  unsafe": a string offset the target lacks (FTEF-27.3). `WARN_STRINGOFFSET`, which no name sets.
- **QCD-7.79** `W0237` "itof emulation: denormals are unsafe NAME", "ftoi emulation: denormals are
  unsafe" and "OP_ADD_EF: qccx entity offsets are unsafe, and denormals are unsafe": a conversion
  the target lacks with no helper (FTEF-27.27); and under `qccx` "string offsetting emulation:
  denormals are unsafe" for a string's float index (FTEF-31.2). `WARN_DENORMAL`, F313, an error
  by default.
- **QCD-7.80** `W0238` "utof emulation: will break if NAME is big": an unsigned to float conversion
  the target lacks with no helper (FTEF-27.27). `WARN_NOTSTANDARDBEHAVIOUR`, F317.
- **QCD-7.81** `W0239` "Result of comparison is constant", "Parameter offsets for && are the same"
  and "Parameters for || are the same": under an FTEQCC profile, a comparison or logic opcode
  emitted on constants or on one operand twice (FTEF-28.1), at the operator.
  `WARN_CONSTANTCOMPARISON`, F319.
- **QCD-7.82** **Withdrawn** (#84): it gave `W0240` a comparison's "'OP' type mismatch: A with B",
  which FTEQCC never reports (FTEF-28.3); replaced by QCD-7.114.
- **QCD-7.83** `W0241` "Assignment to const" and "Assignment to constant NAME": under an FTEQCC
  profile, an assignment to a read-only reference (FTEF-29.1, FTEF-29.3), at the operator.
  `WARN_ASSIGNMENTTOCONSTANT`, Q106.
- **QCD-7.84** `W0242` "suggest parenthesis for assignment used as truth value": an assignment
  that is a condition, not parenthesised (FTEF-29.6). `WARN_ASSIGNMENTINCONDITIONAL`, Q201.
- **QCD-7.85** `W0243` "Implicit type mismatch on assignment to NAME. Needed A, got B." under
  `lax`: a compound assignment's result the target cannot hold (FTEF-29.4). `WARN_LAXCAST`,
  F314.
- **QCD-7.86** `W0244` "Type mismatch on ternary operator: A vs B": arms of `?:` that
  `typecmp_lax` tells apart (FTEF-30.3). Warning 0, which no name sets.
- **QCD-7.87** `W0245` "if (string) tests for null, not empty": a string condition (FTEF-30.21).
  `WARN_IFSTRING_USED`, F322, off by default.
- **QCD-7.88** `W0246` "if (vector) tests only the first element with the current compiler
  flags": a vector condition with `ifvector` off (FTEF-30.21). `WARN_IFVECTOR_DISABLED`, which
  has no name.
- **QCD-7.89** `W0247` "conditional type mismatch: TYPE": a condition of a type with no test
  (FTEF-30.21). `WARN_CONDITIONALTYPEMISMATCH`, which has no name.
- **QCD-7.90** `W0248` "Type mismatch: !void" and the other tests of a `void` value, under `lax`
  (FTEF-30.1). `WARN_LAXCAST`, F314.
- **QCD-7.91** `W0249` "(constant) array index out of bounds (0 <= I < N)": a constant index past
  an array's end (FTEF-31.2). `WARN_BOUNDS`, `bounds`.
- **QCD-7.92** `W0250` "Address-of operator on local TYPE NAME is unsafe if recursing (and still
  bloated when not). Consider use of 'static' or 'auto'.": the address of a local, once per
  local (FTEF-31.4). `WARN_UNSAFELOCALPOINTER`, `localptr`, off by default.
- **QCD-7.93** `W0251` "More than 8 parameters on varargs function" (FTEF-32.3).
  `WARN_TOOMANYPARAMETERSVARARGS`, which has no name.
- **QCD-7.94** `W0252` "too many parameters on call to NAME, argument ARG will be ignored"
  (FTEF-32.3). `WARN_TOOMANYPARAMETERSFORFUNC`, which has no name.
- **QCD-7.95** `W0253` "too few parameters on call to NAME, PARAM will be UNDEFINED" and "too few
  parameters on call to NAME" (FTEF-32.3). `WARN_TOOFEWPARAMS`, Q105.
- **QCD-7.96** `W0254` "NAME: DIRECTIVE requires TYPE at arg N (got TYPE)", "NAME: surplus
  trailing TYPE argument(s) for format ...", "NAME: invalid format string: ..." and the other
  format string warnings: `sprintf` with a constant format (FTEF-33.1). `WARN_FORMATSTRING`,
  F324.
- **QCD-7.97** `W0255` the builtin argument checks of `cvar`, `setviewprop`, `addstat` and
  `sendevent` (FTEF-33.2). `WARN_ARGUMENTCHECK`, F333.
- **QCD-7.98** `W0256` "'NAME' returned nothing, expected TYPE" (FTEF-34.1).
  `WARN_MISSINGRETURNVALUE`, Q203.
- **QCD-7.99** `W0257` "'NAME' returned TYPE, expected void" (FTEF-34.1). `WARN_WRONGRETURNTYPE`,
  Q204.
- **QCD-7.100** `W0258` "NAME: not all control paths return a value" (FTEF-34.6).
  `WARN_MISSINGRETURN`, Q206.
- **QCD-7.101** `W0259` "NAME: contains unreachable code (line N)" (FTEF-34.6).
  `WARN_UNREACHABLECODE`, F323.
- **QCD-7.102** `W0260` "switch caserange MUST be a float or integer" (FTEF-34.5).
  `WARN_SWITCHTYPEMISMATCH`, which has no name.
- **QCD-7.103** `W0261` "if !() is specific to fteqcc" and "if not() is specific to fteqcc or
  hexen2" (FTEF-34.2). `WARN_FTE_SPECIFIC`, F311, off by default.
- **QCD-7.104** `W0262` "Function NAME returns (large) TYPE. This is inefficient." (FTEF-34.8).
  `WARN_SLOW_LARGERETURN`, largereturn.
- **QCD-7.105** `W0263` "ENUM::ITEM not part of switch": an item of a strict enum no case of its
  `switch` covers (FTEF-34.5). The warning of code 0.
- **QCD-7.106** `W0264` "Implicit cast from A to B" between an accessor type and its base
  (FTEF-10.8). The warning of code 0.
- **QCD-7.107** `W0265` "CLASS::NAME was not qualified. Assuming non-virtual." and a
  constructor's "should not be static.", "does not return void." and "Constructor arguments are
  not supported at this time" (FTEF-9.16). `WARN_MISSINGMEMBERQUALIFIER`, F334.
- **QCD-7.108** `W0315` "NAME defined static": a name found only as a `static` global of another
  unit (FTEF-19.60), the warning `WARN_SAMENAMEASGLOBAL`.
- **QCD-7.109** `W0316` "'self' used inside OO function, use 'this'.": `self` in a member
  function (FTEF-17.18), the warning `WARN_SELFNOTTHIS`.
- **QCD-7.110** `W0317` "backslashes in path names are non-portable - PATH": a path new to the
  program's list of sounds, models, textures or files (FTEF-17.19), `WARN_NONPORTABLEFILENAME`.
- **QCD-7.111** `W0318` "That = should be a :": a named field of `spawn` followed by `=`
  (FTEF-17.20).
- **QCD-7.112** `W0319` "INTERNAL: over-freed refcount to NAME": an argument left empty, which
  passes its parameter's default (FTEF-32.9), the warning `WARN_DEBUGGING`.
- **QCD-7.113** `W0320` "Function returning function. Is this what you meant? (suggestion: use
  typedefs)": a parameter list after the name of a definition of an inline function type
  (FTEF-19.67).
- **QCD-7.114** `W0240` "type mismatch: A NAME to B TARGET": a value stored that keeps a type the
  target's is not (FTEF-29.7). `WARN_STRICTTYPEMISMATCH`, F307.
- **QCD-7.115** `W0321` "Local NAME is never used": a local the program declares and no
  expression names, the editor's diagnostic (`qc-ide`, P4-34), which the compiler does not
  report. Its quick fix removes the declaration.
- **QCD-7.116** **Withdrawn** (L-192): it counted only a string literal passed to a precache
  call, so a model precached through a constant string global, as QCD-7.124 reads it, was
  reported as never precached. Replaced by QCD-7.125.
- **QCD-7.117** `W0117` "TEXT": under an FTEQCC profile, a warning FTEQCC gives no name, which no
  `#pragma warning` sets. It has FTEQCC's text. At the construct it is one of:
  - "Include path too long." and "Too many include dirs. Ignoring and hoping the stars align." for a
    `#pragma includedir` (FTEF-14.91);
  - "file contains null bytes N/LEN" (FTEF-14.64);
  - "Unknown target 'NAME'. Ignored." with its list, and "target revision N is unknown, assuming
    revision M" (FTEF-12.11);
  - "'#NAME' is not a macro parameter in MACRO" (FTEF-14.78).

  At no construct, the module's, it is "cmdline: " and the text its command line gives (FTEF-14.89,
  FTEF-14.91) (`dialect-fteqcc.md`).
- **QCD-7.118** `W0323` "using implicitly defined builtin `__builtin_NAME' for `NAME'": under
  GMQCC, a name no definition has that is an intrinsic's alias (GMQ-33.2).
- **QCD-7.119** `W0324` "control reaches end of non-void function (`NAME`) via LABEL": under
  GMQCC, a function that returns a value whose end its code reaches, the warning
  `missing-return-values` no error (GMQ-34.2).
- **QCD-7.120** `W0325` "return without value": under GMQCC, `return;` in a function that returns
  a value, the warning `missing-return-values` no error (GMQ-34.6).
- **QCD-7.121** `W0326` "unreachable statement": under GMQCC, a statement no block reaches, the
  warning `unreachable-code` no error (GMQ-34.7).
- **QCD-7.123** **Withdrawn** (L-192): it checked only a string literal argument, so a precache of
  a constant string global, whose value is as fixed, was not. Replaced by QCD-7.124.
- **QCD-7.124** `W0327` "FILE is in neither the project nor the game". It is given in a server
  module for a file that a call of one of these passes:
  - `precache_model` or `precache_model2`;
  - `precache_sound` or `precache_sound2`, under `sound/`, as `S_LoadSound` in `WinQuake/snd_mem.c`
    reads it.

  The file is the string literal, or the value of a constant string global the index holds constant
  (`string SEXP_SMALL = "progs/s_exp_small.spr";`, as Arcane Dimensions names its models). It is
  given when neither the project's folder nor the search path of the game Play plays has the file.
  It is the editor's diagnostic (`qs-workbench`, L-151), which the compiler does not report. None is
  given until a game is found. The empty name and a brush model's `*N` are not checked, nor is a
  name built at run time. id's engine (id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d)
  stops at a missing model: `PF_precache_model` in `WinQuake/pr_cmds.c` loads it with `sv.models[i]
  = Mod_ForName (s, true);`, and `Mod_LoadModel` in `WinQuake/model.c` then gives `Sys_Error
  ("Mod_NumForName: %s not found", mod->name)`; a missing sound only prints `Con_Printf ("Couldn't
  load %s\n", namebuffer)` in `S_LoadSound`. That stop comes only when the call runs, as when a map
  spawns the entity whose spawn function precaches the model. So Play still starts. A Play that
  fails naming a missing file says the precache call that asks for it. Each missing sound is said in
  the console once the game starts.

- **QCD-7.125** `W0322` "NAME is never precached". It is given for the string literal that a call of
  `setmodel` (its second argument), `sound` (its third) or `ambientsound` (its second) passes. It is
  given when no call of `precache_model`, `precache_model2`, `precache_sound` or `precache_sound2`
  in the module passes the same name, as a string literal or as a constant string global holding it
  (QCD-7.124). It is the editor's diagnostic (`qc-ide`, P4-34), which the compiler does not report.
  id's engine refuses such a name at run time
  (id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d): `PF_setmodel` in
  `WinQuake/pr_cmds.c` stops the program with `PR_RunError ("no precache: %s\n", m)`;
  `PF_ambientsound` prints `Con_Printf ("no precache: %s\n", samp)` and plays nothing;
  `SV_StartSound` in `WinQuake/sv_main.c` prints `Con_Printf ("SV_StartSound: %s not precacheed\n",
  sample)` and plays nothing. A name built at run time is not checked. Its quick fix adds the
  precache call at the start of `worldspawn`'s body.
## QCD-8 Preprocessor errors

**Source:** this project, for the rules in QC-9, which has no id source.

### Behaviour

- **QCD-8.1** `E0108` "unknown directive #NAME": a directive name the vanilla preprocessor
  does not know, outside a skipped block (QC-9.9).
- **QCD-8.2** `E0109` "#NAME without #ifdef or #ifndef": a `#else` or `#endif` with no open
  block (QC-9.6).
- **QCD-8.3** `E0110` "#ifdef or #ifndef without #endif": a block still open at the end of
  the file that opened it, at the directive that opened it (QC-9.6, QC-9.12).
- **QCD-8.4** `E0111` "cannot include PATH: REASON": an `#include` of a file that cannot be
  read (QC-9.11).
- **QCD-8.5** `E0112` "recursive #include of PATH": an `#include` of a file already being
  included (QC-9.11).
- **QCD-8.6** `E0113` "#include expects a file name in quotes" (QC-9.9).
- **QCD-8.7** `E0114` "#NAME expects a macro name": a `#define`, `#undef`, `#ifdef` or
  `#ifndef` without one (QC-9.9).
- **QCD-8.8** `E0115` "bad parameter list for macro NAME" (QC-9.9).
- **QCD-8.9** `E0116` "macro NAME expects N arguments, found M": a function-like macro use
  with the wrong argument count (QC-9.10).
- **QCD-8.10** `E0117` "unterminated argument list for macro NAME" (QC-9.10).
- **QCD-8.11** `E0118` "#Error: TEXT": under an FTEQCC profile, an `#error` on a taken side,
  FTEQCC's error of the same text (`dialect-fteqcc.md`, FTEF-14.38).
- **QCD-8.12** **Withdrawn** (P2-83, #494): it said `E0120` is reported under an FTEQCC profile
  only; the vanilla dialect has the bound too. Replaced by QCD-8.13.
- **QCD-8.13** `E0120` "macro expansion too large": the first macro use past the preprocessor's
  bound on the expansions of one file, under either dialect (`language.md` QC-9.18,
  `dialect-fteqcc.md` FTEF-14.28).
- **QCD-8.14** `E0121` "TEXT": under an FTEQCC profile, an error FTEQCC's preprocessor reports,
  with FTEQCC's text, at the directive: "unexpected tokens at end of line" (FTEF-14.35),
  "Hanging # with no directive" (FTEF-14.52), "unclosed bracket condition", "unclosed defined
  condition" and "unexpected end-of-line" (FTEF-14.33), "malformed #elif" (FTEF-14.37), "No
  more than 5 packs are allowed" (FTEF-14.39) and "Compiler constant name length is too long or
  short" (FTEF-14.42); and this profile's own "#include where this profile does not follow it"
  and "directives nested too deeply" (FTEF-14.96).
- **QCD-8.15** `E0122` "preprocessor directive within preprocessor macro NAME": under an FTEQCC
  profile, a `#define` or `#append` whose body has a continued line that starts with `#`, at
  that `#`, while FTEQCC's F303 is an error, as it is unless a `#pragma warning` says otherwise
  (`dialect-fteqcc.md`, FTEF-14.46).
- **QCD-8.16** Under an FTEQCC profile `E0109`, `E0110` and `E0113` have FTEQCC's texts in
  place of those of QCD-8.2, QCD-8.3 and QCD-8.6: "#else outside of #if", for an `#else` or
  `#elif`, and "unmatched #endif" (FTEF-14.37); "#if with no endif" (FTEF-14.37); and "Not a
  string literal (on a #include)" and "#include continued over line boundry" (FTEF-14.40).
- **QCD-8.17** `E0125` "TEXT": under an FTEQCC profile, a warning `#pragma warning error` (or the
  default) makes FTEQCC report as an error, FTEQCC's "werror", at the warning's place, with the
  warning's text (`dialect-fteqcc.md`, FTEF-14.63). FTEQCC's F303 is `E0122` (QCD-8.15).
- **QCD-8.18** Under an FTEQCC profile `E0103`, `E0105`, `E0501` and `E0502` have FTEQCC's texts:
  "Unknown escape char C", "Input string is not valid utf-8" and "Unable to mask non-ascii chars.
  Attempting to mask bytes" (FTEF-13.21); "Unknown punctuation: '\xNN'" (FTEF-13.15); "EOF inside
  comment" (FTEF-13.18); and "String length exceeds 8191" (FTEF-13.20).
