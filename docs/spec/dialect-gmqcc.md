# GMQCC dialect

Prefix: `GMQ` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

Describes the dialect GMQCC compiles, the third tier of COMP-3's dialect order after the
rerelease subset ([`dialect-fteqcc-rerelease.md`](dialect-fteqcc-rerelease.md), prefix `FTE`)
and the rest of FTEQCC ([`dialect-fteqcc.md`](dialect-fteqcc.md), prefix `FTEF`). The GMQCC
corpus codebase is Xonotic (`xonotic` in [`corpus/manifest.toml`](../../corpus/manifest.toml),
its project file [`corpus/projects/xonotic/quakec.toml`](../../corpus/projects/xonotic/quakec.toml)).

The source is GMQCC's public documentation: its manual page `doc/gmqcc.1` in
[graphitemaster/gmqcc](https://github.com/graphitemaster/gmqcc) at commit
`888ad563c7ff825ef049105adc9142e46a7cfb83` (2026-10-29), read on 2026-11-16. GMQCC is under
the MIT license (`LICENSE` at that commit: "Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler,
Wolfgang Bumiller", "Permission is hereby granted, free of charge, to any person obtaining a
copy of this software ... to deal in the Software without restriction"), which allows use under
GPL-3.0-or-later. It is a registered porting upstream ([`../porting.md`](../porting.md#upstreams)),
ported under ADR-0017's clean-port policy: its behaviour, not its structure. GMQ-1 to GMQ-23
describe what GMQCC accepts, so that we parse and resolve it; GMQ-24 on describe how it reads
and compiles a program, from its code at that commit. Each statement quotes the manual's text
where the manual has it, and the code where it does not.

Where the manual is silent or disagrees with GMQCC's code, the statement says so and follows
the code at the same commit (`main.cpp`, `opts.cpp`), or GMQCC's own tests in `tests/`, whose
`.tmpl` files give each test's options and expected output.

Implemented by the GMQCC dialect profile (L-02, #186). No code implements a statement here
yet, so every statement is listed in [`coverage-baseline.tsv`](coverage-baseline.tsv) until
L-02's tests cite it.

## GMQ-1 The options Xonotic compiles with

**Source:** `doc/gmqcc.1`, OPTIONS, `-std=standard`; Xonotic's `qcsrc/tools/qcc.sh`, the
`QCCFLAGS` array (xonotic-data.pk3dir@`7068eb6bb838b97064a4e55646f3df9c3bd633e6`).

GMQCC's dialect is chosen by `-std` and then adjusted by `-f` flags and `-O` optimisations.
Xonotic's build script passes `-std=gmqcc -O3 -Werror -Wall -Wno-field-redeclared -futf8
-freturn-assignments -frelaxed-switch -Ooverlap-locals`, so the dialect this spec describes is
`-std=gmqcc` with those flags.

### Behaviour

- **GMQ-1.1** `-std=gmqcc` turns on the flags the manual lists for it: "`-fadjust-vector-fields`,
  `-fcorrect-logic`, `-ftrue-empty-strings`, `-floop-labels`, `-finitialized-nonconstants`,
  `-ftranslatable-strings`, `-fno-false-empty-strings`, `-Winvalid-parameter-count`,
  `-Wmissing-returnvalues`, `-fcorrect-ternary` (cannot be turned off)". Each is a section
  below.
- **GMQ-1.2** The manual: "Selecting a standard also implies some -f options and behaves as if
  those options have been written right after the -std option, meaning if you changed them
  before the -std option, you're now overwriting them." A flag before `-std` is overridden by
  the standard; a flag after it overrides the standard.
- **GMQ-1.3** A Xonotic module is compiled with `-std=gmqcc` and, after it, `-futf8`,
  `-freturn-assignments`, `-frelaxed-switch` and `-Ooverlap-locals`, which are sections below.
- **GMQ-1.4** GMQCC's code turns on more under `-std=gmqcc` than the manual lists, and the code
  is what GMQCC does: `main.cpp`'s `-std=gmqcc` branch (lines 136 to 150 at the pinned commit)
  also sets `SHORT_LOGIC`, `UNTYPED_NIL`, `VARIADIC_ARGS` and `EXPRESSIONS_FOR_BUILTINS` and the
  `BREAKDEF` warning, which GMQ-12 to GMQ-15 describe. `CORRECT_TERNARY` and
  `ADJUST_VECTOR_FIELDS` are on by default (`opts.cpp`, `opts_init`, lines 75 and 76), and
  `-std=gmqcc` leaves them on.

## GMQ-2 Vector fields

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fadjust-vector-fields`.

### Behaviour

- **GMQ-2.1** With `-fadjust-vector-fields`, an assignment to a field pointer of type `.vector`
  assigns the whole field. The manual: "When assigning to field pointers of type .vector the
  common behaviour in compilers like fteqcc is to only assign the x-component of the pointer.
  This means that you can use the vector as such, but you cannot use its y and z components
  directly. This flag fixes this behaviour."

## GMQ-3 Vectors and strings as conditions

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fcorrect-logic`, `-ftrue-empty-strings`,
`-ffalse-empty-strings`.

### Behaviour

- **GMQ-3.1** With `-fcorrect-logic`, a vector used as a condition or a logical operand is true
  when any component is nonzero. The manual: "Most QC compilers translate if(a_vector) directly
  as an IF on the vector, which means only the x-component is checked. This option causes
  vectors to be cast to actual booleans via a NOT_V and, if necessary, a NOT_F chained to it";
  its example: "`if (a_vector)` becomes `if not(!a_vector)`" and "`a = a_vector && a_float`
  becomes `a = !!a_vector && a_float`".
- **GMQ-3.2** With `-ftrue-empty-strings`, an empty string is true. The manual: "An empty string
  is considered to be true everywhere. The NOT_S instruction usually considers an empty string
  to be false, this option effectively causes the unary not in strings to use NOT_F instead."
- **GMQ-3.3** `-std=gmqcc` turns `-ffalse-empty-strings` off (GMQ-1.1). With it on, the manual
  says: "An empty string is considered to be false everywhere. This means loops and if
  statements which depend on a string will perform a NOT_S instruction on the string before
  using it."

## GMQ-4 Labelled loops

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-floop-labels`.

### Behaviour

- **GMQ-4.1** With `-floop-labels`, a loop may carry a label, and `break` and `continue` may name
  the loop they leave or continue. The manual: "Allow loops to be labeled, and allow 'break' and
  'continue' to take an optional label to decide which loop to actually jump out of or
  continue"; its example labels a `for` as `for :outer (i = 0; i < n; ++i)` and continues it from
  an inner `while` with `continue outer;`.

## GMQ-5 Initialised variables

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-finitialized-nonconstants`.

### Behaviour

- **GMQ-5.1** With `-finitialized-nonconstants`, a global with an initialiser stays a variable.
  The manual: "Don't implicitly convert initialized variables to constants." Unlike vanilla
  `qcc`, where "An initialised global is a constant" ([`language.md`](language.md) QC-11.6),
  such a global may be assigned.

## GMQ-6 Translatable strings

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-ftranslatable-strings`.

### Behaviour

- **GMQ-6.1** With `-ftranslatable-strings`, `_("...")` is a string constant marked for
  translation. The manual: "Enable the underscore intrinsic: Using _("A string constant") will
  cause the string immediate to get a name with a "dotranslate_" prefix. The darkplaces engine
  recognizes these and translates them in a way similar to how gettext works."

## GMQ-7 The conditional operator's precedence

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fcorrect-ternary`; OPTIONS, `-std=gmqcc`.

### Behaviour

- **GMQ-7.1** Under `-std=gmqcc`, `?:` has C's precedence. The manual: "Use C's operator
  precedence for ternary expressions. Unless your code depends on fteqcc-compatible behaviour,
  you'll want to use this option"; `-std=gmqcc` includes it, and it "cannot be turned off"
  there.

## GMQ-8 UTF-8

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-futf8`.

### Behaviour

- **GMQ-8.1** With `-futf8`, a character constant may be a UTF-8 encoded character and an escape
  may name a code point. The manual: "Enable utf8 characters. This allows utf-8 encoded
  character constants, and escape sequence codepoints in the valid utf-8 range. Effectively
  enabling escape sequences like '\{x2211}'."

## GMQ-9 Assigning to `return`

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-freturn-assignments`.

### Behaviour

- **GMQ-9.1** With `-freturn-assignments`, `return` may be assigned as a local of the function's
  return type, and a bare `return;` returns its value. The manual: "Enabiling this option will
  allow assigning values or expressions to the return keyword as if it were a local variable of
  the same type as the function's signature's return type"; its example `return = bar();
  return; // returns value of bar`.

## GMQ-10 `switch` cases

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-frelaxed-switch`.

### Behaviour

- **GMQ-10.1** With `-frelaxed-switch`, a `case` label may be an expression that is not a
  constant. The manual: "Allow switch cases to use non constant variables."

## GMQ-11 Overlapping locals

**Source:** `doc/gmqcc.1`, OPTIMIZATIONS, `-Ooverlap-locals`.

Xonotic's build script requires this optimisation ("`-Ooverlap-locals` is required",
`qcsrc/tools/qcc.sh`), so a progs built for it lays locals out as below.

### Behaviour

- **GMQ-11.1** With `-Ooverlap-locals`, functions share one local section unless they have local
  arrays or a local GMQCC sees as possibly uninitialised. The manual: "Make all functions which
  use neither local arrays nor have locals which are seen as possibly uninitialized use the same
  local section", and of the risk: "only as long as the functions cannot be called in a
  recursive manner".

## GMQ-12 `nil`

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-funtyped-nil`; on under `-std=gmqcc` (GMQ-1.4).
Xonotic: `lib/compiler.qh` defines `QCC_SUPPORT_NIL`, and `lib/nil.qh` then defines `func_null`
and `string_null` as `nil`.

### Behaviour

- **GMQ-12.1** `nil` is a global of no type that may be assigned to anything, with no type check.
  The manual: "Adds a global named 'nil' which is of no type and can be assigned to anything. No
  typechecking will be performed on assignments. Assigning to it is forbidden, using it in any
  other kind of expression is also not allowed."
- **GMQ-12.2** Assigning `nil` zeroes the whole target. The manual: "the nil global is an actual
  global filled with zeroes, and can be assigned to anything including fields, vectors or
  function pointers, and they end up becoming zeroed."

## GMQ-13 Variadic arguments

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fvariadic-args`; on under `-std=gmqcc` (GMQ-1.4).
Xonotic: `common/notifications/all.qc`, `Local_Notification(..., ...count)`;
`common/minigames/cl_minigames.qc`, `...(i,string)`.

### Behaviour

- **GMQ-13.1** A function's last parameter may be `...` with a name, optionally after a type,
  which holds the number of variadic arguments passed, and `...(index, type)` reads the variadic
  argument `index` as `type`. The manual: "Allow variadic parameters to be accessed by QC code.
  This can be achieved via the '...' function, which takes a parameter index and a typename";
  its example `void vafunc(string...count)` loops `for (i = 0; i < count; ++i)
  print(...(i, string), "\n");`.
- **GMQ-13.2** GMQCC's test `tests/varargs.qc` calls `nbva(1, "Hello", "You", "There")` on
  `void nbva(float a, string...count)` and expects "You gave me 3 additional parameters", and
  `...(0, string)` gives "Hello": the count excludes the named parameters, and index 0 is the
  first variadic argument.
- **GMQ-13.3** A call of a variadic function that is not a builtin stores the count of its arguments
  to the float global `reserved:va_count` before the call (`if ((fun->m_flags & AST_FLAG_VARIADIC)
  && !(funval->m_hasvalue && funval->m_constval.vfunc->m_builtin)) { call->m_va_count =
  parser->m_fold.constgen_float((qcfloat_t)paramcount, false); }` in `parser_close_call`;
  `ir_block_create_store_op(..., INSTR_STORE_F, builder->get_va_count(), va_count)` in
  `ast_call::codegen`). A function that names its count begins by subtracting its fixed parameters'
  number from it into the count (`ast_function::generateFunction`:
  `ir_block_create_binop(m_curblock, m_context, makeLabel("va_count"), INSTR_SUB_F,
  ir->get_va_count(), fixed)` and `INSTR_STORE_F` to it). Only a function that names its count reads
  the global, so our compiler stores it, as FTEQCC does, only for the calls of such a function, as
  `__va_count`, after the arguments (FTEF-32.35): the count each function reads is the same.

## GMQ-14 Short-circuit logic

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fshort-logic`; on under `-std=gmqcc` (GMQ-1.4).

### Behaviour

- **GMQ-14.1** `&&` and `||` stop at the first operand that decides them, and give 0 or 1. The
  manual: "Perform early out in logical AND and OR expressions. The final result will be either a
  0 or a 1".

## GMQ-15 Builtin numbers

**Source:** `doc/gmqcc.1`, COMPILE FLAGS, `-fexpressions-for-builtins`; on under `-std=gmqcc`
(GMQ-1.4). `parser.cpp`, `parse_variable`, at the commit above.

### Behaviour

- **GMQ-15.1** A builtin's number may be any constant expression. The manual: "Usually
  builtin-numbers are just immediate constants. With this flag expressions can be used, as long
  as they are compile-time constant"; its example `void printB() = #2-1;`.
- **GMQ-15.2** `parse_variable` (`parser.cpp`) reads the number with `parse_expression_leave`.
  One that is no constant value is "builtin number must be a compile time constant". An integer
  is its value, and a float is converted to `int` first, `builtin_num =
  number->m_constval.vfloat;`, so `#2.7` is builtin 2: the `modff` that follows sees an integer,
  and its fraction is always 0. Any other type is "builtin number must be an integer constant",
  and a number below 0 is "builtin number must be an integer greater than zero". 0 is accepted.
  The source's own test is `tests/exprforbuiltins.qc`, `void print(string, ...) = #__LINE__ -
  1;` on line 2.

## GMQ-16 Attributes

**Source:** `doc/gmqcc.1`, COMPILE WARNINGS, `-Wunknown-attribute`, and COMPILE FLAGS,
`-fdefault-eraseable`; `tests/accumulate.qc`, `tests/aliases.qc`; `parser.cpp`,
`parse_function_body` and `parse_variable`; `ast.cpp`, `ast_function::generateFunction`; at the
commit above. Xonotic: `lib/compiler.qh`
defines `QCC_SUPPORT_ACCUMULATE`, `QCC_SUPPORT_ERASEABLE` and `QCC_SUPPORT_ALIAS`, and
`lib/_all.inc` then defines `ACCUMULATE` as `[[accumulate]]`, `ERASEABLE` as `[[eraseable]]` and
`ALIAS(var)` as `[[alias(var)]]`.

### Behaviour

- **GMQ-16.1** A definition may be preceded by attributes in double brackets. An attribute GMQCC
  does not know is warned about: "Warn on an unknown attribute. The warning will include only the
  first token inside the enclosing attribute-brackets."
- **GMQ-16.2** `[[accumulate]]` on a function lets it be defined more than once, each definition's
  body run after the ones before it. `tests/accumulate.qc` defines `[[accumulate]] void foo ()`
  three times, printing `"hello "`, `"accumulation "` and `"world\n"`, and expects one call of `foo()`
  to print "hello accumulation world".
- **GMQ-16.3** `[[alias("name")]]` declares another name for the definition `name`.
  `tests/aliases.qc` declares `[[alias("alias_2")]] void alias_2_aliased();` and
  `[[alias("alias_1")]] float alias_1_aliased;`, and expects a call of `alias_2_aliased()` to run
  `alias_2` and `alias_1_aliased` to read `alias_1`'s 3.14; a `vector` alias's components are
  named `alias_3_aliased_x` and so on.
- **GMQ-16.4** `[[eraseable]]` lets GMQCC remove the definition if it is unused. The manual, of
  `-fdefault-eraseable`: it "permits the compiler to remove unused functions, variables and
  statements. This is equivlant to putting [[eraseable]] on all definitions", and `[[noerase]]`
  prevents it.
- **GMQ-16.5** The bodies of an accumulated function are one function. `parse_function_body`
  makes it at the first body, `func = ast_function::make(var->m_context, var->m_name, var);`, and
  at a later one takes it again, `func = var->m_constval.vfunc;`, adding the body's block,
  `func->m_blocks.emplace_back(block);`. `generateFunction` writes the blocks one after another,
  `for (auto &it : m_blocks) { if (!it->codegen(this, false, &dummy)) return false; }`, and the
  function's end after the last: a `return x` in a body ends the function, and a value given by
  `return = x` is returned at the end. Its parameters are the function type's, made once
  (GMQ-23.3); a later declaration renames them, `for (i = 0; i < proto->m_type_params.size();
  ++i) proto->m_type_params[i]->m_name = var->m_type_params[i]->m_name;`, so each body names
  the same parameters, by position, by its own names. Xonotic's constructors are so:
  `CONSTRUCTOR(DamageText, ...)` gives `return = this;` in one body and the constructor's
  statements in an accumulated one.
- **GMQ-16.6** An alias is no definition of its own: `parse_variable` adds it to no global table
  (`if (!(var->m_flags & AST_FLAG_ALIAS)) { parser_addglobal(parser, var->m_name, var); ... }
  else { ast_expression *find = parser_find_global(parser, var->m_desc); ... util_htset(parser->aliases, var->m_name.c_str(),
  find);`), and `parser_find_global` reads `parser->aliases` before the globals, so a use of its
  name is a use of the target. A `vector` alias's components are the other names of the
  target's (`/* generate aliases for vector components */` `util_htset(parser->aliases,
  me[0]->m_name.c_str(), parser_find_global(parser, buffer[0]))`, `buffer[0]` being
  `"%s_x"` of the target's name). Source: `parser.cpp`, `parse_variable` and
  `parser_find_global`, at the commit above.

## GMQ-17 `noref`

**Source:** `doc/gmqcc.1`, COMPILE WARNINGS, `-Wunused-variable`; `tests/noref.qc`. Xonotic:
`lib/spawnfunc.qh`, `noref bool require_spawnfunc_prefix;`.

### Behaviour

- **GMQ-17.1** `noref` before a declaration keeps an unused variable from being warned about,
  and `#pragma noref 1` to `#pragma noref 0` does so for every declaration between. The manual:
  "This can be avoided by adding the noref keyword in front of the variable declaration.
  Additionally a complete section of unreferenced variables can be opened using #pragma noref 1
  and closed via #pragma noref 0."

## GMQ-18 Exponentiation

**Source:** `tests/exponentiation.qc` (options `-std=gmqcc`). The manual does not describe the
operator. Xonotic: `lib/compiler.qh` defines `QCC_SUPPORT_POW`.

### Behaviour

- **GMQ-18.1** `a ** b` raises `a` to the power `b`, as `pow(a, b)` and `__builtin_pow(a, b)` do.
  `tests/exponentiation.qc` sets `hundy` to 10 and expects `ftos(hundy ** 2)` and
  `ftos(pow(hundy, 2))` each to print "100".

## GMQ-19 `goto` and labels

**Source:** `tests/goto.qc` (options `-std=gmqcc`). Xonotic: `lib/compiler.qh` defines
`LABEL(id)` as `:id`, used with `goto` (`client/hud/panel/scoreboard.qc`,
`LABEL(downarrow_action);`).

### Behaviour

- **GMQ-19.1** A label is written as a colon before its name, `:name`, where a statement may
  stand, and `goto name;` jumps to it. `tests/goto.qc` writes `:label_1; print("label_1",
  "\n"); goto label_5;` and expects its jumps to print the labels in the order its comment
  gives: label_3, label_2, label_4, label_3, label_1, label_5.
- **GMQ-19.2** `goto` may take a conditional choice between two labels.
  `tests/goto.qc`: `goto (x == y) ? label_1 : label_2;` goes to `label_2` while `x` is 1 and `y`
  is 2.
- **GMQ-19.3** A computed `goto` is `goto` before a `(`: `parse_goto` reads an expression in which a
  name may be a label (`parse_expression(parser, false, true)`, `with_labels`).
  `parse_goto_computed` makes of it one of two things:
  - of a label, a `goto`;
  - of a ternary, an `if` of its condition whose two arms are each computed `goto`s again (`return
    new ast_ifthen(parser_ctx(parser), cond, on_true, on_false);`).

  Parentheses are passed through. A label is found only once read (`var = parser_find_label(parser,
  parser_tokval(parser));`, the labels the function has read so far). So a label after the `goto` is
  "unexpected identifier: NAME" and then "invalid goto expression". So is an expression that is
  neither a label nor a ternary of them (`goto (x + 1);`). A constant condition takes the one arm,
  as an `if`'s does. Source: `parser.cpp`, `parse_goto`, `parse_goto_computed` and
  `parse_sya_operand`, at the commit above; the pinned GMQCC prints those errors for `goto (x) ?
  later : later; :later;` and `goto (x + 1);`, and runs `goto (x == 1) ? a1 : (x == 2) ? a2 : a3;`
  to `a2` with `x` 2 (2026-12-09).

## GMQ-20 The corpus inventory

The classes above were found by a scan of the GMQCC corpus (Xonotic's `qcsrc`, fetched with
`cargo xtask corpus fetch xonotic`), `cargo xtask gmqcc-coverage`, which was removed on
2026-11-16 once the profile read the corpus with no error (L-02). Its recorded run is
[`vectors/dialect-gmqcc/coverage.txt`](vectors/dialect-gmqcc/coverage.txt).

### Behaviour

- **GMQ-20.1** **Withdrawn** 2026-11-16: it described the removed scan, which failed on a class
  no section named; nothing replaces it.
- **GMQ-20.2** **Withdrawn** 2026-11-16: it described how the removed scan found each class by
  its tokens; nothing replaces it.

## GMQ-21 Macro expansion as Xonotic is preprocessed

**Source:** `ftepp.cpp`, `ftepp_macro_expand`, at the commit above. Xonotic: `qcsrc/Makefile`
(`CPP := cc -xc -E`), `lib/deglobalization.qh` (`#define DEGLOB_LOG(kind, name, ...)
deglob_log(kind, name, __FILE__, __LINE__, __FUNC__, #__VA_ARGS__)`, with the comment "Varargs to
this should already be stringized").

### Behaviour

- **GMQ-21.1** Under this dialect, `#__VA_ARGS__` in a variadic macro's body is the variadic
  arguments' text as one string, `""` when none is given, as the C preprocessor that Xonotic runs
  before GMQCC writes it: `L(1, "o", x + 2)` of `#define L(a, ...) f(a, #__VA_ARGS__)` is `f(1,
  "\"o\", x + 2")`. The string is C's `#` (C11, N1570 6.10.3.2): "Each occurrence of white space
  between the argument's preprocessing tokens becomes a single space character in the character
  string literal. White space before the first preprocessing token and after the last
  preprocessing token composing the argument is deleted. ... a \ character is inserted before
  each " and \ character of a character constant or string literal (including the delimiting "
  characters)", and a comment is white space, "Each comment is replaced by one space character"
  (5.1.1.2). A named parameter's `#param` is the same string; FTEQCC's keeps the text's white
  space and comments (`QCC_PR_ExpandStrCatMarkup`, FTEF-14.31). This is a deliberate divergence from GMQCC's own
  preprocessor. There, `case '#':` stringizes only a parameter's name (`nextok == TOKEN_IDENT ...
  && macro_params_find(...)`), `__VA_ARGS__` is a token of its own (`TOKEN_VA_ARGS`), and so `#`
  is written as it is. Xonotic is never built that way, and `lib/deglobalization.qh` relies on the
  C behaviour in 165 places.
- **GMQ-21.2** Under this dialect, `__VA_OPT__(x)` in a variadic macro's body is `x`, its own
  `__VA_ARGS__` written, when the variadic arguments are given and hold a token. White space and
  comments are no tokens. Otherwise it is nothing. This is as the C preprocessor Xonotic runs first
  writes it: `O(1)` and `O(1, )` of `#define O(a, ...) f(a __VA_OPT__(, g(__VA_ARGS__)))` are
  `f(1)`, `O(1, 2)` is `f(1, g(2))`. GMQCC's own preprocessor has no `__VA_OPT__`, a deliberate
  divergence from it as in GMQ-21.1; Xonotic's `server/compat/quake3.qh` writes
  `__VA_OPT__(this.count *= (__VA_ARGS__);)`.
- **GMQ-21.3** Under this dialect, an expansion whose text ends with the name of a function-like
  macro takes the parenthesised group that follows the use, as the C preprocessor Xonotic runs first
  rescans an expansion together with the text after it. `ORDERED(F)(a, b)` of `#define ORDERED(F)
  F##_UNORDERED` calls `F_UNORDERED(a, b)`, and `LATE(3)` of `#define LATE G` calls `G(3)`.
  Xonotic's `lib/iter.qh` writes `#define FOREACH_ENTITY_CLASS(class, cond, body)
  ORDERED(FOREACH_ENTITY_CLASS)(class, cond, body)`. GMQCC's own preprocessor reads an expansion's
  output as a string of its own (`lex_open_string(ftepp->output_string, ...)`), so this is a
  deliberate divergence from it as in GMQ-21.1. The group is the one in the text the use stands in,
  past the strings and comments in it. That text may end after the use, as an expansion's does. The
  group is then the one that follows in the text below it, another expansion's or the file's. So
  `#define W ORDERED(F)` and `W(1, 2)` call `F_U(1, 2)` too. FTEQCC finds a function-like macro's
  `(` only in the text it stands in (FTEF-14.22).
- **GMQ-21.4** Under this dialect a directive at the start of a line inside a macro call's arguments
  is run as it would be outside the call. The argument is its text around the directive and what the
  directive skips, the line break before the directive kept. Xonotic's `common/items/item/health.qh`
  writes `ATTRIB(HealthSmall, m_icon, string, // ...` with `#ifdef CSQC`, `#else` and `#endif` among
  its last argument's lines. C leaves this undefined (C11, N1570 6.10.3p11: "If there are sequences
  of preprocessing tokens within the list of arguments that would otherwise act as preprocessing
  directives, the behavior is undefined."), and the C preprocessor Xonotic runs first defines it:
  "GNU CPP processes arbitrary directives within macro arguments in exactly the same way as it would
  have processed the directive were the function-like macro invocation not present" (the GCC manual,
  Directives Within Macro Arguments, fetched 2026-11-16). FTEQCC runs a directive only in the white
  space after the `(` or a `,` (FTEF-14.45).
- **GMQ-21.5** Under this dialect a `#define`'s parameter list continued across lines by a `\`
  before each line break names its parameters as written across the lines: `#define R(x, y, \`
  then ` z, ...) z` has the parameters `x`, `y` and `z`. The C preprocessor Xonotic runs first
  joins the lines before it reads any token: "Each instance of a backslash character (\)
  immediately followed by a new-line character is deleted, splicing physical source lines to
  form logical source lines." (C11, N1570 5.1.1.2, phase 2). Xonotic's `lib/p99.qh` writes
  `P00_ARG` so.
  FTEQCC keeps the `\`, the line break and the white space after them in the name
  (`QCC_PR_PreProcessor_Define` passes over only `qcc_iswhitesameline` bytes before a
  parameter), so its `z` is never replaced.
- **GMQ-21.6** Under this dialect each argument of a function-like macro's use is macro-expanded
  alone before it replaces its parameter, unless the parameter is beside `##` or after `#`: "Before
  being substituted, each argument's preprocessing tokens are completely macro replaced as if they
  formed the rest of the preprocessing file; no other preprocessing tokens are available." (C11,
  N1570 6.10.3.1). So `P2(P2(x,y),z)` of `#define C2(a,b) a##b` and `#define P2(a,b) C2(a,b)` is
  `xyz`, where FTEQCC, which writes an argument as it is (FTEF-14.20), gives `xy z`. Xonotic's
  `lib/p99.qh` `P99_IS_EMPTY` and `P99_PASTE5`, which `MUTATOR_CALLHOOK` and `OVERLOAD` use, depend
  on it. The expanded argument's tokens are its text, a space between two that do not touch. Only an
  argument whose parameter the body names beside no `#` or `##`, and that names a macro or a
  built-in constant, is expanded, so `S(G(1))` of `#define S(x) #x` reports nothing of `G`'s use. A
  deliberate divergence: the model keeps FTEQCC's rule that a macro is not expanded while its own
  expansion is open (FTEF-14.17), not C's mark on each token its expansion made. So a macro that
  names itself through an argument (`#define A F(A)` with `#define F(x) [x]`) expands again until
  FTEQCC's open-chunk limit, where C gives `[A]`.
- **GMQ-21.7** Under this dialect a comment inside a macro call's arguments is white space, so a
  `,` or `)` in it separates or ends nothing: `F(1, x // y, z` then ` w)` passes `x w` as `F`'s
  second argument. The C preprocessor replaces "Each comment ... by one space character" before
  it reads a macro's arguments (C11, N1570 5.1.1.2, phase 3), and Xonotic's `IL_EACH` bodies hold
  comments with commas. FTEQCC's scan takes a comment's bytes as the argument's (FTEF-14.22).
- **GMQ-21.8** Under this dialect a last variadic argument left empty after its comma is none:
  `__VA_COUNT__` does not count it, `__VA_ARGS__` does not write it, and `, ## __VA_ARGS__` of
  none takes the comma away. So `O(f, a, )` of `#define O(F, ...) F##_##__VA_COUNT__(__VA_ARGS__)`
  is `f_1(a)`, where FTEQCC counts the empty argument (FTEF-14.26) and writes `f_2(a, )`. GMQCC's
  `ftepp_macro_call_params` reads an argument only `while (ftepp->token != ')')`, so the `)` after
  the last comma ends the list before an empty argument is pushed, and `TOKEN_VA_ARGS` writes
  nothing `if (!varargs)` (`ftepp.cpp` at the commit above). Xonotic's `lib/oo.qh`, read without
  `__STDC__` (PRJ-4.13), writes `#define _TRANSMUTE(cname, this, ...) OVERLOAD(spawn##cname,
  this,##__VA_ARGS__)`, which `TRANSMUTE(Player, this)` calls with the variadic arguments empty.
  The arguments are judged as written, before they are expanded (GMQ-21.6).
- **GMQ-21.9** Under this dialect a `#define` body continued by a `\` before a line break ends
  at the line break of the line it continues onto, so an empty line after the `\` ends it:
  `#define A x \`, an empty line, then `#define B y` defines `A` as `x` and `B` as `y`. The C
  preprocessor joins the lines first (C11, N1570 5.1.1.2, phase 2, GMQ-21.5), and "The last
  token in the sequence is the first new-line character that follows the first token in the
  sequence." (C11, N1570 6.10, paragraph 2). Xonotic's `lib/registry.qh` ends `REGISTRY` with
  `\` and an empty line before `#define REGISTRY_DEFINE_GET`. FTEQCC copies the byte after a
  continued line without looking for the body's end (FTEF-14.24), so its `A` runs on into the
  next line, the `#define B` with it.
  A continued line that starts with `#` is joined as any other, so `#define E x \`, then
  ` #define D 1`, is `E` as `x #define D 1`; FTEQCC keeps the line break there, "#define hacks
  however, require that it becomes foo\nbar\nmoo" (FTEF-14.24), and the line runs as a
  directive when `E` expands.
- **GMQ-21.10** Under this dialect a `#` that does not start a line is written out as it is, and
  a name after it is expanded as anywhere else: `ftepp_preprocess` reads `case '#': if
  (!newline) { ftepp_out(ftepp, ftepp_tokval(ftepp), false); ftepp_next(ftepp); break; }`. So
  `= #__LINE__ - 1;` on line 2 is `= # 2 - 1;`, a builtin number written as an expression
  (GMQ-15.2). FTEQCC instead drops the `#` and expands the name after it (FTE-23.10).
- **GMQ-21.11** Under this dialect `__VA_ARGS__##[N]` in a variadic macro's body is its variadic
  argument `N` alone, counted from 0. `ftepp_define_body` reads `__VA_ARGS__`, then `subscript =
  !!(ftepp_next(ftepp) == '#');`, then needs a second `#`, a `[`, a `TOKEN_INTCONST` and a `]`,
  each with its own error: "expected `##` in __VA_ARGS__ for subscripting", "expected `[` for
  subscripting of __VA_ARGS__", "expected index for __VA_ARGS__ subscript" and "expected `]` in
  __VA_ARGS__ subscript". `ftepp_macro_expand` writes `ftepp_param_out(ftepp, &params[out->
  constval.i + vararg_start]);`, the argument as `ftepp_macro_call_params` split it at each `,`
  outside parentheses with the white space before it skipped, and refuses an index past the last
  with "subscript of `[%u]` is out of bounds for `__VA_ARGS__`" (`if ((size_t)out->constval.i >=
  varargs)`), so no variadic argument at all refuses every index. FTEQCC reads `##` after
  `__VA_ARGS__` as a paste.

## GMQ-22 Arrays of fields

**Source:** `parser.cpp`, the `[` operator in `parser_sy_apply_operator`, `parse_variable` and
`parser_create_array_accessor`, at the commit above. Xonotic: `common/scores.qh` (`.int
_scores[MAX_SCORE];`, `#define scores(this) _scores[(this).m_id]`), used as
`pl.(scores(ps_primary))`.

### Behaviour

- **GMQ-22.1** **Withdrawn** 2026-12-05 (L-107): the pinned FTEQCC compiles `e.(arr[i])` on
  every target, so no `E0331` sets this dialect apart. Replaced by GMQ-22.3.
- **GMQ-22.2** A constant index past the end of an array of fields picked inside `e.( )` is
  reported as any array's is, the warning `W0249` "(constant) array index out of bounds (0 <= I <
  N)". GMQCC refuses it, `ast_array_index::codegen`'s `if (arridx >= m_array->m_count) {
  compile_error(m_context, "array index out of bounds: %i", arridx); return false; }` (`ast.cpp`
  at the commit above); the model's diagnostics under this dialect are FTEQCC's.
- **GMQ-22.3** An element of an array of fields picked inside `e.( )`, `e.(arr[i])`, is the field
  its index names, at a constant index or another, as under FTEQCC (FTEF-31.38). GMQCC's `[`
  takes a field whose type is an array (`exprs[0]->m_vtype == TYPE_FIELD &&
  exprs[0]->m_next->m_vtype == TYPE_ARRAY`), and a global array of fields gets accessor functions
  that give the field (`parse_variable`'s `"%s##SETF"`, made by `parser_create_array_accessor`).
  Only an element is picked: the array named alone, `e.(arr)`, is its head as under FTEQCC. The
  model reads and compiles such an element as FTEQCC's does on id's target (FTEF-31.49), so
  `g = e.(fs[0]); g = e.(fs[h]); e.(fs[h]) = 2; e.(fs[1]) += g;` gives the statements the
  FTEQCC dialect gives.

## GMQ-23 Parameter names

**Source:** `parser.cpp`, `parse_parameter_list`, `parse_function_body`, `parser_find_param` and
`parser_find_local`; `ast.cpp`, `ast_function::generateFunction`; at the commit above.

### Behaviour

- **GMQ-23.1** A parameter that repeats the name of an earlier parameter of its function is no
  error: `void f(entity unused, entity unused)` declares two parameters, each with its own
  argument, and a use of `unused` in the body is the first. GMQCC's `parse_parameter_list`
  pushes each parameter `params.emplace_back(param)` and compares no names, and
  `parser_find_param` returns the first of `fun->m_type_params` whose `it->m_name == name`.
  FTEQCC reports "Duplicate definition of unused." (FTEF-19.1). Xonotic's
  `menu/xonotic/dialog_media_demo_timeconfirm.qc` declares `Handle_TimeDemo_Click(entity unused,
  entity unused)`.
- **GMQ-23.2** A repeated parameter's vector components are found as any vector parameter's are:
  `void f(vector v, vector v)` has a use of `v_y` the second parameter's component and a use of
  `v` the first parameter. GMQCC's `parse_function_body` adds each vector parameter's components
  as locals, `parser_addlocal(parser, me[e]->m_name, me[e])`, which `util_htset` writes over a
  local of the same name, and `parser_find_local` looks among the locals before
  `parser_find_param`.
- **GMQ-23.3** A parameter of a function with a body that has no name is a local as any
  parameter: `ast_function::generateFunction` makes one for each of the function type's
  parameters, named or not, `for (auto &it : m_function_type->m_type_params) { ... if
  (!m_builtin) { if (!it->generateLocal(m_ir_func, true)) return false; } }`. So its words come
  before the later parameters'. Xonotic's mutator hooks are so: `bool
  __Mutator_Send_##name(int params(_MUTATOR_HANDLE_PARAMS, _MUTATOR_HANDLE_NOP))` leaves its
  first parameter, an `int`, unnamed. The model names it as FTEQCC does (FTEF-19.93), a name no
  source can write.

## GMQ-24 Operators and their priorities

**Source:** `lexer.h`, `c_operators`; `lexer.cpp`, `lex_do`; `main.cpp`, `main`; `parser.cpp`,
`parse_expression_leave`, at the commit above.

### Behaviour

- **GMQ-24.1** Under `-std=gmqcc` the operators are `c_operators` ("the standard decides which set
  of operators to use": `if (OPTS_OPTION_U32(OPTION_STANDARD) == COMPILER_GMQCC) { operators =
  c_operators; ...}`), not FTEQCC's `fte_operators`. Tightest first, with the table's priorities:
  - the postfix `++` and `--`, `.`, a call and `[` (17);
  - the prefix `++` and `--` (16);
  - `**` and the prefix `!`, `~`, `+` and `-` (14);
  - `*`, `/`, `%` and `><` (13);
  - `+` and `-` (12);
  - `<<` and `>>` (11);
  - `<`, `>`, `<=>`, `<=` and `>=` (10);
  - `==` and `!=` (9);
  - `&` (8);
  - `^` (7);
  - `|` (6);
  - `&&` (5);
  - `||` (4);
  - `?:` (3);
  - `=` and the compound assignments (2);
  - `,` (0).

  So the bitwise operators bind more loosely than the comparisons, as in C, where FTEQCC's QuakeC
  priorities put them with `*` (FTE-19.3), and `<=>` is a relational operator, where FTEQCC puts it
  with `==` (FTEF-13.24).
- **GMQ-24.2** `**` is one token wherever it is written: `if (ch == '*' || ch == '/') { ...
  nextch = lex_getch(lex); if (nextch == '=' || nextch == '*') { lex_tokench(lex, nextch); }`.
  It is never `*` and a dereference, as FTEQCC reads it without its `ssp` flag (FTEF-12.12), and
  no warning is given.
- **GMQ-24.3** `**`, `?:` and the assignments are right-associative (`ASSOC_RIGHT`), the other
  binary operators left-associative. An operator waiting on the stack is applied before the one
  just read only when it is tighter, or as tight and the new one is left-associative:
  `(op->prec < olast->prec) || (op->assoc == ASSOC_LEFT && op->prec <= olast->prec)`. So `a ** b
  ** c` is `a ** (b ** c)`, and since a prefix operator has the priority of `**`, `-a ** b` is
  `-(a ** b)`, where `-a * b` is `(-a) * b`.
- **GMQ-24.4** A call, `.` and `[` are one left-associative priority in every standard's table
  (`{ ".", 2, opid1('.'), ASSOC_LEFT, 17, 0, false}, { "(", 0, opid1('('), ASSOC_LEFT, 17, 0,
  false}, /* function call */`), so a field or an element read from a call's value is called:
  `fe().th();` of an `entity() fe` and a `.void() th` calls `th` of the entity `fe` returns, where
  FTEQCC ends the expression before the second `(` (FTEF-32.40).

## GMQ-25 Exponentiation's code

**Source:** `parser.cpp`, `parse_expression_leave`, the `opid2('*', '*')` case; `fold.cpp`,
`fold::op_exp` and `fold_can_1`; `intrin.cpp`, `intrin::func_self`, `intrin::func_try` and the
`intrinsics` table; `parser.cpp`, `parse_variable`'s builtin numbering, at the commit above.

### Behaviour

- **GMQ-25.1** Both operands of `**` are floats, or it is the error "invalid types used in
  exponentiation: T and U" (`if (NotSameType(TYPE_FLOAT)) { ... compile_error(ctx, "invalid
  types used in exponentiation: %s and %s", ty1, ty2);`).
- **GMQ-25.2** `**` of two constants, each a value with a value that is `const` and no function
  (`fold_can_1`: `(X)->m_hasvalue && ((X)->m_cvq == CV_CONST) && ((X))->m_vtype !=
  TYPE_FUNCTION`), is the float constant C's `powf` gives of them: `return
  constgen_float((qcfloat_t)powf(immvalue_float(a), immvalue_float(b)), false);`.
- **GMQ-25.3** Any other `a ** b` is a call of `pow` with `a` and `b`: `ast_call::make(...,
  parser->m_intrin.func("pow"))` with the two operands as its arguments. `func_self` takes the
  program's global `pow` when it is a function that a builtin number initialises (`if ((find =
  parser_find_global(m_parser, name)) && ((ast_value*)find)->m_vtype == TYPE_FUNCTION)
  for (auto &it : m_parser->functions) if (... && it->m_builtin < 0) return find;`, where
  `#N` sets `func->m_builtin = -builtin_num-1`); a `pow` with a body of its own is not taken.
  Otherwise it takes GMQCC's own `pow`, the intrinsic whose alias is `pow` (`func_try(offsetof(
  intrin_func_t, alias), name)`, the table's `{&intrin::pow_, "__builtin_pow", "pow", 2}`).

## GMQ-26 A ternary of no value

**Source:** `parser.cpp`, `parse_expression_leave`, the `opid2('?',':')` case; `ast.cpp`,
`ast_ternary::codegen`, at the commit above. Xonotic: `common/effects/all.qc`,
`Send_Effect_Core`, and the `wr_net` methods `common/weapons/all.qh` generates, which write
`(c ? f(a) : g(b));` of two `void` calls.

### Behaviour

- **GMQ-26.1** `c ? a : b` whose arms are both of no value is accepted, since the parser asks
  only that the arms have one type (`if (!exprs[1]->compareType(*exprs[2])) { ...
  compile_error(ctx, "operands of ternary expression must have the same type, got %s and %s",
  ...)`). Run as a statement, it tests the condition and runs one arm: `ast_ternary::codegen`
  generates the condition, then an on-true and an on-false block, each jumping to the merge
  block, and the `if` that chooses between them (`ir_block_create_if(cond_out, m_context,
  condval, ontrue, onfalse)`). Its value, of no type, is never read.

## GMQ-27 The file GMQCC writes

**Source:** `gmqcc.h`, `operand_t`; `code.cpp`, `code_create_header`; `ir.cpp`,
`gen_blocks_recursive`, at the commit above. Xonotic: its `server` module has more than 32767
globals.

### Behaviour

- **GMQ-27.1** GMQCC writes version 6 (`code_header->version = 6;`) and each operand as the 16
  bits of a `union operand_t { int16_t s1; uint16_t u1; };`, a global's offset as `uint16_t`
  (`stmt.o1.u1 = instr->_m_ops[0]->codeAddress();`) and a jump's as `int16_t`. So a global from
  32768 to 65535 is written as its low 16 bits, where id's `short` reads it as that global less
  65536, as FTEQCC's version 6 writes it (FTE-24.2); GMQCC prints nothing of it.

## GMQ-28 The length operator

**Source:** `lexer.cpp`, `lex_do`'s identifiers; `lexer.h`, `c_operators`; `parser.cpp`,
`parse_expression_leave`, the `opid3('l', 'e', 'n')` case; `fold.cpp`, `fold::op_length`, at the
commit above. `tests/length.qc` (options `-std=gmqcc`).

### Behaviour

- **GMQ-28.1** `_length` is an operator, not a name (`else if (!strcmp(v, "_length")) {
  lex->tok.ttype = TOKEN_OPERATOR; }`): a prefix of one operand above every other operator but
  `(` (`{ "_length", 1, opid3('l','e','n'), ASSOC_RIGHT, 98, OP_PREFIX, true}`), so `_length a`
  and `_length(a)` are one. Of a string it is the float constant of its bytes,
  `constgen_float(strlen(immvalue_string(a)), false)`; the string must be a value that is
  `const` (`!(((ast_value*)exprs[0])->m_hasvalue && ((ast_value*)exprs[0])->m_cvq ==
  CV_CONST)` is "operand of length operator not a valid constant expression"), a literal or a
  `const string`. An operand neither a string nor an array is "invalid type for length operator:
  T". `tests/length.qc`: `_length a` of `const string a = "hello world"` and `_length "hello
  world"` each print 11.
- **GMQ-28.2** Of an array it is the float constant of the elements its initialiser gives,
  `constgen_float(a->m_initlist.size(), false)`, not of the array's declared length: `float c[5]
  = { 5, 4, 3, 2, 1 };` is 5, `float b[] = { 1, 2, 3 };` 3, and an array with no initialiser 0.

## GMQ-29 Digraphs and trigraphs

**Source:** `lexer.cpp`, `lex_getch`, `lex_try_trigraph`, `lex_try_digraph` and `lex_do` (its
`if (ch == '"')` branch), at the commit above; `tests/ngraphs.qc`.

### Behaviour

- **GMQ-29.1** Every character of the source is read through `lex_getch`, which reads `?` with
  `lex_try_trigraph`: `??` followed by `=`, `/`, `'`, `(`, `)`, `!`, `<`, `>` or `-` is `#`, `\`,
  `^`, `[`, `]`, `|`, `{`, `}` or `~`. This holds everywhere, in a string too, where `??/` is a
  `\` that starts an escape: `"??/??/"` is the string of one `\`.
- **GMQ-29.2** It reads `<`, `:` and `%` with `lex_try_digraph` unless `lex->flags.nodigraphs`
  is set: `<:` is `[`, `:>` is `]`, `<%` is `{`, `%>` is `}` and `%:` is `#`. `lex_do` sets
  `nodigraphs` while it reads a string, `lex->flags.nodigraphs = true;` before
  `lex_finish_string(lex, '"')` and `false` after it, so `"<:"` is the two bytes; a `"` in a
  comment opens no string, and a character constant or vector, `'...'`, reads digraphs.
- **GMQ-29.3** A character read ahead that makes no n-graph is put back with `lex_ungetch`,
  and `lex_getch` returns a character put back as it is, `return lex->peek[lex->peekpos];`, with
  no translation: `???=` is `???=`, and `?<:>` is `?`, `<` and `]`. The tokens of the translated
  text span the bytes of the source they were read from.

## GMQ-30 The preprocessor's own macros

**Source:** `ftepp.cpp`, `ftepp_create`, `ftepp_add_macro` and `ftepp_math_constants`;
`main.cpp`, `options_parse` (`-std=` and `case 'f':`); `gmqcc.h`, `GMQCC_VERSION_MAJOR` 0 and
`GMQCC_VERSION_MINOR` 3; at the commit above. `tests/pmacros.qc`.

### Behaviour

- **GMQ-30.1** Before the first file `ftepp_create` defines `GMQCC` with no body
  (`ftepp_add_define(ftepp, nullptr, "GMQCC");`), then by the standard `-std=` selected one of
  `__STD_FTEQCC__` (`fte` or `fteqcc`), `__STD_GMQCC__` (`gmqcc` or `default`), `__STD_QCCX__`
  (`qccx`) or `__STD_QCC__` (`qcc`), also with no body. With no `-std=` the standard is `qcc`:
  `main` starts with `opts_init("progs.dat", COMPILER_QCC, (1024 << 3));`. A later `-std=`
  replaces an earlier one.
- **GMQ-30.2** It defines `__STD_VERSION_MAJOR__` and `__STD_VERSION_MINOR__` as strings: `"1"`
  and `"0"` for `fteqcc` and `qcc`, and GMQCC's own version, `"0"` and `"3"`
  (`util_snprintf(major, 32, "\"%d\"", GMQCC_VERSION_MAJOR);`), for `gmqcc` and `qccx`. Then
  `__NULL__` as `nil`: `ftepp_add_macro(ftepp, "__NULL__", "nil");`.
- **GMQ-30.3** Under `-fftepp-mathdefs`, `if (OPTS_FLAG(FTEPP_MATHDEFS))`, it defines each math
  constant of `ftepp_math_constants` not yet defined: `M_E`, `M_LOG2E`, `M_LOG10E`, `M_LN2`,
  `M_LN10`, `M_PI`, `M_PI_2`, `M_PI_4`, `M_1_PI`, `M_2_PI`, `M_2_SQRTPI`, `M_SQRT2`,
  `M_SQRT1_2` and `M_TAU`, each as the decimal text the table gives (`M_PI` is
  `3.14159265358979323846`). A `-f` flag is the option's text after `-f` put through
  `util_strtocmd`, upper case with `_` for `-`, and `-fno-NAME` clears what `-fNAME` sets; the
  last one wins. A module's own defines (`-D`) come after these, so one of them may give a name
  another body.

## GMQ-31 Enumerations

**Source:** `parser.cpp`, `parse_enum`, at the commit above. `tests/enum.qc`.

### Behaviour

- **GMQ-31.1** `enum` is followed by `{` or `:`, else "expected `{` or `:` after `enum`
  keyword", so an enum has no name. Each name is a constant float made and added as a global
  before its value is read: `var->m_constval.vfloat = (flag) ? (num *= 2) : (num ++);
  parser_addglobal(parser, var->m_name, var);`, then `parse_expression_leave`. So a value may
  name the item it gives a value to, which then holds the count: `__ = (__ - 1)` first in an
  enum is -1. The count `num` starts at 0. A value after `=` must be a constant, "constant value
  or expression expected", and the count goes on from it: `num = (var->m_constval.vfloat =
  asvalue->m_constval.vfloat) + 1;`. A `,` may end the list, and an empty list is allowed.
- **GMQ-31.2** After `:` the word is the enum's attribute, not a base type: The words do this:
  - `flag` starts the count at 1 (`num = 1;`) and doubles it before each name with no value, so the
    names are 2, 4, 8 and on.
  - `reverse` numbers the names down to 0 once they are all read, `values[i]-> m_constval.vfloat =
    values.size() - i - 1;`, whatever value was written.
  - Any other word is "invalid attribute `%s` for enumeration".

  The names are floats under every attribute.
- **GMQ-31.3** A name already a field or a global (`parser_find_field`, then
  `parser_find_global`) is "value `%s` has already been declared here: %s:%i", with the file and
  line of the earlier one. FTEQCC makes each name anew (FTEF-17.10).

## GMQ-32 GMQCC's other standards

**Source:** `main.cpp`, `options_parse`'s `-std=` (`COMPILER_FTEQCC` for `fte` and `fteqcc`,
`COMPILER_QCC` for `qcc` and before any), at the commit above; GMQCC's tests whose `.tmpl` names
those standards. The pinned FTEQCC (`fte-team/fteqw` at
`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, as `cargo xtask oracles build` builds it) and id's
`qcc` (the VM oracle's), each given the test's files and options.

### Behaviour

- **GMQ-32.1** Under `-std=fteqcc` and `-std=qcc` GMQCC emulates FTEQCC and id's qcc, and the
  emulation is not exact. A module that names one of those standards is compiled under FTEQCC's
  dialect or id's, so it prints what the real compiler's program prints. Two of GMQCC's tests differ
  under the pinned FTEQCC:
  - In `correct-logic-1`, `correct-logic-1-s` and `correct-vs-short-1`, its program takes a vector
    whose `x` is 0 as false in `&&`, `||` and `!`, only by its `x` (`0, y -> 1 0 1 0 1`). GMQCC's
    takes the whole vector.
  - In `ternary-fte` it reads `a ? b : c` after a string concatenation as FTEQCC binds it and prints
    `1 a=1` on lines of their own. GMQCC's prints `1 a=11 a=21 a=other0 `.
- **GMQ-32.2** What the real compiler refuses is refused under its dialect though GMQCC's
  emulation accepts it. The pinned FTEQCC refuses `enum.qc` ("Unknown value \"__\""),
  `pmacros.qc` ("Unknown value \"gmqcc\"", as it defines no `__STD_FTEQCC__`), `pp_va_args.qc`
  ("expected ;, found [" at `__VA_ARGS__##[0]`) and `perl-logic.qc` ("Unknown value
  \"__builtin_debug_typestring\""); id's qcc refuses `fieldparams.qc`'s builtins file,
  `defs.qh:6:"..." is not a type`. GMQCC's own dialect accepts each (GMQ-21.11, GMQ-30, GMQ-31).

## GMQ-33 Intrinsics

**Source:** `intrin.cpp`, the `intrinsics` table, `intrin::value`, `intrin::func_self`,
`intrin::func_try`, `intrin::do_fold` and each intrinsic's builder; `parser.cpp`,
`parse_sya_operand` (the identifier's lookup) and `parser_close_call` (the fold and
`debug_typestring`); `fold.cpp`, `fold::intrinsic`; `ast.cpp`, `ast_type_to_string_impl` and
`ast_function::generateFunction`; `main.cpp`, `-std=gmqcc`'s `opts_set(opts.werror,
WARN_MISSING_RETURN_VALUES, true)`, at the commit above. GMQCC's test `exponentiation`.

### Behaviour

- **GMQ-33.1** GMQCC builds each intrinsic the first time a program names it, as a function
  `__builtin_NAME` of floats whose code is the AST its builder makes (`value->m_intrinsic = true;`,
  `m_parser->functions.push_back(func)`), and every intrinsic that code calls with it. The
  intrinsics are `isfinite`, `isinf`, `isnan`, `isnormal`, `signbit`, `acosh`, `asinh`, `atanh`,
  `exp`, `exp2`, `expm1`, `mod`, `pow`, `fabs`, `log`, `log10`, `log2`, `logb`, `lshift`, `rshift`,
  `epsilon`, `nan`, `inf` and `ln`. A call in an intrinsic's code (`func_self(name, from)`) takes
  the program's global of that name when it is a function a builtin number initialises
  (`it->m_builtin < 0`), then the intrinsic so named, then the one whose alias it is. What each
  computes is its builder's code, not the comment above it: The functions are:
  - `fabs` is `x <= 0 ? -x : x`.
  - `epsilon` starts from 0 and halves it while `1 + eps * 2 != 1`, so it returns 0.
  - `inf` is `0 / 1`, so 0.
  - `nan` is `0 / 0`.
  - `mod` is `a - b * (sign * floor(sign * (a / b)))`, `sign` being -1 when `a / b < 0` and 1 else.
  - `pow(b, e)` is 1 at `e == 0`, `b` at `e == 1`, `1 / pow(b, -e)` below 0 and `pow(b, e / 2)`
    squared from 1 up. Below 1 it is a search halving between 0 and 1 by `sqrt` until `fabs(mid - e)
    > 0.00001` fails.
  - `exp` sums `(acc *= x / i)` from 1 for `i` from 1 below 200.
  - `ln(power, base)` is the continued fraction of the logarithm. It starts with `if (power <= 0 ||
    base <= 0) return nan();`. It takes `1 / power` and multiplies the sign by -1 twice when `power
    < 1` (so a logarithm below 1 is positive:

  `log2(0.5)` is 1), takes `1 / base` when `base < 1`, and stops when `whole <= 1 + eps`; `log`,
  `log10` and `log2` are `ln(x, 2.7182818284590452354)`, `ln(x, 10)` and `ln(x, 2)`; `logb` is
  `log_variant("log2", 2)`, the same function as `log2`; `lshift` and `rshift` are `floor(a * pow(2,
  b))` and `floor(a / pow(2, b))`. Here the intrinsics a module names are written as QuakeC in two
  files the module is compiled with: their declarations before its first file and their functions
  after its last, the module analysed again with them.
- **GMQ-33.2** A name no definition, field or label has is looked up among the intrinsics:
  `__builtin_NAME` by its name, and any name by the alias the table gives it (`isfinite` to
  `logb`; `lshift`, `rshift`, `epsilon`, `nan`, `inf` and `ln` have none), which warns "using
  implicitly defined builtin `__builtin_NAME' for `NAME'" (`WARN_BUILTINS`). `**` with no
  builtin `pow` calls the intrinsic `pow` (GMQ-25.3).
- **GMQ-33.3** A call of an intrinsic whose arguments are all constants, as many as the table
  gives it, is the float C's `<math.h>` gives of them (`fold_can_1`, `do_fold`,
  `fold::intrinsic`): `isfinite`, `isinf`, `isnan`, `isnormal` and `signbit` 1 or 0, `acoshf`,
  `asinhf`, `(float)atanh`, `expf`, `exp2f`, `expm1f`, `fmodf`, `powf`, `fabsf`, `0.0f / 0.0f`,
  the float epsilon and `1.0f / 0.0f`. So `__builtin_epsilon()`, `__builtin_nan()` and
  `__builtin_inf()` written in a program are always folded, and differ from what the functions
  return when `ln` calls them. The `log`s, `ln` and the shifts are not folded.
- **GMQ-33.4** A call in an intrinsic's code that finds no function is the error "need function
  `NAME', compiler depends on it for `__builtin_FROM'" (`QCD-4.87`), FROM the intrinsic whose
  code calls it, as `pow` and `acosh` do `sqrt` in a program with no builtin `sqrt`.
- **GMQ-33.5** **Withdrawn** 2026-12-09: it gave "failed to generate function __builtin_atanh"
  alone, but GMQCC reports the function's end reached first, and with that warning no error
  generates the function; replaced by GMQ-33.8.
- **GMQ-33.6** `__builtin_debug_typestring(x)` is the string constant `ast_type_to_string` writes of
  `x`'s type. It makes no code of `x`. It writes:
  - a simple type's name (`void`, `string`, `float`, `vector`, `entity`);
  - `.` and a field's type;
  - `*(` a pointer's `)`;
  - a function's return type and its parameters' types in parentheses with `, ` between;
  - an array's element type and `[N]`.

  With other than one argument it is the error "intrinsic __builtin_debug_typestring requires
  exactly 1 parameter".
- **GMQ-33.7** An intrinsic's code is the AST its builder makes (`new ast_value(ctx(), "x",
  TYPE_FLOAT)`), which the preprocessor never reads, so no macro of the program changes a name
  in it. Here the intrinsics are compiled from source: their declarations name no parameter, and
  their definitions, the module's last file, start with an `#undef` of every word they use.
- **GMQ-33.8** `atanh`'s code, `0.5 * log((1 + x) / (1 - x));`, returns nothing, so its end is
  reached from its first block (GMQ-34.2): "control reaches end of non-void function
  (`__builtin_atanh`) via entry", at the place the program first names it, whatever it is called
  with. GMQCC makes it there (`m_parser->functions.push_back(func)`). So it is generated after the
  function that first names it and before the next (GMQ-34.1), each of its findings reported at that
  place. Under `-std=gmqcc` the error fails it, "failed to generate function __builtin_atanh", and
  no function after it is generated. A report that does not fail it (`-Wno-error`,
  `-Wno-missing-return-values`) leaves it a function of the program, with the intrinsics it calls.

## GMQ-34 Code generation's checks

**Source:** `ast.cpp`, `ast_function::generateFunction`, `ast_block::codegen` and
`starts_a_label`, `ast_ifthen::codegen`, `ast_ternary::codegen`, `ast_binary::codegen`,
`ast_loop::codegen`, `ast_switch::codegen`, `ast_label::codegen` and `ast_goto::codegen`;
`fold.cpp`, `fold::cond`; `parser.cpp`, `parse_return`, `parse_function_body` and
`parser_finish`; `conout.cpp`, `vcompile_warning`; `main.cpp`, `options_parse`; `opts.cpp`,
`opts_setdefault`, `opts_setoptimlevel` and `opts_backup_non_Wall`; `opts.def`; at the commit
above. Each case below was compiled with the pinned GMQCC on 2026-12-09, `void main() { }`
first, with `-std=gmqcc` and the options it names.

### Behaviour

- **GMQ-34.1** Once every file is parsed with no error, `parser_finish` generates each function in
  the order the parser made it: a function with a body when its body starts, an intrinsic where the
  program first names it (GMQ-33.8). An `[[accumulate]]` body adds to the function its first body
  made. A function whose generation fails is "failed to generate function NAME" (`QCD-4.92`), and no
  function after it is generated. A warning is reported as `vcompile_warning` has it:
  - nothing when it is off (`opts.warn`);
  - a warning when it is no error (`opts.werror`);
  - an error that fails what found it when it is one and `-fbail-on-werror` is on;
  - an error that goes on with `-fno-bail-on-werror`.

  Both warnings here, `missing-return-values` and `unreachable-code`, are on before any option,
  neither an error, and bailing is on (`opts_setdefault`). The options are read in order: The
  switches are:
  - `-std=gmqcc` or `-std=default` makes `missing-return-values` an error (`opts_set(opts.werror,
    WARN_MISSING_RETURN_VALUES, true)`) and turns `-fshort-logic` on.
  - `-WNAME` and `-Wno-NAME` turn one on and off.
  - `-Werror-NAME` and `-Wno-error-NAME` make it an error or not.
  - `-Wall` and `-Wnone` turn every warning on and off.
  - `-Werror` (`-Werror-all`) and `-Wno-error` (`-Wno-error-all`) make every one an error or not.

  The two here are among those `-Wall` and `-Werror` take, since they stand after `WARN_DEBUG`. A
  name is read in any case, `-` as `_`. Here an error before generation is any error but a "return
  without value" that goes on.
- **GMQ-34.2** A function reports "control reaches end of non-void function (`NAME`) via LABEL"
  (`missing-return-values`; `QCD-4.89`, `QCD-7.119`) when all of these hold:
  - It returns a value and has no `return =` (`m_return_value`).
  - Its last block is open (`!m_curblock->m_final`).
  - That block is the function's first, `entry`, or a jump goes to it (`m_entries`).

  LABEL is the block's name: `entry`, a label's name, or nothing for any other block, which
  `makeLabel` names only under `-dump`. A `return`, a `goto`, a `break` and a `continue` end their
  block, and an `[[accumulate]]` body goes on in the block the body before it ended in. `float f() {
  }` and `void g() { } float f() { g(); }` are reached via entry; `float f() { return 1; }` and
  `float f(float a) { return = a; }` (`-freturn-assignments`) are not.
- **GMQ-34.3** An `if` makes a block of each branch it has, and the code after it a block the
  branches jump to. The exception is when both branches are there and both end. The code after then
  goes on in the second branch's ended block. With `-Oconst-fold-dce` a condition that is a float
  constant (`fold::cond`: `isfloat(condval) && fold_can_1(condval)`) makes only the branch it takes,
  in the block before, or nothing when that branch is absent. `-Oconst-fold-dce` is on from `-O2`,
  with `-Oall` and `-Oconst-fold-dce`, and off below `-O2` and with `-Ono-const-fold-dce`; a level
  is `strtol` of the value made 32 bits, and the value is the rest of `-O` or the next argument.
  `float f(float x) { if (1) return 1; }` is reached via nothing at `-O1` and not at `-O2`; `if (0)
  return 1;` alone is reached via entry at `-O2`.
- **GMQ-34.4** A `?:` makes a block of each value and ends in a block both jump to. When
  `-Oconst-fold-dce` folds its constant condition, it makes only the value taken. `&&` and `||` with
  `-fshort-logic` or `-fperl-logic` end in a block of their own. So `float f(float a) { a && a; }`
  is reached via nothing, and with `-fno-short-logic` via entry.
- **GMQ-34.5** A loop makes a block of its condition before the body, the body, its condition after
  the body and its step. The code after it is `after_loop`. A jump goes there from a condition,
  constant or not, and from a `break`: `while (1) { }`, `while (1) { return 1; }`, `do { } while
  (1);` and `while (1) { break; }` reach the end, `for (;;) { }` does not. A `switch` with no case
  makes nothing but its operand. Else each case with a value is a block of its own. The default's
  code goes on in the block of the last test (or the block before when every case is the default).
  The code after the switch is `after_switch`. A jump goes there:
  - from a `break`;
  - from the end of the last case after the default when it is open;
  - when no case follows the default (which it falls to) and it is open, from the end of the
    default's code;
  - with no default, from the end of the last test.

  A label starts a block named as it is, which the block before jumps to when it is open, and which
  every `goto` naming it jumps to.
- **GMQ-34.6** `return;` in a function that returns a value, before any `return =` of the
  function is parsed, in its body or a body an `[[accumulate]]` body adds to, is "return without
  value" (`missing-return-values`; `QCD-4.90`, `QCD-7.120`), at the `return`.
  The parser goes on (`(void)!parsewarning`), so each is reported, and as an error that bails it
  stops any function being generated (GMQ-34.1).
- **GMQ-34.7** A statement of a block after the block has ended that does not start a label (a
  label, or a block whose first statement starts one) is "unreachable statement"
  (`unreachable-code`; `QCD-4.91`, `QCD-7.121`) and makes no code. These are no statements of a
  block:
  - a local with no value;
  - a `const` local whose value is a constant;
  - a `static` local (`parse_variable` makes their values initial values, no expression);
  - `;` and a block of none of them.

  Each other local given a value is one, reported where its statement starts. `float f() { return 1;
  float y = 2, z = 3; }` reports two.
- **GMQ-34.8** Divergence: with `-debug`, `-dump` or `-dumpfin`, `ast_function::makeLabel` names
  each block and value GMQCC's IR makes `PREFIX` and a count of them all
  (`if (!OPTS_OPTION_BOOL(OPTION_DUMP) && !OPTS_OPTION_BOOL(OPTION_DUMPFIN) &&
  !OPTS_OPTION_BOOL(OPTION_DEBUG)) { return nullptr; }`), so "via LABEL" names a block such as
  `endif12`. The count numbers GMQCC's own IR, which these options print for GMQCC's developers
  and which our compiler does not make; our report names the block as it is without them.

## GMQ-35 The settings file

**Source:** `opts.cpp`, `opts_ini_init`, `opts_ini_parse`, `opts_ini_load`, `opts_ini_bool`,
`opts_ini_next`; `opts.def`; `main.cpp`, `options_parse` (`-config=`), at the commit above.

### Behaviour

- **GMQ-35.1** After its command line GMQCC reads one settings file in the directory it runs in:
  the one the last `-config=FILE` names (`options_long_gcc("config", ...)`, only `-config=FILE`),
  else `gmqcc.ini`, else `gmqcc.cfg` (`if (!(ini = fopen((file = "gmqcc.ini"), "r"))) if (!(ini
  = fopen((file = "gmqcc.cfg"), "r"))) return;`). Its settings come after the command line's.
- **GMQ-35.2** A line, its spaces trimmed (a byte-order mark first skipped), that starts `;` or `#`
  is a comment; `[NAME]` starts a section; `NAME = VALUE` or `NAME : VALUE`, `VALUE` ending at a `;`
  after a space, is a setting of the section. A setting whose name is one of `opts.def`'s, written
  exactly so (`DARKPLACES_STRING_TABLE_BUG`, not `darkplaces-string-table-bug`), sets it:
  - under `[flags]` a flag, as `-fNAME`;
  - under `[warnings]` a warning, as `-WNAME`;
  - under `[errors]` a warning's error, as `-Werror-NAME`;
  - under `[optimizations]` an optimization, as `-ONAME`.

  The value `true`, or a number (`strtol`) that is not 0, sets it on, and anything else off, as the
  option's `no-` form.
- **GMQ-35.3** GMQCC prints `FILE:LINE:0: error: TEXT` of the file when a line is a setting, or
  is none of the forms above, and builds on: `LINE` is the first such line, since a setting's
  load always returns its text (`vec_push(error, '\0'); return error;`), empty when it has no
  problem; `TEXT` is the last setting's: "invalid_section `NAME`" of a section other than
  `includes`, `flags`, `warnings` and `optimizations` (so of `[errors]` with a name it does not
  have), or "invalid_variable `NAME` in section: `SECTION`". A file with neither prints nothing.
- **GMQ-35.4** Under `[includes]`, a line names a file, read as the first is, its settings in their
  place; `FILE` is then the last file opened, and `TEXT` "failed to open file \`NAME' for inclusion"
  of one that is not. The included file is read with the include's text as its error handle
  (`opts_ini_parse(file, &opts_ini_load, &error, parse_file)`). So the include's text is the
  included file's last setting's. The "expected something" appended after it shows only when the
  included file had a line of no setting and no setting.
- **GMQ-35.5** Divergence: a file that includes one being read makes GMQCC read it again without
  end; we read nothing more of it.
