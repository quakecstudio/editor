# qc-preproc

The QuakeC preprocessor. It runs the lines that start with `#`, such as `#include` and `#ifdef`, and puts each
macro's text where the macro is used. The parser then reads the tokens that are left.

id's `qcc` has no preprocessor. For code written for it, the only work here is to turn a frame name such as `$run1`
into its number. FTEQCC has a large one, and most of this crate does what FTEQCC does.

- **Layer:** L2 syntax. It reads tokens from [`qc-lexer`](../qc-lexer/README.md).
- **Spec sections:** QC-8 and QC-9 of [`language.md`](../../docs/spec/language.md), FTEF-12, FTEF-14 and FTEF-20 of
  [`dialect-fteqcc.md`](../../docs/spec/dialect-fteqcc.md), and GMQ-30, GMQ-34 and GMQ-35 of
  [`dialect-gmqcc.md`](../../docs/spec/dialect-gmqcc.md).
- **Ported from:** FTEQCC, under [ADR-0017](../../docs/adr/0017-port-fteqcc.md), and GMQCC. Each file's header names
  the C functions. GMQCC's MIT notice is in [`LICENSE-gmqcc.txt`](LICENSE-gmqcc.txt).

## Four words to know

- A **`Preprocessor`** reads one module's files in order. It remembers macros, frames and settings from one file to
  the next, because the compilers do.
- A **`Loader`** opens files. `FsLoader` reads the disk, and `MemoryLoader` is for tests.
- A **`FileOutput`** is what one file gave: its tokens, its diagnostics, and the settings that changed on the way.
- A **`PpToken`** is a token that knows where it came from. A token from a macro knows both the macro's text and the
  place that used the macro, so an error can point at either.

## Reading a file

1. Make a `Preprocessor` with a `Loader`, and tell it the dialect, the names that are defined, the include
   directories and the command line.
2. Call `preprocess_file` for each file of the module, in the order they are compiled.
3. Give each `FileOutput` to the parser. `Preprocessor::origin` finds the place in the source for any token.

FTEQCC sometimes reads a module twice. `Preprocessor::restart` begins the second reading. It forgets the macros and
keeps the frames.

## How FTEQCC's way differs

FTEQCC works on text and not on tokens. This matters in three places, and the code follows it in each:

- A directive is read as bytes, wherever FTEQCC meets one. That can be inside a macro's text.
- A macro is kept as text. A use writes the text out again, and that text is then lexed.
- A `#pragma` can change a compiler flag or a keyword in the middle of a file. So `FileOutput` lists each change with
  the place where it starts.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs`, `run.rs` | `Preprocessor`, and how it reads a file and a module |
| `output.rs`, `macros.rs` | What one file gives, and the macros known so far |
| `walk.rs`, `token_stream.rs` | Going over the tokens of a file |
| `vanilla_directive.rs`, `vanilla_macro.rs` | The directives and macros of a vanilla file |
| `frames.rs` | Frame names, such as `$run1`, and their numbers |
| `source.rs` | Opening files, and naming a place in one of them |
| `cond.rs` | Working out an `#if` |
| `fte_directive.rs` | FTEQCC's directives, with a file under `fte_directive/` for each kind |
| `fte_directive/load.rs` | Turning a file's bytes into the text that FTEQCC reads |
| `fte_directive/graph.rs` | The same reader for [`qc-project`](../qc-project/README.md), which asks only what files are included |
| `fte_macro.rs` | FTEQCC's macros. `fte_macro/` has a file for each step: the definition, the arguments of a use, and the writing |
| `fte_pragma.rs`, `fte_warning.rs` | What a `#pragma` sets |
| `fte_options.rs`, `fte_cmdline.rs` | FTEQCC's command line, and what it says about a wrong one |
| `compiler_flags.rs`, `fte_keywords.rs` | The flags and keywords in force at each token |
| `fte_tables.rs` | FTEQCC's lists of flags, keywords, opcodes and targets |
| `fte_line.rs` | Where a directive's text ends, for the parser |
| `build_env.rs` | What a build reads from the computer: the time, a random number, and `git` |
| `build_file.rs` | The files that `#merge` and `#datafile` bring in |
| `gmqcc_options.rs`, `gmqcc_config.rs` | GMQCC's command line and its settings file |

## Tests

The tests are in `src/tests/`. These hold for random text:

- Text with no directive and no `$` comes out as the lexer's own tokens.
- A token from a macro has the macro's text, and its origin is the place that used the macro.

`cargo xtask lex-corpus` runs it on whole codebases, and `cargo xtask fuzz qc-preproc` feeds it random bytes.
