# qc-ide

The editor features of QuakeC Studio over the semantic model, with no protocol: go-to-definition,
find-references, rename, hover (with the engine-target database's entry for a builtin),
completion, semantic highlighting, parameter-name inlay hints and diagnostics (LANG-7). The
language server ([`apps/lsp`](../../apps/lsp/README.md)) translates these answers to the
Language Server Protocol, and the desktop editor will read them in process, so a modder gets the
same answers in VS Code, Zed or Neovim as in QuakeC Studio (LANG-9).

This follows rust-analyzer's split of its `ide` crate, which answers questions in its own terms
over the semantic database, from the `rust-analyzer` binary, which owns the protocol, the main
loop and the conversion of offsets to lines and columns. Here every answer is in byte offsets
and paths, and lines, columns and encodings are the front end's.

- **Layer:** L3 semantics. It depends on `qc-sema` and `qc-engines` (L3), `qc-syntax` and
  `qc-project` (L2) and `qc-diag` (L0).
- **Spec sections:** none of its own. It reads the resolution of
  [`language.md`](../../docs/spec/language.md) QC-11 and QC-12 (FTE-22 and FTEF-17 under FTEQCC)
  through `qc-sema`, and the engine tables of
  [`engine-targets.md`](../../docs/spec/engine-targets.md) through `qc-engines`; its tests cite
  the statements its choices rest on.
- **Shipped:** yes.

## How it works

An `AnalysisHost` opens a project directory with `qc_project::open_dir` and keeps one
incremental `qc_sema::Db` per module, since each module compiles its own files in its own order
(QC-23.3). A file several modules compile, such as a shared `defs.qc`, is in each of their
databases, and a definition in it is the same definition in each: its references and its rename
span every such module. The text of a file the editor has open (`set_overlay`) replaces its text
on disk in every module; editing a `quakec.toml` or a `.src` file opens the project again, keeping
the database of each module whose files are unchanged, and a file no module compiles is analysed
as a module of its own while it is open. A module's analysis,
its files' trees as written, its declared builtins and its `W0311` warnings are derived once per
edit.

| Feature | Method | What it reads |
| --- | --- | --- |
| Go-to-definition | `definition` | `ModuleIndex::definition_at`, a later declaration going to the first (QC-11.5) |
| Find-references | `references` | `ModuleIndex::references`, across every module that compiles the definition's file |
| Rename | `prepare_rename`, `rename` | Every declaration and use, a vector's components with it (QC-11.7); refused for a name the engine binds (EDICT-2.2, EDICT-3.2, EDICT-3.4), through a macro (QC-9.7), and unless the edited modules resolve to the same definitions, uses and diagnostics; a function or field a map may name comes with a caution (EDICT-8.2, EDICT-8.6), which the server turns into edits the modder confirms (ADR-0019) |
| Hover | `hover` | The declaration as written, its comment, and for a builtin the target engine's entry and every engine's (ENGT-3.9, ENGT-3.11) |
| Completion | `completions` | The globals declared before the cursor (QC-12.5; all with autoprototyping, FTE-22.3), and the enclosing function's parameters and earlier locals (QC-12.1); after `.` or `->` the members of what the access is made on: a vector's `x`, `y` and `z` (FTE-9.1), a class's and its parents' members then the fields (FTEF-17.3), the fields otherwise (QC-16.6) |
| Highlighting | `highlights` | Each resolved name by what it names, with declaration, constant (QC-11.6, vanilla) and builtin modifiers |
| Inlay hints | `parameter_hints` | The parameter name of each argument (QC-13.5), from the declaration that names them (QC-13.11) |
| Diagnostics | `diagnostics`, `all_diagnostics` | The project graph's, the preprocessor's and parser's, the semantic model's, `W0311` for the target engine, and the editor's own: `W0321` for a local no expression names (QCD-7.115) and `W0322` for a model or sound a call uses that no precache names (QCD-7.116) |
| Precaches | `precaches` | Each model and sound a server module precaches by a string literal or a constant string global, which `qs-workbench` looks up in the project and the game (QCD-7.124) |
| Quick fixes | `code_actions` | A missing builtin declared with its number and signature from the engine table (`E0301`), an unknown field changed to the nearest within two edits (`E0301`, `E0318`, `E0319`), an unused local's declaration removed (`W0321`), a missing precache added to `worldspawn` (`W0322`) |
| Folding | `folding_ranges` | Each block and block comment over several lines (P4-32) |
| Formatting | `format`, `formatted` | Each line indented with tabs to its depth in the blocks, a statement an `if`, `while`, `for`, `else` or `do` governs without braces one more, trailing white space removed, one line break at the end; never joins or splits a line or touches a token, so the program compiles to the same `progs.dat`, and lines in block comments and directives are kept (P4-34) |

A position just after a name names it, as an editor's cursor at the end of a word does.

## Tests

The tests in `src/tests/` build each project in memory through one factory (`ProjectSpec`) and
cite the statement each pins. The language server's tests drive every feature through the
protocol, and `cargo xtask lsp-corpus` drives it against the rerelease.
