# qc-lexer

Splits QuakeC text into tokens: names, numbers, strings, vectors, punctuation, and commands that start with `$`,
such as `$frame`. It is the first stage of the compiler. The preprocessor and the parser both read its tokens.

It always reads to the end of the file. Text that it cannot read becomes a diagnostic, and it goes on after it.

No word is a keyword here. `if` is a name like any other, because in QuakeC only the parser can tell.

- **Layer:** L2 syntax.
- **Spec sections:** QC-1 to QC-8 of [`language.md`](../../docs/spec/language.md), and FTE-5 to FTE-8, FTE-19, FTE-20
  and FTEF-13 of the [`dialect-*.md`](../../docs/spec/README.md) files.

It is written from the spec, but for `fte_string.rs`, which is ported from FTEQCC. The spec's test cases were
recorded from id's `qcc`, and the tests here check them.

## Which function to call

| Function | When |
| --- | --- |
| `lex` | The code is written for id's `qcc` |
| `lex_with` | The code is written for the `Dialect` that you name |
| `lex_flagged` | FTEQCC's compiler flags change how the text is read |

A dialect changes which tokens exist. FTEQCC has more operators, such as `+=` and `->`, more ways to write a number,
and more kinds of string. Its longer operators are tried first, so `+=` is one token and not two.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | The functions above, and the `Lexer` that goes over the text |
| `dialect.rs` | `Dialect`: which compiler the code is written for |
| `token.rs`, `punct.rs` | What a token is, and the punctuation marks |
| `name.rs`, `literal.rs`, `frame.rs` | Reading a name, a string, vector or character, and a `$` command |
| `number.rs`, `convert.rs`, `atof.rs` | Reading a number, and working out its value as C does |
| `trivia.rs` | Stepping over spaces and comments |
| `fte_string.rs` | FTEQCC's strings: their prefixes, their escapes and the bytes they make |
| `flags.rs` | The FTEQCC compiler flags that change how text is read |
| `ngraph.rs` | GMQCC's digraphs and trigraphs, such as `??(` for `[` |
| `directive.rs` | The names of the preprocessor's directives and pragmas, which three crates need |

The diagnostics are in [`qc-diag`](../qc-diag/README.md). This crate gives them out again under its own name.

## Tests

The tests are in `src/tests.rs`. These hold for random bytes:

- Lexing ends. Each token is inside the text, and after the token before it.
- A token's own text gives the same token.
- A byte's line is one more than the number of line feeds before it.

`cargo xtask lex-corpus` lexes whole codebases.
