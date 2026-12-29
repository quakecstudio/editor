# qc-syntax

The QuakeC parser. It turns one file into a tree that shows its structure: this is a function, these are its
statements, this is a call.

The tree keeps every byte of the file, with its comments and spaces. So the formatter can write the file again,
and the editor can change one part and leave the rest as it was.

The parser never fails. Code that is wrong gives a diagnostic and an error node, and the parser goes on with the
next statement or declaration. The editor needs this, because code is wrong most of the time while you type.

- **Layer:** L2 syntax. It reads tokens from [`qc-lexer`](../qc-lexer/README.md), and asks
  [`qc-preproc`](../qc-preproc/README.md) where a directive ends.
- **Spec sections:** QC-10 to QC-15 of [`language.md`](../../docs/spec/language.md) for id's language, and the
  [`dialect-*.md`](../../docs/spec/README.md) files for what FTEQCC and GMQCC add. The errors are QCD-3 and QCD-6 of
  [`language-diagnostics.md`](../../docs/spec/language-diagnostics.md).

It is written from the spec. Three files are ported from FTEQCC: `c_scalar.rs`, `flags.rs` and
`parser/reacc.rs`.

## Which function to call

| Function | What it reads |
| --- | --- |
| `parse`, `parse_with` | A file as it is written. The editor uses this |
| `parse_module_source` | The same, for the first file of a module, which may start with a `#!` line |
| `parse_preprocessed` | Text that the preprocessor wrote. The compiler uses this |
| `parse_preprocessed_after` | The same, with what the files before it declared |

In a file as it is written, macros are still names, and both sides of an `#ifdef` are in the tree. A line that starts
with `#` is kept, but the parser steps over it.

Each function gives a `Parse`. It holds the tree, the diagnostics, and the compiler flags and keywords that were in
force at each place.

## The tree

- A **`SyntaxNode`** is one piece of the program, such as a statement. It knows its parent and its children.
- A **`SyntaxToken`** is one word or mark. Its text is bytes, because a QuakeC file states no encoding.
- **`ast`** is a view of the same tree with a type for each kind of node. It has methods such as "the name of this
  function".

The design comes from rust-analyzer's `rowan`.

## Types and names

FTEQCC knows every type's name while it parses. This parser reads a file before any name is looked up. So it tells
a declaration from an expression by the shape of the tokens. `parse_preprocessed_after` is given the type names of
the files before it.

## Where things are

| Place | What is there |
| --- | --- |
| `parser/mod.rs` | The parser: a function for each construct |
| `parser/fte.rs` | The declarations, types and terms that FTEQCC adds |
| `parser/reacc.rs` | The older syntax that FTEQCC reads under `-Facc` |
| `input.rs` | The tokens as the parser sees them, with comments and directives set aside |
| `kind.rs` | Every kind of node and token |
| `tree.rs`, `ast.rs` | The tree, and the typed view of it |
| `flags.rs` | The compiler flags in force at each token |
| `c_scalar.rs` | C's type words, such as `unsigned long` |
| `binum.rs` | The number of a builtin function, as `#1` gives it |
| `recovery.rs` | A check that one mistake does not spoil the rest of the file |

## After a mistake

- The parser skips to the end of the statement or declaration, or to a line that plainly starts a new one.
- A line at the left margin that looks like a declaration ends the function before it. So a missing `}` spoils only
  its own function.
- Each statement or declaration reports only its first error, as `qcc` does.
- Nesting has a limit, so no file can use up the stack.

## Tests

The tests are in `src/tests/`:

- Any bytes give a tree, and the tree gives back the same bytes.
- When one token of a correct file is deleted, the declarations before it parse as they did. So do those from two
  after it on.

`cargo xtask parse-corpus` parses whole codebases, and `cargo xtask fuzz parser` feeds it broken programs.
