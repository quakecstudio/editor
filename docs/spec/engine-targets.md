# Engine targets

Prefix: `ENGT` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

The engine-target database (LANG-6, P2-04): which builtins and extensions each Quake engine
a project can target supports, where those facts come from, and the diagnostic for a call to
a builtin the target engine lacks (PRIN-8). Implemented by `qc-engines`, with the generator
`cargo xtask engines` (`xtask/src/engines.rs`).

The ten files the tables are generated from are **fact sources, not porting upstreams**:
only facts are taken from them (names, numbers, signatures), never comment text or code.
None of these files is a porting upstream: [`../porting.md`](../porting.md#upstreams) lists
`fte-team/fteqw` for `engine/qclib/` only ([ADR-0017](../adr/0017-port-fteqcc.md)), which
does not include `quakec/menusys/fteextensions.qc`, and lists none of the other repositories.
[ADR-0014](../adr/0014-engine-fact-sources.md) records the decision for the first three and
its legal basis, [ADR-0015](../adr/0015-darkplaces-client-menu-fact-sources.md), which
supersedes it, extends it to DarkPlaces' client and menu QuakeC definitions, and
[ADR-0016](../adr/0016-quakespasm-lineage-fact-sources.md) adds the builtin tables of
QuakeSpasm, Ironwail and vkQuake, which are C.

## ENGT-1 Sources

**Source:** `crates/qc-engines/sources.toml`, which pins:

| Source | Repository and commit | File | SHA-256 |
| --- | --- | --- | --- |
| `fteqw` | `fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e` | `quakec/menusys/fteextensions.qc` | `21322f15aca52dae3a75b98a46be0491ed9a1f5d136511228bf52725ac81ccb0` |
| `darkplaces` | `DarkPlacesEngine/darkplaces@5d80f03e26871b273da103f3b750820a3718c01a` | `dpdefs/dpextensions.qc` | `73237e430e8d36009bf0518c0105b15fb37d7710cdc47120c67da8e5e85e33e5` |
| `darkplaces-client` | `DarkPlacesEngine/darkplaces@5d80f03e26871b273da103f3b750820a3718c01a` | `dpdefs/csprogsdefs.qc` | `f9b3562ccc1298cc4794b44fb07071b5458e9919b6e674f911d666e3c54b76ab` |
| `darkplaces-menu` | `DarkPlacesEngine/darkplaces@5d80f03e26871b273da103f3b750820a3718c01a` | `dpdefs/menudefs.qc` | `1bfe701c54ffece1ba6a362920c9f9ec6738e45aae31413e0ab14ff8fa6f96bd` |
| `rerelease` | `id-Software/quake-rerelease-qc@634eefab09a77eb7b5f5ca7078ba3d8784a91142` | `quakec/defs.qc` | `7694c006223ec43f05b923c8fe7691a6ed8298141d1562d98d6c86162de6129d` |
| `quakespasm` | `sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` | `Quake/pr_cmds.c` | `47081c0293520bbe2a3adefd6629dfbbe051b1e7ce6bfb0d29d79ec94b7a84a1` |
| `quakespasm-rerelease` | `sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` | `Quake/pr_edict.c` | `735ef2b75b0fd37631d1b92f3bcd012895cf874cf710a8e3ae65feedd4bc0f49` |
| `ironwail` | `andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd` | `Quake/pr_cmds.c` | `7a5799ab25c4ffbbc69b20cc288a0e49b553ab2f22a0357e3dfd6113708a20c0` |
| `vkquake` | `Novum/vkQuake@27789d7333a46674474d871137bb71e056719628` | `Quake/pr_cmds.c` | `fdcfdd176306cfc7ba7c56bc1acd73c4008e9e1749f3bfadc19e262cad862b80` |
| `vkquake-ext` | `Novum/vkQuake@27789d7333a46674474d871137bb71e056719628` | `Quake/pr_ext.c` | `15001b28c32f3c9a691b481286e9b1e9fa774a17b32c7c3a530d3d064e775dab` |

The FTEQW, DarkPlaces, QuakeSpasm, Ironwail and vkQuake commits were the tips of each repository's
`master` on 2026-10-19. The three DarkPlaces files are read at the same commit and share its license
file, `COPYING`. The two files of QuakeSpasm and of vkQuake share theirs, `LICENSE.txt`. Each of the
five C files carries id's header granting the GPL "either version 2 of the License, or (at your
option) any later version" (ADR-0016 quotes them). The vanilla builtins are not extracted: they are
id's own table, ported from id's engine in `qc-builtins` (BUILTIN-5).

### Behaviour

- **ENGT-1.1** **Withdrawn** 2026-10-19: it built the database from three files, but
  ADR-0015 added DarkPlaces' `csprogsdefs.qc` and `menudefs.qc`; replaced by ENGT-1.4.
- **ENGT-1.2** Generation is reproducible: `cargo xtask engines` fetches each pinned file and
  writes the tables, and `cargo xtask engines --check` writes nothing and fails when the
  checked-in tables differ from what the sources give. A fetched file or license file whose
  SHA-256 is not the pinned one is an error, and nothing is written.
- **ENGT-1.3** The `rerelease` pin is the corpus manifest's `quake-rerelease-qc` pin
  (`corpus/manifest.toml`): the same commit and the same SHA-256 for `quakec/defs.qc` and
  `COPYING.txt`. A difference is an error.
- **ENGT-1.4** **Withdrawn** 2026-10-19: it built the database from five files, but ADR-0016
  added the five C files of QuakeSpasm, Ironwail and vkQuake; replaced by ENGT-1.5.
- **ENGT-1.5** The database is built from the ten files above, each pinned by repository,
  commit and SHA-256 together with its repository's license file, and from id's vanilla table
  of `qc-builtins` (BUILTIN-5). The generated `crates/qc-engines/src/tables.rs` records every
  pin, so the checked-in tables carry their source checksums.
- **ENGT-1.6** A source may name its `release`: the release its pinned commit is, or the
  release nearest it and how far, as found when the pin was recorded (QuakeSpasm's is "0.97.0,
  two commits before its tag"). `tables.rs` records it with the pin, and an engine's release is
  its source's, the source whose id is the engine's (ENGT-3.4). id's limits are read from the
  pinned commit of id's source and name no release, and KEX has no source.

## ENGT-2 Extraction

**Source:** this project. The rules read the files of ENGT-1 as they are at the pinned
commits.

### Behaviour

- **ENGT-2.1** Only facts are kept: for each builtin its key (ENGT-2.4), its QuakeC name, its
  signature and the extensions it belongs to (ENGT-2.7), and for each file its extension names
  (ENGT-2.6). No comment text, no code and no other declaration is kept.
- **ENGT-2.2** A `//` comment runs to the end of its line and a `/* */` comment may span
  lines; a string literal is code, so a `//` inside one starts no comment. Comments are read
  only for the extension names of ENGT-2.6 and ENGT-2.7.
- **ENGT-2.3** `#if`, `#ifdef`, `#ifndef`, `#else` and `#endif` are evaluated. An `#if` expression
  is built from `defined(NAME)`, `defined NAME`, `!`, `&&`, `||`, parentheses and decimal numbers.
  It is evaluated over two sets of macros:
  - the macros the source defines before it is read (`NQSSQC` and `SSQC` for `fteqw`, choosing its
    server QuakeC builtins; none for the others);
  - the `#define` and `#undef` lines of the parts that are read.

  Only those parts are read. `#pragma` is ignored; any other directive, an `#if` that cannot be
  read, an `#else` or `#endif` with no open block, or a block still open at the end of the file is
  an error.
- **ENGT-2.4** A statement `TYPE NAME = #N`, with `N` at least 1, is the builtin with key
  number `N`; `TYPE NAME = #0:ENGINE_NAME` is the builtin the engine looks up by
  `ENGINE_NAME`. `TYPE` is a function type, and its whitespace is collapsed to single spaces;
  the C-like form `RET NAME(PARAMS) = #N` gives the signature `RET(PARAMS)`. A `#0` with no
  name, a number that is not decimal digits, or a builtin whose name or type cannot be read is
  an error. When a file declares one key twice, the first declaration is kept.
- **ENGT-2.5** The deprecation markers `DEP`, `DEP_CSQC`, `FTEDEP(...)` and
  `__deprecated(...)` before a builtin's type are dropped, with their argument.
- **ENGT-2.6** A file's extension names are kept once each, in file order. They are:
  - the names of its `#define NAME` lines with no parameters and no body;
  - the comment lines that hold nothing but a name.

  The name must have the shape of an extension: upper-case ASCII letters, digits and underscores,
  starting with a letter, with an underscore, and not ending in one.
- **ENGT-2.7** A builtin's extensions are the first of these there is:
  - The names after `Part of ` in the comment on the line where its declaration ends. They are
    separated by commas, up to the first word that is not upper-case letters, digits, underscores
    and `?`.
  - The last comment-line name of ENGT-2.6 above it.
  - None.
- **ENGT-2.8** **Withdrawn** 2026-10-19: it read every source for server QuakeC, but the
  DarkPlaces client and menu sources of ADR-0015 give only a client or a menu table; replaced
  by ENGT-2.10.
- **ENGT-2.9** A statement ends at either of:
  - a `;` outside a string literal;
  - a `}` outside parentheses that closes the statement's outermost `{`, so a function body with no
    `;` after it ends at its closing brace.

  A `{` or `}` inside parentheses, as in FTEQW's `enumflags:float{...}` parameter types, ends
  nothing. A comment line is read for an extension name (ENGT-2.6) only outside a statement: when no
  code of an unfinished statement precedes it and no brace or parenthesis is open.
- **ENGT-2.10** Each source is read once per module kind (PRJ-3.1) it gives a table for, each
  reading by ENGT-2.1 to ENGT-2.7 and ENGT-2.9 with its own predefined macros, giving its own
  builtins and extension names. Each source is read for these kinds:
  - `fteqw` for server QuakeC (`ssqc`) with the macros of ENGT-2.3, for client QuakeC (`csqc`) with
    `CSQC` alone defined and for menu QuakeC (`menuqc`) with `MENU` alone defined. Those are the
    macros its own `#if` lines test for those kinds.
  - `darkplaces` and `rerelease` for server QuakeC, with no macro defined.
  - `darkplaces-client` for client QuakeC and `darkplaces-menu` for menu QuakeC, with no macro
    defined.

  `sources.toml` lists each source's readings as `tables`; a source with no table, a table of any
  other kind, or two tables of one kind is an error, and nothing is written.
- **ENGT-2.11** A source whose file is C (`.c`) is read by ENGT-2.12 to ENGT-2.17 instead of
  ENGT-2.2 to ENGT-2.7 and ENGT-2.9, which read the QuakeC (`.qc`) sources. A reading of a QuakeC
  source gives its `defines` and no C column. A reading of a C source gives the `array` it reads and
  no `defines`. A file of any other kind, or a reading that does not fit its file, is an error, and
  nothing is written. In a C file a `//` comment runs to the end of its line and a `/* */` comment
  may span lines; both are dropped unread, so no comment text of a C source is ever kept. String and
  character literals are single tokens, and a line whose first non-blank character is `#` is a
  directive, continued by a final `\`.
- **ENGT-2.12** `#define NAME BODY`, `#define NAME(PARAMS) BODY` (function-like when the `(` follows
  the name directly) and `#undef NAME` take effect in file order. In the array's initialiser a name
  that is a macro is replaced by its body (a function-like macro followed by `(` with each parameter
  replaced by its argument). The result is expanded again with that macro left alone. Ironwail's
  `PF_SSQC(x)` becomes `x,NULL`, and vkQuake's `D(typestr, desc)` becomes `typestr, desc`.
  Conditional directives are not evaluated: using a macro defined inside an `#if`, `#ifdef` or
  `#ifndef` block, or one whose body has `#` or `##`, is an error. Outside the initialiser any other
  directive is passed over; inside it, any directive but `#define` and `#undef` is an error.
- **ENGT-2.13** The array is the first `NAME [ ] =` followed by a braced initialiser. Its
  elements are split at the commas outside brackets, a final comma ending no element; an
  element in braces is a row, whose columns are split the same way. A column a row does not
  have is zero, as in C: no function, the number 0, no type string and no extension. An array
  that is not found, or an initialiser with no end, is an error.
- **ENGT-2.14** A reading with no `name` column reads a positional array. Element `N` is the builtin
  with key number `N`, named by its C function, with no signature and no extensions. It is no
  builtin when the function is one the reading lists as `absent`. Element 0 is no builtin, and an
  element that is not one name is an error. The engines index these arrays by builtin number:
  QuakeSpasm's `PR_ExecuteProgram` (`pr_exec.c`, at the pinned commit) runs `int i =
  -newf->first_statement; if (i >= pr_numbuiltins) PR_RunError("Bad builtin call number %d", i);
  pr_builtins[i]();`, and its `PF_Fixme` is `PR_RunError ("unimplemented builtin");`. `quakespasm`
  is read for server QuakeC from `pr_builtin`, and `vkquake` for server QuakeC from
  `pr_ssqcbuiltins` and for client QuakeC from `pr_csqcbuiltins`, each with `PF_Fixme` absent;
  vkQuake's `PF_NoCSQC` and `PF_CSQCToDo` are macros for `PF_Fixme` there.
- **ENGT-2.15** A reading with a `name` column and no `target` column reads an array of rows. A
  row's name is its string literals, joined as C joins them, and must be a QuakeC name; a row whose
  name is `NULL` ends the list. A reading with a `function` column takes no builtin from a row whose
  function is missing or listed as `absent`. A `number` of at least 1 is the key number; 0, or no
  `number` column in the row, keys the builtin by its name, `#0:NAME`, since both engines map a `#0`
  function to the row of its name (Ironwail's `PR_InitBuiltins`: `if (!strcmp (name, def->name)) {
  func->first_statement = -def->number;`; vkQuake's `PR_EnableExtensions`: `if (!strcmp
  (extensionbuiltins[j].name, name))`, then `qcvm->functions[i].first_statement =
  -extensionbuiltins[j].number;`). A row with a number is keyed by the number alone, as ENGT-2.4
  keys a QuakeC declaration, though the same lookup maps a `#0` function of its name to it too. A
  negative number is an error. The signature is the last line of the `signature` column's type
  string, split at `\n`, with whitespace collapsed, and must end in `)`; without that column it is
  empty. The `extension` column, one name with the shape of ENGT-2.6, is the builtin's one
  extension. When a key repeats, the first row is kept. A row that cannot be read is an error. Two
  sources have one table for both kinds:
  - `ironwail` is read from `pr_builtindefs`, for server QuakeC with column 1 (the server function
    of `PF_SSQC`, `PF_CSQC` and `PF_BOTH`) and for client QuakeC with column 2. The number is column
    3 and the extension column 4. `NULL` is absent.
  - `vkquake-ext` is read from `extensionbuiltins`, for server QuakeC with column 1 and for client
    QuakeC with column 2. The number is column 3 and the type string column 4. `NULL` and
    `PF_NotImplemented` are absent, since `PF_NotImplemented` is an empty "placeholder for
    intentionally not-implemented functions" (`pr_ext.c`).
- **ENGT-2.16** A reading with a `target` column reads name patches, and needs `name`, `number` and
  `target` columns and a `target_of` naming an earlier source with a reading of its kind; otherwise
  it is an error. A row whose `number` is 0 says the engine gives the `#0` function of its name the
  builtin `#N` of its `target`, written `-N`. It is the builtin with key `#0:NAME`, with the
  signature and extensions of `#N` in the `target_of` reading. It is no builtin when that reading
  lacks `#N`. A row with any other `number` renumbers a numbered builtin and gives no key; a
  `target` that is not a negative number is an error. `quakespasm-rerelease` is read for server
  QuakeC from `exbuiltins`, with name column 0, number column 1, target column 2 and `target_of`
  `quakespasm`, as QuakeSpasm's `PR_PatchRereleaseBuiltins` (`pr_edict.c`) applies them: `f =
  ED_FindFunction (ex->name); if (f && f->first_statement == ex->first_statement) f->first_statement
  = ex->patch_statement;`. So `ex_bprint` is `#23`, and `ex_draw_point` to `ex_draw_cylinder`,
  patched to the `PF_Fixme` slots 81 to 89, are no builtin.
- **ENGT-2.17** A C reading's extension names are the string in the first column of each row of its
  `extension_array`. Each is kept once, in file order. A row whose first column is not a string with
  the shape of ENGT-2.6 is an error. A C reading without an `extension_array` has no extension
  names. `vkquake-ext` takes both readings' extension names from `qcextensions`.

## ENGT-3 Engines

**Source:** the tables of ENGT-1 and ENGT-2. Until ADR-0016, the tables of Ironwail and
vkQuake were id's and the rerelease's builtins, inferred from their READMEs
(`andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`, `README.md`, SHA-256
`4fa1c4d577d7c19e7320f0ff04e1d6b139968c7dcaccd6dd729e40ea7d27cb66`, which lists "ability to
play the [2021 release content](https://store.steampowered.com/app/2310/QUAKE/) with zero
setup", and `Novum/vkQuake@27789d7333a46674474d871137bb71e056719628`, `readme.md`, SHA-256
`f1c0767470d6d7183284cf9914bd03d23d4fe4b193be6f6227f2008b93d17e1d`: "vkQuake has support
for playing the 2021 re-release content."), and QuakeSpasm's id's alone; now each engine's
own builtin tables are fact sources, so its table is what its source implements.

### Behaviour

- **ENGT-3.1** **Withdrawn** 2026-10-19: it gave QuakeSpasm id's table alone and Ironwail
  and vkQuake id's and the rerelease's builtins, but ADR-0016 made their own tables fact
  sources; replaced by ENGT-3.9.
- **ENGT-3.2** KEX's table is exactly what the rerelease `defs.qc` declares, so it has no
  number 23, 24 or 73: the rerelease declares `bprint`, `sprint` and `centerprint` as
  `#0:ex_bprint`, `#0:ex_sprint` and `#0:ex_centerprint` instead, and is silent on the
  numbers.
- **ENGT-3.3** **Withdrawn** 2026-10-19: it gave vkQuake no extension names, but ADR-0016
  made its `qcextensions` list a fact source; replaced by ENGT-3.10.
- **ENGT-3.4** **Withdrawn** (L-148, #1301): it named seven engines, with no QuakeWorld or Hexen
  II. Replaced by ENGT-3.13.
- **ENGT-3.5** A project file's target (PRJ-2.9) selects an engine: `quake` is Vanilla,
  `rerelease` KEX, `fte` FTEQW and `dp` DarkPlaces.
- **ENGT-3.6** The targets `quakespasm`, `ironwail` and `vkquake` (PRJ-2.9) select QuakeSpasm,
  Ironwail and vkQuake, so every engine of ENGT-3.9 is the engine of some target.
- **ENGT-3.7** **Withdrawn** 2026-10-19: it gave only FTEQW client and menu QuakeC tables, but
  ADR-0015 made DarkPlaces' `csprogsdefs.qc` and `menudefs.qc` fact sources; replaced by
  ENGT-3.8.
- **ENGT-3.8** **Withdrawn** 2026-10-19: it gave only FTEQW and DarkPlaces client QuakeC
  tables, but ADR-0016 made Ironwail's and vkQuake's client builtins fact sources; replaced by
  ENGT-3.11.
- **ENGT-3.9** **Withdrawn** (L-148, #1301): it gave seven engines, all of Quake, so a
  QuakeWorld or Hexen II module was checked against Vanilla's table. Replaced by ENGT-3.14.
- **ENGT-3.10** The server QuakeC extension names are: FTEQW's the `fteqw` file's,
  DarkPlaces' the `darkplaces` file's, KEX's the `rerelease` file's, which declares none
  (ENGT-2.6), and vkQuake's the `vkquake-ext` list (ENGT-2.17). Vanilla, QuakeSpasm and
  Ironwail have none: no table of their sources lists extension names.
- **ENGT-3.11** The tables and extension names of ENGT-3.9 and ENGT-3.10 are those for server
  QuakeC. FTEQW also has a client QuakeC table, the `fteqw` builtins of its `csqc` reading
  (ENGT-2.10), and a menu QuakeC table, those of its `menuqc` reading. DarkPlaces also has a client
  QuakeC table, the `darkplaces-client` builtins, and a menu QuakeC table, the `darkplaces-menu`
  builtins, with no layer of id's table under either, since each file declares the builtins of its
  kind from `#1`. Ironwail has a client QuakeC table, the `ironwail` client builtins. vkQuake has
  one made of the `vkquake-ext` client builtins and then the `vkquake` client builtins. Neither has
  a layer of id's table under it, since each source says which builtins its client QuakeC has. Each
  table has its reading's extension names. No other engine has a client or menu QuakeC table, since
  no fact source gives one. A builtin number can mean a different builtin in each kind: in `fteqw`,
  `#5` is `lightstylestatic` for server and `bprint` for menu QuakeC, and in DarkPlaces `#1` is
  `makevectors` for client and `checkextension` for menu QuakeC.
- **ENGT-3.12** KEX loads what the rerelease's own build makes: a version 6 progs whose statements
  use only id's opcodes, 0 to 65 (PROGS-8), and whose globals a statement's signed 16-bit operand
  reaches, at most 32768 (FTE-24.2: FTEQCC writes more as wrapped operands and warns "Globals
  exceeds 32k - an enhanced QCVM will be required"). The rerelease's codebases are built with
  FTEQCC's `-Tid` (`xtask/src/oracles/rerelease.rs`, which checks each output is so); KEX's engine
  is not open source, so nothing says it loads more. A program for KEX is refused when built in
  these cases:
  - It is another version, such as FTE's 32-bit layout for more than 65530 globals (FTE-24.1).
  - It has more globals.
  - It uses another opcode.

  The refusal gives the reason (an opcode's function and line among it), and the program is not
  written. An output an earlier build wrote stays, as a build with errors leaves it (PRJ-3.7). Its
  strings are written as they are, a `$` key included, which the engine localizes (RRE-1.3).
- **ENGT-3.13** Each engine has a display name (`Vanilla`, `QuakeSpasm`, `Ironwail`, `vkQuake`,
  `FTEQW`, `DarkPlaces`, `KEX`, `QuakeWorld`, `Hexen II`) and an id (`vanilla`, `quakespasm`,
  `ironwail`, `vkquake`, `fteqw`, `darkplaces`, `kex`, `quakeworld`, `hexen2`); reading any
  other id gives no engine. Replaces ENGT-3.4.
- **ENGT-3.14** There are nine engines, in this order:
  - The seven of Quake: Vanilla (id's engine), QuakeSpasm, Ironwail, vkQuake, FTEQW, DarkPlaces and
    KEX (the 2021 rerelease). Their server QuakeC tables are as ENGT-3.9 gave them.
  - QuakeWorld (id's `qwsv`). Its table is id's but #48 and then #79 `logfrag`, #80 `infokey`, #81
    `stof` and #82 `multicast` (QW-3.2, QW-3.3).
  - Hexen II. Its table is id's builtin at the numbers H2-4.1 keeps, under id's name, and its own at
    the others H2-4.1 lists, under the names it gives. Its `PF_Fixme` slots are no entry.

  An entry of QuakeWorld's or Hexen II's own has no prototype, as their engines' tables are
  positional C arrays. Neither has a client or menu QuakeC table or an extension name. Replaces
  ENGT-3.9.
- **ENGT-3.15** **Withdrawn** (#1548): it checked a QuakeWorld or Hexen II module against its game's
  own engine whatever the target, so a mod of either game for FTEQW was checked against another
  engine. Replaced by ENGT-3.17.
- **ENGT-3.16** An engine plays these games, and no other pair of a game and an engine can be made:
  - Vanilla, QuakeSpasm, Ironwail, vkQuake, DarkPlaces and KEX play Quake.
  - QuakeWorld plays QuakeWorld.
  - Hexen II plays Hexen II.
  - FTEQW plays all three.

  Each game has an engine of its own: Vanilla for Quake, QuakeWorld for QuakeWorld and Hexen II for
  Hexen II. A pair that cannot be made is refused with a message that names both, such as "the
  QuakeSpasm engine does not play Hexen II".
- **ENGT-3.17** A module is checked, built and run as the project's game (PRJ-3.15) on the engine of
  its target (ENGT-3.5, ENGT-3.6). When that engine does not play the game (ENGT-3.16), it is the
  game on the game's own engine. The hover of a builtin names the engines that play the project's
  game and whose table for the module's kind has the builtin. Replaces ENGT-3.15.
- **ENGT-3.18** FTEQW's server QuakeC table for QuakeWorld is QuakeWorld's builtins and then
  FTEQW's. Its table for Hexen II is Hexen II's builtins and then FTEQW's. A number that the game's
  own table has keeps the game's builtin. **Source:** `PR_ResetBuiltins` in
  `engine/server/pr_cmds.c` of `fte-team/fteqw`. It first installs each builtin that has a number of
  the game, and then each extension whose number is still empty.

- **ENGT-3.19** A project whose `quakec.toml` gives a target whose engine does not play the project's
  game has the warning `W0404` (QCD-7.126) on that file, for the module the target is for. The
  target `quake` gives no warning. It is what a project that names no target has, and means the
  game's own engine.

## ENGT-4 Missing builtins

**Source:** this project, for PRIN-8: "warn ... when an engine lacks a builtin".

### Behaviour

- **ENGT-4.1** Warning `W0311` (QCD-7.17) is raised at the callee's name of a call `f(...)`, in a
  module checked against a target engine, when both of these hold:
  - The callee is a name that resolves (QC-12.5) to a global function declared with a builtin number
    `#N` (QC-13.3).
  - The engine's table lacks `#N`.

  Its message is `NAME is builtin #N, which ENGINE does not have`, `ENGINE` being the display name.
  When an engine's table has `#N` with extensions, the first such engine in the order of ENGT-3.9
  adds them: ` (EXT, EXT)`.
- **ENGT-4.2** There is no `W0311`:
  - when the engine has `#N`;
  - for a call of a name that is not a builtin;
  - for a use of a builtin that is not a call's callee;
  - for a builtin that is declared and never called.
- **ENGT-4.3** **Withdrawn** 2026-10-19: it read every builtin number as a decimal literal,
  but under an FTEQCC dialect FTEQCC reads `#0x10` as 16 and `#010` as 8; replaced by
  ENGT-4.10 and ENGT-4.11.
- **ENGT-4.4** `W0311` is a warning: it never stops a build or changes the emitted progs
  (QCD-7).
- **ENGT-4.5** **Withdrawn** 2026-10-20 (P2-93): it took a name's number from the withdrawn
  ENGT-4.10; replaced by ENGT-4.17, which takes it from ENGT-4.12.
- **ENGT-4.6** **Withdrawn** 2026-10-20 (P2-93): it keyed `#N:NAME` by its number as the
  withdrawn ENGT-4.10 read it; replaced by ENGT-4.18, which reads it as ENGT-4.12 does.
- **ENGT-4.7** Under the vanilla dialect, whose `qcc` takes a builtin number greater than 0
  and nothing after it (QC-13.3), `#0:NAME` gives no key, so a call of such a declaration is
  no `W0311`; the parser reports the declaration instead.
- **ENGT-4.8** A module is checked against its target engine's table for the module's kind
  (PRJ-3.1, ENGT-3.11), and the extensions of ENGT-4.1 and ENGT-4.17 come from the engines'
  tables for that kind. A module of a kind its engine has no table for is not checked and
  has no `W0311`.
- **ENGT-4.9** The `0` of ENGT-4.17 is any number literal that FTEQCC reads as the value 0, in
  any of its number forms (FTEF-3.1): `0`, `00`, `.0`, `0.00`, the hex `0x0` and the
  integer `0i`. FTEQCC's `QCC_PR_ParseInitializerType` (`qcc_pr_comp.c`,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`) keys a builtin by the value
  `QCC_PR_LexNumber` gives, not by its spelling: `if (pr_token_type == tt_immediate &&
  pr_immediate_type == type_float && pr_immediate._float == (int)pr_immediate._float) binum =
  (int)pr_immediate._float; else if (pr_token_type == tt_immediate && pr_immediate_type ==
  type_integer) binum = pr_immediate._int;`, then `if (!*fname && QCC_PR_CheckToken (":"))`
  reads the name; and `QCC_PR_LexNumber` (`qcc_pr_lex.c`) reads `0x` as base 16
  (`if (pr_file_p[0] == '0' && (pr_file_p[1] == 'x' || pr_file_p[1] == 'X')) { ... base =
  16;`), so `#0x0:NAME` is `binum` 0 with the name `NAME`, the same as `#0:NAME`. A literal
  whose value is not 0, such as `0.5` or `0x1`, is no `0` here.
- **ENGT-4.10** **Withdrawn** 2026-10-20: it read a vanilla builtin number as the decimal
  literal, but id's `qcc` binds `f->builtin = (int)pr_immediate._float;`, the literal's float
  value, so `#16777217` is builtin 16777216; replaced by ENGT-4.12.
- **ENGT-4.11** Under an FTEQCC dialect a builtin number is the value FTEQCC reads from the
  literal, in any of its number forms (FTEF-3.1), when that value is a whole number of at least
  1: `#16`, `#16.0`, the hex `#0x10` and the integer `#16i` are all 16, and `#010`, which
  FTEQCC reads in base 8, is 8, where the vanilla dialect reads `#010` as 10. FTEQCC's
  `QCC_PR_ParseInitializerType` (`qcc_pr_comp.c`,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`) takes `binum` from that value, as
  ENGT-4.9 quotes, and `QCC_PR_LexNumber` (`qcc_pr_lex.c`) reads a leading `0` in base 8: `else
  if (pr_file_p[0] == '0') { pr_file_p++; if (*pr_file_p >= '0' && *pr_file_p <= '9')
  QCC_PR_ParseWarning(WARN_OCTAL_IMMEDIATE, "A leading 0 is interpreted as base-8."); base =
  8;`. A value that is not whole, such as `1.5`, is FTEQCC's "Bad builtin immediate" and no
  number here.
- **ENGT-4.12** A builtin's number is that of the first `#N` initialiser of its name, in compilation
  order (QC-11.5). `N` is the number the dialect's compiler binds for the literal when it is at
  least 1:
  - Under the vanilla dialect, it is `qcc`'s `(int)` of the literal's float value (QC-13.10). So
    `#16777217` is 16777216 and `#123456789` is 123456792.
  - Under an FTEQCC dialect, it is FTEQCC's `binum` (ENGT-4.13).

  A literal that gives no number by these rules, a value outside -2^31 to 2^31 - 1 among them, is no
  number here and gives no `W0311` (the parser reports it, QCD-3.9).
- **ENGT-4.13** Under an FTEQCC dialect the number of ENGT-4.11's value is FTEQCC's `binum`
  (FTE-17.6): `(int)` of a float literal's value, so `#123456789` is 123456792, not the
  shortest decimal of the float, 123456790; the `int` of an `i` literal, so `#16777217i` is
  16777217; and no number for a `u` or `l` literal. A float value outside -2^31 to
  2^31 - 1, such as that of `#2147483647`, which is 2^31, is no number (QC-13.10).
- **ENGT-4.14** Under an FTEQCC dialect a builtin declared `= #"NAME"`, `= :"NAME"` or
  `= :NAME` (FTE-17.5) is keyed by `NAME` as `#0:NAME` is (ENGT-4.17), since FTEQCC reads the
  name in place of the number and leaves `binum` 0 (`int binum = 0;` ...
  `else if (pr_token_type == tt_immediate && pr_immediate_type == type_string) QC_strlcpy(fname, pr_immediate_string, sizeof(fname));`,
  `qcc_pr_comp.c`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`). A call of it
  whose engine lacks `NAME` is the `W0311` of ENGT-4.17, with the message
  `FUNC is builtin #0:NAME, which ENGINE does not have`.
- **ENGT-4.15** Under an FTEQCC dialect a `d` literal (`#287d`, `#287.0d`, `#0437d`) gives no
  key and no `W0311`: it is a `double`, which FTEQCC binds no number for and reports as "Bad
  builtin immediate" (`dialect-fteqcc-rerelease.md` FTE-23.3). In hex `d` is a digit, so
  `#0x11d` is 285.
- **ENGT-4.16** Under an FTEQCC dialect the `NAME` of ENGT-4.14 is the one FTEQCC reads
  (`dialect-fteqcc-rerelease.md` FTE-23.5, FTE-23.6):
  - Adjacent strings are joined, so `= #"ex_" "bprint";` is keyed by `ex_bprint`.
  - It is the name after `:` when the strings are empty (`= #"":ex_bprint;`).
  - It is at most its first 255 bytes.
- **ENGT-4.17** Under an FTEQCC dialect a builtin may be declared `= #0:NAME` (FTE-17.4), which the
  engine looks up by `NAME` (ENGT-2.4). A global function whose name has no number by ENGT-4.12
  takes as its key the `NAME` of its first such initialiser in compilation order, `0` being any
  literal whose value is 0 (ENGT-4.9). A call of it, as in ENGT-4.1, is `W0311` when the engine's
  table has no builtin keyed `#0:NAME`, names compared exactly. The message is `FUNC is builtin
  #0:NAME, which ENGINE does not have`, `FUNC` being the function's name. It also gives the
  extensions of the first engine, in the order of ENGT-3.9, whose table has `NAME` with some.
  ENGT-4.2 holds for these keys as for numbers.
- **ENGT-4.18** An initialiser `#N:NAME` with `N` at least 1 is keyed by its number alone, as
  in ENGT-4.12, and its name is not read. FTE-17.4 says FTEQCC accepts the form and is silent
  on which key an engine uses for it; keying by number is this project's choice, since a
  number is what a progs carries for every builtin with one.

### Test vectors

Recorded with `cargo test -p qc-engines` on 2026-10-19, and the rows of ENGT-4.12 to
ENGT-4.16 on 2026-10-20.

| Source, target | Diagnostic | Statements |
| --- | --- | --- |
| `float(float tabsize, float defaulttype) hash_createtab = #287;` called, Ironwail | `W0311` "hash_createtab is builtin #287, which Ironwail does not have (FTE_QC_HASHTABLES)" | ENGT-4.1 |
| the same, FTEQW | none | ENGT-4.2 |
| `float(string s) strlen = #114;` called, QuakeSpasm | `W0311` "strlen is builtin #114, which QuakeSpasm does not have (FRIK_FILE)": Ironwail is the first engine with `#114` and extensions | ENGT-3.9, ENGT-4.1 |
| the same, Ironwail or vkQuake | none | ENGT-2.15, ENGT-3.9 |
| `float() finaleFinished = #79;` called, QuakeSpasm | none | ENGT-2.14, ENGT-3.9 |
| the same, Vanilla | `W0311` "finaleFinished is builtin #79, which Vanilla does not have (QW_ENGINE)" | ENGT-4.1 |
| `void() draw_point = #0:ex_draw_point;` called, FTEQCC dialect, QuakeSpasm or vkQuake | `W0311` "draw_point is builtin #0:ex_draw_point, which QuakeSpasm does not have" (or vkQuake) | ENGT-2.15, ENGT-2.16 |
| the same, KEX | none | ENGT-4.17 |
| `void(string s) bprint = #23;` called, KEX | `W0311` "bprint is builtin #23, which KEX does not have" | ENGT-3.2, ENGT-4.1 |
| `void(string s, ...) bprint = #0:ex_bprint;` called, FTEQCC dialect, FTEQW | `W0311` "bprint is builtin #0:ex_bprint, which FTEQW does not have" | ENGT-4.17 |
| the same, KEX, QuakeSpasm, Ironwail or vkQuake | none | ENGT-2.16, ENGT-4.17 |
| `stuffcmdflags = #0:stuffcmdflags` called, FTEQCC dialect, KEX | `W0311` "stuffcmdflags is builtin #0:stuffcmdflags, which KEX does not have (FTE_QC_STUFFCMDFLAGS)" | ENGT-4.17 |
| `void() f = #.0:nothing;` called, FTEQCC dialect, KEX (and the same with `#00`, `#0.00`, `#0x0`, `#0X00` or `#0i`) | `W0311` "f is builtin #0:nothing, which KEX does not have" | ENGT-4.17, ENGT-4.9 |
| `void() f = #0.5:nothing;` or `#0x1:nothing` called, FTEQCC dialect, KEX | none: neither is zero | ENGT-4.9 |
| `float(float tabsize, float defaulttype) hash_createtab = #0x11F;` called, FTEQCC dialect, Ironwail | `W0311` "hash_createtab is builtin #287, which Ironwail does not have (FTE_QC_HASHTABLES)" | ENGT-4.11, ENGT-4.12 |
| `void() f = #0101;` called, FTEQCC dialect, Vanilla | `W0311` "f is builtin #65, which Vanilla does not have (DP_QC_ETOS)" | ENGT-4.11 |
| the same, vanilla dialect, Vanilla | `W0311` "f is builtin #101, which Vanilla does not have (??MVDSV_BUILTINS)" | ENGT-4.12 |
| `void() f = #16777217;` called, vanilla dialect, Vanilla | `W0311` "f is builtin #16777216, which Vanilla does not have" | ENGT-4.12 |
| `void() f = #2147483648;` called, vanilla dialect, Vanilla | none: no number | ENGT-4.12 |
| `void() f = #123456789;` called, FTEQCC dialect, Vanilla | `W0311` "f is builtin #123456792, which Vanilla does not have" | ENGT-4.13 |
| `#16777217i`, `#4294967313i`; `#16u`, `#2147483647`, FTEQCC dialect | builtins 16777217 and 17; no number | ENGT-4.13 |
| `void(string s, ...) bprint = #"ex_bprint";` (or `:"ex_bprint"`, `:ex_bprint`) called, FTEQCC dialect, FTEQW | `W0311` "bprint is builtin #0:ex_bprint, which FTEQW does not have" | ENGT-4.14 |
| the same, KEX | none | ENGT-4.14 |
| `void() f = #287d;` (or `#287.0d`, `#287D`, `#0437d`) called, FTEQCC dialect, Vanilla | none: no number | ENGT-4.15 |
| `void(string s, ...) bprint = #"ex_" "bprint";` (or `:"ex_b" /* c */ "print"`, `#"":ex_bprint`) called, FTEQCC dialect, FTEQW | `W0311` "bprint is builtin #0:ex_bprint, which FTEQW does not have" | ENGT-4.16 |
| `void() clearscene = #300;` called, FTEQW, client module | none | ENGT-4.8 |
| the same, FTEQW, server module | `W0311` "clearscene is builtin #300, which FTEQW does not have" | ENGT-4.8 |
| `void(entity e) setspawnparms = #78;` called, FTEQW, client module | `W0311` "setspawnparms is builtin #78, which FTEQW does not have" | ENGT-4.8 |
| `float(float tabsize, float defaulttype) hash_createtab = #287;` called, Ironwail or vkQuake, client module | `W0311` "hash_createtab is builtin #287, which Ironwail does not have (FTE_QC_HASHTABLES)" (or vkQuake) | ENGT-3.11, ENGT-4.8 |
| `drawpic = #322` called, Ironwail or vkQuake, client module | none | ENGT-3.11, ENGT-4.8 |
| the same, Ironwail, server module | `W0311` "drawpic is builtin #322, which Ironwail does not have" | ENGT-3.11, ENGT-4.8 |
| the same, DarkPlaces, client module | `W0311` "hash_createtab is builtin #287, which DarkPlaces does not have (FTE_QC_HASHTABLES)" | ENGT-3.11, ENGT-4.8 |
| `void() clearscene = #300;` called, DarkPlaces, client module | none | ENGT-3.11, ENGT-4.8 |
| `void(entity e) setspawnparms = #78;` called, DarkPlaces, client module | `W0311` "setspawnparms is builtin #78, which DarkPlaces does not have" | ENGT-3.11, ENGT-4.8 |
| `float(float max_themes) initparticlespawner = #522;` called, FTEQW, client module | `W0311` "initparticlespawner is builtin #522, which FTEQW does not have (DP_CSQC_SPAWNPARTICLE)" | ENGT-4.8 |
| `vector() getmousepos = #66;` called, DarkPlaces, menu module | none | ENGT-3.11, ENGT-4.8 |
| `string(float ascii) chr = #78;` called, DarkPlaces, menu module | none | ENGT-3.11, ENGT-4.8 |
| the same, FTEQW, menu module | `W0311` "chr is builtin #78, which FTEQW does not have" | ENGT-4.8 |

## ENGT-5 Map limits

**Source:** id's limits are BSP-16 (`docs/spec/bsp.md`, the compiler's `MAX_MAP_*` of
`WinQuake/bspfile.h`), BSP-6 (`Mod_DecompressVis`'s row of `MAX_MAP_LEAFS` leaves), BSP-9.4
(`CalcSurfaceExtents` in `WinQuake/model.c`) and LIMIT-6 (`docs/spec/limits.md`, from
`WinQuake/quakedef.h`), at id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. The
other engines' are read from the files of `sources.toml`'s `[[limit_file]]` entries, each at
the commit of the builtin source of ENGT-1 it names, fetched and checked by SHA-256 as ENGT-1.2
says:

| Engine | Source | File | SHA-256 |
| --- | --- | --- | --- |
| QuakeSpasm | `quakespasm` | `Quake/quakedef.h` | `ba07e7c8f5af47452fde846099e764033fd52d7bf2e83a8ac284895a55cbb3b1` |
| QuakeSpasm | `quakespasm` | `Quake/host.c` | `607cb27beeb25e2d7822af730f3da0aea1851141ebcfcc7b3d05148c0e8ea6e1` |
| QuakeSpasm | `quakespasm` | `Quake/gl_model.c` | `68d164a29fbeaa102a2c77a6d7736fe7c0e302a35d6683c2e5c2fd4e8054d10f` |
| Ironwail | `ironwail` | `Quake/quakedef.h` | `82fbd2e1337fb4968e9b6cab45be7294da24bcb998a0a1b42c716707d7de239c` |
| Ironwail | `ironwail` | `Quake/host.c` | `3a87428cb0a090dc1bc198e013126a7d6200b1831575b21bdd8db9efc8458738` |
| Ironwail | `ironwail` | `Quake/gl_model.c` | `20005b669b1fbf4f983e4913592a09cf40dc04a09c3dbcca62940ffde3bfb6a7` |
| vkQuake | `vkquake` | `Quake/quakedef.h` | `2ee7cfbe17e32b3ce81cd4a290fda62d35d5fdf38740242a1e856a717013549a` |
| vkQuake | `vkquake` | `Quake/host.c` | `0e4327f08aeba5452ee8e2bf59a45f7a952e4873b2367b4fbb399847f3ed5c48` |
| vkQuake | `vkquake` | `Quake/gl_model.c` | `9d2469a131dc50e43ea769ab91484824a858291f4d10ae86ae8b883dc8c4d197` |
| DarkPlaces | `darkplaces` | `qdefs.h` | `92048b2c48e538ded09a9e5d84ffc690ec1da9e6d6391789af84f84413686b31` |
| DarkPlaces | `darkplaces` | `model_brush.c` | `ffae2201a9bc6db3c5cf78c94a70fa4cdbef78a2dea5f8c86ee015073a19d900` |
| FTEQW | `fteqw` | `engine/common/bothdefs.h` | `42286821361025dedbdb537327243c22e5c7bb74eb142fa8e8a83b2d5069556b` |
| FTEQW | `fteqw` | `engine/server/pr_cmds.c` | `2bd90c0efb94e35247cde061d8d1d2f06d9d2fea4370fb0b0aa499dac544ff59` |
| FTEQW | `fteqw` | `engine/gl/gl_model.c` | `31d1023442fe965f29efb61196ec0d2e423f1e304e37b70e3fa621a3921d67ea` |
| QuakeSpasm | `quakespasm` | `Quake/gl_model.h` | `8a19c3245710eac0fd878e032dd0e59a743d529fd204995c1229878a4db9e1ac` |
| QuakeSpasm | `quakespasm` | `Quake/glquake.h` | `cd5cc368b66d1a3c56553a84bfa3ee3871b22c9c83883be1889c69fa84f4d27a` |
| Ironwail | `ironwail` | `Quake/gl_model.h` | `f8b1422f7ab750d6636027781162453c15df3b6aafdbb653ac9074326e9415ee` |
| Ironwail | `ironwail` | `Quake/glquake.h` | `76085825974a4a8af0ace5f8e5b7ae6486a304f19757c075011ee413a63efc91` |
| vkQuake | `vkquake` | `Quake/gl_model.h` | `5ab8369a8b3c197c2eb38d82363307ba7518d555eb5b01dcde51849ac1f0798c` |
| vkQuake | `vkquake` | `Quake/glquake.h` | `f0ea6b8644b1cf52ea2beadd42ba45727537efae03dddbf6ab6d28ced7800ee4` |
| DarkPlaces | `darkplaces` | `model_alias.c` | `656b882a0930681bc80616596a1986e1e3a8d8580d6e7d52a9ebe86c86adc62a` |

Each carries its repository's license as its builtin source does (ENGT-1); only numbers are
taken from them, as from the builtin sources. The KEX rerelease's engine has no source.

### Behaviour

- **ENGT-5.1** Each limit file names a builtin source of ENGT-1 whose repository, commit and
  license file it shares, and one of the five engines QuakeSpasm, Ironwail, vkQuake, FTEQW
  and DarkPlaces. A file naming another source or engine, a limit or a `past` not of ENGT-5.4
  and ENGT-5.5, or neither a limit nor a `bsp2` quote, is an error, and nothing is written.
  The generated `tables.rs` records each file in `LIMIT_SOURCES` with its SHA-256.
- **ENGT-5.2** A limit is read from a quote of its file's code. The quote and the file are each
  split into C tokens with comments dropped, as ENGT-2.11 splits a C source, a directive's rest
  compared with its runs of whitespace collapsed. The quote must occur in the file exactly once. Its
  `at`, the whole quote when not given, must be part of it. Otherwise it is an error, and nothing is
  written. So a quote reads the code, never a comment.
- **ENGT-5.3** The limit is taken from the numbers of `at` in order, by its `reading`. The numbers
  are:
  - each number literal, decimal or after `0x`, its `u` and `l` suffixes dropped;
  - each string literal that is a decimal number;
  - those of a directive's rest.

  The readings are:
  - `number`: the first is the most.
  - `entries`: the first is a list's entries with entry 0 kept empty, so one fewer is the most.
  - `luxels`: the first is a lightmap's most samples on an axis, so the most extent is one fewer
    times 16 texels.
  - `shift`: the first shifted left by the second.
  - `unsigned_short`: the quote declares an index `unsigned short`, so 65536.

  A reading with no number to take is an error.
- **ENGT-5.4** The limits are:
  - each lump's count of BSP-16 (models, entities, entity text in bytes, planes, nodes, clipnodes,
    leafs, vertexes, faces, marksurfaces, texinfo, edges, surfedges, textures, lighting and
    visibility in bytes);
  - the world model's `visleafs`;
  - the largest extent of a face that is not `TEX_SPECIAL` (BSP-9.4);
  - the server's edicts, precached models, precached sounds and light styles (LIMIT-6).

  The lumps and the face extent are measured in a compiled BSP; the others in the map spawned by the
  game's code.
- **ENGT-5.5** Past its limit an engine does one of these:
  - It refuses the map (it does not load, or the game stops with an error).
  - It warns and goes on.
  - It checks nothing while id's compiler cannot write the map (`tools`, BSP-16.1).
  - It checks nothing and writes past an array, which is undefined.

  A limit applies to every format, or to BSP29 only when its check is in a loader of BSP29's 16-bit
  lumps.
- **ENGT-5.6** An engine reads BSP2 (BSP-17) when its limit file quotes the code that loads
  it: QuakeSpasm's, Ironwail's and vkQuake's `case BSP2VERSION_BSP2: bsp2 = 2;`
  (`Mod_LoadBrushModel`), DarkPlaces' `void Mod_BSP2_Load(` and FTEQW's registration of
  `"Quake1 BSP2 Map (bsp)"` (`gl_model.c`). id's engine reads BSP29 alone (BSP-1.2). Whether
  KEX reads BSP2 is unknown.
- **ENGT-5.7** An engine's bound on a limit for a map of a format is the least of its limits of
  ENGT-5.4 that apply to that format. id's are:
  - BSP-16's compiler limits, `tools` past them;
  - `visleafs` at `MAX_MAP_LEAFS`, 8192, undefined past it (BSP-6);
  - a face extent of 256, refused past it (BSP-9.4);
  - 600 edicts (LIMIT-6.1), 255 models and 255 sounds (LIMIT-6.2), all refused past them;
  - 64 light styles, undefined past them (`LIMIT_MAX_LIGHTSTYLES`, which `PF_lightstyle` does not
    check, BUILTIN-12.6).

  An engine with a source and no limit of ENGT-5.4 for a limit sets none: its loader at the pinned
  commit has no check on that count. Every limit of KEX is unknown, never guessed.
- **ENGT-5.8** The limits read are:

  | Limit | QuakeSpasm | Ironwail | vkQuake | FTEQW | DarkPlaces |
  | --- | --- | --- | --- | --- | --- |
  | edicts | 8192 refused: `host.c`, `cvar_t max_edicts = {"max_edicts", "8192"`, which `SV_SpawnServer` takes as `sv.max_edicts`, and `ED_Alloc`'s `Host_Error ("ED_Alloc: no free edicts (max_edicts is %i)"` | 16384, as QuakeSpasm | 32000, as QuakeSpasm | 131072 refused: `pr_cmds.c`, `cvar_t pr_maxedicts = CVARAFD("pr_maxedicts", "131072"`, and `ED_Alloc: no free edicts` | 32768 refused: `qdefs.h`, `#define MAX_EDICTS 32768`, the `limit_edicts` of the default protocol (`sv_main.c`, `else prog->limit_edicts = MAX_EDICTS;`), and `PRVM_ED_Alloc: no free edicts` |
  | precached models | 4095 refused: `quakedef.h`, `#define MAX_MODELS 4096`, entry 0 empty, `PR_RunError ("PF_precache_model: overflow")` | 4095, as QuakeSpasm | 8191: `#define MAX_MODELS 8192` | 16383: `bothdefs.h`, `#define MAX_PRECACHE_MODELS 16384` | 8191: `#define MAX_MODELS 8192` |
  | precached sounds | 2047 refused: `#define MAX_SOUNDS 2048` | 2047 | 2047 | 4095: `#define MAX_PRECACHE_SOUNDS 4096` | 4095: `#define MAX_SOUNDS 4096` |
  | light styles | 64 warned: `#define MAX_LIGHTSTYLES 64`; `PF_lightstyle`'s `Con_DWarning("PF_lightstyle: invalid style %d\n", style);` | 64 | 64 | 65536 warned: `#define lightstyleindex_t unsigned short` under `Q1BSPS`; `PF_applylightstyle`'s `WARNING: Bad lightstyle` | 256 refused: `#define MAX_LIGHTSTYLES 256`; `PF_lightstyle`'s `prog->error_cmd` |
  | face extent | 2000 refused: `gl_model.c`, `s->extents[i] > 2000)` then `Sys_Error ("Bad surface extents")` | 2000 | 2000 | none: the check in `gl_q2bsp.c` is commented out | 4080 refused: `model_brush.c`, `if (ssize > 256 \|\| tsize > 256) Host_Error("Bad surface extents");` of the Quake BSP loader, 256 luxels |
  | faces, nodes, clipnodes, marksurfaces | 32767 warned, BSP29: `if (count > 32767 ...) Con_DWarning ("%i faces exceeds standard limit of 32767.\n", count);` and the same for the others | as QuakeSpasm | as QuakeSpasm | clipnodes 65536 refused, BSP29: `if (count > (1u<<16)) {` | none |
  | leafs | 32767 refused, BSP29: `Host_Error ("Mod_LoadLeafs: %i leafs exceeds limit of 32767.", count);` | as QuakeSpasm | as QuakeSpasm | none | none |
  | visleafs | 8192 warned: `if (out->visleafs > 8192) Con_DWarning` | as QuakeSpasm | as QuakeSpasm | none | none |

  The QuakeSpasm lineage's `max_edicts` is a setting, clamped to `MIN_EDICTS` 256 and
  `MAX_EDICTS` 32000, so its default is the bound; FTEQW's `pr_maxedicts` likewise, below its
  `MAX_EDICTS` of `(1<<22)-1`.
- **ENGT-5.9** A limit may also be read `below`: the first number is the first value the
  engine refuses, its bound tested `>=`, so one fewer is the most, as DarkPlaces' `BOUNDI`
  (`if (VALUE < MIN || VALUE >= MAX) Host_Error(...)`).
- **ENGT-5.10** A limit file may also give an engine's model limits, which an alias model
  (`.mdl`, MDL) reaches: its vertices, triangles, frames, poses, skins and skin height. Frames
  are the header's `numframes`, a frame group counting once, as DarkPlaces' check counts them
  (`BOUNDI(loadmodel->numframes,0,65536);`); poses count each single frame and each frame of a
  frame group, as the QuakeSpasm lineage's loaders count them (`if (posenum >= MAXALIASFRAMES)
  Sys_Error ("posenum >= MAXALIASFRAMES");`). An engine bounds whichever its code counts. A
  model limit is read as a map
  limit is (ENGT-5.2, ENGT-5.3, ENGT-5.9), applies to every format, and is an error with
  `applies`. The generated `tables.rs` holds each engine's model limits beside its map limits.
- **ENGT-5.11** id's model limits are those of its two programs, WinQuake and GLQuake, at
  id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. The lower of the two is taken, since
  a model of the game loads in both. They are 1024 vertices, refused (`MDL_GL_MAX_VERTS`, GLQuake's
  `if (pheader->numverts > MAXALIASVERTS) Sys_Error ("model %s has too many vertices", mod->name);`;
  WinQuake takes 2000, `MDL_MAX_VERTS`). There are also 2048 triangles and 256 poses, undefined past
  them (`MDL_GL_MAX_TRIS` and `MDL_GL_MAX_POSES`: GLQuake's `mtriangle_t triangles[MAXALIASTRIS];`
  and `trivertx_t *poseverts[MAXALIASFRAMES];` are filled unchecked, and WinQuake has neither
  array); 32 skins, refused (`MDL_GL_MAX_SKINS`, `if (numskins < 1 || numskins > MAX_SKINS)
  Sys_Error ("Mod_LoadAliasModel: Invalid # of skins: %d\n", numskins);`); and 480 texels of skin
  height, refused by both (`MDL_MAX_SKIN_HEIGHT`, `if (pheader->skinheight > MAX_LBM_HEIGHT)
  Sys_Error ("model %s has a skin taller than %d", ...`). Neither bounds the header's frames beyond
  there being one.
- **ENGT-5.12** An engine's bound on a model limit is the least of its model limits of that
  limit. An engine with a source and no model limit for a limit sets none: its loader at the
  pinned commit has no check on that count. Every model limit of KEX is unknown.
- **ENGT-5.13** The model limits read are, each line read at the engine's release (ENGT-1.6):

  | Limit | QuakeSpasm | Ironwail | vkQuake | FTEQW | DarkPlaces |
  | --- | --- | --- | --- | --- | --- |
  | vertices | 2400 refused: `gl_model.h`, `#define MAXALIASVERTS 2400`, and `Sys_Error ("model %s has too many vertices (%d; max = %d)", ...)` | 2000 warned: `#define MAXALIASVERTS_QS 2000`, `Con_Warning ("model %s vertex count of %d exceeds QS limit of %d\n", ...)` under `developer` or `map_checks`; 32767 refused, `#define MAXALIASVERTS 0x7fff` | 2400 warned: `#define MAXALIASVERTS_QS 2400` and `Con_DWarning`; 32767 refused | none: its loader checks only that there are some | 65535 refused: `model_alias.c`, `BOUNDI(numverts,0,65536);` |
  | triangles | 4096 refused: `#define MAXALIASTRIS 4096` | 4096 warned: `#define MAXALIASTRIS_QS 4096` | 4096 warned: `#define MAXALIASTRIS_QS 4096` | none | 65535 refused: `BOUNDI(loadmodel->surfmesh.num_triangles,0,65536);` |
  | frames | none | none | none | none | 65535 refused: `BOUNDI(loadmodel->numframes,0,65536);` |
  | poses | 1024 refused: `#define MAXALIASFRAMES 1024` | 1024 refused | 2048 refused: `#define MAXALIASFRAMES 2048` | none | none |
  | skins | 32 refused: `#define MAX_SKINS 32` | 32 refused | 32 refused | none | 65535 refused: `BOUNDI(loadmodel->numskins,0,65536);` |
  | skin height | 480 warned: `glquake.h`, `#define MAX_LBM_HEIGHT 480`, and `Con_DWarning ("model %s has a skin taller than %d", ...)` | 480 warned | 480 warned | none | 65535 refused: `BOUNDI(skinheight,0,65536);` |
- **ENGT-5.14** Every map and model limit of QuakeWorld's and Hexen II's engines is unknown, as
  KEX's is (ENGT-5.7, ENGT-5.12): no limit file reads their sources, so none is guessed, and a
  map or model measured against them is past no bound.

## ENGT-6 The engine a game folder was made for

**Source:** this project, for a mod that a person has as a folder of files and no project. The signs
come from the programs of the corpus, read in
[`docs/spikes/engine-signs.md`](../spikes/engine-signs.md). `Q_InitProgs` and `FS_FLocateFile` are
in `engine/server/pr_cmds.c` and `engine/common/fs.c` of
`fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

### Behaviour

- **ENGT-6.1** A game folder with no project plays on FTEQW when its server's program has the sign of
  ENGT-6.2, ENGT-6.3 or ENGT-6.4. Any other plays on its game's own engine (ENGT-3.16). So does a
  folder whose program is missing or cannot be read.
- **ENGT-6.2** A program in FTE's 16-bit or 32-bit version 7 format (PROGS-19, PROGS-20) is FTEQW's.
  uHexen2's own version 7 (H2-1.2) is not this sign.
- **ENGT-6.3** A program whose header CRC is a game's is FTEQW's when it has a statement whose opcode
  that game's own engine lacks. id's opcodes are numbered up to 65 and Hexen II's up to 104.
- **ENGT-6.4** A version 6 program whose header CRC is no game's is FTEQW's when it has an opcode past
  104. An opcode from 66 to 104 is no sign there, because HexenWorld's programs have such a CRC and
  use Hexen II's opcodes, whose numbers FTE's also use.
- **ENGT-6.5** A person or a command may name another engine, which is then used in place of the one
  found. The game played is chosen in this order:
  - The game that the program's header CRC names, when the engine plays it. So a QuakeWorld mod in a
    Quake install plays as QuakeWorld.
  - The install's game. An engine that does not play it is refused (ENGT-3.16).
- **ENGT-6.6** The server's program file is the one that the engine loads:
  - For Hexen II it is the one of H2-2.4.
  - For Quake and QuakeWorld on FTEQW it is `progs.dat` or `qwprogs.dat`, whichever is in the game
    directory searched first. `Q_InitProgs` compares their depths: `if (d1 < d2) //progs.dat is
    closer to the gamedir`.
  - When one directory has both, FTEQW's is the game's own (QW-1.1): `qwprogs.dat` for QuakeWorld.
    `Q_InitProgs` takes `progs.dat` there, except in a deathmatch without `-game`, and the setting
    `pr_ssqc_progs` names another. The host is always told which game it plays, so it needs no such
    setting.
  - For Quake and QuakeWorld on any other engine it is the game's own (QW-1.1), and
    `progs.dat` when there is none.

  ENGT-6.1 reads the program that FTEQW loads for the install's game, and ENGT-6.5 the one that the
  engine named loads.
- **ENGT-6.7** These are no sign of an engine, because programs that id's engine plays have them, or
  because several engines read them: the builtins that a program declares or calls, a `csprogs.dat`
  and a `menu.dat`.
- **ENGT-6.8** The app offers a person these engines for a game folder, because the host has rules of
  each one's own: id's, vkQuake, FTEQW and QuakeWorld for Quake, and Hexen II's and FTEQW for Hexen
  II. It leaves out QuakeSpasm, Ironwail, DarkPlaces and KEX, which the host plays as id's engine.
