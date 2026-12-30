# Projects and the project file

Prefix: `PRJ` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

Describes what a QuakeC Studio project is:

- the `quakec.toml` file that declares its modules (server QuakeC, client QuakeC and menu QuakeC,
  LANG-3 and LANG-10);
- what is opened when there is no `quakec.toml`;
- how each module's ordered file graph is built from its `progs.src`.

Implemented by `qc-project`.

The project file is this project's own definition; no compiler or engine reads it. The
`progs.src` list form is id's (QC-23 in [`language.md`](language.md), from `qcc/qcc.c`, `main`
and `qcc/cmdlib.c`, `COM_Parse` in
[id-Software/Quake-Tools](https://github.com/id-Software/Quake-Tools) at commit
`c0d1b91c74eb654365ac7755bc837e497caaca73`). The source form, `#includelist`, the pragmas and
`#if` are FTEQCC's, read on 2026-10-16 from `engine/qclib/qccmain.c` (`QCC_main`,
`QCC_ContinueCompile`, `QCC_RegisterSourceFile`), `engine/qclib/qcc_pr_lex.c`
(`QCC_PR_Precompiler`, `ParsePrecompilerIf`, `QCC_PR_FalsePreProcessorIf`,
`QCC_FindBestInclude`, `QCC_JoinPaths`, `QCC_PR_SimpleGetToken`),
`engine/qclib/qcc_cmdlib.c` (`QCC_COM_Parse`) and `engine/qclib/qcctui.c` (`QCC_FileSize`,
`QCC_ReadFile`) of [fte-team/fteqw](https://github.com/fte-team/fteqw)
at commit `f937b9d88f71fc4429db5fe56c6a98d922711b2e`, the commit QC-9 cites. FTEQCC is not a
registered upstream ([`../porting.md`](../porting.md#upstreams)), so nothing here is ported
from it: these statements are this project's rules, written to agree with FTEQCC on every
`progs.src` in the corpus. Output paths follow
[ADR-0008](../adr/0008-game-directories.md).

Paths in this file are relative to the project directory unless a statement says otherwise.
"Resolved against a directory" means joined to it, with `.` components removed and each `..`
folded into the name before it, so one file has one path.

## PRJ-1 Opening a project

**Source:** this project. Prior art: Cargo opens the directory holding `Cargo.toml`; FTEQCC
compiles `progs.src` in its source directory when given no file (`QCC_main`).

### Behaviour

- **PRJ-1.1** Opening a directory that holds `quakec.toml` opens that file (PRJ-2), and the
  directory is the project directory. Opening a `quakec.toml` file directly does the same.
- **PRJ-1.2** Opening a directory without `quakec.toml` opens a bare project: its modules are
  the directory's `progs.src`, then its `csprogs.src` if there is one, then every source file
  either registers with `#pragma sourcefile` (PRJ-5.7), each read once in that order. A
  directory with neither `quakec.toml` nor `progs.src` is an error and opens nothing.
- **PRJ-1.3** Opening any other file opens a bare project of that file and the source files
  it registers, with the file's directory as the project directory.
- **PRJ-1.4** A bare project's name is the project directory's name (`project` when it has none),
  its mod name (PRJ-2.3) is that name when it is a valid mod name and `mod` otherwise, its dialect
  is `vanilla` and its target is `quake`. Each module's name is its source's path relative to the
  project directory, with `/` between components and without the extension when that is `.src`. Its
  kind comes from its declared output (PRJ-3.3). It has no defines and no include directories.
- **PRJ-1.5** In a bare project, a file in source form (PRJ-4.1) is a list of programs when all of
  these hold:
  - It compiles no file but itself.
  - It declares no output.
  - It registers at least one source file.

  FreeCS's top-level `progs.src` is one. Such a file is not a module, and the files it registers
  are.
- **PRJ-1.6** A file's project directory is the nearest directory, from the file's own up to
  the root, that holds `quakec.toml` or `progs.src`; a file with no such directory above it
  has none. Opening a file from outside the app (Finder) opens that project, as Cargo finds
  the `Cargo.toml` above the current directory.
- **PRJ-1.7** The command line opens the project at the absolute path of the directory it is
  given, made against the working directory, as the MCP server does: `.` is the directory the
  command runs in, with its name, so `quakec-ide build` run in `mymod` builds to `build/mymod/`.
  The project's reading itself never consults the working directory: a path with no name it is
  given is PRJ-1.4's `project` and `mod`.
- **PRJ-1.8** The app, the command line and the MCP server read a bare project in the dialect they
  are given (`--dialect`), and with none in the dialect its sources are guessed to be written in, in
  place of PRJ-1.4's `vanilla`. That guess is `fteqcc` when either of these holds:
  - A module of the project read in the vanilla dialect has an error that is a sign of FTEQCC's
    QuakeC: an unknown escape (`E0103`), punctuation (`E0105`) or directive (`E0108`), or an FTEQCC
    construct (`E0510`).
  - The FTEQCC dialect reports fewer errors and warnings than the vanilla dialect's errors, and has
    fewer errors read in the FTEQCC dialect. This counts the errors of its file graph (PRJ-6) and
    the syntax errors of each of its files in each dialect.

  It is `vanilla` otherwise. So a vanilla mod with an ordinary mistake that FTEQCC forgives, such as
  a missing last `;`, stays vanilla. The guess is made once when the project opens and kept as its
  files change. When the app asks for the games of a bare project (PRJ-2.23) it asks its dialect
  with them, the guess chosen, and Save writes the answer into the new `quakec.toml` as the
  project's `dialect` (PRJ-2.25).
- **PRJ-1.9** A module read in the vanilla dialect that does not build, and that PRJ-1.8 would
  guess is FTEQCC's, reports after its errors a warning with the code `dialect` that the project
  may need `dialect = "fteqcc"` in its `quakec.toml`.

## PRJ-2 quakec.toml

**Source:** this project; the format is [TOML 1.0](https://toml.io/en/v1.0.0).

```toml
[project]
name = "Copper"            # optional; default: the project directory's name
mod = "copper"             # optional; default as for a bare project (PRJ-1.4)
base = "hipnotic"          # optional; the add-on of the game the mod is built on (PRJ-2.13)
dialect = "fteqcc"         # optional; vanilla (default), fteqcc, gmqcc or preqcc
target = "quake"           # optional; quake (default), quakespasm, ironwail, vkquake,
                           # rerelease, fte or dp
title = "Copper"           # optional; the mod's name in the engines' Mods menu (PRJ-2.15)
game = "quake"             # optional; quake, quakeworld or hexen2; default: PRJ-3.15
default_module = "server"  # optional; the module played when none is chosen (PRJ-2.22)

[[module]]
kind = "ssqc"              # required; ssqc, csqc or menuqc
src = "progs.src"          # required; the module's progs.src, or a root source file
name = "server"            # optional; default: the kind
dialect = "fteqcc"         # optional; default: the project's
target = "fte"             # optional; default: the project's
output = "build/copper/progs.dat"  # optional; default: PRJ-3.7
game = "quakeworld"        # optional; default: the project's, else PRJ-3.15
defines = ["CSQC", "VERSION=2"]    # optional; macros defined before the first file
fixed = ["CSQC"]                   # optional; names no file's #define or #undef changes (PRJ-5.19)
include_dirs = ["lib"]             # optional; searched after the including file's directory

[[task]]
name = "pack"              # required; unique in the project
command = "make pak"       # required; run by the user's shell in the project directory

[[action]]
label = "Grappling hook"   # required; the key setup menu's name for it (PRJ-2.16)
impulse = 22               # one of impulse (1 to 255) and command
command = "+hook"
```

### Behaviour

- **PRJ-2.1** `quakec.toml` holds an optional `[project]` table and one or more `[[module]]` tables
  with the keys above and no others. Each of these is an error that names the file, and the project
  does not open:
  - a key that is not listed;
  - a value of the wrong type;
  - a value outside its list;
  - a file that is not valid TOML;
  - a file with no `[[module]]`.
- **PRJ-2.2** **Withdrawn** (P2-29, #407): it allowed only four targets. Replaced by PRJ-2.8
  for `dialect` and PRJ-2.9 for `target`.
- **PRJ-2.3** The mod name is the single directory name ADR-0008 puts the build output in.
  It is valid when it is not empty, is not `.` or `..`, and holds no `/`, `\` or `:`. An
  invalid `mod` is an error.
- **PRJ-2.4** Module names are unique within a project; a repeated name is an error. A
  module without `name` is named after its kind.
- **PRJ-2.5** `src`, `output` and each `include_dirs` entry are relative paths resolved
  against the project directory. An absolute `src`, `output` or include directory (one with
  a root, such as `/x`, or on Windows a drive), or an `output` with a `..` component, is an error, so build
  output never leaves the project.
- **PRJ-2.6** Each `defines` entry is `NAME` or `NAME=VALUE`, where `NAME` is a QuakeC name
  (QC-3.1); `NAME` alone defines the macro with an empty body. Any other entry is an error.
- **PRJ-2.7** A module's `#pragma sourcefile` lines (PRJ-5.7) add no modules: the modules of
  a project with `quakec.toml` are exactly those it declares.
- **PRJ-2.8** **Withdrawn** (#1173): it allowed only three dialects. Replaced by PRJ-2.17.
- **PRJ-2.9** `target` is one of `quake` (id's engine, which the preview host follows),
  `quakespasm`, `ironwail`, `vkquake`, `rerelease` (the 2021 KEX engine, a compile target
  only, ENG-8), `fte` and `dp`; each selects an engine of the engine-target database
  (`engine-targets.md`, ENGT-3.5 and ENGT-3.6). A module without its own `target` takes the
  project's.
- **PRJ-2.10** Zero or more `[[task]]` tables each name a command (P4-36, UI-20): `name`
  and `command` are both required strings. Task names are unique within a project and not
  empty; a repeated or empty name is an error. A bare project has no tasks.
- **PRJ-2.11** A task runs its `command` as one command line of the user's shell, in the
  project directory: on Unix `$SHELL -c` (`/bin/sh` when `SHELL` is unset or empty), on
  Windows `%COMSPEC% /C` (`cmd.exe` when unset). It ends with the shell's exit status.
- **PRJ-2.12** A module whose `src` cannot be read is error `E0402` on line 0 of
  `quakec.toml`, its message naming the module and the file. The project still opens, with
  the module's other problems and the other modules, and the module builds nothing (PRJ-6.6).
- **PRJ-2.13** `base` names the add-on of the game the mod is built on. It is one directory of the
  game's install beside `id1`, such as a mission pack's `hipnotic` or `rogue` or the rerelease's
  `mg1` or `mg3`. The mod is played over its maps, models and sounds. It is a single directory name
  as PRJ-2.3 says. It is neither of these, each compared ASCII case-insensitively as game
  directories are matched (FS-3.7):
  - `id1`, which every game is played over;
  - the mod's own name, whether `mod` gives it or the default does.

  Any other value is an error. A project without `base`, and a bare project, has none and is played
  over `id1` alone. One base is all a project has: an add-on built on another is not expressed.
- **PRJ-2.14** A project with a `base` is played, by Play and by a scenario, in a run root
  (ADR-0008) that also links the install's directory of that name. The directory is found whatever
  its case (FS-3.7) among the install's game directories (FS-6.1, FS-6.8, H2-9.1) and linked under
  the name it has on disk. The host is given a `-game` for it before the mod's. So the mod's files
  are searched first, then the add-on's, then `id1`'s (FS-1.11; QuakeWorld's, QW-15.13). Where
  several installs are found, the first that has the add-on is the one played over. With none that
  has it the error names the add-on and the first install, and nothing is played; a scenario test is
  then skipped with that reason (QCT-3.3). A mod whose folder has the add-on's own name is an error
  too, since one link cannot be both. Nothing is written inside the install. The model, one key
  naming one add-on with the engine given each `-game` in turn as Ironwail reads them, was chosen by
  Justin on 2026-11-30.
- **PRJ-2.15** `title` is the mod's name as the engines' Mods menu shows it, written to
  `descript.ion` (MODF-1). It is a string that is not blank (not only white space) and holds no
  control character. An engine reads the file's first line as a C string, so a line break or a NUL
  would end it. Any other value is an error. A project without `title`, and a bare project, has
  none.
- **PRJ-2.16** Zero or more `[[action]]` tables each declare one of the mod's actions for the
  engines' key setup menu, written to `bindlist.lst` (MODF-2) in the order declared: `label`, a
  required string, names it. Exactly one of these says what the key does:
  - `impulse`, a whole number from 1 to 255 (the client sends `in_impulse` as one byte, and 0 is
    none). `impulse N` is the command `impulse N`.
  - `command`, a string.

  The label and the command are held to these rules, since each is written as one quoted token on
  one line of a C string:
  - They are not empty and hold no `"` and no control character, a line break or a NUL among them.
  - The command is not `-`, which marks a separator.
  - The line `"command" "label"` with its newline is shorter than the 1024 bytes QSS reads a line
    into (`char line[1024]`, `fgets(line, sizeof(line), file)` in `M_Keys_Populate`).

  An error names the table's line. A bare project has no actions.
- **PRJ-2.17** `dialect` is one of `vanilla`, `fteqcc`, `gmqcc` and `preqcc`. A module without its
  own `dialect` takes the project's. `preqcc` is PreQCC, the preprocessor Team Fortress 2.5 ships as
  `PREQCC.EXE` and 2.82 builds from its `PREPROGS.SRC` with. It writes a `.pqc` per file. Its files
  are lexed, parsed and checked as the FTEQCC dialect's, with the command line `-std=preqcc` that
  FTEQCC reads PreQCC's source with (FTEF-14.72: `preqcc` turns `hashonly` and `macroinstrings` on),
  and everything this specification says of the FTEQCC dialect holds for it; its files are opened as
  PRJ-7.4 says.
- **PRJ-2.18** A module's `options` is a list of strings, its compiler's command line, empty by
  default. `quakec-ide build`, `check` and `test` add the words after `--` to every module's. They
  give them to a project with no `quakec.toml` too, read in the dialect `--dialect` names
  (PRJ-2.17). Under the vanilla dialect they are id's `qcc`'s (`CheckParm`, the first word that is
  the option in any case, `strcasecmp`): id's `qcc` reads these words and no other:
  - `-src DIR` reads `DIR/progs.src` beside the module's source in place of it (`sprintf (filename,
    "%sprogs.src", sourcedir)`).
  - `-asm`, `-bspmodels`, `-copy`, `-pak` and `-pak2` act after compiling (QC-25.8, QC-26.6,
    QC-26.7).
  - `-help` and `-?` print id's usage ("qcc looks for progs.src in the current directory." and its
    four other lines) instead of compiling.

  Under the other dialects they follow the dialect's own (`-std=gmqcc`, `-std=preqcc`) on FTEQCC's
  command line:
  - Its `-W`, `-F`, `-K`, `-O`, `-T` and `-std=` options set the module's warnings, flags and target
    (FTEF-14.72, FTEF-14.88).
  - Its `-D` options are defines after the module's `defines`.
  - Its `-I` options are include directories after its `include_dirs`, each under the source's
    directory, where FTEQCC runs (FTEF-14.90, FTEF-14.91).
  - FTEQCC's help options print its help instead of compiling (FTEF-14.92).
  - What its command line says against "cmdline" is the module's problems, at no place in a file
    (FTEF-14.89).

  There, these are the manifest's error, "module NAME: option "OPTION" chooses the files or the
  output, which src and output give" (`ManifestError::BadOption`):
  - a word that is no option (a file FTEQCC would compile);
  - `-srcfile`, `-src`, `-o` and every option starting `-o`;
  - `--version`;
  - `-E` (preprocess only) and `-qc` (an object file);
  - the archive options of FTEQCC's front end (`-d`, `-l`, `-x`, `-p`, `-z`, `-0`, `-9`).

  The module's `src` and `output` say those. Given to a project with no `quakec.toml`, the error is
  "option "OPTION" chooses the files or the output, which progs.src and the build directory give".
  The value of `-I` and of each `-max_` option is no file, and `?` and `/?` ask for the help. A
  build that prints the help writes nothing and succeeds (FTEQCC's `main` returns `EXIT_SUCCESS`
  after `CompileParams`'s help; id's `void main` returns no status). A module whose program is
  written is built even when `-copy`, `-pak` or `-bspmodels` then stops. The error is among its
  problems, and the build fails with it. Source: id-Software/
  Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`, `qcc/qcc.c`, `main`; `qcc/cmdlib.c`,
  `CheckParm`; fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, `engine/qclib/qccmain.c`,
  `QCC_PR_CommandLinePrecompilerOptions`, `QCC_main`; `engine/qclib/qcctui.c`, `main`.
- **PRJ-2.19** A GMQCC module reads GMQCC's settings file in its source's directory, where GMQCC
  runs: the file the last `-config=FILE` of its options names, or `gmqcc.ini`, else `gmqcc.cfg`
  (GMQ-35.1). Each setting is the option that makes it, after the module's options. GMQCC's message
  of the file is the warning `W0403` at the line it names, in the file it names (`QCD-7.122`). A
  module with no such file reads nothing more.
- **PRJ-2.20** **Withdrawn** (L-182): it made the project's `game` the game of all its
  programs, which a module now states for itself (PRJ-2.21). Replaced by PRJ-2.24.
- **PRJ-2.21** A `[[module]]` table's `game` is one of `quake`, `quakeworld` and `hexen2`: that
  module's game (PRJ-3.15), over the project's `game` and over every guess from its files or its
  built program. Any other value is an error that names the three.
- **PRJ-2.22** `[project] default_module` names a module of the project: the one played when
  none is chosen (PRJ-3.13), as Cargo's `default-run` names the binary `cargo run` runs. Any
  other name is an error that names the project's modules.
- **PRJ-2.23** `project.state_games` writes the `game` of each module it is given into
  `quakec.toml`:
  - With a `quakec.toml`, it writes into that module's `[[module]]` table of the editor's text of
    the file. Every other line is kept as written.
  - For a bare project, it writes a new `quakec.toml` that declares each of its modules by its name,
    kind and source, with the bare project's dialect when it is not `vanilla`. So the project opens
    again as the same modules.

  A module whose PRJ-1.4 name another module took is named by its source's path within the project,
  then `-2`, `-3` and on while that is taken. It then reads the project again. It refuses:
  - a module the project does not have, naming its modules;
  - a text that does not parse or does not declare one `[[module]]` table for each of the project's
    modules;
  - a `quakec.toml` with unsaved changes, which writing would save unasked.

  A user may open a project in the app (Open Folder, a recent project, the Finder or the command
  line) with a module whose game is a guess (PRJ-3.15). The app then asks the game of each such
  module, its guess chosen. Save writes the answers with `project.state_games`. Not Now writes
  nothing, so the project asks again the next time it opens. A project the agent or a client over
  MCP opens is not asked about.
- **PRJ-2.24** `[project] game` is one of `quake`, `quakeworld` and `hexen2`: the game of each
  module that does not state its own (PRJ-2.21, PRJ-3.15). Any other value is an error that
  names the three. Replaces PRJ-2.20.
- **PRJ-2.25** `project.state_games` given a dialect also writes it as the project's `dialect`
  (PRJ-2.17). It goes into the `[project]` table of the editor's text of `quakec.toml`, made when
  there is none. For a bare project it goes into the new `quakec.toml`, where it is written even
  when it is `vanilla`. It removes each `[[module]]` table's own `dialect`, which would otherwise
  override the answer (PRJ-2.17). Without one, the file's dialect is as PRJ-2.23 says.

## PRJ-3 Modules and output paths

**Source:** this project and [ADR-0008](../adr/0008-game-directories.md), "Build output". The
output file names are the ones FTE loads for each module, from the corpus: `progs.dat`,
`csprogs.dat` and `menu.dat`.

### Behaviour

- **PRJ-3.1** A module is one program: a kind (`ssqc`, server QuakeC; `csqc`, client
  QuakeC; `menuqc`, menu QuakeC), a source (`src`), a dialect, a target, an output path and
  its file graph (PRJ-6). Modules are separate programs, each with its own symbol table
  (LANG-3): a macro, include directory or `#pragma once` of one module does not carry into
  another.
- **PRJ-3.2** **Withdrawn** (L-148, #1301): it gave a server program the file name
  `PRJ_SSQC_OUTPUT` whatever the game, so a QuakeWorld project wrote `progs.dat`, which
  QuakeWorld's server reads only when there is no `qwprogs.dat` (QW-1.1). Replaced by PRJ-3.7.
- **PRJ-3.3** In a bare project a module's kind is `csqc` when the file name of its declared
  output is `csprogs.dat`, `menuqc` when it is `menu.dat`, compared without regard to ASCII
  case, and `ssqc` otherwise, including when it declares none.
- **PRJ-3.4** **Withdrawn** (L-107, #1217): it said `quakec.toml` gives no option but the
  defines and include directories, so the rest of each compiler's command line was not modelled;
  a module's `options` give it (PRJ-2.18). Replaced by PRJ-3.5.
- **PRJ-3.5** A module is compiled as one of these is run in the directory of its source, with its
  `options` after (PRJ-2.18):
  - id's `qcc` (`qcc/qcc.c`, `main`);
  - `fteqcc -Tid` with a `-I` for each of its include directories and a `-D` for each of its defines
    (FTEF-14.48, FTEF-14.49).

  `-srcfile`, which names the source as the module's `src` does, changes nothing else. A
  `[[module]]` table has no other key for a command line: `flags`, `warnings` and `args` are unknown
  keys. What each compiler sets up for code generation before its first file, id's
  `PR_BeginCompilation` among it, has no part in reading the files and is the compiler's
  (`crates/qc-codegen/src/program.rs`, L-01).
- **PRJ-3.6** **Withdrawn** (L-172, #1357; L-176, #1361): it gave one game to a whole project, from
  its first built server program. So Team Fortress's Quake and QuakeWorld modules were all played as
  one game, and a HexenC project was Quake's until it was first built. Replaced by PRJ-3.9.
- **PRJ-3.7** A module's output path is its `output` when `quakec.toml` gives one. Otherwise it is
  `build/<mod>/<file>` with the file name of its kind:
  - For `ssqc` it is the first file the server of the module's game loads (PRJ-3.15), as the
    project's `game` or the module's own files state it. That is `qwprogs.dat` for QuakeWorld
    (QW-1.1) and `PRJ_SSQC_OUTPUT` for Quake and Hexen II.
  - For the others it is `PRJ_CSQC_OUTPUT` or `PRJ_MENUQC_OUTPUT`.

  The output the `progs.src` itself declares (PRJ-4.12, PRJ-5.6) is kept as the module's declared
  output and does not change where the IDE writes (ADR-0008: nothing is written outside the
  project). Replaces PRJ-3.2.
- **PRJ-3.8** **Withdrawn** (L-172, #1357): it refused a program for another game than the
  project's, which a module with a game of its own is not. Replaced by PRJ-3.10.
- **PRJ-3.9** **Withdrawn** (L-182): it took a module's game from the project's `game` before
  anything else, so a project of Quake and QuakeWorld modules could not state each one's.
  Replaced by PRJ-3.15.
- **PRJ-3.10** **Withdrawn** (L-186): it left a program whose header CRC no game's definitions
  have to the engine, whose refusal speaks of `progdefs.h` to a modder who wrote no code yet.
  Replaced by PRJ-3.19.
- **PRJ-3.11** Play and `project.test`'s scenarios play the program from the folder the project's
  `mod` names (PRJ-2.3), `build/<mod>/`, which the run root links as the game's folder (ADR-0008). A
  module's program may be built elsewhere, as its own `output` puts it. It is then copied there with
  its line map (LNO-1) under the file name its game's server loads first (QW-1.1). A line map left
  there by another program is removed. A `mod` that is the game's own folder, `id1` or `data1` in
  any letter case, is refused with a message saying to give the mod a folder of its own with
  `[project] mod`.
- **PRJ-3.12** **Withdrawn** (L-182): it took the module chosen for Play, else the first
  declared, without the project's `default_module` (PRJ-2.22). Replaced by PRJ-3.16.
- **PRJ-3.13** The module played is the first of these there is:
  - the one the command names;
  - the module chosen (`project.choose_module`) while the project still has it;
  - the project's `default_module` (PRJ-2.22).

  With none of them, every module is built and the first server module that builds is played. Play,
  `project.test`, `scenario.run`, `vm.run` and `project.export` (PRJ-3.16) take it the same way in
  the app, `quakec-ide` and over MCP, and build only the module played when there is one. The module
  chosen is kept in the project's settings as `game.module` and chosen again when the project opens,
  by whichever of them opens it; one the project no longer has is not chosen. `quakec-ide test`
  names a module with `--module`, and `project.test` with `module`.
- **PRJ-3.14** Each title has its own install folder: Quake's, `game.folder`, which the original
  game, the rerelease and QuakeWorld play over, and Hexen II's, `game.hexen2_folder`.
  `preview.choose_game` keeps a folder as the install of the title it is chosen for, else of the
  title it holds (FS-6), Hexen II's when it holds both. A module is played, tested, run and exported
  over its title's folder. The module tested or exported is the one built. For Hexen II with none
  chosen, that is Quake's folder when it holds Hexen II. Else it is the first install of its title
  found (FS-6). Before a game runs, the map editor and the game checks read the install of the game
  the project plays (PRJ-3.13): the played module's, else the first module's. `quakec-ide` takes
  `--game` (or its environment variable) as the folder of both titles, and otherwise the two saved
  settings, `doctor` included.
- **PRJ-3.15** Each module has a game, the first of these that gives one:
  - Its own `game` (PRJ-2.21).
  - The project's `game` (PRJ-2.24).
  - A guess from its files. It is QuakeWorld when the file name of its output (PRJ-3.7) or of the
    output its `progs.src` declares is `qwprogs.dat`, the file QuakeWorld's server loads (QW-1.1),
    compared without regard to ASCII case. It is Hexen II when it compiles a file named `.hc`,
    HexenC (H2-1).
  - For a server module, a guess from its built program, the game whose system definitions the
    header CRC of the program names (PROGS-3.2, QW-1.2, H2-1.1). It is read when the project opens
    and after each build, and is Quake before it is built.
  - For a client or menu module, the first server module's game.
  - Quake.

  A game written in `quakec.toml` is never changed by a build. The project's game is its first
  server module's. Each module is checked against its game's engine (ENGT-3.15). `project.info`
  names each module's game and where it comes from:
  - The game is `quake`, `quake_rerelease` (a Quake module whose target is the rerelease's engine,
    ENGT-3.5), `quakeworld` or `hexen2`.
  - It comes from `written`, `files`, `built` or `server`.

  The toolbar's module picker names each module with its game, and says "(guessed)" when it is not
  written. Play, `project.test`, `scenario.run` and `vm.run` read the program of the module they
  play as a program of its game. They start the preview host with `--definition` and the game's
  name. The game is played over an install of its title (PRJ-3.14): Quake's `id1` for Quake and
  QuakeWorld and Hexen II's `data1` for Hexen II (H2-9). The game-folder check,
  `preview.game_files`, `project.export` and `quakec-ide doctor` look for that folder. Replaces
  PRJ-3.9.
- **PRJ-3.16** `project.export` puts one program under each file name: where several modules
  build a file of the same name, as alternative builds of one source do, it takes the module
  played (PRJ-3.13), else the first of them declared. It builds only the modules it takes, so
  one left out neither writes over their programs nor stops the export with its errors; the game
  it answers, and its README names, is theirs (ADR-0008): `quake`, `quake_rerelease`,
  `quakeworld` or `hexen2`, Hexen II when one is Hexen II's, else the rerelease when one is built
  for the rerelease's engine, else QuakeWorld when one is QuakeWorld's, else Quake. It answers
  the modules in the order declared. A `module` the project does not have is refused before
  anything builds, naming its modules. Replaces PRJ-3.12.
- **PRJ-3.17** A `mod` named like another folder of the install played over, in any letter case (a
  mission pack, `qw`, an add-on), is refused as the game's own folder is (PRJ-3.11). The mod's
  folder would take that folder's place on the search path. The message names the install's folder.
  When that is a game directory the project can be built on, it says to write `base` with its name
  (PRJ-2.14). A folder of the install that is the project's own folder, or holds it, is not refused:
  the mod kept in the install is the mod played.
- **PRJ-3.18** `project.export` takes the program of the module Play plays (the one exported by
  name, else the one chosen, else the first) as Play plays it (PRJ-3.11). Built in the mod's folder,
  it goes under its own name. Built anywhere else, it goes under the file name its game's server
  loads first (QW-1.1). So whatever Play plays exports. Every other module's program keeps its own
  file name, so a client program stays `csprogs.dat` and never takes the server's name.
- **PRJ-3.19** A built program whose header CRC names another game's system definitions than its
  module's game (PRJ-3.15) is not played: Play, `project.test`, `scenario.run` and `vm.run` refuse
  it with a message, and never play the base game's own program in its place. The message names:
  - the program;
  - both games;
  - the two ways to agree them (build with the game's system definitions, or name the program's game
    in `quakec.toml`).

  A program whose CRC no game's definitions have, as the empty QuakeWorld and Hexen II projects
  build (PRJ-2.24), is refused by the four before the host starts, naming the game and its
  definitions file to put first in `progs.src`: `defs.qc` for Quake and QuakeWorld, `global.hc` and
  `entity.hc` for Hexen II. A file that does not read as a program is the engine's to refuse
  (PROGS-15). Replaces PRJ-3.10.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `PRJ_MANIFEST` | `quakec.toml` | this project |
| `PRJ_SSQC_OUTPUT` | `progs.dat` | id's engine, `PR_LoadProgs` in `WinQuake/pr_edict.c` |
| `PRJ_CSQC_OUTPUT` | `csprogs.dat` | FTE, as the corpus's client QuakeC names it |
| `PRJ_MENUQC_OUTPUT` | `menu.dat` | FTE, as the corpus's menu QuakeC names it |
| `PRJ_BUILD_DIR` | `build` | ADR-0008, "Build output" |

## PRJ-4 The two forms of progs.src

**Source:** `qcc/qcc.c`, `main`, and `qcc/cmdlib.c`, `COM_Parse` and `LoadFile` (Quake-Tools);
FTEQCC `QCC_main` (the `#!` and `*qcc_token == '#'` tests, after `QCC_LoadFile`),
`QCC_ContinueCompile` and `QCC_COM_Parse`.

### Behaviour

- **PRJ-4.1** A module's source is read in list form or source form, decided by its first
  token as QC-23.2 splits tokens, with `/* */` comments also skipped: source form when the
  first token starts with `#`, list form otherwise. The file's extension does not matter.
- **PRJ-4.2** In list form the tokens are split as QC-23.2 says, and in addition `/* */`
  comments are skipped and a line whose first non-blank byte is `#` followed by a name is a
  directive (PRJ-5), not tokens. Neither changes a list id's `qcc` accepts: no such list has
  a `/*` or a line starting `#` and a name, because each would be a file name it cannot open.
- **PRJ-4.3** **Withdrawn** (P2-116, #544): it made a list with no token error `E0401` under
  every dialect, but FTEQCC reads one with no error (PRJ-4.9). Replaced by PRJ-4.12.
- **PRJ-4.4** In source form the file is itself the first file compiled: its text is
  QuakeC, and the files it brings in with `#include` and `#includelist` are compiled where
  they appear. It declares its output with `#output` or `#pragma progs_dat` (PRJ-5.6), or
  not at all.
- **PRJ-4.5** A module's source that cannot be read is error `E0402` (QCD-5.2) and the
  module has no files.
- **PRJ-4.6** Under the FTEQCC and GMQCC dialects a module's source is read as the text FTEQCC's
  `QCC_LoadFile` gives it (`dialect-fteqcc.md` FTEF-14.64): FTEQCC's `QCC_main` loads it with `if
  (QCC_LoadFile (qccmprogsdat, (void *)&qccmsrc) == -1)` before `pr_file_p =
  QCC_COM_Parse(qccmsrc);` reads its first word and `if (*qcc_token == '#')` picks the source form
  (`qccmain.c`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`). So a source that starts
  with a UTF-16 or UTF-32 byte order mark is decoded before PRJ-4.1 tells its form and before a
  list's words are read. A UTF-8 mark is skipped once. Each NUL byte is a space that splits two
  words. The source form is then read as PRJ-5.13 says. The graph cases of the directive family of
  `cargo xtask oracles builtins` with a `progs.src` of their own are `progs_cases` in
  `xtask/src/oracles/builtins/directives.rs`. They hold each form in each wide encoding and with
  NULs and marks. The graph lists the file that binds `f` exactly when the pinned FTEQCC binds it.
  The GMQCC dialect reads its source so too, as it reads every file with FTEQCC's reader (PRJ-5.15):
  GMQCC's own reading is not quoted here and waits for its dialect profile, as PRJ-5.15 says. Under
  the vanilla dialect the source is read as PRJ-4.11 says.
- **PRJ-4.7** **Withdrawn** (P2-116, #544): it ended a quoted word at its line's end, but id's
  `COM_Parse` reads it on to its closing quote across lines (QC-23.9). Replaced by PRJ-4.11.
- **PRJ-4.8** **Withdrawn** (P2-116, #544): it made a source of only a `#!` line error `E0401`,
  but FTEQCC reads it as a list with no word, which is no error (PRJ-4.9). Replaced by PRJ-4.10.
- **PRJ-4.9** Under the FTEQCC and GMQCC dialects a list-form source is read as FTEQCC's `QCC_main`
  and `QCC_ContinueCompile` read it (`qccmain.c`,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`), by the graph's reader of PRJ-5.13
  (`qc_preproc::FteFileReader::progs`). Its form is that of the first word `QCC_COM_Parse` reads
  (`if (*qcc_token == '#')`). Then `QCC_PR_LexWhitespace(false)` reads the white space and comments,
  and runs each directive at a line's start (FTEF-14.45, FTEF-14.52), before the output and before
  each later word. The output is the word `QCC_PR_SimpleGetToken` reads, which ends at white space,
  `,`, `;`, `(`, `)`, `]` or `//` and may be empty, naming no output. Each later word is
  `QCC_COM_Parse`'s (`qc_preproc::com_parse`), read so:
  - `,`, `{`, `}`, `(`, `)`, `'` and `:` are each a word of their own.
  - `"` ends a word.
  - A quoted word takes `\"`, `\\`, `\n`, `\r` and `\t`. It ends at its closing quote, at a line
    break after an escaped quote and at the end of the text.
  - A word keeps at most 1023 bytes (FTEF-14.66).

  Each names a file found as `QCC_FindBestInclude(qcc_token, compilingrootfile, 2)` finds it, joined
  to the source's directory and then to each include directory. So `progs.dat,a.qc` names the file
  `,`, which the pinned FTEQCC fails at ("Couldn't open file ,"), `progs.dat;x` names `;x` and
  `a.qc(b.qc)` names `(`. A list with no word, an empty source or one of only white space, comments
  or a `#!` line (PRJ-4.10), has no output and no file and is no error: `if (!qccmsrc) QCC_Error
  (ERR_NOOUTPUT, ...)` follows `qccmsrc = pr_file_p;`, which is never null, and the pinned FTEQCC
  writes nothing ("nothing to write") and exits 0. An output past 1023 bytes is "token exceeds 1023
  chars" (`E0121`, FTEF-14.66) and a comment the text ends in "EOF inside comment" (`E0501`,
  FTEF-14.67), after which the graph reads no more of the list.
- **PRJ-4.10** Under the FTEQCC and GMQCC dialects a module's source may have a text, as PRJ-4.6
  gives it, that starts with the two bytes `#!`. Its first line is then passed over before PRJ-4.1
  tells its form, before a list's words are read, and before the source form is read as PRJ-5.13
  says and as the preprocessor reads it: FTEQCC's `QCC_main` (`qccmain.c`,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`) runs `if (qccmsrc[0] == '#' &&
  qccmsrc[1] == '!') qccmsrc = strchr(qccmsrc, '\n');` ("ignore the first line if it starts with a
  #! for unix scripts") after `QCC_LoadFile` and before `pr_file_p = QCC_COM_Parse(qccmsrc);`. The
  line is passed over whatever it holds: a `\` at its end joins nothing to the next line, and a `/*`
  or `"` in it opens nothing. The test is of the first two bytes of that text, so it holds after a
  UTF-8 mark that is skipped and in a decoded UTF-16 or UTF-32 source, and not after a blank or a
  NUL. A source of one such line with no line feed is all passed over, since `QCC_LoadFile` writes a
  line feed after the text, and is a list with no word, which is no error (PRJ-4.9), as an empty
  source is. The line keeps its place, so the lines after it keep their numbers. The vanilla dialect
  reads a `#!` line as PRJ-4.1 and PRJ-4.11 say. The graph cases of the directive family of `cargo
  xtask oracles builtins` with a `progs.src` of their own hold a `#!` first line:
  - before a list and before a source form;
  - after a UTF-8 mark and in each wide encoding;
  - with a `\`, a `/*` and a `"` in it.

  The graph lists the file that binds `f` exactly when the pinned FTEQCC binds it. The GMQCC dialect
  reads its source so too, as PRJ-4.6 says.
- **PRJ-4.11** Under the vanilla dialect a module's form is told from, and a list's words are read
  from, its bytes past a UTF-8 byte order mark (PRJ-5.1) up to the NUL byte where id's `qcc` ends
  its list (QC-23.7). That is the first NUL between words, or that ends a word or a `//` comment. A
  quoted word runs on past a NUL in it, to its closing quote, across lines (QC-23.9), and names the
  file of its text up to that NUL. So `progs.dat`, a NUL and `a.qc` list no file, and a source that
  starts with a NUL is a list with no token, error `E0401`. A source in source form is then read as
  its bytes (PRJ-5.1), as before. The vanilla graph cases of the directive family of `cargo xtask
  oracles builtins` with a `progs.src` of their own are `VANILLA_PROGS` in
  `xtask/src/oracles/builtins/directives.rs`. They hold a NUL between words, in and after a word, in
  a `//` comment and in a quoted word. The graph lists the file that binds `f` exactly when the
  pinned id `qcc` binds it.
- **PRJ-4.12** In list form the first token is the declared output, resolved against the
  directory of the `progs.src`, and every later token is a source file, resolved against the
  same directory and compiled in the order listed (QC-23.3). The `progs.src` itself is not
  compiled. Under the vanilla dialect a list with no token is error `E0401` (QCD-5.1); under the
  FTEQCC and GMQCC dialects it is no error (PRJ-4.9).
- **PRJ-4.13** Under the GMQCC dialect a module's source in source form is the file compiled,
  with the files it brings in with `#include` read where they stand. GMQCC has no source form: `main.cpp` compiles a file named on
  its command line as QuakeC (`item.type = TYPE_QC;`, "it's a QC filename") and reads only a
  `progs.src` as a list (graphitemaster/gmqcc@`888ad563c7ff825ef049105adc9142e46a7cfb83`).
  Xonotic, the GMQCC corpus, builds this way: its `qcsrc/tools/qcc.sh` runs the C preprocessor
  over `server/progs.inc` and passes gmqcc the one file that results.
- **PRJ-4.14** Under the GMQCC dialect a module is read with the command line `-std=gmqcc`, as
  FTEQCC reads code written for GMQCC (FTEF-14.72, FTEF-20.17): `qc_preproc`'s `-std=gmqcc` sets
  FTEQCC's `attributes` (GMQ-16), `dblstarexp` (GMQ-18), `assumevar` (GMQ-5.1), `cpriority`
  (GMQ-7.1), `ifvector` and `vectorlogic` (GMQ-3.1) among its flags, and its warnings, with no
  `-std=` option in the project file.
- **PRJ-4.15** A file the project, a source's `#include` or a command names is read only when it is
  a regular file, links followed to what they name. A directory is refused as one, and a device, a
  FIFO or anything else as not a regular file. The error is E0402 or E0111 where a source names it.
  A device such as `/dev/zero` never ends and a FIFO nothing writes to never answers. So reading
  either would hang the compiler, the language server or the app. id's `qcc` and FTEQCC open
  whatever the name gives (`SafeOpenRead`, `QCC_LoadFile`). This project refuses it instead.
- **PRJ-4.16** This is under FTEQCC's dialects with the flag `acc` on (`-Facc`, or `-std=reacc`,
  which turns it on; FTEF-14.72). A module whose source cannot be opened reads in its place what
  FTEQCC's `QCC_FindQCFiles` makes when it is given no source (`else if (flag_acc &&
  !numsourcefiles)`). That is a list whose output is `progs.dat`. Its files are those of the
  source's directory, where FTEQCC runs, whose names end `.qc` in any case. They are in the order
  `stricmp` puts their names, each on a line of its own. FTEQCC lists them only on Windows
  (`FindFirstFile("*.qc", &fd)`, which matches ignoring case). Elsewhere it prints "-Facc is not
  supported on this platform. Please make a progs.src file instead" and lists none. This project
  lists them on every host, as on Windows. Two names that differ only in case, which a Windows
  directory cannot hold, keep the order of their bytes. A directory with no such file is FTEQCC's
  error "Couldn't find any qc files." (`ERR_COULDNTOPENFILE`), `E0402` against the module. Source:
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, `engine/qclib/qccmain.c`,
  `QCC_FindQCFiles`, `QCC_main`.

## PRJ-5 Directives the graph follows

**Source:** FTEQCC `QCC_PR_Precompiler`, `ParsePrecompilerIf`, `QCC_PR_FalsePreProcessorIf`,
`QCC_FindBestInclude`, `QCC_JoinPaths` and `QCC_PR_SimpleGetToken`; QC-9 for the directives
both share.

Only the directives that decide which files are read are followed here. Every other
directive, and the macro expansion of ordinary text, is the preprocessor's (QC-9) and the
dialect profiles' work, and so are the errors in a directive's form: the graph skips a
malformed directive without a diagnostic.

### Behaviour

- **PRJ-5.1** A directive is a line, outside any `/* */` comment, whose first non-blank
  byte is `#` followed, after optional blanks, by a name (QC-9.1). A line ending in `\`
  continues on the next line. Directive names are compared exactly; pragma names (PRJ-5.6 to
  PRJ-5.9) without regard to ASCII case. Text in string literals and comments never starts a
  directive or a comment. A UTF-8 byte order mark at the start of a file is skipped, as
  FTEQCC's `QCC_LoadFile` (`qcc_cmdlib.c`) skips it.
- **PRJ-5.2** `#include "path"` and `#include <path>` compile the named file at that point.
  The path is resolved against the directory of the file holding the directive, then against
  each include directory in order (the module's `include_dirs`, then those added by
  `#pragma includedir`); the first that names a readable file is used. None is error `E0111`
  (QCD-8.4), and the line is skipped.
- **PRJ-5.3** `#includelist` starts a list that runs to a line `#endlist`. Each word of the
  lines between is a file, found as `#include` finds one and compiled in order. Words are
  split at blanks and at `,`, `;`, `(`, `)` and `]`, `//` ends the line, a pair of `"` around
  a word is removed, and directive lines inside the list are followed (so `#ifdef` can skip
  entries). A word that names no readable file is error `E0402` (QCD-5.2). A file that ends
  inside a list is error `E0406` (QCD-5.6), and the list ends there.
- **PRJ-5.4** `#define NAME text` and `#undef NAME` define and remove macros for the
  conditionals; a function-like `#define` defines its name. Macros from a module's `defines`
  are defined first, and macros run on across the files of the module in compilation order
  (QC-9.8).
- **PRJ-5.5** `#ifdef NAME`, `#ifndef NAME`, `#if expr`, `#elif expr`, `#elifdef NAME`,
  `#elifndef NAME`, `#else` and `#endif` skip lines as in C (FTEQCC reads the last two
  `#elif` forms in `QCC_PR_FalsePreProcessorIf`): in a skipped block only these directives
  are read, for nesting, and comments are not tracked. An
  `#if` or `#elif` expression is made of decimal integers, names, `defined NAME`,
  `defined(NAME)`, parentheses, `!`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&` and `||` with C's
  precedence. A name's value is its macro's text read as a decimal integer, and 0 when the
  macro is undefined or its text is not a number. An expression that does not parse is false.
  A block is closed in the file that opens it (QC-9.12); an `#else`, `#elif` or `#endif`
  without a block is skipped.
- **PRJ-5.6** `#output "path"` and `#pragma progs_dat "path"` declare the module's output,
  resolved against the directory of the file holding them; a later one replaces an earlier
  one.
- **PRJ-5.7** `#pragma sourcefile a b ...` registers each token (QC-23.2 rules) as another
  program's source, resolved against the directory of the module's source. A file
  registered twice is one program.
- **PRJ-5.8** `#pragma includedir "path"` adds an include directory, resolved against the
  directory of the file holding it, after the ones already in use, for the rest of the
  module.
- **PRJ-5.9** `#pragma once` marks the file holding it: a later `#include`, `#includelist`
  entry or list entry naming it again compiles nothing.
- **PRJ-5.10** An `#if` or `#elif` expression whose value stands inside more than 63 parentheses and
  `!`s together is false, as one that does not parse is. The reader nests at most `MAX_DEPTH` = 64
  levels (`qc-preproc`'s `cond.rs`), the value itself one. So no input can exhaust its stack. `&&`,
  `||` and the comparisons chain without nesting. Under an FTEQCC profile the limit is FTEF-14.12's.
- **PRJ-5.11** Under the FTEQCC dialect (GMQCC's is PRJ-5.12) the file being compiled, FTEQCC's
  `compilingfile`, stands where PRJ-5.2, PRJ-5.3, PRJ-5.8 and PRJ-5.9 say the file holding the
  directive:
  - An `#include` and an `#includelist` entry are resolved against its directory
    (`QCC_FindBestInclude(msg, compilingfile, ...)`, `dialect-fteqcc.md` FTEF-14.40).
  - A `#pragma includedir` path is joined to it.
  - `#pragma once` marks it.

  The file being compiled is the source of the source form, an entry of a list-form `progs.src` or
  of an `#includelist`, never an `#include`d file, which is read for the file that includes it. So
  with `progs.src` listing `src/a.qc`, which includes `x/b.qh`, which includes `c.qh`, the graph
  reads `src/c.qh`, as the pinned FTEQCC does.
- **PRJ-5.12** Under the GMQCC dialect an `#include` is found in the first of these that has it:
  - beside the file holding it;
  - beside the file being compiled;
  - in the module's include directories (PRJ-5.2), which GMQCC itself has none of.

  GMQCC's `ftepp_include_find` tries `ftepp_include_find_path(file, ftepp->includename)` and then
  `ftepp_include_find_path(file, ftepp->itemname)`. `ftepp_directive_include` sets
  `ftepp->includename = filename;` to the included file while it reads it
  (graphitemaster/gmqcc@b2a319efb41069b9a250e76991dbe505ff8d030d, `ftepp.cpp`). GMQCC's preprocessor
  has no `#includelist` and passes `#pragma` lines to its compiler (`ftepp_out(ftepp, "#",
  false);`), so it is silent on them. This dialect keeps PRJ-5.3, PRJ-5.8 and PRJ-5.9 for an
  `#includelist` entry, `#pragma includedir` and `#pragma once`, by the file holding the directive.
  The C preprocessor Xonotic is read with likewise marks the header that holds `#pragma once`. The
  preprocessor does the same. So with `progs.src` listing `src/a.qc`, which includes `x/b.qh`, which
  includes `c.qh`, the graph reads `src/x/c.qh`, and `src/c.qh` when that is missing. Xonotic, which
  the C preprocessor reads before GMQCC compiles it, relies on the first of these.
- **PRJ-5.13** Under the FTEQCC dialect the graph reads each QuakeC file with the preprocessor's
  directive reader (`qc_preproc::FteFileReader`). The files are the source of the source form, each
  list entry, each `#includelist` entry and each `#include`d file. The reader takes the place of the
  lines of PRJ-5.1 and the reading of PRJ-5.3 to PRJ-5.5. It reads as FTEQCC's `QCC_PR_Precompiler`
  does (`engine/qclib/qcc_pr_lex.c`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`;
  `dialect-fteqcc.md` FTEF-14.33 to FTEF-14.48, FTEF-14.52). Its rules are:
  - A directive is at a `#` that `QCC_PR_NewLine` reaches, at a compiled file's start after spaces
    and tabs and at an included file's first byte (FTEF-14.52).
  - Its name is matched by its first bytes. So `#defined N 1` defines `N` and `#iffy` opens no
    block.
  - Its line ends where `QCC_PR_SkipToEndOfLine` ends it (FTEF-14.35). So after `#undef N // c \`
    the next line, an `#include` too, is the directive's.
  - `#if` and `#elif` read as FTEF-14.33 says.
  - A side that is not taken is skipped by `QCC_PR_FalsePreProcessorIf` (FTEF-14.37), whose one
    count of open sides runs from file to file. So a side an included file leaves open is closed, or
    ended by an `#else`, in the file that included it, and QC-9.12 does not hold.
  - `#eof` and `#package` end the file.
  - `#pragma DONT_COMPILE_THIS_FILE` passes over the rest of it with the directives at its lines'
    starts still run (FTEF-14.39, FTEF-14.70).
  - An `#includelist`'s words, and the directives on its lines, are read as FTEF-14.41 says. So a
    word in quotes names a file with the quotes in its name.
  - `FTEQCC` and `__FTEQCC__` are defined before the module's `defines` (FTEF-14.48).

  Between directives the code is read as the preprocessor reads it, a token of its lexer at a time.
  A `#` token that starts a line as FTEF-14.52 says is a directive's. So no string, raw string
  `R"d(...)d"`, character constant or comment starts one, and the graph meets a directive where the
  preprocessor does. A list-form `progs.src` is still read as PRJ-5.1 and QC-23 say, in the text
  PRJ-4.6 gives. So the graph lists the files the pinned FTEQCC compiles for a program that brings a
  file in, by an `#include` or an `#includelist`, after or around each directive form of FTEF-14.35
  to FTEF-14.70 and FTEF-14.52. The graph cases of the directive family of `cargo xtask oracles
  builtins` show it. FTEQCC binds `f` from the one file that binds it exactly when the graph lists
  that file.
- **PRJ-5.14** These are deliberate divergences of PRJ-5.13, as the graph expands no macro:
  - A directive a macro's body or arguments hold is run where it stands in the file's text, not
    where the expansion is read (FTEF-14.45, FTEF-14.46).
  - An `#include` in the text `#pragma DONT_COMPILE_THIS_FILE` passes over, in an `#includelist`
    there too, brings in no file and runs none of its directives. FTEQCC passes over that file's
    text too, running its directives. So a macro it defines or a list it holds is FTEQCC's and not
    the graph's.
  - The conditionals of a list-form `progs.src` are its own, as PRJ-5.5 and QC-9.12 say. FTEQCC's
    one count of open sides runs through it too.
  - An `#include` among an `#includelist`'s lines brings its file in as an `#include`. FTEQCC reads
    that file's words as the list's (FTEF-14.96).
  - A program FTEQCC stops at an error, such as an `#error` or "unexpected tokens at end of line",
    is read on to its end.
  - An `#includelist` or `DONT_COMPILE_THIS_FILE` met while 64 others are open in one file ends that
    file, as the preprocessor's bound on nested directives does (FTEF-14.96). So no file exhausts
    the graph's memory.
- **PRJ-5.15** Under the GMQCC dialect the graph reads each QuakeC file as PRJ-5.13 and PRJ-5.14
  say, with the preprocessor's directive reader. The preprocessor reads a GMQCC file with it too, so
  the two meet the same directives and list the same files. PRJ-5.12 still says where an `#include`,
  an `#includelist` entry, `#pragma includedir` and `#pragma once` are resolved. Neither defines
  `FTEQCC` or `__FTEQCC__`: GMQCC's `ftepp_create` defines `GMQCC` and, by the standard chosen,
  `__STD_FTEQCC__`, `__STD_GMQCC__`, `__STD_QCCX__` or `__STD_QCC__`. It never defines `FTEQCC`
  (`ftepp_add_define(ftepp, nullptr, "GMQCC");`,
  graphitemaster/gmqcc@b2a319efb41069b9a250e76991dbe505ff8d030d, `ftepp.cpp`). The C preprocessor
  Xonotic is read with (`CPP := cc -xc -E`, Xonotic's `qcsrc/Makefile`) defines neither. So `#ifdef
  FTEQCC` is false and Xonotic's `server/progs.inc` skips its `#pragma target`. A `\` that ends a
  directive's `//` comment carries the next line, an `#include` too, into the directive
  (FTEF-14.35). The C preprocessor does the same, since its line splicing comes before comments are
  replaced ("Whenever backslash appears at the end of a line (immediately followed by the newline
  character), both backslash and newline are deleted", phase 2, before phase 3's "Each comment is
  replaced by one space character", https://en.cppreference.com/w/c/language/translation_phases,
  read 2026-10-21). GMQCC's own lexer ends a `//` comment at its line break (`while (ch != EOF && ch
  != '\n')`, `lex_skipwhite`, `lexer.cpp` at the same commit), so the comment does not carry the
  next line. This is a deliberate divergence from `ftepp`, since Xonotic, the GMQCC corpus, is built
  with the C preprocessor. The rest of the reading is FTEQCC's too, where `ftepp` and the C
  preprocessor read otherwise:
  - A `//` comment of code that ends in a `\` carries nothing. So an `#include` on the next line is
    read (FTEF-14.52), where the C preprocessor's splicing hides it.
  - Directive names match by their first bytes (`#defined Q 1` defines `Q`).
  - An `#include`d file's first line is a directive's only at its first byte.

  The GMQCC dialect's own reading waits for its dialect profile. GMQCC's own macros are a module's
  `defines` (PRJ-5.4), as Xonotic's `quakec.toml` gives `GMQCC`.
- **PRJ-5.16** Under the vanilla dialect the graph reads each QuakeC file, a source-form source
  among them, only to its first NUL byte, as id's `LoadFile` and the lexer end its text (QC-1.1),
  so a directive after the NUL is not followed. Under the FTEQCC and GMQCC dialects a NUL is a
  space (FTEF-14.64).
- **PRJ-5.17** Under the GMQCC dialect a `#pragma once` mark (PRJ-5.9) names the file its name
  reaches. The name is kept and compared with these taken out:
  - each `.`;
  - each empty part after the first;
  - each `..` after a directory, with that directory.

  So `x/y/../b.qh` and `x//b.qh` are `x/b.qh`. Xonotic's `common/` headers include `"../teams.qh"`
  from below a directory that included it as `"teams.qh"`. The C preprocessor Xonotic runs first
  marks the file itself, which these names reach. Under FTEQCC the name is compared as written,
  `QCC_FindBestInclude`'s `if (!strcmp(onced->name, fullname))` (FTEF-14.40).

- **PRJ-5.18** Under the GMQCC dialect an `#include` of a file that is open, being read, reads it
  again inside itself, as the C preprocessor Xonotic runs first does, until 200 files are open:
  "Nesting levels of '#include' files. We impose an arbitrary limit of 200 levels, to avoid
  runaway recursion." (the GCC manual, Implementation limits, fetched 2026-11-16). Past that it is
  `E0112`. Xonotic's generated `menu/xonotic/guide/_mod.qh` includes `guide.qh`, which includes
  `_mod.qh` again; the files it includes carry `#pragma once`, so the second reading ends. Under
  the FTEQCC dialect an `#include` of an open file is `E0112` "recursive #include of PATH".
- **PRJ-5.19** Each `fixed` entry of a module is a QuakeC name (QC-3.1), with no `=VALUE`; any other
  entry is an error. A fixed name keeps, through every file of the module, the value the module's
  `defines` give it, or stays undefined when they give it none. A `#define`, `#append` or `#undef`
  of it in a file changes nothing and is no redefinition, with no diagnostic. This holds in the
  graph (so `#ifdef` and `#if` choose files by it) as in the preprocessor. This is our own rule, for
  a codebase whose builds are chosen by editing a file: Team Fortress 2.82's README.TXT says of its
  four builds "Before compiling, comment out the appropriate lines in the options.qc file to select
  the version you want to compile to", and a module that fixes the names those lines define is that
  build of the files as shipped. FTEQCC and the C preprocessor have no such option: a `-D` name is
  redefined by the first `#define` of it.

## PRJ-6 The file graph

**Source:** this project; the order is QC-23.3 and FTEQCC's.

### Behaviour

- **PRJ-6.1** A module's file graph is the list of files the module compiles, in
  compilation order: each file appears where it starts to be read, before the files it
  brings in. Each entry records its path, how it came in (the source-form root, a list entry,
  an `#includelist` entry or an `#include`) and the entry of the file that brought it in.
- **PRJ-6.2** A file brought in more than once is compiled, and appears, each time, except
  as PRJ-5.9 says. Files in the source directory that nothing brings in are not part of the
  module (QC-23.6).
- **PRJ-6.3** A file that brings in a file already being read, directly or through others, reads it
  again from the start. FTEQCC (`QCC_Include` has no guard) and the C preprocessor Xonotic builds
  with do the same. `#pragma once` is how such a file stops it. Bringing in a file while
  `PRJ_MAX_DEPTH` files are being read is error `E0408` (QCD-5.8), and that file is skipped. The
  vanilla preprocessor is stricter (QC-9.11); that is a dialect difference, and the graph follows
  the compilers that accept such projects.
- **PRJ-6.4** A graph holds at most `PRJ_MAX_FILES` entries. Bringing in one more is error
  `E0407` (QCD-5.7), and the graph stops there.
- **PRJ-6.5** Every diagnostic names the file and the 1-based line of the directive or list
  entry that raised it, or line 0 when it is about the whole source: one that cannot be read
  or has no token.
- **PRJ-6.6** A file that cannot be opened, a listed one (`E0402`) or an included one (`E0111`),
  is fatal to both compilers: id's `SafeOpenRead` calls `Error`, which exits, and FTEQCC's
  `QCC_FindBestInclude` calls `QCC_Error`, so neither compiles a file after it nor writes its
  output. The graph reports each such file and reads on, so every file a module names is
  listed. This is a deliberate divergence: the compile's outcome, an error, is the same, and
  the IDE shows every missing file at once rather than one a build.
- **PRJ-6.7** Under the FTEQCC dialect each entry also records the file's name, relative to the
  graph's directory, the source's own (FTEQCC run there, as `cargo xtask oracles builtins` runs it):
  - The source is named by its file name, `compilingrootfile` (`QC_strlcpy(compilingrootfile,
    qccmprogsdat, sizeof(compilingrootfile));` after `QC_snprintfz (qccmprogsdat,
    sizeof(qccmprogsdat), "%s%s", qccmsourcedir, sourcefileslist[currentsourcefile++]);`,
    `qccmain.c`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`).
  - A list entry is `QCC_FindBestInclude(qcc_token, compilingrootfile, 2);`.
  - An `#includelist` entry is `QCC_FindBestInclude(pr_token, compilingfile, true);`.
  - An `#include` is `QCC_FindBestInclude(msg, compilingfile, false);` (`qcc_pr_lex.c`).

  Each of the last three is one of:
  - the word joined by `QCC_JoinPaths(fullname, sizeof(fullname), newfile, currentfile);` after the
    last `/` or `\` of the name of the file it is found beside;
  - the word alone when it starts with one (`if (*newfile == '/' || *newfile == '\\')`);
  - the word joined so to the name of the include directory it is found in.

  An include directory is named as `QCC_PR_AddIncludePath` keeps it. It is as given, `.` when empty,
  with a `/` after it unless it ends in `/` or `\` (`if (*e != '/' && *e != '\\')`). A `#pragma
  includedir` one is its token with that `/`, joined to the name of the file being compiled
  (`QCC_JoinPaths(newinc, sizeof(newinc), qcc_token, compilingfile);`). The beside file is the one
  PRJ-5.2 and PRJ-5.11 say. A name is not normalized: `src/./a.qc` stays so. Under the vanilla and
  GMQCC dialects an entry has no name, as how their compilers name a file is not quoted here. So
  with `progs.src` listing `src/a.qc`, which includes `x/b.qh`, which includes `c.qh`, the names are
  `src/a.qc`, `src/x/b.qh` and `src/c.qh`, and with it listing `sub\top.qc`, which includes
  `tab.qh`, `sub\top.qc` and `sub\tab.qh`.
- **PRJ-6.8** Under the FTEQCC dialect the file a name brings in is the file of that name in the
  graph's directory, as FTEQCC opens it there: `QCC_FileSize` and `QCC_ReadFile` (`qcctui.c`)
  open the name with `f = fopen(fname, "rb");`, and `QCC_FindBestInclude` takes the first name
  for which `if (qccprogfuncs->funcs.parms->FileSize(fullname) == -1)` is false. So `\` in a name separates directories only where
  the host's separator does, and an include directory given relative is in the graph's
  directory. `#pragma once` marks the name of the file being compiled (FTEF-14.70) and a name
  found is skipped when it is marked (`if (!strcmp(onced->name, fullname))`, then `return;`), so a list
  that names `a.qc`, which holds `#pragma once`, then `./a.qc`, compiles it twice. An include
  directory's file is the word in the directory's path, the directory given relative in the
  graph's directory. The vanilla and GMQCC dialects find files as PRJ-5.2 and PRJ-5.12 say and
  mark the file itself.
- **PRJ-6.9** Under the FTEQCC dialect a file of an `#includelist` is compiled where the list stands.
  `QCC_Include` calls `QCC_PR_CompileFile(newfile, fname);` for it there (`qcc_pr_comp.c`), and the
  file with the list goes on after it.
  Ours compiles each file of a list on its own, after the file with the list. The two orders are the
  same when no code follows the list. The files are read where the list stands when code follows it
  in either of these:
  - the file with the list;
  - a file that brings it in with `#include`, or that it brings in after the list.

  A list read this way passes over a file that cannot be opened (PRJ-5.3) and one marked by
  `#pragma once` (PRJ-5.9).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `PRJ_MAX_FILES` | 65536 | this project: a bound on graphs that bring files in exponentially often |
| `PRJ_MAX_DEPTH` | 200 | this project: a bound on files that bring themselves in with no `#pragma once` |

### Test vectors

The unit tests in `crates/qc-project` hold the small cases. The corpus was checked on
2026-10-16 against three compilers, each reading the same files:

- **id's `qcc`** at the pinned commit (`cargo xtask oracles id101`): the source files of the
  2091 functions in the `progs.dat` it compiles from id 1.01 appear in the graph's order
  (`cargo xtask project-corpus --progs`, which CI runs). Swapping two lines of the
  `progs.src` makes the check fail.
- **FTEQCC**, the pinned build `cargo xtask oracles build` makes (P1-26), run with `-srcfile` in a
  copy of each module's directory by `cargo xtask project-corpus --fteqcc`, which CI runs on the
  codebases FTEQCC compiles (P1-33). With default verbosity (`verbose == VERBOSE_PROGRESS`, 0) it
  prints `compiling %s` for each list entry and `including %s` for each `#includelist` entry, and
  nothing for an `#include`. It prints them from `QCC_FindBestInclude`
  (`engine/qclib/qcc_pr_lex.c`). `QCC_ContinueCompile` (`engine/qclib/qccmain.c`) calls that with
  `includetype == 2` for a list entry. `QCC_PR_Precompiler` calls it with `true` for an
  `#includelist` entry and `false` for an `#include`. The guard is `if (includetype && verbose
  >= VERBOSE_PROGRESS)`. So the files it reports are the graph's `Via::Listed` and
  `Via::IncludeList` entries, compared in order. "Prefix" means FTEQCC stopped early, on a
  compile error or a crash (signal 11, cause not investigated), and every entry it printed was
  in the graph's order; the check accepts a prefix. The first recording was on arm64 macOS on
  2026-10-16.
- **The C preprocessor** (`cc -xc -E -H`, Apple clang 21) for Xonotic, which builds with it
  (`qcsrc/Makefile`, `CPP := cc -xc -E`): its include trace is the whole graph, `#include`
  entries and all. `quakec.toml` gave the defines of `qcsrc/tools/qcc.sh`, with
  `__STDC__=1`, which the C preprocessor defines itself, and `include_dirs = ["."]`; it is
  `corpus/projects/xonotic/quakec.toml`, which `cargo xtask corpus fetch xonotic` writes
  into the codebase.

| Codebase | Modules (source form unless noted) | Graph entries | Against |
| --- | --- | --- | --- |
| id 1.01 | `progs.src` (list) | 31 | `qcc`: same order; FTEQCC: 31 same |
| rerelease, Scourge of Armagon, Dissolution of Eternity, Capture the Flag | `progs.src` (list) | 33, 55, 61, 22 | FTEQCC: all same |
| Dimension of the Machine | `progs.src` | 46 | FTEQCC: 45 entries same |
| Dawn of the Machine | `progs.src` | 64 | FTEQCC: prefix of 6 (compile error in `ai.qc`) |
| Copper, Starts with a Bang, CRMod 7 | `progs.src`, `csprogs.src` (list) | 61 + 5, 62 + 6, 72 + 2 | FTEQCC: all same |
| Arcane Dimensions | `progs.src`, `csqc_progs.src` (list) | 139 + 3 | FTEQCC: all same |
| Alkaline | `progs.src` (list), `csprogs.src` (list, registered) | 92 + 3 | FTEQCC: `csprogs.src` same, `progs.src` prefix of 29 (crash) |
| progs_dump, Re:Mobilize | `progs.src` (list) | 60, 64 | FTEQCC: prefixes of 28 (crash) |
| LibreQuake | `progs.src`, `__QW__` undefined | 35 | FTEQCC: 34 same |
| Conduit, Quake Reignited | `progs.src` (list) | 44, 31 | FTEQCC: all same |
| Nuclide | 11 root `.src` files, menu modules from `menu.dat` | 604 | FTEQCC: `hud.src` 13 and `menu-fn` 95 same, `menu-vgui` prefix of 53 (crash) |
| FreeCS, in a Nuclide tree at `cstrike/src` | top-level `progs.src` lists 3 programs; 8 modules in all | 843 without FreeHL; 855, with no error, in the `freecs-tree` tree that adds it at `valve/src`; 850 in the 7 modules of its Makefiles, opened there through `corpus/projects/freecs/quakec.toml` (in CI, on macOS) | FTEQCC, without FreeHL: `hud` and the 4 rules same; `client` and `server` prefixes of 14 and 211; the 20 files of FreeHL were E0402. `shared/defs.h` includes `"animations.h"` and the file is `Animations.h`: on macOS client and server each have warning W0402 there (PRJ-7.2, checked in CI). On a case-sensitive file system (Linux) the name does not open beside `defs.h` (PRJ-7.1). With the include directory `valve/src/shared` that FreeCS's `client/Makefile` and `server/Makefile` give FTEQCC, it opens Rad-Therapy's `animations.h` there (FTEF-14.40). There are 850 entries, no error and no warning, and each module compiles to the statements it has on macOS. Opened with no include directory, both have E0111 there and 853 entries |
| Nazi Zombies: Portable | `progs/ssqc.src`, `csqc.src`, `menu.src` with `#pragma includedir` | 113 | FTEQCC: `menu` 21 same, `csqc` and `ssqc` prefixes of 19 and 4 (crash); `hash_table.qc`, which `tools/qc-compiler-gnu.sh` generates before compiling, is E0402 |
| Xonotic | `quakec.toml` (`corpus/projects/xonotic/`): server, client, menu `progs.inc` | 1764, 1195, 1006 | C preprocessor: all three the same order (in CI: no error) |

## PRJ-7 Matching a name to a file

**Source:** FTEQCC at the commit above: `QCC_FindBestInclude` in `engine/qclib/qcc_pr_lex.c`,
which `QCC_PR_Precompiler` calls for `#include` and each `#includelist` entry and
`QCC_ContinueCompile` (`engine/qclib/qccmain.c`) for each list entry, and `QCC_FileSize` and
`QCC_ReadFile` in `engine/qclib/qcctui.c`, which `QCC_FinishCompile` installs as
`funcs.funcs.parms->FileSize = QCC_FileSize;` and `funcs.funcs.parms->ReadFile =
QCC_ReadFile;`. id's `qcc`: `main` in `qcc/qcc.c` and `LoadFile` and `SafeOpenRead` in
`qcc/cmdlib.c` (Quake-Tools at the commit above).

`QCC_FindBestInclude` joins the name to the including file's directory, then to each include
directory, and takes the first path the file size probe accepts:

```c
if (qccprogfuncs->funcs.parms->FileSize(fullname) == -1)
{
	includepath++;
	continue;
}
```

and when none does, `QCC_Error(ERR_COULDNTOPENFILE, "Couldn't open file %s", newfile);`. The
probe and the read are both a plain `fopen`, with no case folding and no directory listing:

```c
static int PDECL QCC_FileSize (const char *fname)
{
	long    length;
	FILE *f;
	f = fopen(fname, "rb");
	if (!f)
		return -1;
```

and `QCC_ReadFile` opens with `f = fopen(fname, "rb");`. id's `qcc` builds each list entry's
path with `sprintf (filename, "%s%s", sourcedir, com_token);` and reads it with `LoadFile`,
whose `SafeOpenRead` does `handle = open(filename,O_RDONLY | O_BINARY);` and, when that fails,
`Error ("Error opening %s: %s",filename,strerror(errno));`. Neither compiler matches case
itself: each leaves it to the host file system, so the same project opens on a file system
that ignores case (macOS and Windows by default) and fails on one that does not (Linux).

### Behaviour

- **PRJ-7.1** A name that brings a file into the graph (a list entry, PRJ-4.12; an `#include`,
  PRJ-5.2; an `#includelist` entry, PRJ-5.3), once resolved, is opened as the host file system opens
  that path. Both compilers do the same. The name matches exactly where the file system matches
  case, and ignoring case where it does not. The entry's path is the resolved name in the name's own
  case. So a name that differs in case from its file opens on macOS and Windows and is `E0402` or
  `E0111` on Linux, where FTEQCC and id's `qcc` fail too.
- **PRJ-7.2** When a name opens a file, each path component the name spells (the components it adds
  to the directory it was resolved against, once `.` and `..` are folded away) is compared with the
  entry the directory holding it stores. When an entry with exactly that name exists it matches;
  otherwise the entry whose name differs only in case is the stored one. If any component differs,
  the graph reports warning `W0402` (QCD-7.16) at the line of the entry or directive, naming the
  name and the stored spelling of the components it spells, once per entry brought in. The stored
  names are read from the directory, not inferred from whether the file opened. So the warning is
  the same on every OS where the file opens. A project that would fail on a case-sensitive file
  system says so on macOS and Windows too. The directory the name was resolved against is not
  compared.
- **PRJ-7.3** Names that bring no file into the graph are opened as PRJ-7.1 says and not
  compared: a module's `src`, the `progs.src` and `csprogs.src` of PRJ-1.2, `#pragma
  sourcefile` entries, include directories and declared outputs.
- **PRJ-7.4** Under the PreQCC dialect (PRJ-2.17) every file the module reads, its `src` included,
  is opened on every host as DOS, where PreQCC ran, opened it:
  - Each component of the resolved path is replaced by the entry the directory holding it stores
    whose name differs at most in case (PRJ-7.2's comparison). A component with no such entry is
    kept as written.
  - The file's text ends before its first Ctrl-Z byte (0x1a), the end of a DOS text file.

  No `W0402` is reported, a mismatch in case being no fault on DOS. Team Fortress 2.82's
  `PREPROGS.SRC` lists `defs.qc` and `combat.qc` for the stored `Defs.qc` and `COMBAT.QC`, and
  `COMBAT.QC` ends with a 0x1a byte after its last `};`, which the `combat.pqc` PreQCC wrote beside
  it stops before.

### Why not FS-3.7

The game's file system matches loose files ignoring case on every OS (FS-3.7, a deliberate
divergence). It fixes the answer of id's DOS and Windows engine builds, so that an install copied
from a CD in upper case or a mod made on Windows runs the same everywhere. Nothing else reads those
files. A project's source names are different: they are read by a compiler on the modder's own
machine or a build machine, and both compilers above take that host's answer. Matching them ignoring
case would open, with no error, a project that FTEQCC cannot build on Linux, and would have to pick
one of two files whose names differ only in case, which a case-sensitive file system allows. So the
graph agrees with the compilers on the host it runs on (PRJ-7.1) and warns where the answer would
change on another host (PRJ-7.2).
