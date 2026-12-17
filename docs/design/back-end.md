# The compiler's back end

How `crates/qc-codegen` turns the semantic model's checked program into a `progs.dat`, and
what is still to come. It carries
[ADR-0020](../adr/0020-compiler-compatibility-tiers.md) and issue
[#685](https://github.com/quakecstudio/editor/issues/685) (L-14, COMP-11). Read
[`semantic-model.md`](semantic-model.md) first: this document starts where it stops.

## The one rule

**The semantic model decides what a program means; the back end decides only where values
live and which statements carry them.** Names, types, conversions, constant values and every
diagnostic come from `qc-sema` (`semantic-model.md`, "The one rule"). The back end never works
any of them out again.

## Prior art

- **rust-analyzer**: `hir-def` lowers each body into an arena of expressions (`Body`), and
  `hir-ty` records each expression's type and its adjustments, the implicit conversions, in an
  `InferenceResult`. Consumers read both instead of re-reading the syntax.
- **rustc**: the typed tree is lowered to MIR, a control-flow graph of statements over locals
  and temporaries, and allocation and optimisations are passes over MIR.
- **GMQCC**, the other modern QuakeC compiler (graphitemaster/gmqcc@888ad563c7ff825ef049105adc9142e46a7cfb83):
  `parser.cpp` builds an AST (`ast.cpp`), which is lowered to an IR (`ir.h`: `ir_function`,
  `ir_block`, `ir_instr`, `ir_value`). Each `ir_value` keeps life ranges, commented "For the
  temp allocator", and `code.cpp` writes the progs from the IR.

We follow the same three steps: a typed body from the semantic model, an intermediate layer
lowered from it, and passes over that layer before the progs is written.

## Where it stands

`qc-sema`'s checker (`check/`) gives each function body a `TypedBody`, which holds:

- the typed tree of the body (`tree()`). Every expression has its type, the definition a name
  resolves to, the conversion applied and the opcode `QCC_PR_ChooseOpcode` picks;
- `omitted()`, the construct the checker does not follow, if the body has one (`Omission`).

An `Omission` is one of:

- braces with designated and positional parts both;
- a member array's element that starts at no word of its field;
- a field picked from an array of fields by a parenthesised index;
- a frame cycle.

The checker generates no code. It keeps the small model of FTEQCC's temporaries and last statement.
That model decides which emission diagnostics appear (E0320, E0321, E0345, W0235 to W0238) and the
`temp_N` names they print (FTEF-27.16). It is here because those diagnostics are the semantic
model's, and the language server reports them without compiling (ADR-0032, "Amendment").

The intermediate layer is `qc_codegen::ir`, and the code generator's lowering (`lower/`) makes it
from the tree: `lower/vanilla.rs` as id's `qcc` emits each body, `lower/fteqcc.rs` as FTEQCC does,
and `lower/zeroes.rs` the stores FTEQCC makes to clear a local. A lowered `Body` holds the
statements in emission order. Each is an `ir::BodyStatement` whose operands are `ir::Name`s, values
rather than offsets. A name is one of:

- a definition's word;
- an immediate or a word of one;
- a string literal;
- the value a statement made (`Made`) or a word of it (`MadeWord`);
- the return global or a word of it;
- a parameter slot or its default;
- a jump's target statement;
- the `__va_list`, the `ret*` local or `prior`;
- an array's getter or setter;
- a nested function's number.

An opcode the target lacks is emulated there, once. Beside the statements:

| A lowered `Body` holds | What it is for |
| --- | --- |
| `effects()` | what the body makes without a statement reading it. In order:<br>- each local it declares;<br>- a fold's immediate;<br>- a block of words taken before the statements that write it (a vector or a struct);<br>- what a dropped branch or `NOT` named (FTE-3.6, FTEF-34.16);<br>- a constant local's or an `autocvar`'s initial value;<br>- a nested function;<br>- where each `for` loop begins and ends (FTEF-19.78) |
| `origin(i)` | the source statement each statement was generated in, for the `.lno` (QC-27.19) |
| `BodyStatement::uses`, `temp_words` | which operands an opcode reads or writes, and the temporary each statement takes as it is generated (QC-21.5) |

A body the checker left incomplete, or one with a construct the FTEQCC lowering does not cover
(`lower::Gap`), is an internal error; `cargo xtask codegen-corpus --lowering` counts both (L-109).
`qc-codegen` writes every body from the layer (`compile/body.rs`): each effect made where the body
makes it, each value given its slot by the allocation pass, each name resolved to its global. The
code generator's own work beside the bodies is declarations and global initialisers (their values
from `ModuleIndex::initial_value`), the array functions FTEQCC synthesises, precaches, and writing
the progs and its `.lno`. It reads the declarations from the semantic model, each file's in the
order it writes them (`qc_sema::order::FileOrder`, `Db::declarations`):

- each declarator's name at the span the model resolved;
- its initialiser's literal as the lexer read it with the flags in force there;
- a body's locals and `autocvar` defaults;
- an aggregate's elements;
- a builtin's number and engine name;
- an `enum`'s items and reacc's definitions.

It depends on neither `qc-syntax` nor `qc-lexer` (L-111).

What FTEQCC makes of a class is the model's too. A virtual member's body defines the function
`CLASS::NAME`, a definition the resolver declares (`ModuleIndex::virtual_function`), which the
body is written to and a scoped call (`super::m()`) names (FTEF-9.29). A class's spawn function
that the program gives no body is a `SpawnFunction` the model describes (FTEF-9.27,
`ModuleIndex::spawn_functions`): the class's name, its function table and its constructors. The
lowering makes its statements (`Body::spawn`), and the code generator writes that body as any
other, after the array functions.

The passes are chosen by the dialect's profile (`back_end.rs`, `BackEnd::of`):

| Pass | Vanilla | FTEQCC | Where |
| --- | --- | --- | --- |
| Allocation | each value a new slot in creation order (QC-21.5) | a slot reused once its value is dead, from the module's shared temporaries; a value read after a call in the function's block (FTE-21.8) | `compile/allocate.rs`, `CreationOrder`, `Overlapping` |
| Layout | parameters, locals and temporaries among the globals as they are met (QC-21.4) | a block per function after every global (FTE-21.9) | `program.rs`, `open_block`, `resolve_blocks` |

Every body of the corpus codebases that compile and of 2,000 generated programs of seed 1 is
written from the layer. The vanilla output is byte for byte what it was when the syntax walk
wrote it. Under FTEQCC the output differs from the walk's in allocation, temporaries taken in
creation order, and where the walk was wrong: a constant vector's component is a constant that
FTEQCC folds (FTEF-31.9). The compiler differentials find no divergence from the oracles beyond
the defects ADR-0020 lets the harness prove.

## The target

```mermaid
flowchart LR
  T[qc-sema check: TypedBody per function, and the emission diagnostics] --> L[qc-codegen lower: Ir per function]
  L --> P1[qc-codegen profile passes: assignment folding, return-alias copies, ...]
  P1 --> A[allocation: temporaries]
  A --> Y[layout: locals, blocks, immediates]
  Y --> W[write: progs.dat and .lno]
```

1. **`TypedBody`, finished as documented** (`qc-sema`, L3). Each expression in an arena, in
   source order, with its type, the definition a name resolves to, the conversion applied to
   it and its constant value when the profile folds it. The checker already computes all of
   them; it now keeps them.
2. **`Ir`** (`qc_codegen::ir`, L4). Per function, a list of statements in emission order, each an
   opcode with operands that are values, not offsets: a definition, an immediate, a
   temporary `t0, t1, ...` the lowering made, or the return global. A temporary's life is
   explicit: the statement that writes it and the statements that read it. Jumps name
   statements. Each statement keeps its source origin, for the `.lno` (QC-27.19). The
   lowering is where an opcode the target lacks becomes the statements that emulate it
   (`QCC_PR_StatementFlags`, FTEF-23.10), once. The warnings that depend on the emitted code,
   the emulation warnings and the ones naming a temporary `temp_N` (FTEF-27.16), stay with the
   checker, which keeps only the model of FTEQCC's temporaries and last statement that decides
   them (ADR-0032, "Amendment").
3. **Passes** over `Ir`, chosen by the dialect profile, each with its spec statements: the
   FTEQCC behaviours now inline in `compile.rs` (`opt_assignments`, FTE-18.12; the return
   global's copies, FTE-18.13; the `?:` result as a local). No pass optimises beyond what the dialect's own compiler does
   (Justin, 2026-11-28).
4. **Allocation**: each temporary gets a slot. Vanilla `qcc` takes a new slot for every temporary
   (QC-21.5). The FTEQCC profile reuses them as `QCC_GetTemp` does under `opt_overlaptemps`
   (FTE-21.8):
   - Each value's range runs from the statement that makes it to the last that names it. It is
     extended to a loop's back jump while the value is live at the loop's start.
   - A value whose range holds a call takes a slot of the function's block, as
     `QCC_RemapLockedTemps` moves it.
   - Any other value takes the first free one of the module's shared temporaries of its size, laid
     out after every block.

   A big mod needs it: Arcane Dimensions had 94,535 globals with a new slot per temporary, where
   FTEQCC's progs has 22,799 and fits version 6.
5. **Layout and writing**: definitions, blocks (FTE-21.9), immediates and temporaries get
   their global offsets, then the progs and its `.lno` are written, as `write.rs` does today.

The statements' order stays `qcc`'s: the lowering visits each body in the order `qcc`'s and
FTEQCC's parsers emit, as `compile.rs` does now, so the vanilla output stays byte for byte
`qcc`'s where QC-27 says it is.

### An example

Generated program 555's `arr[(gf1 | K1) & 3] |= self.ff ? self.fv.x : (gf1 || gf1);` lowers
under FTEQCC to this `Ir` (an element is read and written through the array's `ArrayGet*` and `ArraySet*` functions, FTEF-19.78):

```
t0 = BITAND gf1, 3
t1 = LOAD_F self, ff
IFNOT t1, L1
t2 = LOAD_V self, fv        ; FTE-9.3: (e.v).x loads the whole vector
GOTO L2
L1: t2 = OR gf1, gf1
L2: STORE_F t0, parm0
CALL1 ArrayGet*arr
t3 = BITOR return, t2
STORE_F t0, parm0
STORE_F t3, parm1
CALL2 ArraySet*arr
```

`t2` is written as three words by `LOAD_V` and read as one. Allocation and layout decide what
those extra two words overwrite. Today's code generator gives `t2` a slot past the others, so
nothing is overwritten; FTEQCC gives it a one-word local below `t0`, so it overwrites the
index (ADR-0020, tier 3). In the `Ir` that is a property of two passes, not of the lowering.

## Getting there

Each step kept every differential green. A golden check compiled every corpus codebase and the
generated programs of seed 1 before and after each one.

1. **`TypedBody` as documented.** The checker keeps each expression's type, conversion,
   constant value and the opcode `QCC_PR_ChooseOpcode` picks (#688). Done.
2. **`Ir` with a creation-order allocator.** The checker lowered each body into the layer,
   emulations included, and `qc-codegen` wrote the progs from it. The
   syntax walk, its operand types and conversions, its inline emulations and the per-operator
   fragments it read are removed; allocation and layout are passes the profile chooses. Done
   (#685).
3. **The boundary of ADR-0032.** The checker records a typed tree of each body (L-108). `qc-codegen`
   lowers the tree (L-109) and owns `ir`. The checker's emission is deleted (L-110). `qc-codegen`
   reads each file's declarations from the model instead of the syntax (L-111). Done.
4. **Profile passes.** The lowering still makes some FTEQCC behaviours as it generates: the folding
   of a store into the statement that made its value (`opt_assignments`, FTE-18.12), and the return
   global's copies (FTE-18.13). These move into passes over the layer, one behaviour per change,
   each with its spec statements and a test of its own.
5. **What the passes make possible**: the oracle-defect proof of #649 can read the layer; a GMQCC
   profile (L-02) and the FTE extended format become passes and writers.

## Decided

- **Where `Ir` lives** (Justin, 2026-12-06, ADR-0032, replacing the 2026-11-03 entry that kept
  it in L3): in `qc-codegen`, with its lowering, the passes, allocation, layout and writing.
  `qc-sema` gives a typed tree of each body and generates no code. The emission diagnostics and
  their `temp_N` names stay in `qc-sema` (amended 2026-12-08), which keeps only the model of
  FTEQCC's temporaries and last statement that decides them.
- **Step 1's scope**: it includes the opcode choice, since the types already agree and
  reading only them would remove almost nothing.
