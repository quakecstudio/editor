# qc-project

What a QuakeC project is, and which files it compiles. A mod often has more than one program: one for the server,
one for the client and one for the menus. Each is a **module**, with its own list of files, its own compiler dialect
and its own output.

- **Layer:** L2 syntax. It reads directives with [`qc-preproc`](../qc-preproc/README.md).
- **Spec sections:** [`project-file.md`](../../docs/spec/project-file.md), and QC-23 of
  [`language.md`](../../docs/spec/language.md), which is how id's `qcc` reads `progs.src`.
- **Decisions:** [ADR-0008](../../docs/adr/0008-game-directories.md) says where the output goes.

It is written from the spec and is not a port.

## Opening a project

`open` takes a path. The project is described in one of two ways:

- By a file named `quakec.toml`, which lists the modules and their settings.
- By nothing but the code. Then the modules are worked out from the directory or the `progs.src` file.

The result is a `Project` with its `Module`s. A module can say which game it is for. If it does not, the game is
guessed from its files. `Project::stating_games` writes the user's answer into `quakec.toml`.

## Finding a module's files

`build_graph` gives a `FileGraph`: the files in the order they are compiled, and for each one what brought it in.
`progs.src` has two forms:

- **id's form** is a list: the output's name, then the source files.
- **FTEQCC's form** is QuakeC itself, with an `#includelist`.

The graph follows only the directives that decide which files are read, such as `#include` and `#ifdef`. It reads
an FTEQCC file with the preprocessor's own reader, so the two agree. The compilers stop at a file that they cannot
open. The graph reports it and goes on.

## Upper and lower case

A name that differs from the file's only in case opens on Windows and macOS, and fails on most Linux systems. So the
graph warns about it on every system (`W0402`). A PreQCC module is the exception: any case opens and nothing is said.

## Where things are

| Place | What is there |
| --- | --- |
| `open.rs` | Opening a project |
| `project.rs`, `module.rs`, `dialect.rs` | What a project, a module, a dialect and a target are |
| `manifest.rs` | Reading `quakec.toml` |
| `graph.rs` | `build_graph`, which reads the files one after another |
| `graph/form.rs`, `line.rs`, `cursor.rs` | Which form `progs.src` is in, the words of its lines, and how far each file is read |
| `graph/follow.rs` | The directives and pragmas that decide which files are read |
| `graph/find.rs` | Finding the file that a name means |
| `graph/missing.rs` | What is read when a module's source is missing |
| `options.rs` | A module's compiler options |
| `stating.rs` | Writing each module's game into `quakec.toml` |

## Tests

The tests are in `src/tests/`. For any bytes, building a graph ends. Each file comes after the file that brought it
in, and there are never more than `PRJ_MAX_FILES`.

`cargo xtask project-corpus` opens whole codebases and checks each module's files. `cargo xtask fuzz qc-project`
feeds it random bytes.
