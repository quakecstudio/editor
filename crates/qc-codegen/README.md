# qc-codegen

The QuakeC compiler's code generator: a module the semantic model resolved, lowered to a
version 6 `progs.dat`, the progs id's `qcc` writes for the same program, byte for byte, but
where [`docs/spec/language.md`](../../docs/spec/language.md) QC-27 says otherwise (GOAL-2,
COMP-1).

The semantic model gives each function body a typed tree (`qc_sema::TypedBody`), and this
crate lowers it into its intermediate layer (`ir`, `lower/`,
[`docs/design/back-end.md`](../../docs/design/back-end.md)): the statements `qcc` or FTEQCC
emits for it, in order, emulations included, with operands that name values. It reads each
compiled file's declarations, the expansion `qc_sema::Db::analyze_module` read (QC-9.16), in
the order `qcc`'s parser meets them, as the semantic model gives them (`qc_sema::order`,
`Db::declarations`), and takes the definition each name is from the model (QC-12); it reads no
syntax (ADR-0032). It builds what `qcc` builds, in
the same order: the definition list and the global area, each definition placed when first met
(QC-21), literals shared by value (QC-20), each body written from the layer by the passes its
dialect's profile chooses (`back_end.rs`: allocation by creation order, QC-21.5, or FTEQCC's
overlapping temporaries, FTE-21.8, and the layout of locals and temporaries, QC-21.4 or
FTE-21.9), the functions in the order their definitions
end (QC-25.2) and the string table (QC-25.4); then `progdefs.h`, whose CRC the header carries,
and the progs tables (QC-25). The type rules of expressions and their errors are the semantic
model's (QC-16 to QC-19, QCD-4). The precache lists `qcc -copy` reads are kept beside the
progs (QC-26).

- **Layer:** L4 bridges. It depends on `qc-sema` (L3), `qc-preproc` (L2) for the compiler
  flags, and `qc-progs`, `qc-lno`, `qc-types`, `qc-diag`, `qs-bytes` and `qs-vfs` (L0).
- **Spec sections:** QC-13 to QC-22, QC-25, QC-26 and the code-generation divergences of QC-27
  (QC-27.11 to QC-27.13, QC-27.17 to QC-27.19) of
  [`language.md`](../../docs/spec/language.md); QCD-4.2 to QCD-4.7 of
  [`language-diagnostics.md`](../../docs/spec/language-diagnostics.md); under the FTEQCC
  profile the rerelease subset of
  [`dialect-fteqcc-rerelease.md`](../../docs/spec/dialect-fteqcc-rerelease.md) (FTE-2, FTE-3,
  FTE-5, FTE-8, FTE-9, FTE-13 to FTE-15, FTE-17, FTE-19 and FTE-22) on the vanilla opcodes;
  a `#merge`'s tables and the zip of `#datafile`s FTEQCC writes after the progs, FTEF-14.93 to
  FTEF-14.95 of [`dialect-fteqcc.md`](../../docs/spec/dialect-fteqcc.md) (`program/merge.rs`,
  `embed.rs`); reacc's definitions and function records, FTEF-35.4, FTEF-35.5 and FTEF-35.7
  (`compile/reacc.rs`); and the CRC `#forcecrc` and `CodeSys` force, FTEF-12.5 and FTEF-35.3.
  Under the GMQCC profile, the code GMQCC writes where it differs from FTEQCC's, of
  [`dialect-gmqcc.md`](../../docs/spec/dialect-gmqcc.md): GMQ-13, GMQ-15, GMQ-16, GMQ-19,
  GMQ-22, GMQ-23 and GMQ-25 to GMQ-28, the values of GMQ-31's enums, and GMQ-33's
  intrinsics, folded or made as functions from the files the semantic model writes.
- **Ported from:** id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`,
  `qcc/pr_comp.c` (`PR_CompileFile`, `PR_ParseDefs`, `PR_ParseImmediateStatements`,
  `PR_ParseState`, `PR_ParseStatement`, `PR_Expression`, `PR_Term`, `PR_ParseValue`,
  `PR_ParseFunctionCall`, `PR_ParseImmediate`, `PR_GetDef`'s allocation, `PR_Statement`,
  `pr_opcodes`, `PrecacheSound`, `PrecacheModel`, `PrecacheFile`) and `qcc/qcc.c` (`InitData`,
  `PR_BeginCompilation`, `CopyString`, `PR_WriteProgdefs`, `WriteData`), function by function
  as [`docs/spec/inventory-l4.md`](../../docs/spec/inventory-l4.md) lists; and
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, `engine/qclib/qcc_pr_comp.c`
  (`QCC_LoadFromArray`, `QCC_PR_ParseRefArrayPointer`, `QCC_PR_EmitArrayGetFunction`,
  `QCC_PR_ArrayRecurseDivideRegular`), behaviour only, under ADR-0017; and
  graphitemaster/gmqcc@`888ad563c7ff825ef049105adc9142e46a7cfb83`, behaviour only, under
  ADR-0017, its MIT notice kept in [`LICENSE-gmqcc.txt`](LICENSE-gmqcc.txt).
- **Shipped:** yes.

## Input

A module of a `qc_sema::Db` with no errors: its `ModuleIndex`, each function's `TypedBody`,
each compiled file's declarations in compilation order (`qc_sema::order::FileOrder`), and the
dialect it compiles under, which chooses the lowering (`lower/vanilla.rs`, or `lower/fteqcc.rs`
for FTEQCC and GMQCC) and the passes (`back_end.rs`).

## Output

- The progs (`qc_progs::ProgsFile`), its `.lno` line map, `progdefs.h` and its CRC, and the
  precache lists, in `Compiled`.
- The one diagnostic only code generation raises: E0512, a progs that does not fit its format
  (too many globals, fields, functions or statements, QCD-6.12). Every other diagnostic is the
  semantic model's.
- `ir`, the intermediate layer each body is lowered to, which `qc-entities` reads.

## Public shape

- `compile_module(db, input, name_of)`: compiles a module of a `qc_sema::Db` under its
  dialect, vanilla, FTEQCC or GMQCC, each file named in the progs as `name_of` says (the name `progs.src` lists it by,
  QC-27.17); a preprocessor, parser, semantic or compiler error stops it, with every
  diagnostic at a span of its source file.
- `Compiled`: the `qc_progs::ProgsFile`, the text of `progdefs.h`, its CRC, the precache lists,
  the `.lno` line map (`qc_lno::LnoFile`, QC-27.19) and the warnings. `qc_progs::write` writes
  the progs and `LnoFile::write` the line map.
- `Code::of(index, dialect)`: every function's body lowered to `ir`, for reading, as
  `qc-entities` does. A body with an error keeps the statements it can lower: one that cannot
  be lowered, as one naming an unknown name, is left out with what it made, as the semantic
  model checks on at the next statement (FTEF-23.6; FTEQCC itself stops the function).
- `CompileError`: the diagnostics, or an `Internal` construct the semantic model should have
  refused or the compiler does not lower; `Internal::uncompiled` names a construct it does not
  compile yet, which the build reports as such.

## What it is not, yet

Under FTEQCC it writes the bodies the semantic model follows, on the vanilla opcodes (FTE-1.1):
every body of the rerelease codebases, the corpus mods that compile and the generated programs.
FTE's extended opcodes and the rest of FTEQCC are not lowered: among them a read through a
pointer, a compound assignment to an element its setter stores, a builtin local, and casts
that convert between basic types.
`cargo xtask codegen-corpus <dir>...` compiles codebases under the profile each declares, and
`cargo xtask oracles gmqcc` runs GMQCC's own test programs compiled by GMQCC and by this crate.

## Tests

- The unit tests in `src/tests/` cite the statement each pins (`// spec <ID>`), a module per
  spec section under a directory per spec file; their expected
  statements were read from id's `qcc` built by `cargo xtask oracles build` (`qcc -asm`). The
  property tests in `src/tests/api.rs` put token soup through the compiler: every program the
  semantic model accepts is lowered.
- `cargo xtask oracles id101 <dir>` compiles id's QuakeC 1.01 with this crate: the progs.dat is
  id's `qcc`'s, byte for byte (410,616 bytes), and the scenarios the VM oracle runs on it leave
  the records `qcc`'s does.
- `cargo xtask compiler-diff` (P2-09, `docs/spec/differential.md` DIFF-12) compiles id 1.01
  with id's `qcc` and with this crate, and calls every function of
  each progs in `qc-vm` from the differential scenarios' worlds: no divergence, and at least
  90% of `qcc`'s statements executed. `--full` also compiles the rerelease with the pinned
  FTEQCC and with this crate in the FTEQCC dialect, held to the same bar (DIFF-12.30, DIFF-12.11);
  the mission packs and CTF are compared when named, until they pass (P2-150).
- `cargo xtask oracles codegen` compiles the hand-written programs of
  `xtask/src/oracles/codegen/cases.rs` and 300 generated ones with both compilers: the two
  progs must be the same bytes, or both refused with `qcc`'s message among ours, but for the
  five that QC-27 says diverge. The outcomes are recorded in
  `xtask/fixtures/oracles/codegen-outcomes.json`, so `cargo test -p xtask` checks this crate
  against them on every host.
