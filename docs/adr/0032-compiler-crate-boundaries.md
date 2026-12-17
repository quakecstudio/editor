# ADR-0032: Generate code in qc-codegen from a typed tree qc-sema gives it

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** Justin Plock, 2026-12-06, choosing "Two crates" of three options
- **Issue:** [#1224](https://github.com/quakecstudio/editor/issues/1224) to [#1228](https://github.com/quakecstudio/editor/issues/1228) (L-108 to L-112)
- **Requirements:** GOAL-2, ARCH-1

## Question

Which crate generates the program's statements, and what does each compiler crate take and
give?

## Context

From outside, the compiler's crates have no stated input and output. `qc-sema` checks QuakeC and
generates every statement of the program as it checks it: `check/` is 21,489 lines with 265
places that emit, and its `Value` carries eight optional fields saying where a value lives in the
emitted code. `qc-codegen` depends on `qc-syntax` and `qc-lexer` and walks each file's
declarations itself (`compile.rs`). Justin, 2026-12-06: each crate should have "a defined
boundary of its input and its output", and how the output is reached is ours to choose.

The intermediate layer stays: ADR-0020 rejected porting FTEQCC's temporary allocator, so
temporaries are allocated from the lifetimes the layer makes explicit. The question is only where
the layer and its lowering live. `docs/design/back-end.md` put them in L3 (Justin, 2026-11-03)
"because the semantic model's warnings depend on the emitted code"; on 2026-11-18 a proposal to
move them to `qc-codegen` was withdrawn for that reason. The diagnostics only code generation
raises are E0321, E0345, W0235 to W0238 and the messages that name a temporary `temp_N`, of 199
diagnostic sites in `check/`. Besides `qc-codegen`, one crate reads the generated code:
`qc-entities` (L3), whose only dependent is `qs-workbench` (L5).

`TypedBody` today keeps each expression's type and opcode by its span, and the generated
statements; it holds no tree. The checker reads 39 kinds of syntax node.

## Options

| Option | Consequences |
| --- | --- |
| A. Two crates | `qc-sema` gives a typed tree and the semantic diagnostics and generates nothing; `qc-codegen` lowers the tree to the intermediate layer, allocates, lays out and writes, and raises the emission diagnostics. The IDE shows those after the compile it runs on save, as rust-analyzer shows `cargo check`'s. `qc-entities` moves to L4. |
| B. Three crates | A new L3 crate between them holds the lowering and the intermediate layer, so the emission diagnostics stay live as you type. One more crate and boundary; kept the 2026-11-03 decision. Not chosen: the extra boundary buys only seven diagnostics shown before a save. |
| C. One crate, split inside | Checking and lowering become separate modules of `qc-sema`, as `back-end.md` planned. Least work, but the boundary stays invisible from outside `qc-sema`, which is what was asked to change. Not chosen. |

## Decision

Option A. `qc-sema` takes the source, the project and the dialect, and gives the typed model:

- a typed tree of every function body, in which each statement and expression has its type, the
  definition a name resolves to, its conversion, its constant value and the opcode
  `QCC_PR_ChooseOpcode` picks;
- the module's declarations in compilation order;
- the semantic diagnostics.

It generates no code. `qc-codegen` takes that model and gives `progs.dat`, its `.lno` and the
diagnostics only code generation raises; it owns the lowering, the intermediate layer, allocation,
layout and writing, and reads no syntax. This replaces the "Where `Ir` lives" entry of
`docs/design/back-end.md`: the emission diagnostics now come from the compile, so the semantic model
needs no model of emitted code, and the duplication editor#685 removed does not return.

## Consequences

- `qc-sema` gains the typed tree, built by both checkers where they read the syntax (L-108).
- `qc-codegen` gains the lowering of the tree, held to the checker's own statements on every
  corpus body until it writes every body (L-109); then the checker's emission (the 265 sites),
  `ir` and the location fields of `Value` leave `qc-sema` (L-110).
- `qc-codegen` drops `qc-syntax` and `qc-lexer`; its declaration walk reads the model's
  declarations in compilation order (L-111).
- The language server reports the emission diagnostics after a compile, not as you type;
  `quakec-ide build` reports the same diagnostics as before (L-110).
- `qc-entities` moves to L4 and reads the generated code from `qc-codegen` (L-110).
- Every step keeps every program byte for byte: the corpus builds, the generated statement cases
  and the compiler differentials.
- `docs/design/back-end.md`, `docs/design/semantic-model.md`, both crates' READMEs (each with an
  Input and an Output section), `layers.toml` and `docs/layers.md` follow (L-110). The tests are
  grouped by spec section, the recorded oracle cases kept as data (L-112).

## Amendment: the emission diagnostics stay in qc-sema

Justin, 2026-12-07 and 2026-12-08, amending the Decision's last sentence and the Consequences'
fourth item. `qc-sema` raises the emission diagnostics (E0320, E0321, E0345, W0235 to W0238), in
FTEQCC's order, with the `temp_N` they name, and `qc-codegen` lowers every body, a body with an
error included, and names nothing. Two facts found in L-110 decide it:

- E0321 abandons the function, and any error stops the nested functions being checked
  (FTEF-34.17): these diagnostics change what the checker itself does next.
- The checker tracks FTEQCC's temporaries and its last statement anyway, because they decide
  which diagnostics appear: FTEF-27.24's rewrite of `OP_MUL_I` then `OP_ADD_I` to `OP_ADD_PIW`
  decides whether W0235 "AddInt function not defined" is given. With that model the checker
  gives the right `temp_N` (FTEF-27.16); naming it in `qc-codegen` would make both crates
  compute FTEQCC's temporary numbering.

So the language server shows them as you type, and `quakec-ide build` reports the same
diagnostics as before. The checker keeps no statement: its model is the last statement's
opcode and temporary, the live call value and the temporaries' offsets.

## Links

- Issues [#1224](https://github.com/quakecstudio/editor/issues/1224) to [#1228](https://github.com/quakecstudio/editor/issues/1228) (L-108 to L-112).
- Related: ADR-0020 (the intermediate layer and the temporary allocation it makes possible).
- Sources: `docs/design/back-end.md` ("Decided"); `crates/qc-sema/src/check/` (`TypedBody`,
  `Value`); `crates/qc-codegen/src/compile.rs`; `crates/qc-entities/src/entities.rs`.
