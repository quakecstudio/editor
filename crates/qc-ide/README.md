# qc-ide

What the editor can tell you about QuakeC code: where a name is defined, who uses it, what could come next, and what
is wrong.

The desktop app and the [language server](../../apps/lsp/README.md) both ask this crate. So you get the same answers
in QuakeC Studio as in VS Code, Zed or Neovim. It knows nothing of screens or protocols. An answer is a path and a
range of bytes, and the caller turns that into a line and a column.

The design comes from rust-analyzer, whose `ide` crate has the same place.

- **Layer:** L3 semantics. [`qc-sema`](../qc-sema/README.md) works out what the code means, and
  [`qc-engines`](../qc-engines/README.md) knows the engines.
- **Spec sections:** none of its own. The tests cite the statements that an answer rests on.

## How it works

An **`AnalysisHost`** has one project open.

- It keeps a separate `qc_sema::Db` for each module, because each module compiles its own files in its own order.
- Two modules can share a file, such as `defs.qc`. Then finding uses and renaming cover both.
- `set_overlay` gives it the text of a file that is open in the editor. That text is used in place of the disk's.
- An edit to `quakec.toml` or a `.src` file opens the project again. Modules whose files are the same keep their work.
- A file that no module compiles is read as a module of its own while it is open.

## What it answers

| Feature | Method | File |
| --- | --- | --- |
| Go to definition, find references | `definition`, `references` | `navigation.rs` |
| Rename | `prepare_rename`, `rename` | `rename.rs` |
| Hover | `hover` | `hover.rs` |
| Completion | `completions` | `completion.rs` |
| Colours that depend on meaning | `highlights` | `highlight.rs` |
| Parameter names shown in a call | `parameter_hints` | `hints.rs` |
| Problems | `diagnostics`, `all_diagnostics` | `diagnostics.rs` |
| Quick fixes | `code_actions` | `actions.rs` |
| Models and sounds that the code loads | `precaches` | `diagnostics.rs`, `actions/precache.rs` |
| Outline of a file, and every name in the project | `document_symbols`, `workspace_symbols` | `symbols.rs` |
| Parts that can be folded away | `folding_ranges` | `highlight.rs` |
| Formatting | `formatted` | `format.rs` |

`host.rs` has the `AnalysisHost`. Its folder has the parts:

| Place | What is there |
| --- | --- |
| `host/open.rs` | Reading the project, and reading it again when a file that shapes it changes |
| `host/overlay.rs` | The text of the files that are open in the editor |
| `host/module.rs` | One module, and the analysis of it |
| `host/facts.rs` | What the project's file says of the project as a whole |
| `host/build.rs` | What a compiler needs to build the modules |

`guess.rs` guesses which compiler a project is written for. `syntax.rs` has what the features read from the syntax
tree.

Three of them have rules worth knowing:

- **Rename** refuses a name that the engine needs, and a name that comes from a macro. After the edit, it checks that
  the code still means the same. It gives a warning when a map may use the old name.
- **Formatting** changes only the space at the ends of a line. It never joins or splits a line, so the program
  compiles to the same `progs.dat`.
- **Completion** offers only what is declared above the cursor, unless the compiler allows a later one.

## Tests

The tests in `src/tests/` build small projects in memory with `ProjectSpec`. `cargo xtask lsp-corpus` asks the
language server about the whole rerelease.
