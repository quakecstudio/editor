# Porting from id's source

Read before porting any of id's code. The full process, with the worked example, is
[`docs/porting.md`](../../docs/porting.md); this is the checklist that must hold on every port.

The project is GPL-3.0-or-later ([ADR-0002](../../docs/adr/0002-license-model.md)), so id's
GPL source may be ported directly. A port is done when four things exist together.

1. **The Rust code**, whose file header is, in this order:

   ```rust
   // SPDX-License-Identifier: GPL-3.0-or-later
   // Copyright (C) 1996-1997 Id Software, Inc.
   // Copyright (C) 2026 QuakeC Studio contributors
   //
   // Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_NewString
   ```

   One `Ported from <owner>/<repo>@<40-hex commit>: <path>, <Function>[, <Function>...]` line
   per upstream file, the commit from the upstream table in `docs/porting.md`, and that
   upstream's copyright line above ours. `cargo xtask licenses` enforces it (rules H1 to H5).
   `cargo xtask citations` checks that the file exists and defines each function.
   The item's rustdoc names id's function and says `Implements <SECTION>`.
2. **A spec section** in `docs/spec/`, written with the C open: the source with its commit,
   numbered statements covering the edge cases and any undefined behaviour, named constants
   with citations, and test vectors.
3. **Tests that cite the statements**, one or more per statement, each preceded by
   `// spec <ID>: <paraphrase>`.
4. **A differential result** showing the port and id's code agree: the oracle suite
   ([#35](https://github.com/quakecstudio/editor/issues/35)), or before it exists a recorded
   local run (the command, the inputs and the result) in the PR and the spec's test vectors.

Rules that are easy to miss:

- **Never write an upstream name, file or quotation from memory.** Run `cargo xtask citations`: it
  fetches every pinned source and prints the folder. Find the function there with `rg`, read it, and
  copy its name and the file it is defined in. In December 2026 fourteen names in this repository
  were found to exist in no pinned source, though each one looked right.

- Port only from an upstream and commit listed in `docs/porting.md`. A source whose license is
  compatible with GPL-3.0-or-later may always be read and ported (Justin, 2026-11-29): adding it
  is a row there, with its license read from its own files, its commit and its copyright lines,
  and needs no decision or ADR; never write an issue that waits on one. `Quake-Tools/qutils/`
  (the map tools) is portable since ADR-0029 ruled it GPL with no version stated; a port keeps
  `Copyright (C) 1996-1997 Id Software, Inc.` as the `qcc/` ports do.
- FTEQCC (`fte-team/fteqw`, `engine/qclib/`) is portable under ADR-0017's clean-port policy:
  port its behaviour, not its structure; cite its functions as the authority; write the Rust
  fresh in our lexer, preprocessor, CST and semantic model, with no globals, no transliterated
  control flow and CONV-17 throughout; one implementation with dialect profiles; the oracle
  differentials stay as the proof. Its copyright line is `Copyright (c) 2004-2025 FTE's team
  and its contributors`.
  FTEQW's virtual machine (the rest of `engine/qclib/`) and what `engine/server/pr_cmds.c` does
  for its opcodes are portable the same way. An opcode of `execloop.h` is cited as `pr_exec.c`'s
  `PR_ExecuteCode16` and `PR_ExecuteCode32`, which include it. A port of `pr_cmds.c` keeps id's
  line above FTE's.
- FTEQW's model converter (`fte-team/fteqw`, `iqm/`) is portable for model import under the
  same policy (ADR-0030). It is Lee Salzman's IQM exporter under the MIT license with FTE's
  changes: a port keeps `Copyright (c) 2010-2016 Lee Salzman` and FTE's line above ours, and
  the MIT notice stays in `crates/qs-mdl/LICENSE-iqm.txt`.
- QuakeSpasm (`sezero/quakespasm`), Ironwail (`andrei-drexler/ironwail`) and vkQuake
  (`Novum/vkQuake`) are portable for the preview host under the same policy (ADR-0018), but
  only files whose own header grants GPL "version 2 ... or (at your option) any later
  version"; never their bundled third-party code. A port keeps every `Copyright` line of the
  upstream file's header, in its order, above ours. id's engine stays the oracle (ADR-0005):
  none of the three is built or run in CI.
- uHexen2 (`sezero/uhexen2`), Hexen II's engine, is portable for the Hexen II game definition
  (L-91) under the same policy: only files whose own header grants GPL "version 2 ... or (at
  your option) any later version". A port keeps every `Copyright` line of the upstream file's
  header, in its order (id's line, then Raven Software's), above ours. uHexen2's own server is
  the Hexen II oracle.
- Zed (`zed-industries/zed`) is portable for the IDE layers (L5 to L7 and `apps/`) under the
  same policy (ADR-0021), but only crates whose `Cargo.toml` says
  `license = "GPL-3.0-or-later"`; never `gpui` or its other Apache-2.0 crates. Its files have no
  header, so a port keeps `Copyright 2022 - 2025 Zed Industries, Inc.` above ours. Port the
  behaviour into egui and our commands, not its entities, actions or settings; tests cite the
  Zed setting or function they pin.
- ericw-tools (`ericwa/ericw-tools`) is portable under the same policy: its `qbsp/` for
  `qs-map-bsp`'s extended dialect (ADR-0023), its `vis/` and `light/` for `qs-map-vis` and
  `qs-map-light` (ADR-0025). A port keeps every `Copyright` line of the upstream file's header;
  `vis/flow.cc` and `vis/vis.cc` have none, so a port of them keeps `vis/main.cc`'s id line. The
  id dialect and id-exact output stay proved against id's tools.
- GMQCC (`graphitemaster/gmqcc`) is portable for the GMQCC dialect's code generation under the
  same policy. It is MIT: its files carry no header, so a port keeps `LICENSE`'s line,
  `Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller`, and the MIT notice stays
  in `crates/qc-codegen/LICENSE-gmqcc.txt`. Its oracle builds the pinned commit; its `tests/`
  programs are fetched by commit, never committed.
- Never commit id's C. Oracles fetch it by commit and checksum.
- Keep the behaviour, not the C: no globals (they become an explicit context), errors as
  `Err` values, every wrap, truncation and float comparison written out with the `#[expect]`
  reason citing the spec statement. The no-panic lints apply in full.
- Name the Rust function after id's in snake case: `ED_NewString` becomes `ed_new_string`.
- A deliberate divergence from id's behaviour is a spec statement with its reason, and the
  differential suite lists it as expected.
- The PR body lists `Spec:` IDs and the upstream commit, and ticks the porting checklist in
  `docs/porting.md`.
