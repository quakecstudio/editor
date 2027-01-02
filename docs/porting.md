# Porting from id's source

QuakeC Studio is GPL-3.0-or-later ([ADR-0002](adr/0002-license-model.md)), so we port id's
formats, VM and tools to Rust directly, with the C open beside us. A port is done when four
things exist together:

1. the Rust code, with id's copyright line and a citation of the file, function and commit;
2. a section in [`docs/spec/`](spec/README.md) that states the behaviour as numbered,
   testable statements;
3. tests that cite those statements;
4. a differential test showing the port and id's code agree.

The [worked example](#worked-example) at the end does all four for one function.
Requirements: LIC-2 and PM-3 in [`plan/requirements.yaml`](../plan/requirements.yaml).

## Upstreams

Port only from a pinned commit of an upstream listed here. The commit is the one the oracles
build ([#35](https://github.com/quakecstudio/editor/issues/35)); the copyright line is the one
a ported file must keep. A repository with a row for each of two of its directories, named
in backticks with a `/` at their end, is cited by the row whose directory holds the file, and by none for a file outside them. A row
whose last cell starts "Each of" has every one of its lines kept; of any other row's, at least
one.

| Upstream | Commit | License | Copyright line to keep |
| --- | --- | --- | --- |
| [`id-Software/Quake`](https://github.com/id-Software/Quake) | `bf4ac424ce754894ac8f1dae6a3981954bc9852d` | GPL-2.0-or-later (file headers) | `Copyright (C) 1996-1997 Id Software, Inc.` |
| [`id-Software/Quake-Tools`](https://github.com/id-Software/Quake-Tools), `qcc/` and `qutils/` (qbsp, vis, light and the other map tools) | `c0d1b91c74eb654365ac7755bc837e497caaca73` | `qcc/`: GPL-2.0-or-later (file headers). `qutils/`: GPL with no version stated, so any version, GPL-3.0-or-later among them ([ADR-0029](adr/0029-license-review.md)): its files carry no notice, `qutils/COPYING` is the GPL-2.0 text, whose section 9 lets a program that "does not specify a version number" be used under "any version ever published", and id's commit releases them "to be GPL" | `Copyright (C) 1996-1997 Id Software, Inc.` |
| [`fte-team/fteqw`](https://github.com/fte-team/fteqw), `engine/qclib/` ([ADR-0017](adr/0017-port-fteqcc.md)) | `f937b9d88f71fc4429db5fe56c6a98d922711b2e` | GPL-2.0-or-later as [ADR-0029](adr/0029-license-review.md) reads it: `README.md` "FTEQW is supplied to you under the terms of the same license as the original Quake sources, the GNU General Public License Version 2.", `engine/qclib/LICENSE` the GPL-2.0 text; the `qcc_*.c` files carry no notice, so a ported file keeps the README's line | `Copyright (c) 2004-2025 FTE's team and its contributors` |
| [`fte-team/fteqw`](https://github.com/fte-team/fteqw), `engine/server/`, what its server does for the virtual machine ([ADR-0017](adr/0017-port-fteqcc.md)) | `f937b9d88f71fc4429db5fe56c6a98d922711b2e` | GPL-2.0-or-later (`pr_cmds.c`'s header, which has id's line; FTE's changes carry no notice, as in `engine/qclib/`) | Each of `Copyright (C) 1996-1997 Id Software, Inc.` and `Copyright (c) 2004-2025 FTE's team and its contributors` |
| [`fte-team/fteqw`](https://github.com/fte-team/fteqw), `engine/common/` and `engine/client/`, how it finds and starts a game ([ADR-0017](adr/0017-port-fteqcc.md)) | `f937b9d88f71fc4429db5fe56c6a98d922711b2e` | GPL-2.0-or-later: `common.c`, `cvar.c`, `cmd.c` and `cl_main.c` have id's header, "either version 2 of the License, or (at your option) any later version"; `fs.c`, `fs_pak.c` and `fs_zip.c` carry no notice, so a ported file keeps the README's line, as in `engine/qclib/` | Each of `Copyright (C) 1996-1997 Id Software, Inc.` and `Copyright (c) 2004-2025 FTE's team and its contributors` |
| [`fte-team/fteqw`](https://github.com/fte-team/fteqw), `engine/gl/`, what it reads of a map's faces ([ADR-0017](adr/0017-port-fteqcc.md)) | `f937b9d88f71fc4429db5fe56c6a98d922711b2e` | GPL-2.0-or-later: `gl_model.c` has id's header, "either version 2 of the License, or (at your option) any later version"; `gl_shader.c` says the same, with the line `Copyright (C) 2002-2003 Victor Luchits`, which a port of it keeps too | Each of `Copyright (C) 1996-1997 Id Software, Inc.` and `Copyright (c) 2004-2025 FTE's team and its contributors` |
| [`fte-team/fteqw`](https://github.com/fte-team/fteqw), `iqm/`, its model converter, for model import ([ADR-0030](adr/0030-fteqw-iqm-porting-upstream.md)) | `f937b9d88f71fc4429db5fe56c6a98d922711b2e` | MIT: `iqm/LICENSE` is the MIT text, "Copyright (c) 2010-2016 Lee Salzman", kept as `crates/qs-mdl/LICENSE-iqm.txt`; `iqm/README.txt` "FTE's fork of Lee Salzman's commandline IQM exporter", and FTE's changes, which carry no notice, are GPL-2.0-or-later as [ADR-0029](adr/0029-license-review.md) reads the rest of FTEQW | Each of `Copyright (c) 2010-2016 Lee Salzman` and `Copyright (c) 2004-2025 FTE's team and its contributors` |
| [`sezero/quakespasm`](https://github.com/sezero/quakespasm), for the preview host ([ADR-0018](adr/0018-quakespasm-lineage-porting-upstreams.md)) | `c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` | GPL-2.0-or-later: a file's own header must say "either version 2 of the License, or (at your option) any later version"; `LICENSE.txt` is the GPL-2.0 text | `Copyright (C) 1996-2001 Id Software, Inc.`, `Copyright (C) 2002-2009 John Fitzgibbons and others`, `Copyright (C) 2010-2014 QuakeSpasm developers`, `Copyright (C) 1999-2005 Id Software, Inc.` and `Copyright (C) 2010-2018 O.Sezer <sezero@users.sourceforge.net>` (`Quake/bgmusic.c`) |
| [`andrei-drexler/ironwail`](https://github.com/andrei-drexler/ironwail), for the preview host ([ADR-0018](adr/0018-quakespasm-lineage-porting-upstreams.md)) | `08d578136ff43d7d1ef38e636dfbfd3e844be7cd` | GPL-2.0-or-later: a file's own header must say "either version 2 of the License, or (at your option) any later version"; `LICENSE.txt` is the GPL-2.0 text | `Copyright (C) 1996-2001 Id Software, Inc.`, `Copyright (C) 2002-2009 John Fitzgibbons and others`, `Copyright (C) 2010-2014 QuakeSpasm developers`, `Copyright (C) 2016 Spike`, `Copyright (C) 2022 A. Drexler` |
| [`Novum/vkQuake`](https://github.com/Novum/vkQuake), for the preview host ([ADR-0018](adr/0018-quakespasm-lineage-porting-upstreams.md)) | `27789d7333a46674474d871137bb71e056719628` | GPL-2.0-or-later: a file's own header must say "either version 2 of the License, or (at your option) any later version"; `LICENSE.txt` is the GPL-2.0 text | `Copyright (C) 1996-2001 Id Software, Inc.`, `Copyright (C) 2002-2009 John Fitzgibbons and others`, `Copyright (C) 2010-2014 QuakeSpasm developers`, `Copyright (C) 2016 Spike`, `Copyright (C) 2016 Axel Gneiting`, `Copyright (C) 1996-1997 Id Software, Inc.` |
| [`zed-industries/zed`](https://github.com/zed-industries/zed), for the IDE, its GPL-3.0-or-later crates only ([ADR-0021](adr/0021-zed-porting-upstream.md)) | `4a6121bb0f10c6e8037b741b7dc0a4cd639ae289` | GPL-3.0-or-later: a crate's `Cargo.toml` must say `license = "GPL-3.0-or-later"`; its Apache-2.0 crates (`gpui` among them) and crates with no stated licence are not portable; `LICENSE-GPL` is the GPL-3.0 text. Its source files carry no header, so a port keeps the line of `LICENSE-APACHE` | `Copyright 2022 - 2025 Zed Industries, Inc.` |
| [`ericwa/ericw-tools`](https://github.com/ericwa/ericw-tools), its `qbsp/` for `qs-map-bsp`'s extended dialect ([ADR-0023](adr/0023-ericw-tools-porting-upstream.md)), its `vis/` and `light/` for `qs-map-vis` and `qs-map-light` ([ADR-0025](adr/0025-ericw-tools-vis-and-light.md)) | `36eec1da2a194467e6baac2f444c2dd04b57d266` | GPL-2.0-or-later: each file's notice grants "either version 2 of the License, or (at your option) any later version", `COPYING` is the GPL-2.0 text; `vis/flow.cc` and `vis/vis.cc` carry no notice and are ported under `COPYING`, as FTEQW's files are (ADR-0025); bundled third-party code and `common/qvec.cc`'s Silicon Graphics function are not portable | `Copyright (C) 1996-1997  Id Software, Inc.`, `Copyright (C) 1997       Greg Lewis`, `Copyright (C) 2016 Eric Wasylishen`, `Copyright (C) 2017 Eric Wasylishen` |
| [`sezero/uhexen2`](https://github.com/sezero/uhexen2), Hammer of Thyrion, Hexen II's engine, for the Hexen II game definition (L-91) | `cdf6788628638b30fc5be9f739df5e547b381a03` | GPL-2.0-or-later: a file's own header must say "either version 2 of the License, or (at your option) any later version", as `engine/h2shared/pr_edict.c` and `engine/h2shared/pr_cmds.c` do; `docs/COPYING` is the GPL-2.0 text. A file whose header has no such grant (`common/strlcpy.c`, `engine/h2shared/snd_wave.h` and others) is not ported | `Copyright (C) 1996-1997  Id Software, Inc.`, `Copyright (C) 1997-1998  Raven Software Corp.`, `Copyright (C) 2005-2012  O.Sezer <sezero@users.sourceforge.net>`, and `engine/h2shared/snd_dma.c`'s `Copyright (C) 1996-2001  Id Software, Inc.` and `Copyright (C) 2010-2011  O. Sezer <sezero@users.sourceforge.net>` |
| [`id-Software/Quake-III-Arena`](https://github.com/id-Software/Quake-III-Arena), `code/botlib/`, `code/bspc/` and `code/game/`, for the navigation of bots and players ([ADR-0036](adr/0036-one-navigation-system.md)) | `dbe4ddb10315479fc00086f08e25d968b4b43c49` | GPL-2.0-or-later: a file's own header must say "either version 2 of the License, or (at your option) any later version", as `code/botlib/be_aas_move.c` does | `Copyright (C) 1999-2005 Id Software, Inc.` |
| [`graphitemaster/gmqcc`](https://github.com/graphitemaster/gmqcc), for the GMQCC dialect's code generation and its `tests/` corpus (L-90) | `888ad563c7ff825ef049105adc9142e46a7cfb83` | MIT: `LICENSE` is the MIT text, "Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler Wolfgang Bumiller", granting the rights "to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies" on the condition that "The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software"; kept as `crates/qc-codegen/LICENSE-gmqcc.txt`, `crates/qc-preproc/LICENSE-gmqcc.txt` and `crates/qc-sema/LICENSE-gmqcc.txt`. Its source files carry no notice, so a port keeps `LICENSE`'s line | `Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller` |

The QuakeSpasm lineage's files carry different sets of copyright lines, so their rows list the lines
most of them carry. A file ported from one of them keeps every `Copyright` line of the header of
each upstream file it ports, in that file's order, including lines the row does not list (`Copyright
(C) 2007-2008 Kristian Duske`, ...). Rule H4 checks that at least one of the row's lines is there
and that the header's first `Copyright` line is one of them. Review checks the rest against the
cited file. An upstream file whose first `Copyright` line is not in the row (vkQuake's files that
carry only `Copyright (C) 2023 Axel Gneiting`, say) needs that line added to the row before it is
ported. Bundled third-party files (`lodepng.c`, `miniz.c`, `strlcpy.c`, ...) and files with no
notice are not portable.

A source whose license is compatible with GPL-3.0-or-later may always be read and ported (Justin
Plock's rule of 2026-11-29): it needs no decision and no ADR of its own. Adding an upstream
(uHexen2, ...) is a PR that adds a row here after reading its license from its own files and
checking that it allows use under GPL-3.0-or-later. The row records the commit and the copyright
lines its
files carry. The port then follows the clean-port policy of ADR-0017. An ADR is for a license that
needs a ruling, as ADR-0029 gave `qutils/`. The upstreams below were each added by a decision,
before that rule. FTEQW was added by Justin Plock's decision of 2026-10-20 (ADR-0017); the licence
compliance review (P4-22) confirms how its version 2 terms combine with ours. QuakeSpasm, Ironwail
and vkQuake were added by his decision of the same day (ADR-0018), as porting sources for the
preview host; id's engine stays its oracle ([ADR-0005](adr/0005-default-preview-target.md)), and
none of the three is built or run in CI. Zed was added by his decision of 2026-11-06 (ADR-0021), as
a porting source for the IDE layers (L5 to L7 and `apps/`) under the same clean-port policy. It has
no oracle. So a port from it is proved by tests that cite the Zed setting, function or test they
pin. ericw-tools was added by his decision of 2026-11-13 (ADR-0023), as the porting source for
`qs-map-bsp`'s extended dialect under the same clean-port policy; its qbsp stays the extended
dialect's oracle in the map compiler differential, and the id dialect stays id's. His decision of
2026-11-14 (ADR-0025) added its `vis/` and `light/` for `qs-map-vis` and `qs-map-light`, whose
output stays proved against id's vis and light.

### Porting FTEQCC and the QuakeSpasm lineage: behaviour, not structure

FTEQCC is ported under a clean-port policy ([ADR-0017](adr/0017-port-fteqcc.md)), so the
FTEQCC dialect stays one supportable implementation, not an amalgamation of two compilers:

- port FTEQCC's behaviour, not its structure;
- its source is the authority, read and cited function by function (`QCC_PR_CheckCompConst`,
  `QCC_PR_ExpandPreProcessorMacro`, ...), in the `Ported from` header and the rustdoc;
- the Rust is written fresh inside the existing lexer, preprocessor, CST and semantic model;
- no globals and no transliterated control flow, and [CONV-17](conventions.md) throughout;
- one implementation with dialect profiles, never a parallel compiler;
- the oracle differentials (`cargo xtask oracles`) stay as the proof.

FTEQW's virtual machine, the rest of `engine/qclib/`, is ported the same way for the preview host
([`spec/fte-vm.md`](spec/fte-vm.md)). Its opcodes are in `execloop.h`, which `pr_exec.c` includes as
the body of `PR_ExecuteCode16` and `PR_ExecuteCode32`. So a port of an opcode cites those two
functions. `cargo xtask oracles fte` runs FTEQW's own machine as the proof.

QuakeSpasm, Ironwail and vkQuake are ported under the same policy
([ADR-0018](adr/0018-quakespasm-lineage-porting-upstreams.md)): their behaviour, cited function by
function, written fresh inside the preview host's own design. id's code stays the first source. A
port from them is for behaviour id's engine lacks (the rerelease's engine support) or an improvement
L-13 adopts. Each place the host departs from id's engine is a spec statement with its reason and an
expected difference in the engine differential against id's engine.

## Sources read, never ported

The specifications and the code also cite these sources. Nothing is ported from them.
`cargo xtask citations` checks what is cited of them, as it does for the upstreams above.

| Source | Commit | Read for |
| --- | --- | --- |
| [`DarkPlacesEngine/darkplaces`](https://github.com/DarkPlacesEngine/darkplaces) | `5d80f03e26871b273da103f3b750820a3718c01a` | The engine-target database ([ADR-0014](adr/0014-engine-fact-sources.md)) |
| [`Shpoike/Quakespasm`](https://github.com/Shpoike/Quakespasm) | `4c0c55f7830715cf8670f586c7be01ebce262d23` | QSS: the files a mod may hold |
| [`TrenchBroom/TrenchBroom`](https://github.com/TrenchBroom/TrenchBroom) | `8f329f11e65e3d21b355a42bcae199cb3e4e0812` | The map editor's behaviour and keys |
| [`videogamepreservation/hexen2`](https://github.com/videogamepreservation/hexen2) | `eac5fd50832ce2509226761b3b1a387c468e7a50` | Raven's own Hexen II, where uHexen2 differs from it |
| [`id-Software/quake-rerelease-qc`](https://github.com/id-Software/quake-rerelease-qc) | `634eefab09a77eb7b5f5ca7078ba3d8784a91142` | The rerelease's QuakeC |
| [`graphitemaster/gmqcc`](https://github.com/graphitemaster/gmqcc) | `b2a319efb41069b9a250e76991dbe505ff8d030d` | GMQCC's command line, at the later commit `docs/spec/project-file.md` cites |

## Which source is authoritative

| Layer | Behaviour | Authoritative source |
| --- | --- | --- |
| L0 formats | progs.dat header, statements, defs, functions, strings | `WinQuake/pr_comp.h`, `progs.h`, `pr_edict.c` (`PR_LoadProgs`) |
| L0 formats | PAK | `WinQuake/common.c` (`COM_LoadPackFile`) |
| L0 formats | WAD2 | `WinQuake/wad.c`, `wad.h` |
| L0 formats | BSP29, MDL | `WinQuake/bspfile.h`, `modelgen.h`, `model.c` (`Mod_LoadBrushModel`, `Mod_LoadAliasModel`); for BSPs, `model.c` and `gl_model.c` are authoritative for the WinQuake and GLQuake loader modes |
| L0 formats | BSP loading by default | QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, `Quake/gl_model.c`) as `docs/spec/bsp.md` BSP-20 describes it, read for description and not ported ([ADR-0012](adr/0012-bsp-loader-default.md)) |
| L0 formats | .lno, BSP2, .map | No portable id source: `.lno` and BSP2 come from FTEQCC, GMQCC and ericw-tools once registered above; `.map` from `qutils/QBSP/MAP.C` (ADR-0029) |
| L1 VM | Opcodes, calls, local stack, runaway guard | `WinQuake/pr_exec.c` |
| L1 VM | Edicts, fields, system globals, entity lump parsing | `WinQuake/pr_edict.c`, `progdefs.h`, `progs.h` |
| L1 VM | Builtins | `WinQuake/pr_cmds.c` |
| L2 syntax | Lexer, `$frame` and other `$` commands, `progs.src` | `Quake-Tools/qcc/pr_lex.c`, `qcc.c` |
| L2, L3 | The FTEQCC dialect: lexer, preprocessor, parser, semantics | `fte-team/fteqw` `engine/qclib/qcc_pr_lex.c`, `qcc_pr_comp.c`, `qcc_cmdlib.c` ([ADR-0017](adr/0017-port-fteqcc.md)) |
| L0 formats | Model import: md5mesh and md5anim, smd and fbx meshes to an alias model | `fte-team/fteqw` `iqm/iqm.cpp` ([ADR-0030](adr/0030-fteqw-iqm-porting-upstream.md)) |
| L3 semantics | Types, definitions, scopes, type checking | `Quake-Tools/qcc/pr_comp.c`, `qcc.h` |
| L4 compiler | Code generation, progs.dat output, `progdefs.h` CRC | `Quake-Tools/qcc/pr_comp.c`, `qcc.c` |
| L5 to L7 | Commands, agent, UI | No id source; nothing to port |

When sources disagree:

- **The engine wins over the compiler** for what a progs.dat means (L0, L1): the game is what
  players run. The compiler's view governs only what our compiler emits (L4).
- **WinQuake wins over QuakeWorld** (`QW/`). A spec that follows QuakeWorld says so in its
  statement.
- **The pinned commit wins over memory, forums and other ports.** QuakeSpasm and others are
  useful for understanding, but a spec statement cites id's code unless the behaviour has no
  id source (then it cites the registered upstream it follows). The FTEQCC dialect has no id
  source: FTEQW's `engine/qclib` at its pinned commit is its authority.

For the preview host, where id's engine and the QuakeSpasm lineage differ
([ADR-0026](adr/0026-preview-host-later-engine-improvements.md)):

- **The server simulation is id's** (`qs-sim`), so the engine oracle's frame-by-frame differential
  holds (ENG-15). A later engine's simulation fix is not taken.
- **A client-side defect id has** (drawing, sound, input, the 2D layer) is fixed as the later
  engine fixes it, by default, with id's behaviour behind an option.
- **Limits and formats** are the later engines' by default, id's behind an option.
- **The frame rate** is decoupled from the server's, as vkQuake and Ironwail do.
- **Rendering** has the later engines' look by default and GLQuake's as the other look.
- **Performance** changes are taken wherever the output is the same, each with a measurement.

## File headers

Every source file starts with the SPDX line ([`conventions.md`](conventions.md#source-file-headers)).
A file containing ported code has this header, in this order:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_NewString
```

- One `Ported from` line per upstream file:
  `Ported from <owner>/<repo>@<40-hex commit>: <path>, <Function>[, <Function>...]`.
  A file ported from several id files has several lines.
- The upstream's copyright lines, copied from the upstream file and listed in the upstream
  table, come right after the SPDX line and above ours. A file ported from two upstreams, such as an ADR-0017 port that also
  follows id's code, keeps both lines, in the order of its `Ported from` lines:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_lex.c, PR_LexString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_LexString
```

- A file ported from QuakeSpasm, Ironwail or vkQuake keeps every `Copyright` line of the
  upstream file's own header, in that file's order, whether or not the table lists it. A port
  of a function from QuakeSpasm's `Quake/world.c`, whose header has four lines:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/world.c, SV_LinkEdict
```

- The item that holds the port also names id's function in its rustdoc and links its spec
  section (`Implements EXAMPLE-1`).

### The rule `cargo xtask licenses` enforces

[#2](https://github.com/quakecstudio/editor/issues/2) (P0-02) implements this rule. It applies
to every file the SPDX scan covers; Markdown is exempt because a spec cites id's code without
porting it. The **header** is the leading block of comment lines (`//`, `#`, or one `/* */`
block for C), ending at the first line that is blank or not a comment.

1. **H1.** A file whose header contains `ported from` (any case), `id software` (any case) or
   `id-Software/` is a ported file.
2. **H2.** Every header line containing `ported from` (any case) matches
   `^(//|#|\s*\*)?\s*Ported from [\w.-]+/[\w.-]+@[0-9a-f]{40}: \S+, \w+(, \w+)*$`.
3. **H3.** A ported file has at least one line that passes H2.
4. **H4.** For each upstream named in an H2 line, the header contains one of that upstream's
   copyright lines from the table above (for `id-Software/*`, its only line, `Copyright (C)
   1996-1997 Id Software,
   Inc.`), compared with runs of spaces collapsed. Upstreams whose
   rows list the same lines (`id-Software/Quake` and `id-Software/Quake-Tools`) count once.
   - When every upstream named has a one-line row (id's, FTEQW's), those lines, each once, are
     the header's first `Copyright` lines, in the order the `Ported from` lines first name
     their upstreams, so every upstream's line is above ours.
   - When one has a row of several lines (the QuakeSpasm lineage), these hold:
     - The header's first `Copyright` line is one of the first-named upstream's.
     - Each later upstream's first line is found searching on from the earlier upstream's. So the
       upstreams come in the order their `Ported from` lines name them, and may share lines.
     - Other lines the upstream files carry may sit among them.
     - No line a named upstream's row lists is below ours, the line naming `QuakeC Studio
       contributors`.
5. **H5.** An upstream named in an H2 line must be in the table above.

The error names the file, the rule and what is missing. These headers are the fixtures for
the check's tests:

Passes: the three headers above.

Fails H4, ported from id but without id's copyright line:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_NewString
```

Fails H3, says it is based on id's code without a citation:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Based on id Software's pr_exec.c.
```

Fails H2, citation without the commit:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake: WinQuake/pr_exec.c, PR_ExecuteProgram
```

Fails H5, an upstream that is not registered:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from example/quake-port@0123456789abcdef0123456789abcdef01234567: src/vm.c, run
```

### The rule `cargo xtask citations` enforces

A name or a quotation written from memory looks as good as a true one. So this check fetches each
source of the two tables above at its commit and looks for what the repository cites. It reads the
comments of every Rust file, every Markdown file and `plan/`. It keeps the sources in the cache of
the test assets and prints where. Search them there before writing a citation.

1. **C1.** A `Ported from` line names a commit a table pins, a file of it, and functions which that
   file defines. A call of the function is no definition.
2. **C2.** Names in backticks beside a file in backticks are in that file:
   - After the file and a comma, as in "`pr_edict.c`, `ED_NewString`", the file defines the name.
   - Before "in" or "of" and the file, or in brackets after it, the file has the name.
3. **C3.** A name in backticks with an upstream's prefix (`SV_`, `PF_`, `QCC_PR_`, ...) is in some
   source. `Mod_Load*` stands for every name that starts so. The names the documents say FTEQCC does
   not have are listed in `xtask/src/citations.rs`.
4. **C4.** C in backticks that reads a member with `->` is in some source, statement by statement.
   - White space, braces and comments do not count.
   - `...` stands for what is left out.
   - A paraphrase is written as prose, with no backticks round it.
   - An example of FTEQCC's own pointers uses names of at most three letters.

5. **C5.** Every backtick has its pair, or what follows it in the paragraph would be read wrongly.
   A line of a wrapped formula does not start with `+ `, `- ` or `* `, which Markdown reads as an
   item of a list.

The check proves that a name exists, not that what is said of it is true. Reading the function
proves that.

## Writing the port

- **Name it after id's function**, in snake case: `ED_NewString` becomes `ed_new_string`.
  The rustdoc says which id function it is.
- **Keep the behaviour, not the C.** Idiomatic Rust is fine (iterators instead of pointer
  walks, slices instead of NUL-terminated strings) as long as every observable result is
  the same. Keep id's structure where it carries behaviour, such as the order checks run in.
- **No global state.** id's globals (`pr_globals`, `pr_strings`, `sv`) become parameters or
  fields of an explicit context.
- **Spell out C's arithmetic.** The no-panic lints in [`conventions.md`](conventions.md)
  force each wrap, saturate, truncate or checked conversion to be written; pick the one the
  C does on the reference platform and cite the spec statement in the `#[expect]` reason.
  Float comparisons stay exact.
- **Errors are values.** `Sys_Error`, `Host_Error` and `PR_RunError` become `Err` variants;
  the spec says which error each case raises.
- **Undefined behaviour in the C** (signed overflow, out-of-range float-to-int, reads past a
  buffer) gets a spec statement that fixes the answer, normally what the original x86 build
  did, and says why. The port implements the statement, not a guess.
- **Never commit id's C.** The oracles fetch it by commit and checksum. Only the Rust port,
  which is a derived work under the GPL, lives in the repo. id's comments may be carried over.

## Writing the spec

Each port has a section in `docs/spec/`, written with the C open, following
[`spec/README.md`](spec/README.md) and [`spec/_template.md`](spec/_template.md): a stable ID,
the source with its commit, numbered behaviour statements covering the edge cases, named
constants with citations, and test vectors. If the port behaves differently from id's code
on purpose, the difference is a statement with its reason, and the differential suite lists
it as an expected divergence.

## Differential tests

The unit tests pin each statement; the differential tests prove the port and id's code
agree. Together they must cover:

- **Every statement.** Each statement has a unit test that cites it, with vectors checked
  against id's code.
- **The same inputs through both.** id's function runs in the oracles
  ([#35](https://github.com/quakecstudio/editor/issues/35)) and the port runs in Rust on the same
  inputs. Results are compared byte for byte. For the VM the results are globals and edicts after
  every statement ([#37](https://github.com/quakecstudio/editor/issues/37), using the harness in
  [#51](https://github.com/quakecstudio/editor/issues/51)).
- **Edges.** Each named constant at, below and above its limit; empty and maximal input;
  malformed input; every undefined-behaviour statement.
- **Breadth.** The corpus (id 1.01 and rerelease QuakeC, public mods) and, for parsers and
  the VM, fuzz-generated input.
- **The bar** in [`testing.md`](testing.md) (TEST-6): zero divergences, and at least 90% of the
  oracle's statements or code paths exercised; for the id VM differential suite, zero
  divergences, with statement coverage measured and reported but not gated
  ([ADR-0013](adr/0013-differential-coverage-bar.md)).
- **Sensitivity.** A deliberately broken port fails the differential test. cargo-mutants on
  the port finds no surviving mutant that the differential test should catch.

The oracles are built by `cargo xtask oracles` ([`oracles/README.md`](../oracles/README.md)): id's
VM as a trace runner, with id's engine functions extracted unchanged from the pinned source where
the mock engine runs them, and id's qcc. A function the oracles do not compile yet is checked as the
earlier ports were:

- Build it from the pinned commit locally.
- Run it on the vectors.
- Record the command, the inputs and the result in the PR and the spec's test vectors section.
- Then add it to the oracles.

## Porting PR checklist

- [ ] Header follows [File headers](#file-headers); `cargo xtask licenses` passes.
- [ ] Every name and quotation was copied from the source; `cargo xtask citations` passes.
- [ ] The rustdoc names id's function and says which spec section it implements.
- [ ] The spec section exists, cites the file, function and commit, and every statement has
      a test that cites it.
- [ ] Differential result: the oracle suite, or for a function the oracles do not compile
      yet, the recorded local run.
- [ ] The PR body lists `Spec:` IDs and the upstream commit.

## Worked example

id's `ED_NewString` decodes the backslash escapes in string values from a map's entity lump
or a saved game.

| Piece | Where |
| --- | --- |
| id's function | `WinQuake/pr_edict.c`, `ED_NewString`, at [`bf4ac42`](https://github.com/id-Software/Quake/blob/bf4ac424ce754894ac8f1dae6a3981954bc9852d/WinQuake/pr_edict.c#L693-L717) |
| The port | [`crates/qc-edict/src/new_string.rs`](../crates/qc-edict/src/new_string.rs): header with id's copyright line and the `Ported from` citation; `ed_new_string` |
| The spec | [`docs/spec/example.md`](spec/example.md), section EXAMPLE-1, statements EXAMPLE-1.1 to EXAMPLE-1.7 |
| The tests | Unit tests in the same file, one per statement, each starting `// spec EXAMPLE-1.n` |

What porting it showed:

- The C's bounds check `i < l-1` never fails for a backslash, so a trailing backslash reads the
  terminating NUL as its escaped byte and still produces a backslash. The spec states this as
  EXAMPLE-1.4 instead of leaving it to the reader of the C.
- The C takes a NUL-terminated string; the port takes a byte slice, so EXAMPLE-1.1 pins that
  input ends at the first NUL.

Differential result, recorded on 2026-10-15 because the oracles do not exist yet: id's
`ED_NewString` was copied unchanged from the pinned commit (lines 693 to 717). It was built with the
system C compiler with `Hunk_Alloc` replaced by `calloc` (the engine's hunk is zeroed). It was run
on every input of up to six bytes drawn from `\`, `n`, `a`, 0xFF and NUL. All 19,531 outputs matched
`ed_new_string`. Removing the trailing-backslash case from the port produced 3,255 divergences and
failed two unit tests, and cargo-mutants caught all five mutants of the crate.

The crate is a workspace member, so `cargo xtask ci` builds and tests it once the workspace
([#1](https://github.com/quakecstudio/editor/issues/1)) and xtask
([#2](https://github.com/quakecstudio/editor/issues/2)) land.
