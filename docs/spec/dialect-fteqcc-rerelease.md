# FTEQCC features the rerelease uses

Prefix: `FTE` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

Describes the non-vanilla QuakeC constructs the six codebases of
[id-Software/quake-rerelease-qc](https://github.com/id-Software/quake-rerelease-qc) use, at
the commit `corpus/manifest.toml` pins
(`634eefab09a77eb7b5f5ca7078ba3d8784a91142`). The rerelease's own README states the need:
"These progs also use some advanced QuakeC features that are only available in modern
compilers. We recommend using [FTEQCC](https://www.fteqcc.org) for compiling this release."
(id-Software/quake-rerelease-qc@`634eefab09a77eb7b5f5ca7078ba3d8784a91142`, `README.md`, read
on 2026-10-17.) This file is the first of COMP-3's dialect order: the FTEQCC features the
MVP must accept. The rest of FTEQCC, and GMQCC, come later.

The vanilla language is [`language.md`](language.md) (prefix `QC`); every construct here is
one vanilla `qcc` rejects, named by the vanilla rule it breaks. The syntax and semantics
below follow FTEQCC, whose source is `engine/qclib/qcc_pr_comp.c`, `qcc_pr_lex.c` and
`qccmain.c` of [fte-team/fteqw](https://github.com/fte-team/fteqw) at commit
`f937b9d88f71fc4429db5fe56c6a98d922711b2e` (the commit [`progs.md`](progs.md) and
[`lno.md`](lno.md) already cite); it was read on 2026-10-17. FTEQCC is not a registered
porting upstream ([`../porting.md`](../porting.md)), so nothing here is ported from it: these
statements are this project's own rules, written to compile the rerelease the way FTEQCC
does. Where FTEQCC's behaviour and the rerelease's use of a feature differ, the rule follows
what the rerelease relies on and says so.

To be implemented by the dialect profiles (P2-03) and `qc-codegen` (P2-06); until code cites
them the semantic and encoding statements are in
[`coverage-baseline.tsv`](coverage-baseline.tsv). The construct-detection statements (the
`.1` of each section) are cited by the parser's and the semantic model's tests of each
construct (FTE-1).

## How the inventory was taken

A scan, `cargo xtask fteqcc-coverage`, parsed every `.qc` and `.qh` file of the six rerelease
codebases (`cargo xtask corpus fetch rerelease rerelease-hipnotic rerelease-rogue rerelease-mg1
rerelease-ctf rerelease-mg3`) with the vanilla parser (`qc-syntax`, [`language.md`](language.md))
and grouped each construct the vanilla grammar rejects into one of the classes below by its
signature token. It was removed on 2026-11-16; `cargo xtask fteqcc-profile` holds the codebases to
zero errors under the profile. Its recorded run is in
[`vectors/dialect-fteqcc-rerelease/coverage.txt`](vectors/), and covers FTE-2 to FTE-21. FTE-17 to
FTE-22 and FTE-15.4 were found later, when the dialect profile (P2-03) parsed and resolved every
module of the six codebases with zero errors (`cargo xtask fteqcc-profile`), and their classes were
added to the check after (P2-33). FTE-22 is name resolution, which has no syntax of its own, so it
has no class. The hanging `;` of FTE-21.5 exists only once a macro whose body ends in `;` is
expanded. So the check finds it as a use of such a macro followed by `;`, in a file the vanilla
parser may accept as written.

## FTE-1 The rerelease fits version 6

**Source:** the recorded differential-oracle build of the six codebases with FTEQCC
(`xtask/src/oracles/rerelease.rs`, P1-26), and `progs.md` PROGS-8 (the opcode set id's VM
has).

FTEQCC compiles the rerelease to a `progs.dat` id's own VM can run. It does not need FTE's
extended version 7 progs format.

### Behaviour

- **FTE-1.1** Every rerelease codebase compiles to a version 6 `progs.dat`
  (`progs.md` PROGS-2.1) whose statements all use opcodes 0 to 65, the opcodes id's VM has
  (`progs.md` PROGS-8.1). None uses an FTE extended opcode or the version 7 format. So the
  rerelease needs no extension to the progs format this project already reads; the dialect is
  a front-end concern, not a format one.
- **FTE-1.2** FTEQCC compiles the rerelease with `-Tid`, its target that refuses any opcode
  id's VM lacks. The mission-pack codebase Dawn of the Machine (`rerelease-mg3`) also needs
  `-Fautoproto`, because it uses functions and constants before it declares them, which
  FTEQCC resolves only when it collects prototypes in a first pass. Both facts are recorded
  by the oracle (`xtask/src/oracles/rerelease.rs`).

## FTE-2 `for` loops

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseStatement` (the `for` case), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has `if`, `while` and `do` only (QC-14.1); `for` is not a statement keyword, so
`for (...)` parses `for` as a name and fails.

### Behaviour

- **FTE-2.1** `for (init; cond; step) body` is a statement. `init` and `step` are expression
  statements (either may be empty), `cond` is an expression (an empty `cond` is always true),
  and `body` is one statement or a block.
- **FTE-2.2** `init` may be a local declaration with an initialiser: `for (float i = 0; ...)`
  declares `i` for the loop. The rerelease uses this form
  (`rerelease-mg1/misc_corpses.qc`, `rerelease-mg3/mg3_upgrades.qc`).
- **FTE-2.3** The loop runs `init` once, then while `cond` is true runs `body` then `step`.
  `continue` (FTE-4) jumps to `step`; `break` (FTE-4) leaves the loop.
- **FTE-2.4** Progs encoding: a `for` lowers to the statements of `while` (QC-22, QC-14.3):
  `init`; a test with `IFNOT` to after the loop; `body`; `step`; a `GOTO` back to the test.
  No new opcode is used.

## FTE-3 `switch`, `case` and `default`

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseStatement` (the `switch` case), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `switch`; the words `switch`, `case` and `default` are ordinary names
(QC-3.2), so `switch (x)` fails on the `(`.

### Behaviour

- **FTE-3.1** `switch (expr) { ... }` selects among `case value:` labels and an optional
  `default:` label by comparing `expr` to each `case` value. A `case` value is a
  constant expression (the rerelease uses named float constants, for example
  `rerelease/itemnames.qc`).
- **FTE-3.2** Control enters at the first matching `case`, or at `default` if none matches and
  a `default` is present, or leaves the `switch` if none matches and there is no `default`.
- **FTE-3.3** Execution falls through from one label's statements into the next unless a
  `break` (FTE-4) leaves the `switch`. A `case` whose body is a block `{ ... }` is accepted
  (`rerelease/itemnames.qc` uses `case IT_KEY1: { ... }`).
- **FTE-3.4** Progs encoding: a `switch` lowers to a chain of equality tests and `GOTO`s over
  vanilla opcodes (`EQ_F` or the comparison for the switched type, `IFNOT`, `GOTO`), with no
  new opcode; a `break` becomes a `GOTO` to after the `switch`.
- **FTE-3.5** A call's value switched on is copied out of the return global to a temporary
  before the `GOTO` to the tests (`QCC_ClobberDef(NULL);` before `patch1 =
  QCC_Generate_OP_GOTO();`), so a call in the body does not change the value the cases test:
  `switch (ceil(t)) { case 1: centerprint(self, "a"); break; }` tests the copy.

- **FTE-3.6** A constant condition makes no test. In `while`, a float constant (`eval =
  QCC_SRef_EvalConst(e); if (eval && /*opt_compound_jumps &&*/ e.cast->type == ev_float)`) that is
  true makes no jump (`patch1 = NULL`) and one that is false a `GOTO` past the loop (`if
  ((!eval->_float) != wasuntil) QCC_FreeTemp(QCC_PR_Statement (&pr_opcodes[OP_GOTO], ...,
  &patch1))`), so `while (1)` is its body and `GOTO` back. In `do ... while`, a constant of any type
  that is true by its word (`if (until?!eval->_int:eval->_int)`) is a `GOTO` back and one that is
  false nothing. In `if`, a constant of any type keeps the branch it selects and no jump. A float is
  taken by its value and any other by its word (`if (e.cast->type == ev_float) striptruth =
  eval->_float == 0; else striptruth = eval->_int == 0;`). So `if ("a")` and `if (world)` keep a
  branch each. The other branch's statements are parsed and taken out again
  (`QCC_UngenerateStatements(oldnumst)`) when no label was made in them. That is by `striptruth` for
  a false condition and `stripfalse` for a true one, inverted by `if not` and `if !` (FTEF-16.5,
  FTEF-18.8). Copper's `CycleWeaponCommand` loops `while (1)`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseStatement`.
- **FTE-3.7** After a `switch`'s body, the `GOTO` past the tests is made unless both of these hold:
  - The body's last statement is a `RETURN`, `DONE` or `GOTO` (`QCC_StatementIsAJump`).
  - No jump of the function so far targets the statement after it
    (`QCC_AStatementJumpsTo(numstatements, pr_scope->code, numstatements)`).

  A `case` or `default` label recorded at that statement counts as a jump to it (`for (st = 0; st <
  num_cases; st++) if (pr_cases[st] == targ) return true;`): `if (oldst == numstatements ||
  !QCC_StatementIsAJump(numstatements-1, numstatements-1) || QCC_AStatementJumpsTo(numstatements,
  pr_scope->code, numstatements)) patch2 = QCC_Generate_OP_GOTO();`. So:
  - A body whose cases all `return` (the rerelease's `GetNetName`) has no `GOTO` after its last
    `RETURN`.
  - A body ending in `break` after an `if` whose branch ended in `break` too has one (crmod7's
    `config_command`).
  - A body ending in `break` or `return` followed by an empty `case 3:` or `default:` has one.
  - An empty body has one.

  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseStatement`, `QCC_AStatementJumpsTo`.
- **FTE-3.8** A `case` whose constant's word is 0 (`const QCC_eval_t *eval =
  QCC_SRef_EvalConst(dmin); if (!eval || eval->_int)` is false) tests the switched value itself with
  `IFNOT` to its label (`patch3 = QCC_Generate_OP_IFNOT(e, false)`), with no `EQ_*`. The `GOTO`
  after the tests is made only when there is a `default` case (`if (defaultcase>=0) { patch3 =
  QCC_Generate_OP_GOTO(); ... }`). The tests otherwise fall through to the end. Copper's
  `target_sound_next` switches on `self.lip` with a `case 0:`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseStatement`.

## FTE-4 `break` and `continue`

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseStatement` (the `break` and `continue` cases), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `break` or `continue` statement; both words are ordinary names
(QC-3.2). (id 1.01 does use `break` as the *name* of builtin #6, `void() break = #6;`, which
is a declaration, not a statement; that stays vanilla.)

### Behaviour

- **FTE-4.1** `break;` leaves the innermost enclosing `while`, `do`, `for` (FTE-2) or `switch`
  (FTE-3). `continue;` jumps to the next iteration of the innermost enclosing loop (its
  `step` in a `for`, or its condition test). The rerelease uses both
  (`rerelease/monsters/chthon.qc`, `rerelease-mg1/misc_fx.qc`).
- **FTE-4.2** A `break` or `continue` with no enclosing loop or switch is an error.
- **FTE-4.3** Progs encoding: each becomes a `GOTO` to the loop or switch's exit or
  continue point; no new opcode is used.

## FTE-5 Increment and decrement operators

**Source:** `qcc_pr_lex.c`, `QCC_PR_LexPunctuation` (the `++` and `--` tokens);
`qcc_pr_comp.c`, `QCC_PR_Expression`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

`qcc.h` states vanilla QuakeC has none: "There are no ++ / -- operators" (QC-7.4).

### Behaviour

- **FTE-5.1** `lvalue++` and `lvalue--` are postfix expressions that read the lvalue, then
  store it plus or minus one. The rerelease uses `i++` in `for` loop steps
  (`rerelease-mg1/misc_corpses.qc`, `rerelease-mg3/mg3_upgrades.qc`).
- **FTE-5.2** As a statement the result is unused, so postfix and prefix have the same effect;
  the rerelease uses only the postfix form in a `for` step.
- **FTE-5.3** Progs encoding: `x++` lowers to `ADD_F x, 1` into a temporary and `STORE_F` back
  to `x` (or the field store for a field), over vanilla opcodes; no new opcode is used.

## FTE-6 Compound assignment operators

**Source:** `qcc_pr_lex.c`, `QCC_PR_LexPunctuation` (the `+=`, `-=`, `*=`, `/=` tokens);
`qcc_pr_comp.c`, `QCC_PR_Expression`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

`qcc.h` states vanilla QuakeC has none: "or operate/assign operators" (QC-7.4).

### Behaviour

- **FTE-6.1** `lvalue += rhs`, `-=`, `*=` and `/=` read the lvalue, apply the operator with
  `rhs`, and store the result back. The rerelease uses all four on floats and vectors
  (`rerelease/ai.qc` `ang_x *= -1`, `rerelease-ctf/hook.qc` `start += offset`,
  `rerelease-mg1/math.qc` `num/= 2`).
- **FTE-6.2** The operand types follow the matching binary operator (QC-16): `+=` and `-=`
  on `float` or `vector`, `*=` with a `float` or vector-scale right side, `/=` by a `float`.
- **FTE-6.3** Progs encoding: `x += y` lowers to the binary op into a temporary and a store
  back to `x`, over vanilla opcodes (`ADD_F`/`ADD_V` and so on); no new opcode is used.
- **FTE-6.4** A store to an entity's field, `=` or a compound one, `++` or `--`, evaluates the
  entity first, then the stored value, and makes the field's `ADDRESS` last, right before its
  `STOREP_*`: `QCC_PR_RefExpression` reads the left side as a reference, `QCC_PR_BuildRef(refbuf,
  REF_FIELD, QCC_RefToDef(lhs, true), ...)`, which loads the entity but not the field, then reads
  the right side, `rhsr = QCC_PR_RefExpression (&rhsbuf, priority, ...)`, and `QCC_StoreSRefToRef`
  makes the address when it stores. For a compound store the field is read after the right side: on
  id's opcodes no `ops_ptr` row is valid, so `lhsd = QCC_RefToDef(lhsr, false);` loads it before the
  operator. So in `self.health = g();` and `self.health += g();` the call to `g` comes before the
  `ADDRESS`, and in the second before the `LOAD_F` of `health` too, where id's `qcc` makes the
  `ADDRESS` first (QC-17.3). The pinned FTEQCC (`-Tid`) writes `CALL0 ADDRESS STOREP_F` for the
  first, `CALL0 LOAD_F ADD_F ADDRESS STOREP_F` for the second, `LOAD_F ADD_F ADDRESS STOREP_F` for
  `self.health++;`, and `CALL0 ADDRESS STOREP_F` for `self.origin_x = g();` (FTE-9.4). So a compound
  store's read sees a call in the right side that changes the field. It also sees one that changes
  `self` in `self.health = g();`, whose `ADDRESS` reads `self` after the call. It does not see one
  in `self.enemy.health = g();`, whose entity is loaded before it.

## FTE-7 Modulo operator

**Source:** `qcc_pr_lex.c`, `QCC_PR_LexPunctuation` (the `%` token); `qcc_pr_comp.c`,
`QCC_PR_Expression`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `%`: it is "Unknown punctuation" (QC-7.2, QC-7.4).

### Behaviour

- **FTE-7.1** `a % b` is the floating-point remainder of `a` divided by `b`. The rerelease
  uses it on floats (`rerelease-mg1/horde.qc` `self.wave % 3`).
- **FTE-7.2** Division by zero follows FTEQCC's generated code; the exact result is fixed when
  P2-06 implements the lowering and is checked against the rerelease's runtime behaviour in
  the differential suite.
- **FTE-7.3** Progs encoding: `%` has no vanilla opcode, so FTEQCC emits a short sequence of
  vanilla float opcodes (a division, truncation and multiply-subtract). The exact statements
  are fixed by P2-06 and recorded in this section's vectors then.

## FTE-8 Ternary conditional operator

**Source:** `qcc_pr_lex.c`, `QCC_PR_LexPunctuation` (the `?` and `:` tokens);
`qcc_pr_comp.c`, `QCC_PR_Expression`, `QCC_PR_RefExpression` and `QCC_PrioritiseOpcodes`,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has neither `?` nor `:` as punctuation: each is "Unknown punctuation"
(QC-7.2).

### Behaviour

- **FTE-8.1** `cond ? a : b` evaluates to `a` when `cond` is true (QC-19) and to `b`
  otherwise. The rerelease uses it, including nested
  (`rerelease-mg1/ai.qc`, `rerelease-mg1/misc_fx.qc`).
- **FTE-8.2** `a` and `b` must have the same type; that is the type of the whole expression.
- **FTE-8.3** Progs encoding: lowers to an `IFNOT` over the two arms storing into a shared
  temporary, over vanilla opcodes; no new opcode is used.
- **FTE-8.4** `?:` is read at FTEQCC's `TERNARY_PRIORITY`, the assignment priority, which
  is tighter than `&&` and `||`: without `flag_cpriority`, `QCC_PrioritiseOpcodes` sets
  `priority_class[PC_LOGICAND] = 7;`, `priority_class[PC_LOGICOR] = 7;`,
  `priority_class[PC_TERNARY] = 6;` and `priority_class[PC_STORE] = 6;`, and
  `QCC_PR_RefExpression` tries `if (priority == TERNARY_PRIORITY && QCC_PR_CheckToken ("?"))`
  on the operand it read at the priority below. The right operand of `=` is read at its own
  priority and that of `&&` and `||` at the one below theirs, so each reaches the `?` first:
  `x = a ? b : c` assigns the conditional, and `a && b ? c : d` is `a && (b ? c : d)`, as is
  `a || b ? c : d` with `||`. A comparison, `a == b ? c : d`, is the condition. Both arms are
  read at `TOP_PRIORITY` (`val = QCC_PR_Expression(TOP_PRIORITY, 0);` for the middle and
  `QCC_PR_Expression(TOP_PRIORITY, EXPR_DISALLOW_COMMA)` for the last), so a conditional in
  the last arm nests to the right, `a ? b : c ? d : e` is `a ? b : (c ? d : e)`, and the last
  arm takes `&&` and `=`. This differs from C, where `?:` is looser than `||`; FTEQCC takes
  the C order only with `flag_cpriority` (`priority_class[PC_TERNARY] = 12;`), which is not
  its default.

## FTE-9 Vector member access

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseValue` (the `.x`, `.y`, `.z` member on a vector),
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` reads `v.x` as the field named `x` of entity-typed `v` (QC-18, member access is
only entity-field access); a vector has no members. The rerelease applies `.z` directly to a
`vector` local.

### Behaviour

- **FTE-9.1** On an expression of type `vector`, `.x`, `.y` and `.z` name its first, second
  and third float. The rerelease uses `.z` as an lvalue (`rerelease-ctf/hook.qc`
  `offset.z *= -1`).
- **FTE-9.2** A member is a float lvalue when its base is an lvalue, so it may be assigned and
  used with a compound operator (FTE-6).
- **FTE-9.3** Progs encoding: a vector's three floats are consecutive globals (QC-21), so `v.x`,
  `v.y` and `v.z` are the global at the vector's offset, offset plus one and offset plus two; no new
  opcode is used. A parenthesised field, `(e.v).y`, is the value of `e.v`, `LOAD_V` into a
  temporary, and the component its word. So:
  - `gf0 = (world.fv).z * 2` is `LOAD_V world fv t`, `MUL_F t+2 2 gf0`.
  - `f((world.fv).y)` is `LOAD_V`, `STORE_F t+1` to the parameter slot.
  - `(world.fv).x = 1` stores into the copy.

  Without parentheses `e.v.y` is the component field `e.v_y` (FTE-9.4, FTE-18.11). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseField`, `QCC_PR_RefTerm`.
- **FTE-9.4** A store to a component of an entity's vector field, `e.v.x = f` or `e.v[0] = f`,
  stores through `ADDRESS` of the component's own field `v_x` (QC-11.12) with `STOREP_F`; a
  compound assignment or increment reads it first by `LOAD_F` of that field. The component is
  never a copy of the loaded vector. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseRefArrayPointer`
  (`fieldarrayindex`, `type_floatfield`).

- **FTE-9.5** `e.v.y`, and `e.v[1]` with a constant index, of an entity's vector field `v` is a
  reference to the component field `e.v_y`, not the vector loaded and its word taken. It is read by
  `LOAD_F` of the field `v_y`'s own definition and stored through its own `ADDRESS`
  (`QCC_PR_ParseArrayPointer` moves a field reference's index by the component, `ref index.ofs +=
  idx`, for a vector). SWAB's `w_rockets.qc` reads `other.angles.y`, the rerelease's `doors.qc`
  `self.movedir[0]`. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseArrayPointer`, `QCC_PR_ParseValue`.

- **FTE-9.6** A component of a call's vector value, `(f()).y`, is a word of the call's alias of the
  return global (FTE-18.13): `QCC_PR_ParseRefArrayPointer`'s `vectorarrayindex` makes the member a
  constant index into the alias. `QCC_RefToDef` moves the alias's offset by it (`ret.ofs +=
  QCC_Eval_Int (idxeval, ...)`). So the word is read from wherever the alias is when the statement
  is made. That is the return global, or the temporary a clobber before a later call copied the
  whole value to. So `gf0 = (normalize(gv0)).y + ff1(1);` is `CALL1 normalize`, the argument store,
  `STORE_V` of the return global to a temporary `t`, `CALL1 ff1` and `ADD_F t+1, OFS_RETURN`, and
  `gf0 = (normalize(gv0)).z;` with no call after it reads `OFS_RETURN+2`. A member of a call's
  struct value is the same, but the clobber copies a struct's alias with one `STORE_F`
  (`QCC_ClobberDef` stores `OP_STORE_V` only for a vector or a variant, `OP_STORE_I64` for a 64-bit
  type, else `OP_STORE_F`). So a member past the first word read after a later call is a word the
  copy never wrote. This compiler copies the same. A shortened `NOT` of a word of a call's value
  revives its alias (FTE-18.13), so `if (!(normalize(v)).y)` is `STORE_V` of the return global to
  `t` and `IF t+1`. A cast within one basic type keeps the word (FTEF-30.6). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseRefArrayPointer`, `QCC_RefToDef`, `QCC_GetAliasTemp`, `QCC_ClobberDef`.

## FTE-10 `const` declarations

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs` (the `const` keyword), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `const`; `const` at the start of a declaration is read as a name and is
"not a type" (QC-11).

### Behaviour

- **FTE-10.1** `const T name = value;` declares a named compile-time constant of type `T`.
  The rerelease uses it heavily for float and string constants
  (`rerelease-mg1/lights.qc`, `rerelease-mg3/defs.qc`).
- **FTE-10.2** A `const` is folded at compile time where it is used; it may initialise another
  `const` (`rerelease-mg1/lights.qc` `const float LightStyles_MAX = LightStyles.length - 1`).
- **FTE-10.3** Assigning to a `const` is an error.
- **FTE-10.4** Progs encoding: a `const` that is only folded contributes no global of its
  own; its value is emitted as an immediate (QC-20) wherever it is used.

## FTE-11 `var` declarations

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs` (the `var` keyword), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `var`; it is read as a name and is "not a type" (QC-11).

### Behaviour

- **FTE-11.1** `var T name = value;` declares a mutable global of type `T` with an initial
  value, the opposite of `const`. The rerelease uses `var float`
  (`rerelease-mg1/defs.qc` `var float num_players = 0;`,
  `rerelease-rogue/newplats.qc` `var float elvButnDir = 0;`).
- **FTE-11.2** It differs from a bare `T name = value;` global by overriding FTEQCC's default
  that an initialised global is constant, so the name may be assigned to later.
- **FTE-11.3** Progs encoding: a global definition (QC-21) with its initial value, writable at
  runtime; no new opcode is used.

## FTE-12 `nosave` storage qualifier

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs` (the `nosave` keyword), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no storage qualifiers; `nosave` is read as a name and is "not a type"
(QC-11).

### Behaviour

- **FTE-12.1** `nosave T name;` declares a global that the engine's save and load of the
  globals skips. The rerelease uses `nosave float`
  (`rerelease-mg1/defs.qc` `nosave float load_flag;`).
- **FTE-12.2** It is otherwise an ordinary global of type `T` (QC-21). The qualifier affects
  only savegames, which id's VM spec does not cover, so its only compile-time effect is to
  be accepted.
- **FTE-12.3** Progs encoding: an ordinary global definition (QC-21); the `nosave` flag lives
  in FTEQCC's extended def flags, which a version 6 progs does not carry, so it is a
  front-end-only qualifier here.

## FTE-13 Arrays

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs`, `QCC_PR_ParseArrayPointer`, and the `.length`
member in `QCC_PR_ParseValue`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no arrays: `[` after a name in a declaration is "Unknown punctuation" in
that position, and subscripting is not an expression form (QC-7, QC-15).

### Behaviour

- **FTE-13.1** `T name[N] = { ... };` and `T name[] = { ... };` (size inferred from the
  initialiser) declare an array of `T`. The rerelease declares string and struct (FTE-14)
  arrays with an inferred size (`rerelease-mg1/lights.qc` `const string LightStyles[] = {...}`,
  `rerelease-mg1/misc_corpses.qc` `poseInfo poses[] = { ... }`).
- **FTE-13.2** `name[i]` subscripts the array with a float index `i`. The rerelease uses both
  a loop variable and a field as the index (`rerelease-mg1/misc_corpses.qc`
  `poses[i].mdl`, `poses[self.style]`).
- **FTE-13.3** `name.length` is the element count as a float constant
  (`rerelease-mg1/lights.qc` `LightStyles.length`, `rerelease-mg1/misc_corpses.qc`
  `poses.length` in a `for` bound).
- **FTE-13.4** Progs encoding: FTEQCC lays an array out as consecutive globals and compiles a
  subscript to its array-access helper over vanilla opcodes (it does not use a version 7
  feature for the rerelease, FTE-1.1). The exact lowering is fixed by P2-06 and recorded in
  this section's vectors then.
- **FTE-13.5** **Withdrawn** 2026-10-30: it held each value of an aggregate initialiser to a
  literal, where FTEQCC copies any constant's words; replaced by FTE-13.10. An array of `N` elements of `T` takes `N` times `T`'s words in consecutive
  globals from the definition's offset; a vector array makes no `_x`, `_y` or `_z`
  definitions. An aggregate initialiser writes element `k` at word `k` times the element's
  words, each value a literal (a frame macro is its number). A literal never shares an
  array's word as it shares an initialised constant's (QC-20.2). Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseDefs`,
  `QCC_PR_ParseInitializerType`.
- **FTE-13.6** A subscript by a constant whole number `i` within the array is the global at
  the array's offset plus `i` times the element's words, with no statement: `QCC_RefNeedsCalls`
  returns false when `QCC_SRef_EvalConst(ref->index)` ("can short it"). A constant index
  outside the array, which FTEQCC warns of and reads anyway (WARN_BOUNDS), is not lowered.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseRefArrayPointer`, `QCC_RefNeedsCalls`.
- **FTE-13.7** **Withdrawn** 2026-10-30: it said a store through a subscript by a value is not
  lowered, which FTE-13.11 now lowers; replaced by FTE-13.12. A subscript by a float value on the
  vanilla opcodes, which have no `LOADA`, `GLOAD` or `FETCH_GBL`, calls the array's getter,
  `ArrayGet*NAME` of type `T(float)` (`QCC_LoadFromArray`, `accel` 0). The index is in words:
  `MUL_F` by the element's words when they are not 1 (`else if (t->size != 1)`), then `ADD_F` of a
  struct member's word (an `ADD_F` of 0 is left out here). The argument is stored with `STORE_F` to
  the first parameter and `CALL1` made. A vector array's index is divided by 3 first (`OP_DIV_F ...
  3`). A value of more than one word is read a word at a time, the index plus `w` for word `w`, each
  result stored with `STORE_F` to a temporary. A store through a subscript by a value needs the
  array's setter (`ArraySet*NAME`), which is not lowered. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_LoadFromArray`, `QCC_PR_ParseRefArrayPointer`.
- **FTE-13.8** A getter is made at the first subscript that needs it and emitted after every file
  (`QCC_PR_EmitArrayGetFunction` from `qccmain.c`'s loop over `ArrayGet*` definitions). Its
  parameter is `__indexg`. With bound checks on (`boundchecks` is a default flag) it has `IF` of
  `__indexg < 0` to the bounds error. Then comes `QCC_PR_ArrayRecurseDivideRegular` over the slots
  (the elements times their words, or a vector array's elements with a stride of 3):
  - One slot `min` is `LT __indexg, min+1`, `IFNOT` over the next statement and `RETURN` of its
    word.
  - More are halved at `mid = min + (max-min)/2`. When more than four remain, a `LT __indexg, mid+1`
    with `IFNOT` goes past the lower half.

  The bounds error calls `error` with `sprintf("bounds check failed (0 <= %g < %g is false)\n",
  __indexg, slots)` when the program defines `sprintf`, else with `"bounds check failed\n"`; then
  the last slot is returned and `DONE` ends the function. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_EmitArrayGetFunction`, `QCC_PR_ArrayRecurseDivideRegular`.
- **FTE-13.9** `name.length` is lowered as a float immediate of the element count. FTEQCC makes
  it an `int` constant (`QCC_MakeIntConst(arraysize)`), which the vanilla opcodes take only
  converted to a float, so the value read is the same; a deliberate divergence in the
  immediate's type. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseRefArrayPointer`.
- **FTE-13.10** An array of `N` elements of `T` takes `N` times `T`'s words in consecutive globals
  from the definition's offset; a vector array makes no `_x`, `_y` or `_z` definitions. An aggregate
  initialiser writes element `k` at word `k` times the element's words. Each value is a constant
  whose words are copied (`const int *srcdata = (const void*)QCC_SRef_EvalConst(tmp);`): a literal
  (a frame macro is its number), a constant's name, or an expression that folds to one. So `const
  float f[2] = { IT_AXE, IT_SHOTGUN };` holds the two constants' values. A literal never shares an
  array's word as it shares an initialised constant's (QC-20.2). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseDefs`, `QCC_PR_ParseInitializerType`, `QCC_PR_GenerateInitializerType`.
- **FTE-13.11** On the vanilla opcodes a store to an element by an index that is a value calls the
  array's setter, `ArraySet*NAME` of type `void(float, T)`. The setter is made at the first such
  store and emitted with the getters after every file, in the order the two kinds were made
  (`QCC_StoreToArray`; `qccmain.c` emits each `ArraySet*` definition by
  `QCC_PR_EmitArraySetFunction`). The statements are:
  - The index in words is read as a getter's is (FTE-13.12), then the value. A vector array's index
    is divided by 3 (`OP_DIV_F`).
  - `STORE_F` of the index to the first parameter.
  - The value is stored to the second by its type.
  - `CALL2`.

  A null value is a float 0, or `'0 0 0'` for a vector array. The setter has the parameters
  `indexs___` and `value___`. With bound checks on, it has `LT_F index, 0` and `IF`, then `GE_F
  index, slots` and `IF`, both to the bounds error. Then comes `QCC_PR_ArraySetRecurseDivide` over
  the slots:
  - One slot `min` is `LT_F index, min+1`, `IFNOT` over three statements (`st->b.ofs = 3;`),
    `STORE_V` of the value for a vector array or else `STORE_F` to the slot's word, and `RETURN`.
  - More are halved at `mid = min + (max-min)/2`. When more than four remain, `LT_F index, mid+1`
    and `IFNOT` go past the lower half.

  The bounds error calls `error("bounds check failed\n")`, and `DONE` ends the function. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_StoreToArray`, `QCC_PR_EmitArraySetFunction`, `QCC_PR_ArraySetRecurseDivide`.
- **FTE-13.12** A subscript by a float value on the vanilla opcodes, which have no `LOADA`, `GLOAD`
  or `FETCH_GBL`, calls the array's getter, `ArrayGet*NAME` of type `T(float)` (`QCC_LoadFromArray`,
  `accel` 0). The index is in words: `MUL_F` by the element's words when they are not 1 (`else if
  (t->size != 1)`), then `ADD_F` of a struct member's word (an `ADD_F` of 0 is left out here). The
  argument is stored with `STORE_F` to the first parameter and `CALL1` made. A vector array's index
  is divided by 3 first (`OP_DIV_F ... 3`). A value of more than one word is read a word at a time,
  the index plus `w` for word `w`, each result stored with `STORE_F` to a temporary. A store through
  a subscript by a value calls the array's setter (FTE-13.11). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_LoadFromArray`, `QCC_PR_ParseRefArrayPointer`.
- **FTE-13.13** **Withdrawn** 2026-11-22: it wrote a struct's member that is an array as one
  definition and a member that is a struct with its header. The pinned FTEQCC writes each element of
  the one and only the members of the other. Replaced by FTE-13.19.
- **FTE-13.14** A field's definition is written only for a constant field at file level, a
  static one or one initialised (`else if (def->type->type == ev_field && def->constant &&
  (!def->scope || def->isstatic || def->initialized)) { QCC_GenerateFieldDefs(def, def->name, 0,
  def->type->aux_type); continue; }`), so a parameter of a field type, `void(.string field)
  f`, makes no field definition. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qccmain.c`, `QCC_WriteData`.

- **FTE-13.15** An element store by a value's index, `arr[i] = x`, is `QCC_StoreToArray`'s
  `QCC_PR_GenerateFunctionCall2` of the setter. The index is stored to the first slot. The value is
  stored to the second by its size (`STORE_F` for one word, `STORE_V` for three) whatever its type.
  A call's value is first copied out of the return global to a temporary after the index's store
  (`arr[i] = f(x)` is `STORE_F i`, `STORE_F` of the return global to a temporary, `STORE_F` of it to
  the second slot, `CALL2`). A call's value as the index is stored straight from the return global.
  The functions `QCC_PR_EmitArrayGetFunction` and `QCC_PR_EmitArraySetFunction` emit store every
  one-word argument of the calls they make, `error`'s message and `sprintf`'s format among them,
  with `OP_STORE_F`. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_StoreToArray`, `QCC_PR_GenerateFunctionCall2`,
  `QCC_PR_EmitArrayGetFunction`, `QCC_PR_EmitArraySetFunction`.
- **FTE-13.16** An array's size is read as an expression (`arraysize = QCC_PR_IntConstExpr();`,
  whose `QCC_PR_Expression(TOP_PRIORITY, 0)` parses it and `QCC_SRef_EvalConst` takes its value). So
  each literal in it is an immediate (`QCC_PR_ParseImmediate`) made before the array's globals, in
  the order written, and shared by every later use of the same value: `float arr[4]; string
  sarr[3];` lays out the immediate `4`, `arr`'s four words, the immediate `3` and `sarr`'s three. A
  statement that writes past an element, such as `MUL_FV` into `arr[3]` (FTE-13.15), reaches those
  neighbours. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseDefs`, `QCC_PR_IntConstExpr`.
- **FTE-13.18** A field access as a statement of its own, `self.ff;` or `e.v.y;` (parenthesised or
  not), reads its entity, and a computed field `e.(f);` its field, and loads nothing. The
  statement's expression is a reference that nothing converts to a value. `QCC_PR_DiscardRef` frees
  its base and index (`QCC_FreeTemp(ref->base); if (ref->index.cast) QCC_FreeTemp(ref->index);`). A
  parenthesised field with a component, `(e.v).y;`, loads the vector first, as FTE-9.3 converts the
  parenthesised field. The warning is FTEF-18.25's. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_DiscardExpression`, `QCC_PR_DiscardRef`.
- **FTE-13.19** FTEQCC writes no definition for an array's head, only for its elements
  (`QCC_WriteData`: "the head of an array/struct is never written. only, its member fields are.").
  Each is made by `QCC_PR_DummyDef` and named `NAME[i]` (`QC_snprintfz(array, sizeof(array), "[%i]",
  a);`) at the element's first word, typed as the element:
  - An element of an array of structs is `ev_struct` (14 in `progslib.h`'s `etype_t`), followed by
    each member's definition, `NAME[i].member`.
  - An element of an array type is as FTEF-5.8 says.
  - A vector array's elements have no `_x`, `_y` or `_z`.

  A struct value, global or local, is written as its members alone, `NAME.member`:
  - a member that is a struct as its own members, `NAME.member.inner`;
  - a member that is an array as each of its elements, `NAME.member[i]`, with no definition for the
    member itself.

  So `string s[2];` writes `s[0]` and `s[1]`, a local `pose p;` of a struct of `mdl` and `frame`
  writes `p.mdl` and `p.frame`, and a `struct S { float a[2]; } s;` writes `s.a[0]` and `s.a[1]`.
  This profile writes an element of an array of unions other than an array type as a struct's, as
  the model keeps no union apart from a struct. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qccmain.c`,
  `QCC_WriteData`; `engine/qclib/qcc_pr_comp.c`, `QCC_PR_DummyDef`.
- **FTE-13.17** A subscript by a value as a statement of its own, `arr[i];` (parenthesised or
  not), computes its index (FTE-13.12: `BITAND` for `i & 3`, and `MUL_F` by the element's
  words for a vector array) and calls no getter: the statement's expression is a reference
  (`QCC_PR_RefExpression`) that nothing converts to a value, and `QCC_FreeTemp` releases its
  index. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseStatement`, `QCC_PR_RefExpression`.

## FTE-14 `typedef struct` and member access

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs`/`QCC_PR_ParseStruct` and the typedef handling,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has `void`, `float`, `vector`, `string` and `entity` only (QC-10.1): no
`struct`, no `typedef`, no user-named aggregate type.

### Behaviour

- **FTE-14.1** `typedef struct { T1 f1; T2 f2; ... } Name;` defines an aggregate type `Name`
  with the named fields, in declaration order. The rerelease defines one
  (`rerelease-mg1/misc_corpses.qc` `typedef struct { string mdl; float frame; } poseInfo;`).
- **FTE-14.2** `Name v;` declares a value of the type; `v.f` reads field `f`. The rerelease
  reads struct fields through an array element (`poses[self.style].mdl`,
  `poses[i].frame`).
- **FTE-14.3** A struct initialiser `{ a, b }` gives its fields in order, and an array of
  structs (FTE-13) is initialised with one such brace group per element.
- **FTE-14.4** Progs encoding: a struct value occupies the sum of its fields' sizes in
  consecutive globals; field access is a fixed offset. No version 7 feature is used for the
  rerelease (FTE-1.1); the exact layout is fixed by P2-06 and recorded then.
- **FTE-14.5** A struct value takes its layout's words (FTEF-6.13). `v.f` is the global at `v`'s
  offset plus the member's word, read and stored with no statement of its own. An array element's
  member `a[i].f` is the element's word plus the member's (FTE-13.6, FTE-13.12). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseRefArrayPointer`.
- **FTE-14.6** A struct value stored to another of its type is copied a word group at a time,
  `STORE_V` for each three words and `STORE_F` for the rest. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_StoreSRefToRef`.
- **FTE-14.7** A struct's aggregate initialiser `{ a, b }` writes each member's value at its
  word in order, an array of structs one brace group per element (FTE-13.10). Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseInitializerType`.

- **FTE-14.8** **Withdrawn** 2026-11-19: it said a struct local's initialiser is copied a
  word at a time by `STORE_FLD`, which is so only of a struct of two words on a target
  without `OP_STORE_I64`; replaced by FTE-14.9.
- **FTE-14.9** A local's initialiser that is no constant is stored by
  `QCC_PR_GenerateInitializerType`'s loop over the local's words:
  - While three or more are left, it is `OP_STORE_V` (`if (type->size - i >= 3) { rhs.cast =
    def.cast = type_vector; ... OP_STORE_V`).
  - For two left, it is `OP_STORE_I64` (`else if (type->size - i >= 2) ... OP_STORE_I64`), which a
    target without it writes as `OP_STORE_FLD` of each word (FTEF-27.20).
  - One left is stored by the local's basic type: `OP_STORE_FNC`, `OP_STORE_S`, `OP_STORE_ENT`,
    `OP_STORE_FLD`, `OP_STORE_I` for an integer, or else `OP_STORE_F`, a pointer's too.

  For example:
  - `poseInfo pose = poses[i];` of a struct of two words is two `STORE_FLD` on the standard target,
    as Dimension of the Past's `misc_corpse` initialises its `pose`.
  - A struct of five words is `STORE_V` and two `STORE_FLD` there, and `STORE_V`, `STORE_I64` on an
    FTE target.
  - One of four is `STORE_V`, `STORE_F`.
  - A double is the pair's store, where an assignment of one copies it by its size (FTEF-2.13).

  An assignment `a = b;` of struct values is FTE-14.6's. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_GenerateInitializerType`.
- **FTE-14.10** A local struct's or union's braces, `P p = { a, b };`, are read by
  `QCC_PR_ParseInitializerType_Internal` ("structs go recursive") a member at a time. Each value is
  its member's, in the members' order, or with `{ .name = value, ... }` the member named
  ("designated initialisers"). It is read by `QCC_PR_Expression(TOP_PRIORITY, EXPR_DISALLOW_COMMA)`
  and cast to the member's type by `QCC_EvaluateCast(tmp, type, true)` with the cast's warning (a
  float for a vector member is `OP_MUL_FV` by `'1 1 1'`, or a vector constant). It is stored to the
  member's words by `QCC_PR_GenerateInitializerType` as FTE-14.9 says. Or it is folded into the
  statement that made it, unless that statement's result is wider (DIFF-14.11). A `const` local's
  braces are its value at compile time instead, as an array's are. A member's own braces are read as
  its type's:
  - A struct's or a union's are read so.
  - A vector's are read as up to three floats ("vectors can be treated as an array of 3 floats"),
    each cast and stored or folded so and a word none is given not filled, as a vector local's own
    braces are.
  - An array's are read as its elements'.

  Each member is marked at its word, `isinited[def.ofs] |= ...`, and then "anything not already set
  needs to be filled with a default value". Each member at a word not marked is stored
  `QCC_MakeIntConst(0)` by its own type, once. So a union's other members are not stored, and of an
  array member only the first element is. So `struct Out { float a; struct In in; vector v; float
  xs[2]; }` with `Out o = { 1 };` is `STORE_F`, two `STORE_FLD` for the two words of `in` on the
  standard target, `STORE_V` and one `STORE_F`. The parts are positional, walking every member of
  `type->params`, or all designated ("designated initialisers require all members to be initialised
  the same way"). The model follows only braces whose every member starts at a word. It refuses
  those of a struct with a bitfield, an 8- or 16-bit integer or an unnamed member, which it does not
  place. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseInitializerType_Internal`,
  `QCC_PR_GenerateInitializerType`.

## FTE-15 `enum`

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseEnum`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has no `enum`; the word is read as a name and is "not a type" (QC-11).

### Behaviour

- **FTE-15.1** `enum { A, B, C };` declares named float constants starting at 0 and
  increasing by one, like a sequence of `const float` (FTE-10). The rerelease uses the bare
  form and the typed forms `enum : int { ... }` and `enum class Name : int { ... }`
  (`rerelease-mg1/lights.qc`, `rerelease-mg3/defs.qc`, `rerelease-hipnotic/defs.qc`).
- **FTE-15.2** An explicit value `A = n` sets the running value; the next unvalued name is
  `n + 1`. QuakeC floats hold these, so `: int` and `enum class` names resolve to the same
  float constants; the `: int` and `class` are accepted and otherwise ignored for a version
  6 target.
- **FTE-15.3** Progs encoding: each name is a folded float constant (FTE-10.4); an `enum`
  contributes no global of its own.
- **FTE-15.4** `enum Name { ... }` also names a type, `Name`, which declares parameters and
  variables of the enum: `QCC_PR_ParseEnum` reads the name (`name = QCC_PR_ParseName();`) and
  makes it a type (`enumtype = QCC_PR_NewType(name, basetype->type, true);`). The rerelease
  declares `enum UpgradeType { ... }` and `float GetUpgradeAmount(UpgradeType Type)`
  (`rerelease-mg3/defs.qc`, `rerelease-mg3/mg3_upgrades.qc`).
- **FTE-15.5** Each item of an `enum` is a constant global made in the order the items are
  written and initialised with the item's value. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseEnum`.
- **FTE-15.6** A named enum's type stands for its base type, and a typedef's name for its type,
  so a parameter `UpgradeType t` is a float: `QCC_PR_NewType(name, basetype->type, true)`.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseEnum`.
- **FTE-15.7** An `enum : int` item read where the vanilla opcodes take a float is the float
  its value converts to, C's `(float)` of the integer (`QCC_SupplyConversion` of a constant
  makes the converted constant). Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_SupplyConversion`.
- **FTE-15.8** A number literal initialising an `int` or `unsigned` global is the integer C's
  conversion of the float gives (`QCC_SupplyConversion` of a constant), not the float's bits.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_SupplyConversion`.
- **FTE-15.9** A literal is a definition named `IMMEDIATE` (`QCC_PR_ParseImmediate`), so a
  constant initialised with one has two records at its offset: `const float K0 = 1;` writes
  `K0` and then `IMMEDIATE`, both at `K0`'s slot, and `x = 1` reads that slot. An `enum`
  item's value is made an immediate first (`QCC_MakeFloatConst(iv)`) and the item a name
  for it, which the progs never lists: `enum { EN_A, EN_B = 3, EN_C }` writes three
  `IMMEDIATE` records, `0`, `3` and `4`. This compiler writes the item's own record after its
  `IMMEDIATE`, so a slot's first record is the same as FTEQCC's; a definition nothing refers
  to, which FTEQCC leaves out (DIFF-12.11), keeps its record here. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseImmediate`, `QCC_PR_ParseEnum`, `QCC_PR_ParseDefs`.

## FTE-16 `#pragma` directive

**Source:** `qcc_pr_lex.c`, `QCC_PR_Precompiler` (the `pragma` case), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

This project's vanilla preprocessor (QC-9) handles `#include`, `#define`, `#undef`, `#ifdef`,
`#ifndef`, `#else` and `#endif`, which the rerelease also uses and which stay vanilla; QC-9.9
makes any other directive an error. `#pragma` is that other directive, and QC-9's note
assigns it here.

### Behaviour

- **FTE-16.1** `#pragma name args` is a compiler directive. The rerelease uses
  `#pragma warning disable F317` and `#pragma warning enable F317`
  (`rerelease-mg1/misc_corpses.qc`), which turn one FTEQCC warning off and on around a block.
- **FTE-16.2** A `#pragma` this compiler does not recognise is accepted and ignored with a
  warning, so unknown build-time hints do not stop a compile. `#pragma warning` is recognised
  and adjusts whether the named diagnostic is reported.
- **FTE-16.3** `#pragma` produces no tokens and no progs output; it affects only diagnostics
  and the build.

## FTE-17 C-style function declarations

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseDefs` and `QCC_PR_ParseInitializerType` (the function
case), fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` declares a function only as `rettype(params) name` (QC-10.3), wants `=`, `,` or `;`
after the name (QC-11.1), and takes a builtin number greater than 0 (QC-13.3). The rerelease's
`defs.qc` and code also use C's order, `void makevectorsfixed(vector ang);`, define functions
with no `=` (`void InitLightStyles() { ... }` in `rerelease-mg3/lights.qc`), and bind engine
builtins by name, `void localsound( entity client, string sample ) = #0:ex_localsound;`.

### Behaviour

- **FTE-17.1** `rettype name(params)` declares `name` with the function type
  `rettype(params)`: after the name `QCC_PR_ParseDefs` reads
  `if (QCC_PR_CheckToken("("))` ... `type = QCC_PR_ParseFunctionType(false, type);`. The type is
  the one `rettype(params) name` declares, so a C-style definition and a vanilla prototype
  (`void() InitLightStyles;` in `rerelease-mg3/world.qc`) are the same function (QC-11.5).
- **FTE-17.2** **Withdrawn** (P2-133, #574): it let a `[` right after a function declarator's
  name be its state header, but `QCC_PR_ParseDefs` reads the array suffix there first, for every
  type, so an array of functions was refused; replaced by FTE-17.7.
- **FTE-17.3** The `;` after a function declaration is optional: `QCC_PR_ParseDefs` ends with
  `if (type->type == ev_function) QCC_PR_CheckTokenComment (";", ...)`, which takes a `;` if
  there is one. A `;` before a definition is skipped (`while (QCC_PR_CheckToken(";")) ;` at the
  start of `QCC_PR_ParseDefs`), so `};` after a body is also accepted.
- **FTE-17.4** A builtin initialiser is `#number` or `#number:name`, and the number may be 0:
  `QCC_PR_ParseInitializerType` takes any integral immediate
  (`pr_immediate._float == (int)pr_immediate._float`), then
  `if (!*fname && QCC_PR_CheckToken (":")) QC_strlcpy(fname, QCC_PR_ParseName(), ...)`; the
  name is the engine's name for the builtin. The rerelease binds its `ex_` extensions this way.
- **FTE-17.5** A function's builtin initialiser may also start with `:` in place of `#`. The engine
  name may also stand in place of the number. A string literal after `#` or `:`, or a name after
  `:`, is the name, and the number is then 0. `QCC_PR_ParseInitializerType_Internal`
  (`qcc_pr_comp.c`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`), when `if (type->type
  == ev_function && pr_token_type == tt_punct)`, reads `if (QCC_PR_CheckToken ("#") ||
  QCC_PR_CheckToken (":"))`, with `int binum = 0;`, then the number of FTE-17.4, `else if
  (pr_token_type == tt_immediate && pr_immediate_type == type_string) QC_strlcpy(fname,
  pr_immediate_string, sizeof(fname)); else if (pr_token_type == tt_name) QC_strlcpy(fname,
  pr_token, sizeof(fname));`, and a `:name` after it only `if (!*fname && QCC_PR_CheckToken (":"))`,
  so `#"a":b` and `:a:b` are errors. A name directly after `#` never reaches it: `QCC_PR_Lex`
  (`qcc_pr_lex.c`) reads `#` and a letter as a macro use, and with no such macro reports "Explicit
  precompiler usage when not defined %s"; this profile reports it as `E0209`. By FTE-17.2's
  `pr_token[0] == ':'` the `:` form may follow a function declarator with no `=`, and only a
  function takes it. The pinned FTEQCC, built by `cargo xtask oracles build`, compiles `void(string
  s, ...) bp = #"ex_bprint";`, `= :ex_bprint3;`, `= :5;`, `= :"ex_bprint4";`, `= :0:ex_bprint5;` and
  `void(string s, ...) bx :ex_bprint6;` with 0 warnings, and rejects `= #"ex_a":ex_b;`, `=
  :ex_a:ex_b;`, `= #ex_bprint2;` and `float fx = :ex_bprint7;`. The vanilla profile reads none of
  these forms (QC-13.3).
- **FTE-17.6** The number of a builtin initialiser is FTEQCC's `binum`, which depends on the
  literal's type (FTEF-3.1):
  - A `float` literal is bound as in QC-13.10, `(int)` of its value once that value is whole and
    from -2^31 to 2^31 - 1. So `#123456789` is 123456792.
  - An integer literal with the `i` suffix is its `int`, the whole number kept to 32 bits. So
    `#16777217i` is 16777217 and `#4294967313i` is 17.
  - A literal with a `u` or `l` suffix is "Bad builtin immediate" (`E0209`).

  `QCC_PR_ParseInitializerType_Internal` (`qcc_pr_comp.c`,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`) reads `if (pr_token_type ==
  tt_immediate && pr_immediate_type == type_float && pr_immediate._float ==
  (int)pr_immediate._float) binum = (int)pr_immediate._float; else if (pr_token_type == tt_immediate
  && pr_immediate_type == type_integer) binum = pr_immediate._int;`. It then reads the string and
  name of FTE-17.5, `else QCC_PR_ParseError (ERR_BADBUILTINIMMEDIATE, "Bad builtin immediate");`.
  `QCC_PR_LexNumber` (`qcc_pr_lex.c`) gives the types:
  - a number with no suffix and no fraction `float` (`pr_immediate._float = (float)(num*sign);`);
  - an `i` suffix `type_integer` with `pr_immediate._int = num;`;
  - a `u` or `l` suffix `type_uint`, `type_int64` or `type_uint64`, which no branch takes.

  The pinned FTEQCC binds `#16777217i` as 16777217, `#0x1000001i` as 16777217 and `#4294967313i` as
  17, and rejects `#16u`, `#16l` and `#16ll`; built for arm64 it binds `#2147483648` as 2147483647,
  where the x86 result of VM-9.2 is the rule.
- **FTE-17.7** A function declarator's body, state header or builtin may follow it without `=` once
  its array suffixes are read: after the name `QCC_PR_ParseDefs` runs `if (!arraysize &&
  QCC_PR_CheckToken ("[")) { dynlength = QCC_PR_ParseDefArray(&type, name, istypedef,
  istypedef||isstatic);` for every type, and only then `isinitialised = QCC_PR_CheckToken ("=") ||
  ((type->type == ev_function) && (pr_token[0] == '{' || pr_token[0] == '[' || pr_token[0] ==
  ':'));`. So a `[` right after the name is the array suffix: `void() h = {}; void() g[2] = { h, h
  };` declares an array of two functions. So do:
  - `g[]`, `*g[2]` and `void(float a) g[2]`;
  - it with `static`, `var` or `const`, or with `{ h }` or `{}`;
  - a two-dimensional one with braces per dimension (`g[2][2] = { { h, h }, { h, h } }`, and `{ h,
    h, h, h }` is "expected {, found h", FTEF-19.8);
  - one through a typedef (`typedef void() fn; fn g[2] = { h, h };`, `fn *g[2]`, `typedef fn fns[2];
    fns g = { h, h };`).

  `g[0]()` calls an element. One with no initialiser, `void() x[2];`, holds functions with no body
  ("function x has no body", FTEF-17.11). `void() g [1, g] {};` and `$frame a1 void() g [$a1, g] {
  };` are refused, `1, g` being no array size. With no suffix the body, state header and builtin
  follow as before, in both orders, `void InitLightStyles() { ... }` and `void(entity e) remove {
  ... }` (`rerelease-mg1/defs.qc`), `void() g = [1, g] {};`, `void() g { };` and `void() g : 6;`.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseDefs`.

## FTE-18 Parameter lists

**Source:** `qcc_pr_lex.c`, `QCC_PR_ParseFunctionType`,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` has `(...)` only as the whole list (QC-10.4), a parameter is a vanilla type and a
name (QC-10.3), and nothing follows the name.

### Behaviour

- **FTE-18.1** `...` may end a list after named parameters: each parameter begins with
  `if (QCC_PR_CheckToken ("..."))`, which, with no type after it, sets `ftype->vargs = true`
  and ends the list. The rerelease declares `void(string s, ...) bprint = #0:ex_bprint;`.
- **FTE-18.2** A parameter may have a default value, `type name = value`:
  `if (QCC_PR_CheckToken("=")) paramlist[numparms].defltvalue =
  QCC_PR_ParseDefaultInitialiser(paramlist[numparms].type);`. The rerelease writes
  `float(entity e) predicate = (float(entity e))SUB_True` (`rerelease-mg1/subs.qc`).
- **FTE-18.3** A parameter's type is read by `QCC_PR_ParseType`, so it may be a type name the
  program defined, such as the named enum (FTE-15.4) of `float GetUpgradeAmount(UpgradeType
  Type)` (`rerelease-mg3/mg3_upgrades.qc`).
- **FTE-18.4** A call reads every argument before it stores any to a parameter slot
  (`QCC_PR_ParseFunctionCall` collects the arguments as references, which
  `QCC_PR_GenerateFunctionCallRef` copies to the slots). A call's value among them is copied out of
  the return global to a temporary where a later argument's call clobbers it, after that call's own
  argument stores (FTE-18.13). So a call in an argument overwrites no slot an earlier argument
  filled. An argument past the last parameter is read and ignored. `f(g(1), g(2))` is `STORE_F 1`,
  `CALL1 g`, `STORE_F 2`, `STORE_F` of the return global to a temporary, `CALL1 g`, `STORE_F` of the
  temporary to the first slot, `STORE_F` of the return global to the second, `CALL2 f`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseFunctionCall`, `QCC_PR_GenerateFunctionCallRef`.
- **FTE-18.5** A call's value as the left operand of a binary operator is copied out of the return
  global before a call in the right operand overwrites it. The value is an alias of `OFS_RETURN`
  (`QCC_GetAliasTemp`). Before each call `QCC_ClobberDef` copies the aliases still in use to
  temporaries. So `f() + g()` adds `f()`'s value to `g()`'s, where id's `qcc` adds `g()`'s to itself
  (QC-18.6). For `x = f() + g();` the pinned FTEQCC (`-Tid`) writes `CALL0 f`, `STORE_F` of the
  return global to a temporary, `CALL0 g` and `ADD_F` of the temporary and the return global. It
  writes the same for `==` and `%`. It writes no copy for `f() + 2`, where no call follows: `ADD_F`
  of the return global and the constant. `qc-codegen` does the same (FTE-18.13). The rerelease's
  `dog_bite` (`rerelease/monsters/rottweiler.qc`) sums `random() + random() + random()`.

  The copy's statement depends on the type that the called function returns:

  - a vector and a variant: `STORE_V`, of three words;
  - an `__int64`, a `__uint64` and a `__double`, through a typedef or an enum too: `STORE_I64`, of
    two words, or two `STORE_FLD` on a target without `STORE_I64` (FTEF-27.20);
  - every other type: `STORE_F`, of one word.

  The last item includes a struct, a union and an accessor type of any size. So a word of them past
  the first is lost when a later call overwrites the return global. This compiler copies the same.
  The temporary has all the words of the type. `vectors/dialect-fteqcc-rerelease/call-values.qc`
  has a case for each type (DIFF-14.15). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_GetAliasTemp`, `QCC_ClobberDef`.
- **FTE-18.6** A QC function with `...` copies the parameter slots after its named ones into a
  static array of 24 vectors, `__va_list`, as its first statements, for `va_arg` to read
  (`QCC_PR_ParseImmediateStatements`: `int maxvacount = 24;`, `va_list = QCC_PR_GetSRef(type_vector,
  "__va_list", pr_scope, true, maxvacount, ...)` and for each `i` a store of slot `i + num_parms`):
  `STORE_V` of each slot to `__va_list`'s element `i`, a slot below 8 being `OFS_PARM0 + 3 * u` and
  a later one a vector global `$parmN` made the first time it is needed. The array is a static of
  the function (`saved` is set and `pr_scope` the function). So it takes the next globals when the
  body is read, before the function's parameters and locals, which FTEQCC lays out after every
  function's statics (`QCC_UnmarshalLocals`). The record's `parm_start` is above it and its `locals`
  count it out. `rerelease-mg3`'s `float(...) SUB_True` makes one, written as its 24 elements
  (FTE-13.19), and a variadic function with no body use of `va_arg` makes one all the same. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseImmediateStatements`.
- **FTE-18.7** A call passes a parameter's default value where its argument is left empty,
  `f(a, , c)` (`else if (arg < t->num_parms && (QCC_PR_PeekToken (",") || QCC_PR_PeekToken
  (")"))) ... e = QCC_DefToRef(&parambuf[arg], func.cast->params[arg].defltvalue);`), and for
  each parameter after the last argument that has a default and is not `optional` (`while (arg
  < np && func.cast->params[arg].defltvalue.cast && !func.cast->params[arg].optional)`), stored
  to its slot as an argument is: `rerelease-mg1`'s `GetFogInfoEntity(source)` passes its
  `.string field = fog_info_entity`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseFunctionCall`.
- **FTE-18.8** With `-Fautoproto` a default value that names a definition is no default. The first
  pass reads the function's type, which the second keeps (FTEF-19.6's comparison accepts a default
  where the other has none), and initialises nothing. So `QCC_PR_ParseDefaultInitialiser` finds the
  value uninitialised and gives none (`if (!ref.sym->initialized) { if (autoprototype) return
  nullsref; ...`). A call then passes nothing for it (FTE-18.7 stops at a parameter without a
  default), and `rerelease-mg3`'s `SUB_CountTargets(self)` leaves its `predicate = (float(entity
  e))SUB_True` slot as it was, which FTEQCC's program then calls. A literal, an immediate the first
  pass makes initialised, stays the default. So does a field, which its declaration gives its offset
  in the first pass (`rerelease-mg3`'s `GetFogInfoEntity(e)` passes `.string field =
  fog_info_entity`). An enum item, which the first pass also initialises, is not modelled as one.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseDefaultInitialiser`.
- **FTE-18.9** Each argument is stored to its parameter slot by its own size once every argument is
  read (`if (args[i].ref.cast->size == 3) ... OP_STORE_V ... else if (args[i].ref.cast->size == 1)
  ... OP_STORE_F`), so a one-word argument leaves the slot's other two words as they were, where
  vanilla `qcc` stores every argument by `STORE_V` (QC-18.3). The size is the argument's after its
  cast to the parameter's type:
  - A `__variant` parameter, a field of `__variant` included, is three words. So Copper's
    `clientstat(STAT_KEYCOUNTS, 2, worldtype)` stores the float `worldtype` with `STORE_V`.
  - A null passed to a `vector` parameter is the vector constant `'0 0 0'`, three words
    (FTEF-29.16).
  - A float argument of an `int` parameter is converted as it is read (`QCC_SupplyConversion` in
    `QCC_PR_ParseFunctionCall`). A constant is converted at compile time (`QCC_MakeIntConst`). Any
    other value is converted by the program's `ftoi`: `STORE_F` of it to the first slot and `CALL1
    ftoi` before the call's own stores, the return global then the argument (FTEF-26.3; crmod7's
    `uri_get_callback` passes `data ? strlen(data) : 0` to an `__int`).

  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_GenerateFunctionCallRef`, `QCC_PR_ParseFunctionCall`.
- **FTE-18.10** A bare `return;` in a function that returns a value returns a local named `ret*` of
  the return type. It is made at the first such `return` and returned by every later one (`if
  (!pr_scope->returndef.cast) { //but if it does, allocate a local that can be return=foo; before
  the return. depend upon qc's null initialisation rules for the default value. pr_scope->returndef
  = QCC_PR_GetSRef(pr_scope->type->aux_type, "ret*", pr_scope, true, 0, GDF_NONE);` and
  `QCC_PR_Statement (&pr_opcodes[OP_RETURN], pr_scope->returndef, ...)`). In a `void` function it
  returns 0. A body that made the local ends with one more `RETURN` of it before `DONE` (`if
  (f->returndef.cast && f->type->aux_type->size <= type_vector->size) { ... QCC_PR_Statement
  (&pr_opcodes[OP_RETURN], f->returndef, nullsref, NULL)); }` at the function's end), so `float() f
  = { if (x) return; return; };` has three `RETURN ret*`. `rerelease-hipnotic`'s and
  `rerelease-rogue`'s `FindTarget` return so. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_ParseStatement`, `QCC_PR_ParseImmediateStatements`.

- **FTE-18.11** An argument may still be a reference to an entity's field when the call is
  generated, `e.f`, `e.v.y` or `e.v[1]` (FTE-9.5), its entity read. It is then loaded straight into
  its parameter slot, `LOAD_V` for three words and `LOAD_F` for one whatever the field's type (`case
  REF_FIELD: ... copyop[2] = OP_LOAD_V; ... copyop[0] = OP_LOAD_F;` in
  `QCC_PR_GenerateFunctionCallRef`'s loop that writes the arguments into temps). The loads are in
  argument order, after every argument's own statements and before any argument is stored. So
  `setorigin(targ, targ.owner.origin)` is `LOAD_ENT targ owner`, `LOAD_V` of the temporary's
  `origin` into the second slot, `STORE_F targ` to the first, `CALL2`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_GenerateFunctionCallRef`.
- **FTE-18.12** A store whose value is the temporary the statement before wrote writes that
  statement to the store's target instead, `opt_assignments` (`-O1`, a default optimisation): `if
  (OpAssignsToC(statements[numstatements-1].op) && opt_assignments && var_a.cast && var_a.sym ==
  statements[numstatements-1].c.sym && var_a.ofs == statements[numstatements-1].c.ofs) { if
  (var_a.cast->type == var_b.cast->type) { if (var_a.sym && var_b.sym && var_a.sym->temp &&
  var_a.sym->refcount==1) { statement = &statements[numstatements-1]; statement->c = var_b; ...
  return var_b;` in `QCC_PR_StatementFlags`. It applies to:
  - a parameter slot (`foo(x - 1, x)` is `SUB_F x 1` into the first slot, `STORE_F x` to the second;
    `foo(x, x - 1)` stores both, the `SUB_F` no longer the statement before);
  - any word of a definition, a local vector's component (`offset_z = x * -1` is `MUL_F` into the
    word);
  - a `?:`'s temporary (`x = c ? a / b : d` is `DIV_F` into the temporary);
  - a vector constructor's word;
  - the first slot of the calls `%`, `<<` and an array's index make (FTE-19.8, FTE-19.11, FTE-13.8).

  It never applies:
  - when the temporary is read again later, as a struct element's index is for its second word;
  - when the value is a definition's word read as a value (an element at a constant index,
    `as_finalammo = shellqty[9]`);
  - when the statement before is a call, whose value is an alias (FTE-18.13);
  - to a `?:`'s temporary from the other arm, which wrote it too.

  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_StatementFlags`, `QCC_CollapseStore`.
- **FTE-18.13** A call's value is an alias of the return global (`QCC_GetAliasTemp`), read in place
  until a clobber copies it: `QCC_ClobberDef` copies every alias still referenced to a temporary of
  its type, by the statement FTE-18.5 names, and points its later reads at the temporary. The
  clobbers are:
  - Before a function call is generated (`QCC_ClobberDef(&def_ret)` and `QCC_LockActiveTemps` in
    `QCC_PR_GenerateFunctionCallSref`, after that call's argument stores).
  - Before a statement a caller asks for, a patched `IF`, `IFNOT` or `GOTO` (`if (outstatement)
    QCC_ClobberDef(NULL);` before the statement is made in `QCC_PR_StatementFlags`). So `if (f())`
    is `CALL0`, `STORE_F` of the return global to a temporary and `IFNOT` of it, and `switch (f())`
    the same before its `GOTO` (FTE-3.5).
  - At the start of every statement (`QCC_ClobberDef(NULL); //make sure any conditionals don't weird
    out.`).

  An alias is freed when a statement reads it (`QCC_FreeTemp` of the operands in
  `QCC_PR_StatementFlags`) or an expression statement discards it. So `x = f() + 2` and `f(); g();`
  copy nothing. Other cases are:
  - An assignment expression keeps its value readable (`QCC_StoreSRefToRef` with `readable`). So
    `while ((line = fgets(f)))` copies before its `IFNOT`, but a `for`'s condition reads the value
    itself.
  - The two `STORE_FLD` that an `OP_STORE_I64` is written as (FTEF-27.20) do not free the alias. So
    after `x = f();` of an `__int64` the next statement copies the value once more.
  - A value stored to an array by its setter is still live when the setter is called, so the call
    copies it, whether the program reads it again or not. An index that is still a call's value is
    read by the store or the call, and is not copied. So `arr[f()] = x` copies nothing, and
    `arr[f()] = g()` copies both.
  - A dropped `NOT` (FTEF-34.16) gives the alias back to the `IF` (`QCC_ForceUnFreeDef(var_a.sym)`).
    So `if (!f())` is `CALL0`, `STORE_F` of the return global to a temporary and `IF` of it.
  - The `^` emulation (FTE-19.12) frees only one of an operand's two references. So `seedval ^=
    magicshift(...)` leaves the call's value live and the next call copies it.
  - A function's end drops its aliases (`QCC_PurgeTemps`).

  Under FTEQCC an alias keeps the type of its own call; under id's `qcc` the return global is
  retyped by the last call (QC-18.6). Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_GetAliasTemp`, `QCC_ClobberDef`, `QCC_PR_StatementFlags`, `QCC_PR_ParseStatement`,
  `QCC_PR_GenerateFunctionCallSref`.

## FTE-19 Further operators

**Source:** `qcc_pr_lex.c`, `pr_punctuation[]` and `pr_punctuationremap[]`; `qcc_pr_comp.c`,
`QCC_PrioritiseOpcodes`, `QCC_PR_RefTerm` and `QCC_PR_RefExpression`,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc`'s punctuation is QC-7.1; `~`, `^` and the rest below are "Unknown punctuation"
(QC-7.2), and an expression term has no prefix operator but `!` (QC-15.7). The rerelease clears
and sets flags with `self.flags &~= FL_ONGROUND` and `other.flags (+) FL_INSHELTER`
(`rerelease-mg1/weapons.qc`, `rerelease-mg1/triggers.qc`), uses `self->effects`
(`rerelease/client.qc`), `~` (`rerelease-mg1/items_runes.qc`), `-fabs(...)`
(`rerelease-mg1/rotate.qc`) and a cast (FTE-18.2).

### Behaviour

- **FTE-19.1** FTEQCC's punctuation adds, among others, `->`, `~`, `^`, `<<`, `>>`, `&=`, `|=`,
  `^=`, `&~=`, `<<=`, `>>=`, `(+)` and `(-)`, tried before shorter punctuation as its table
  says: "longer symbols must be before a shorter partial match". `^` is exclusive or, `<<` and
  `>>` shift, and each `op=` stores `a op b` back to `a`; `&~=` clears the bits of its right
  side.
- **FTE-19.2** `pr_punctuationremap[]` reads three of them as others: "(+) -> |=", "-> -> ." and
  "(-) -> &~=". So `a (+) b` is `a |= b`, `a (-) b` is `a &~= b`, and `e->f` is `e.f`.
- **FTE-19.3** Without `flag_cpriority` (the default for the rerelease's `-Tid` build),
  `QCC_PrioritiseOpcodes` gives shifts, `&`, `^` and `|` the priority of `*` and `/`
  (`priority_class[PC_MULDIV] = 3; ... priority_class[PC_SHIFT] = 3; ...
  priority_class[PC_BITAND] = 3; priority_class[PC_BITXOR] = 3; priority_class[PC_BITOR] = 3;`),
  one tighter than `+` and `-` as in vanilla (QC-15.1). The compound assignments are in
  `PC_STORE`, with `=`: right-associative, at the assignment priority.
- **FTE-19.4** A term may start with `-`, `+` or `~`: `QCC_PR_RefTerm` reads
  `if (QCC_PR_CheckToken ("-")) { ... e = QCC_PR_Expression (UNARY_PRIORITY, EXPR_DISALLOW_COMMA);`
  and the same for `+`, with `#define UNARY_PRIORITY 1`, so the operand is a term with its
  postfix forms; `~` takes `QCC_PR_Expression (NOT_PRIORITY, ...)`, the operand of `!`
  (QC-15.6). `-e` negates, `+e` is `e`, and `~e` is the bitwise not.
- **FTE-19.5** A negative number where a binary operator belongs is a subtraction:
  `QCC_PR_RefExpression` "work[s] around (4-3) being parsed as 4 -3 with no operator between"
  by reading the token as `+` and the negative number after it, at the priority of `+`. The
  lexer still reads `-1` after a value as one number (QC-4.1). The rerelease writes
  `self.count -1` (`rerelease-mg3/mg3_sacrifice_triggers.qc`).
- **FTE-19.6** `(type) e` is a cast: `QCC_PR_RefTerm` reads `(`, then
  `newtype = QCC_PR_ParseType(false, true, false)`; if it is a type, `)` and
  `e = QCC_PR_Expression (UNARY_PRIORITY, EXPR_DISALLOW_COMMA); e = QCC_EvaluateCast(e,
  newtype, false);`. A parenthesis that does not open a type is a parenthesised expression,
  as in vanilla. This profile parses before names are known, so it takes a cast at a `(`
  followed by a type keyword or `.`; the rerelease casts to no type a program defines.
- **FTE-19.7** `a ^ b` of floats on the vanilla opcodes is `OP_BITXOR_F`'s emulation, `(a & ~b)
  | (b & ~a)`: `BITNOT_F b`, `BITAND_F a, ~b`, `BITNOT_F a`, `BITAND_F b, ~a`, `BITOR_F`, each
  `~x` as `OP_BITNOT_F`'s emulation `-1 - x`; `a ^= b` stores it to `a`. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_StatementFlags`.
- **FTE-19.8** `a % b` of floats on the vanilla opcodes is `OP_MOD_F`'s emulation: a `CALL2` of
  the program's `mod(a, b)` when it defines one (`QCC_PR_EmulationFunc(mod)`), else `a - b *
  (a/b | a/b)`, `DIV_F`, `BITOR_F` of the quotient with itself, `MUL_F` and `SUB_F`.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_StatementFlags`.
- **FTE-19.9** `v / f` of a vector and a float is `OP_DIV_VF`'s emulation, `v * (1 / f)`:
  `DIV_F 1, f` then `MUL_VF`. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`, `QCC_PR_StatementFlags`.

- **FTE-19.10** `a && b` and `a || b` whose operands are not both floats are `OP_AND_ANY` and
  `OP_OR_ANY` on the vanilla opcodes. A vector operand is first `MUL_V` of it with itself under
  `vectorlogic` (a default flag), then `AND` or `OR` of the two words. A string's word is read as it
  is, `ifstring` being off by default. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_StatementFlags`.
- **FTE-19.11** `a << b` and `a >> b` of floats are `OP_LSHIFT_F` and `OP_RSHIFT_F`. Two constants
  fold, each truncated to an `int` and shifted (`QCC_MakeFloatConst (QCC_PR_RoundFloatConst(eval_a)
  << QCC_PR_RoundFloatConst(eval_b))`, `dialect-fteqcc.md` FTEF-26.2). Otherwise, on the vanilla
  opcodes, which have no `OP_LSHIFT_I`, they are emulated with the program's functions
  (`QCC_PR_EmulationFunc`): with `powf`, or else `pow`, and `floor`, `a << b` is `floor(a * pow(2,
  b))` ("a<<b === floor(a*pow(2,b))") and `a >> b` `floor(a / pow(2, b))`: `CALL2` of the power with
  the float 2 and `b`, `MUL_F` or `DIV_F` of `a` and its value, and `CALL1` of `floor`. Else with
  `bitshift`, it is `bitshift(a, b)` and `bitshift(a, 0 - b)` (`SUB_F` of 0 and `b` first). Else it
  is the warning "bitshift function not defined: cannot emulate OP_LSHIFT_F*", which this profile
  does not lower. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_StatementFlags`.
- **FTE-19.12** `v & w` and `v | w` of vectors are `OP_BITAND_V` and `OP_BITOR_V`. The vanilla
  opcodes emulate them as `BITAND_F` or `BITOR_F` of each component pair into the matching word of a
  vector temporary (`QCC_PR_SimpleStatement(op, var_a, var_b, var_c, true); var_a.ofs++;
  var_b.ofs++; var_c.ofs++;` three times). `v ^ w` of vectors is `OP_BITXOR_V`'s `(a & ~b) | (b &
  ~a)` with each `~` as `OP_BITNOT_V`, `'-1 -1 -1' - x` by `SUB_V`. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_StatementFlags`.
- **FTE-19.13** The vanilla opcodes have no `OP_RAND*` (`if
  (QCC_OPCodeValid(&pr_opcodes[OP_RAND0]))` is false under `-Tid`). `random(a)` and `random(a, b)`
  on them are `random()` called and its value scaled:
  - The arguments are read.
  - Then come `QCC_ClobberDef(&def_ret)` and `CALL0 random`, the value an alias of the return
    global.
  - For one argument, it is `MUL_F` of it and `a`.
  - For two arguments, `min + (max-min)*random()` is `SUB_F b a`, `MUL_F` of the value and that, and
    `ADD_F` of the product and `a` (`t = QCC_PR_StatementFlags(&pr_opcodes[OP_SUB_F], d, e, NULL,
    STFL_PRESERVEB); out = QCC_PR_Statement(&pr_opcodes[OP_MUL_F], out, t, NULL); out =
    QCC_PR_Statement(&pr_opcodes[OP_ADD_F], out, e, NULL);`).

  Arcane Dimensions' `part.velocity_x = random(self.part_vel_x) + self.part_vel_x;` loads the field,
  calls, and multiplies. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_ParseFunctionCall`.

## FTE-20 Further literals

**Source:** `qcc_pr_lex.c`, `QCC_PR_Lex`, `QCC_PR_LexNumber` and `QCC_PR_LexEscapedCodepoint`,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Vanilla `qcc` starts a number only at a digit or at `-` and a digit (QC-4.1), and knows the
escapes `\n` and `\"` only (QC-6.2).

### Behaviour

- **FTE-20.1** A `.` followed by a digit starts a number: `QCC_PR_Lex` dispatches
  `(c == '.'&&pr_file_p[1]!='.'&&pr_file_p[1] >='0' && pr_file_p[1] <= '9')` to
  `QCC_PR_LexNumber`. The rerelease writes `float DRAW_AI_SINGLE_FRAME = .1;`
  (`rerelease/defs.qc`).
- **FTE-20.2** A number may end in the float suffix `f` or `F`, which is not part of its value:
  after the fraction `QCC_PR_LexNumber` has `else if (c == 'f' || c == 'F') { pr_immediate_type
  = type_float; pr_file_p++; break; }`. The rerelease writes `1.0f` (`rerelease/client.qc`).
- **FTE-20.3** **Withdrawn** (P2-26, #82): it kept FTEQCC's escapes beyond one byte "Unknown
  escape char" under the FTEQCC profile, which now also reads the full dialect. Replaced by
  FTE-20.4 for the one-byte escapes and `dialect-fteqcc.md` FTEF-13.4 for the rest.
- **FTE-20.4** Besides `\n` and `\"`, the escapes that stand for one ASCII byte are `\r`, `\t`,
  `\a`, `\v`, `\f`, `\#`, `\\`, `\?` and `\'`, as `QCC_PR_LexEscapedCodepoint` maps them
  (`else if (c == 't') c = '\t';	//tab` and the rest). The rerelease uses `\t`
  (`rerelease-mg1/misc_corpses.qc`). FTEQCC's other escapes are the full dialect's
  (`dialect-fteqcc.md` FTEF-13.11).
- **FTE-20.5** A number's immediate is shared only with an immediate of its size and bits
  (`QCC_Make32bitConst`: `if (((QCC_eval_t*)cn->symboldata)->_uint == value) return
  QCC_MakeSRefForce(cn, 0, type);` over `floatconstdefstable`, else a new `"IMMEDIATE"` with
  `cn->constant = true;`), and a constant takes the immediate's place when its value folds
  (`dialect-fteqcc.md` FTEF-34.15). So a literal never shares a variable's word, unlike id's
  `qcc`, which shares any initialised definition's (QC-20.2): after `var float two = 2;` the
  literal `2` is its own immediate, and a store to `two` does not change it. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_Make32bitConst`.

## FTE-21 Declarations and statements in a body

**Source:** `qcc_pr_comp.c`, `QCC_PR_ParseStatement` and `QCC_PR_ParseDefs`,
fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

In vanilla `qcc` a local is declared with `local` (QC-11.10), a local may not be a field or a
function (QC-11.9), every definition and statement ends with `;`, and a nested block may not be
empty (QC-14.2).

### Behaviour

- **FTE-21.1** A statement that starts with a type declares locals with no `local`:
  `QCC_PR_ParseStatement` passes a name for which `QCC_TypeForName(pr_token)` finds a type, or
  one of the words `float`, `vector`, `string`, `entity`, `var`, `const` and the other type and
  storage keywords, to `QCC_PR_ParseDefs`, and also a statement starting with `.` ("for local
  .entity without var/local"). Such a declaration may stand anywhere among the statements. The
  rerelease writes `float playerFlags = CheckPlayerEXFlags(playerEnt);` mid-body
  (`rerelease/weapons.qc`) and `poseInfo pose = poses[self.style];`
  (`rerelease-mg1/misc_corpses.qc`). This profile parses before names are known, so it takes a
  statement that starts with a name and then another name, `Type name`, for a declaration of
  a type the program defined; no expression statement starts that way.
- **FTE-21.2** A local may be a field or a function variable: FTEQCC's check is commented out,
  `//		QCC_PR_ParseError ("Fields must be global");`. The rerelease declares
  `void() tutsh;` and `local void() pain_event;` in bodies
  (`rerelease-mg1/map_specific/mge2m2.qc`, `rerelease-mg3/monsters/boss_final.qc`).
- **FTE-21.3** A definition that is not a function may lack its `;`: `QCC_PR_ParseDefs` reports
  `QCC_PR_ParseWarning(WARN_UNDESIRABLECONVENTION, "Missing semicolon at end of definition");`
  and goes on. The rerelease's `local float color = bottom + top * 16` has none
  (`rerelease-ctf/teamplay.qc`). This profile reports `W0203` (QCD-7.18).
- **FTE-21.4** A block may be empty: `QCC_PR_ParseStatement` reads
  `while (!QCC_PR_CheckToken("}")) QCC_PR_ParseStatement ();`. The rerelease has `else { }`
  holding only a comment (`rerelease-mg3/mg3_upgrades.qc`).
- **FTE-21.5** A `;` alone is an empty statement: `QCC_PR_ParseStatement` takes it with
  `QCC_PR_ParseWarning(WARN_POINTLESSSTATEMENT, "Hanging ';'");`, unless a macro expansion
  produced it. A macro written `if (CheckContentsDamage()) return;` and used with a `;` after it
  makes one (`rerelease-mg1/ai.qc`, `rerelease-mg1/monsters/tarbaby.qc`). This profile reports
  `W0204` (QCD-7.19) for every one, since the parser does not see expansions.
- **FTE-21.6** **Withdrawn** 2026-11-05, replaced by FTE-21.10: it said `qc-codegen` counts a
  function's temporaries among its `locals`; only the ones it locks are (FTE-21.8).
- **FTE-21.7** **Withdrawn** 2026-11-05, replaced by FTE-21.8 and FTE-21.9: it said this
  compiler reuses no temporary, so its blocks were wider than FTEQCC's; it now reuses them as
  FTEQCC does (FTE-21.8).
- **FTE-21.8** This is under `opt_overlaptemps`, on by default (`{&opt_overlaptemps, "r", 1,
  FLAG_ASDEFAULT, "overlaptemps", ...}`). A statement's result takes the first of the module's
  temporaries, in the order they were made, that no reference holds and that has the result's size
  (`if (!tempsinfo[u].def->refcount && tempsinfo[u].size == type->size) break;`). Else it takes a
  new one after the last (`tempsused += size;`). The temporaries are the module's, not a function's.
  They are laid out after every block (`QCC_UnmarshalLocals ();` then `QCC_FinaliseTemps ();`, which
  gives each `tempsinfo[i].def->ofs = numpr_globals; numpr_globals += tempsinfo[i].size;`). A
  temporary still held when a call is generated is locked (`QCC_LockActiveTemps`: `if
  (tempsinfo[u].def->refcount && u != excludeofs) tempsinfo[u].locked = true;`). When the function
  ends each locked temporary becomes a local of the function, every statement of it that names the
  temporary naming the local instead (`QCC_RemapLockedTemps`, `QCC_RemapLockedTemp`,
  `QCC_MakeLocked`). So a callee's temporaries never overwrite a value its caller reads after the
  call. This compiler allocates the same way from the intermediate layer. A value is held from the
  statement that makes it to the last that names it. While it is live at the start of a loop, it is
  held to the loop's back jump. A value whose range has a `CALL` strictly inside it takes a slot of
  the function's own block (FTE-21.9). Any other takes the first shared temporary of its size that
  no value of the body holds at the statement that makes it, else a new one. A value's size is the
  widest any statement writes it, so the three words a `LOAD_V` arm writes to a one-word `?:` value
  (FTE-9.3) reach no other value, as the fixed FTEQCC's vector `ternary` local holds them
  (DIFF-14.6). The statement's operands are still held there, so a result never takes an operand's
  slot, as the fixed FTEQCC frees them (DIFF-14.7), where the pinned FTEQCC frees them first. A
  temporary a statement takes and nothing reads, such as the one a fold leaves, takes a slot as any
  other. A locked value takes its shared slot too, as `QCC_GetTemp` gave it one before
  `QCC_RemapLockedTemp` made it a local, and is read from a slot of its function's block after the
  locals. A temporary a dropped statement took is taken among the shared ones and freed.
  `QCC_UngenerateStatements` forgets the dropped statements' gotos, labels, breaks, continues and
  cases and not their temporaries. The dropped statements are taken one after another, where FTEQCC
  held each until its expression ended. That is a deliberate difference in where an unnamed
  temporary sits that no value depends on. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_GetTemp`, `QCC_FreeTemp`, `QCC_LockActiveTemps`, `QCC_RemapLockedTemps`, `QCC_FinaliseTemps`;
  `engine/qclib/qccmain.c`, `optimisations`.
- **FTE-21.9** A function's parameters, locals and locked temporaries (FTE-21.8) form one block of
  globals laid out when the progs is written, after every global, static and immediate of the
  module: `QCC_UnmarshalLocals` finalises, in this order:
  - every global and static (`if (!d->localscope || d->isstatic) QCC_FinaliseDef(d);`);
  - each function's static and initialised constant locals;
  - in the order of the function records, each function's private locals (`for (d =
    functions[i].firstlocal; d; d = d->nextlocal) if (!d->isstatic && !(d->constant &&
    d->initialized)) QCC_FinaliseDef(d);`).

  So an immediate a body makes sits below every block. A block's words are contiguous, its
  parameters first, then its locals, then the temporaries it locks (FTE-21.8). This compiler lays
  its blocks out the same way, and gives an initialised constant local its storage where the body is
  read, as a static's (FTEF-32.16), where FTEQCC lays it out after every global. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qccmain.c`,
  `QCC_UnmarshalLocals`.

- **FTE-21.10** A QuakeC function's record counts its parameters among its `locals`, so
  `PR_EnterFunction` saves them when a call enters the function again and `PR_LeaveFunction`
  restores them: `QCC_WriteData` sets `funcs[i].parm_start = local->ofs;` at the first
  parameter, adds each parameter's size, `funcs[i].locals += size;`, and then each used local
  that is not static and not an initialised constant. id's `qcc` counts only up to the end of
  the last `local` declaration, so a function with parameters and no `local` has `locals` 0
  (QC-21.4) and a nested call of it overwrites the caller's parameters. In the rerelease
  `ai_run(12)` reaches `ai_run(16)` through `CheckAnyAttack`, `WizardCheckAttack` and
  `wiz_run1`, and then calls `movetogoal(dist)` with 12; the pinned FTEQCC's record of `ai_run`
  has `locals` 1. `qc-codegen` counts the parameters and every global from them to the end of
  the last `local` declaration, then the temporaries it locks (FTE-21.8). The record's
  `numparms` is the
  count of the named parameters given space, `funcs[i].numparms = p;` after the loop over
  `functions[i].type->num_parms` of them, a variadic function's too: `entity(...) f` has
  `numparms` 0 and `float(float a, ...) g` 1, where id's `qcc` writes -1 for any variadic
  function (QC-13.3), so `PR_EnterFunction` copies the named parameters of a variadic call.

## FTE-22 Name resolution

**Source:** `qcc_pr_comp.c`, `QCC_PR_GetDef`, `QCC_PR_ParseInitializerType_Internal`,
`QCC_PR_ParseDefs` and `QCC_PR_CompileFile`; `qcc_pr_lex.c`, `QCC_PR_ClearGrabMacros` and
`QCC_PR_MacroFrame`; `qccmain.c`, the `compiler_flag[]` table and
`QCC_SetDefaultProperties`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

In vanilla `qcc` a local or parameter named like a global is that global (QC-12.3), a name is
initialised once (QC-11.5), a name is known only after its declaration (QC-12.5), and the frame
list starts empty in each file (QC-8.3).

### Behaviour

- **FTE-22.1** A parameter or local is a new definition that shadows a global of the same name,
  whatever its type: when `QCC_PR_GetDef` allocates in a function's scope it skips global
  definitions, `if ( (def->scope || (scope && allocate)) && def->scope != scope) { ... continue;
  // in a different function }`. A use in the body finds the function's own definition first.
  The rerelease names a parameter `light` beside the spawn function `void() light`
  (`rerelease-mg3/mg3_weapons.qc`, `rerelease-mg3/lights.qc`). A second declaration of a name
  in the same function is still that definition again, or a type mismatch (QC-11.5).
- **FTE-22.2** **Withdrawn** (P2-26, #82): it made a second initialiser that is not a literal
  always "NAME redeclared", which the full dialect's corpus contradicts. Replaced by FTE-22.5
  for literals and `dialect-fteqcc.md` FTEF-17.5 for the rest.
- **FTE-22.5** **Withdrawn** 2026-10-28: it kept "NAME redeclared" (QCD-3.6) for a differing
  literal by this profile's choice, but the pinned FTEQCC reports `"incompatible redeclaration"`
  there, and compares no value that is not a constant; replaced by FTE-22.6.
- **FTE-22.6** A name initialised twice with the same value is accepted. For a "dupe initialisation"
  (`basedef->initialized && !basedef->unused && !(flags & PIF_STRONGER)`)
  `QCC_PR_GenerateInitializerType` compares the two word by word. When they differ, it reports the
  fatal error `QCC_PR_ParseErrorPrintSRef (ERR_REDECLARATION, def, "incompatible redeclaration")`,
  `E0363` (QCD-4.64). The exceptions are the `parseentitydata` and builtin-after-body warnings
  (FTEF-17.9, QCD-7.49). The comparison is in the branch for a constant value only: a value that is
  not one is "initializer for 'NAME' is not constant" (QCD-3.14) and nothing more. The rerelease
  initialises `float SIGIL_E1 = 1;` in both `rerelease-mg1/defs.qc` and
  `rerelease-mg1/items_runes.qc`. So `float A = 1; float A = 2;`, `string A = "a"; string A = "b";`
  and `float B = 2; float A = 1; float A = B;` are "incompatible redeclaration", and `float x; float
  A = 1; float A = x;` is only "not constant"; other initialisers compare as FTEF-17.10 says.
  Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qcc_pr_comp.c`,
  `QCC_PR_GenerateInitializerType`.
- **FTE-22.3** With `-Fautoproto` every top-level declaration of the program is visible in every
  function body: `qccmain.c` describes the flag as "Causes compilation to take two passes
  instead of one. The first pass, only the definitions are read. The second pass actually
  compiles your code." `rerelease-mg3` needs it (FTE-1.2). Between the passes
  `QCC_SetDefaultProperties` makes a new table of `#define`s
  (`Hash_InitTable(&compconstantstable, ...)`), so the second pass defines its macros again.
- **FTE-22.4** Frame macros (QC-8) carry from one file to the next: at the start of a file
  `QCC_PR_CompileFile` calls `QCC_PR_ClearGrabMacros (true)`, which with `newfile` set only
  restarts the numbering (`if (!newfile) pr_nummacros = 0; pr_macrovalue = 0;`). A `$frame`
  name another file defined takes the new value ("old file, override it"); one this file
  already defined keeps its first (QC-8.7). With `-Fautoproto` the frame macros of the first
  pass are still defined in the second, so a file may use a frame name a later file defines
  (`rerelease-mg3/misc_corpses.qc` uses `$CORPSEFRAME_PLAYER_6` from `rerelease-mg3/player.qc`).
- **FTE-22.7** The first pass makes each definition the program declares at the top level, in the
  order of the files and of their text, before the second pass compiles any body. The second keeps
  them (`pbool autoprototype; //take two passes over the source code. First time round doesn't enter
  and functions or initialise variables.`). So a function used in one file and defined in a later
  one is defined among the later file's definitions, in the place its definition is written
  (`rerelease-mg3`'s `cleanup_markers`, used in `weapons.qc` and defined in `client.qc` after
  `check_exits`). The definitions of a function's body are made in the second pass. Source:
  fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `engine/qclib/qccmain.c`, the
  `autoprototype` passes of `QCC_main` and `QCC_ContinueCompile`.

### Test vectors

Larger vectors: [`vectors/dialect-fteqcc-rerelease/`](vectors/). The recorded coverage run
over the six codebases is
[`vectors/dialect-fteqcc-rerelease/coverage.txt`](vectors/dialect-fteqcc-rerelease/coverage.txt).
The progs-encoding vectors (the `.4`/`.3` statements that say "fixed by P2-06") are filled in
when that issue lands, each checked against FTEQCC's output and the rerelease's runtime
behaviour.

## FTE-23 Builtin initialisers, read end to end

**Source:** `qcc_pr_lex.c`, `QCC_PR_Lex`, `QCC_PR_LexNumber` and `QCC_PR_LexString`;
`qcc_pr_comp.c`, `QCC_PR_ParseInitializerType_Internal`, `QCC_PR_GenerateBuiltinFunction` and
the "dupe initialisation" comparison of `QCC_PR_GenerateInitializerType`; `qccmain.c`,
`QCC_WriteData`; fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, the FTEQCC that
`cargo xtask oracles build` builds. id's `qcc`: `qcc/pr_lex.c`, `qcc/pr_comp.c`,
id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`.

FTE-17.4 to FTE-17.6 say which builtin initialisers FTEQCC takes. This section follows one from the
first byte to the function FTEQCC writes:

- how its lexer reads what follows `#` or `:`;
- what each literal's type is;
- how strings join;
- what an engine name is;
- when a second initialiser of the same function is the same builtin.

A builtin initialiser is `QCC_PR_ParseInitializerType_Internal`'s function case:

```c
char fname[256];
...
if (QCC_PR_CheckToken ("#") || QCC_PR_CheckToken (":"))
{
	int binum = 0;
	if (pr_token_type == tt_immediate
	&& pr_immediate_type == type_float
	&& pr_immediate._float == (int)pr_immediate._float)
		binum = (int)pr_immediate._float;
	else if (pr_token_type == tt_immediate && pr_immediate_type == type_integer)
		binum = pr_immediate._int;
	else if (pr_token_type == tt_immediate && pr_immediate_type == type_string)
		QC_strlcpy(fname, pr_immediate_string, sizeof(fname));
	else if (pr_token_type == tt_name)
		QC_strlcpy(fname, pr_token, sizeof(fname));
	else
		QCC_PR_ParseError (ERR_BADBUILTINIMMEDIATE, "Bad builtin immediate");
	QCC_PR_Lex();

	if (!*fname && QCC_PR_CheckToken (":"))
		QC_strlcpy(fname, QCC_PR_ParseName(), sizeof(fname));
```

### Behaviour

- **FTE-23.1** Under FTEQCC a `#` opens a builtin only when the byte right after it is `"`,
  `-`, a digit, `)` or `,`. `QCC_PR_Lex` reads any other as a macro use: `if (c == '#' &&
  !(pr_file_p[1]==')' || pr_file_p[1]==',' || pr_file_p[1]=='\"' || pr_file_p[1]=='-' ||
  (pr_file_p[1]>='0' && pr_file_p[1] <='9')))	//hash and not number`, then `if
  (!QCC_PR_CheckCompConst()) { ... QCC_PR_ParseError(ERR_CONSTANTNOTDEFINED, "Explicit
  precompiler usage when not defined %s", pr_token); }`. So `= # 5;`, `= # "x";`, `= #'a';`,
  `= #.5;`, `= #+5;`, `= #(5);`, `= #/**/5;`, `= #\t5;` and `= #;` are errors, which this
  profile reports as `E0209`, and `= #5;`, `= #-5;` and `= #"x";` are builtins. `:` is plain
  punctuation, so `= : 5;`, `= :'a';` (97) and `= : "nmr";` (`nmr`) are builtins. The
  vanilla `#` is plain punctuation too (`pr_punctuation[]` in id's `qcc/pr_lex.c` lists
  `"#"`), and id's `qcc` binds `= # 5;` as 5, as the vanilla profile does.
- **FTE-23.2** An FTEQCC hex number with a fraction is C's `atof` of its text, which reads
  `0x` as a hexadecimal float: `QCC_PR_LexNumber` keeps the `0x` in `pr_token`, takes only
  decimal digits after the `.` (`if (c >= '0' && c <= '9') { pr_token[tokenlen++] = c; }`),
  and sets `pr_immediate._float = (float)atof(pr_token);`. The digits before the `.` are read in full, so
  `0x10000000000000005.0` is about 1.8e19 and binds no number. So `0x10.0` is 16, `-0x10.0` -16,
  `0x1.8` 1.5 and `0x1.08` 1.03125; `0x1.a` is `0x1.` (1) and then a name.
- **FTE-23.3** A `d` literal is a `double`, and FTEQCC binds no builtin number for it: the
  initialiser takes only `type_float`, `type_integer` and `type_string` immediates, and
  `QCC_PR_LexNumber` gives `type_double` to a `d` or `D` after a fraction (`else if (c == 'd'
  || c == 'D') { pr_immediate_type = type_double;`) and after the digits of base 8 or 10
  (`else if (c == 'd' || c == 'D') {	//note: conflicts with hex.`). So `= #16d;`,
  `= #16.0d;`, `= #0d;`, `= #010d;`, `= #0x1.5d;` and `= :16d;` are "Bad builtin immediate"
  (`E0209`), and `qc_syntax::builtin_binum` gives them no number. In base 16 `d` and `f` are
  digits (`c < 'a'+base-10`), so `#0x1d` is 29 and `#0x10f` 271; in base 8 or 10 `f` makes a
  `float`, so `#16f` and `#16.0f` are 16.
- **FTE-23.4** A `-` is part of a number only right before a digit (`QCC_PR_Lex`: `( c=='-' &&
  pr_file_p[1]>='0' && pr_file_p[1] <='9')`), and FTEQCC binds a negative builtin number like
  any other (FTE-17.4): `#-5` and `:-5i` are -5, `#-0x10` -16. `= #- 5;`, `= #-.5;`, `= :- 5;`
  and `= :-.5;` read the `-` alone and are "Bad builtin immediate" (`E0209`).
- **FTE-23.5** Adjacent string literals are one string (FTEF-16.8): `QCC_PR_LexString` loops,
  skipping whitespace and comments with `QCC_PR_LexComment(&pr_token_precomment);` before each
  part, until `else if (first) { ... } else break;`. So `= #"ab" "cd";` binds the engine name
  `abcd`, `= :"x" "y";` `xy`, and the parts may stand on separate lines or around a comment.
  An empty string sets no name: `fname` stays empty, so the builtin is named after the
  definition (`QCC_PR_GenerateBuiltinFunction(def.sym, binum, *fname?fname:def.sym->name)`)
  with `binum` 0, and `if (!*fname && QCC_PR_CheckToken (":"))` still reads a name after it:
  `= #"";` is builtin 0 named after the function and `= #"":ex_b;` binds `ex_b`. After a
  non-empty string a `:name` is an error, as FTE-17.5 says.
- **FTE-23.6** An engine name is at most 255 bytes: `QC_strlcpy(fname, ..., sizeof(fname))`
  into `char fname[256];` keeps the first 255 of a longer string or name. It copies a C
  string, so a string's name ends at its first NUL byte: `#"ab\x00cd"` binds `ab`, and
  `#"\x00":ex_b` names nothing before the `:` and binds `ex_b`. Names are bytes, compared with
  `strcmp`, so two bronze names (`\b`, bytes of 0x80 and above) differ when their bytes do. A name after `:` is
  `pr_token`, which `QCC_PR_ParseName`'s "name too long" check does not see.
- **FTE-23.7** **Withdrawn** 2026-10-28: it gave the differing builtin reinitialiser `E0206`, but the pinned FTEQCC reports `"incompatible redeclaration"`, `E0363` (FTE-22.6); replaced by FTE-23.17.
- **FTE-23.17** A builtin initialiser makes a builtin function, numbered `binum` and named the
  engine name or, with none, the definition's name, unless it initialises a definition already
  initialised and FTEQCC finds one to reuse: `if (basedef && basedef->initialized)` it takes the
  first function, in the order they were made, with `functions[i].code == -1 && functions[i].builtin
  == binum` and `!strcmp(functions[i].name, fname)`, or with no `fname` `(!*functions[i].name ||
  !strcmp(functions[i].name, defname))`; `if (!tmp.cast) f = QCC_PR_GenerateBuiltinFunction(def.sym,
  binum, *fname?fname:def.sym->name);`. The "dupe initialisation" comparison then reports
  `"incompatible redeclaration"` unless the function is the one the definition has. So a second
  builtin initialiser is the same value exactly when its number and engine name are those of the
  first and no function with them was made before the definition's: under this profile it is
  otherwise `E0363`. These are `E0363`: `#0:ex_a` then `#0:ex_b`, `#5:ex_a` then `#5:ex_b`, `#5`
  then `#5:ex_a` and `#0` then `:ex_a`. These are not: `:ex_a` then `:"ex_a"`, `#0:ex_a` then
  `:ex_a`, `#"ex_a"` then `:ex_a` and `#5` then `#5.0`. For a definition `f`, `#5` then `#5:f` and
  `#0` then `:f` are not either. After `void() g = #5:ex_a;`, `void() f = #5:ex_a;` given twice is
  `E0363`, since FTEQCC reuses `g`'s function; a function made for a redeclaration it reuses none
  for counts as made then. FTEQCC reports the redeclaration only once it has read the initialiser,
  so a bad literal in it is that error instead; id's `qcc` reports `"%s redeclared"` at the `=`,
  before it (`PR_ParseDefs`).
- **FTE-23.18** A builtin function's record, as `QCC_WriteData` writes it for id's format
  (`PST_DEFAULT`), has no parameter or local slots and its named parameters' count: `else if
  (functions[i].code == -1) { funcs[i].parm_start = 0; funcs[i].locals = 0; funcs[i].numparms =
  functions[i].type->num_parms; if (funcs[i].numparms > MAX_PARMS) funcs[i].numparms =
  MAX_PARMS; p = 0; }`, and then `while(p < MAX_PARMS) funcs[i].parm_size[p++] = 0;`. So
  `void(string s, ...) bprint = #0:ex_bprint;` is a record with `first_statement` 0,
  `parm_start` 0, `locals` 0, `numparms` 1 and every `parm_size` 0, where id's `qcc` writes the
  next free global, the parameters' sizes and `numparms` -1 for a variadic function (QC-13.3).
  An engine that resolves a `#0` builtin by its name never enters the record; one that does not
  runs it as a QuakeC function from statement 0, and `PR_EnterFunction` then copies no parameter
  into the globals.
- **FTE-23.8** **Withdrawn** (P2-71 to P2-73, #474 to #476): it described the cross product
  before it had the macro, prefixed-string and long-name cases. Replaced by FTE-23.12.
- **FTE-23.9** **Withdrawn** (P2-71 to P2-73, #474 to #476): it said this profile reports every
  `#NAME` as `E0209`, lexes no prefixed string and takes names of at most 62 bytes. Replaced by
  FTE-23.10 for `#NAME`, `dialect-fteqcc.md` FTEF-13.7 to FTEF-13.11 for the strings and
  FTEF-15.7 for the names.
- **FTE-23.10** Under FTEQCC a `#` that opens no builtin (FTE-23.1) is a macro use: `QCC_PR_Lex`
  skips it (`pr_file_p++;`) and `if (!QCC_PR_CheckCompConst())` reports "Explicit precompiler usage
  when not defined %s" (`E0209` here), else reads on in the expansion (`QCC_PR_Lex();`).
  `QCC_PR_CheckCompConst` takes the word from the byte after the `#` up to the first `qcc_iswhite`
  byte (space, CR, LF, tab, VT) or one of `)(+-*/|&=^~[]"{};:<>,.#`. It expands it when it names a
  macro (`pHash_Get(&compconstantstable, pr_token)`) or a built-in constant
  (`QCC_PR_CheckBuiltinCompConst`, FTEF-14.82). It expands a function-like macro only when a `(`
  follows, after spaces and tabs. For example:
  - With `#define N 5`, `= #N;` is `= 5;`, `= :#N;` is `= :5;` and `= #N:ex_b;` is `= 5:ex_b;`.
  - `#M(5)` with `#define M(x) x` is `5`.
  - `#__LINE__` is the line.
  - An empty `N` leaves `#N #5` as `#5`.
  - `# N`, `#N!` (the word is `N!`), `#M` with no `(` and `#U` with no macro `U` are `E0209`.

  The preprocessor (`qc-preproc`) drops such a `#` and expands the macro; the vanilla `#` is
  punctuation (FTE-23.1) and stays.
- **FTE-23.11** **Withdrawn** (P2-117, #545): it said this profile checks no types, but it now
  casts a literal initialiser as FTEQCC does (`dialect-fteqcc.md` FTEF-19.2). Replaced by
  FTE-23.16.
- **FTE-23.12** **Withdrawn** (P2-75 to P2-77, #480 to #482): it described the cross product
  before it had the character-constant, macro-word, label and macro-argument cases. Replaced by
  FTE-23.13.
- **FTE-23.13** **Withdrawn** (P2-78, P2-79, #484, #485): it described the cross product before it
  had the paste, string, recursion and argument-list cases. Replaced by FTE-23.14.
- **FTE-23.14** **Withdrawn** (P2-94 to P2-99, #507 to #512): it described the cross product
  before it had the directive family and projects of several files. Replaced by FTE-23.15.
- **FTE-23.15** `cargo xtask oracles builtins` (and `cargo xtask oracles`, which CI runs on Linux,
  macOS and Windows) compiles every builtin initialiser of a cross product. It uses the pinned
  FTEQCC under the FTEQCC profile and id's `qcc` under the vanilla profile. It compares each outcome
  with the profile's. The outcome is the builtin number and engine name of `f`'s function in the
  `progs.dat` written (`first_statement` is `-binum`, `WriteData`: `if (functions[i].code == -1)
  funcs[i].first_statement = PRLittleLong (-functions[i].builtin);`). Or it is that the compiler:
  - accepted it with no builtin number (id's `qcc` for a number not above 0, whose `first_statement`
    it leaves uninitialised for `#0`, QC-13.4; FTEQCC for a function initialised with a string,
    FTE-23.11);
  - refused it as a redeclaration;
  - refused it otherwise;
  - ran for more than 20 seconds and was killed (FTEF-13.8).

  The cases are these. The cross product is `#`, `:`, `# ` and `: `, before each of 133 values, each
  with no engine name or one written five ways after it, and after each of three function
  declarators. The values are:
  - decimal, octal and hex numbers with their signs;
  - fractions;
  - the `f`, `d`, `i`, `u` and `l` suffixes and their combinations;
  - character constants and a vector;
  - names;
  - strings, joined across spaces, comments and lines, empty, with a NUL byte or bronze `\b` text,
    and longer than FTE-23.6's limit;
  - strings with each prefix of FTEF-13.7, joined to plain ones, raw, and with the escapes and bytes
    FTEF-13.8 to FTEF-13.11 write differently by prefix.

  There are 32 builtin forms given twice to one function in every pairing, with and without another
  function bound by the first form before them (the vanilla dialect only the `#number` forms). Under
  FTEQCC there are also:
  - 17 macro bodies (numbers, strings, a name, builtin initialisers written with and without their
    spacing, QC-9.16, and nothing), each used 12 ways (after `#` and `:` with and without a space,
    before an engine name and as one, before a `!`, alone, after `##` and after `#5`);
  - 13 other uses (function-like macros with and without their arguments, the built-in constants, a
    name that is no macro and one undefined again);
  - two strings FTEQCC never finishes (FTEF-13.8);
  - 46 character constants after `:`, each escape of FTEF-13.11 with and without its errors
    (FTEF-13.13);
  - a macro name followed by each of the 64 ASCII bytes from 1 that are no part of a name, each with
    the rest of an expression it starts once the macro is `5` (`!=5`, `?1:2`, `%2`, a line break
    after `\`), and by characters of two, three and four UTF-8 bytes;
  - 21 macros that put a macro name before such a byte in their body or after an argument
    (FTEF-14.13), or a parameter in a word the body stores across a dropped comment or line break
    (QC-9.16);
  - 20 macros whose argument or body token, or an empty expansion, meets a label's `:` (QC-9.16,
    FTEF-18.23);
  - 19 macros whose argument, or a `#` and a name across a dropped comment, meets a builtin's body
    token (QC-9.16, FTE-23.1, FTE-23.4).

  Three of these families are in a function `g` defined after `f`, which binds `f` only when `g` has
  no error: the macro name followed by a byte, the 21 macros and the 20 macros. There are 102
  initialisers a macro writes:
  - `##` with each side empty or not, at each place in the body, with and without spaces, three in a
    row and in an object-like macro (FTEF-14.14, FTEF-14.16);
  - `#` before each kind of argument, before no parameter and at the body's end (FTEF-14.31);
  - empty arguments and variadic macros given none, nested and recursive macros (FTEF-14.17);
  - uses whose `(` or arguments are past a line break, a comment, the end of an expansion or the end
    of the file (FTEF-14.29);
  - arguments beside `##` and built-in constants in arguments (FTEF-14.14, FTEF-14.20).

  There are 18 statements of `g` that a paste, a string, a nested or an unfinished macro writes.
  There are 188 programs of the macro-text family, whose macros FTEQCC reads as text where a token
  model would not:
  - a `,`, `(` or `)` in an argument's character constant, `/* */` or `//` comment or string,
    against 15 uses each, strings that end in `\`, and line breaks and `\` in arguments
    (FTEF-14.22);
  - built-in constants an argument copies after white space, comments and line breaks, and
    `__LINESTR__` read in nested and multi-line expansions (FTEF-14.27);
  - a function-like macro's name and `(` across 15 gaps a stored body drops, and bodies with escaped
    quotes before a `//`, comments and continuations (FTEF-14.24);
  - strings and numbers after `#` and `##` (FTEF-14.25);
  - parameter lists with duplicate, empty, spaced and misplaced names (FTEF-14.23);
  - `__VA_COUNT__`, `,##__VA_ARGS__` and empty variadic arguments (FTEF-14.26);
  - functions with no body, `noref` or not and referred to or not (FTEF-17.11);
  - declarators ended by a `,` (FTEF-15.8);
  - `__FILE__` under 12 `#pragma file` names, through two macros and after three pragmas whose text
    holds a comment, a string or a `\` (FTEF-14.74).

  In both dialects there are names of 62, 63, 70, 254, 255 and 300 bytes after `#5:` and as a
  builtin's own name (QC-3.3, FTEF-15.7). Under FTEQCC there are 1351 programs of the directive
  family (`xtask/src/oracles/builtins/directives.rs`), every directive and pragma FTEQCC's
  `QCC_PR_Precompiler` knows read where FTEQCC reads one:
  - 18 directives each ending its line under 9 tails, and `#includelist` under them, before a line
    it hides or none (FTEF-14.35);
  - 55 directive names matched by their first bytes, with their operands, and macro names of 1, 62,
    63, 64 and 65 bytes (FTEF-14.52, FTEF-14.57, FTEF-14.38, FTEF-14.39, FTEF-14.42);
  - 48 conditionals whose skipped sides nest by prefix, end their lines, and take an `#elif` or
    `#else`, `#if` expressions FTEQCC refuses and its predefined macros (FTEF-14.33, FTEF-14.37,
    FTEF-14.48);
  - 37 directive and pragma forms each at a line's start, after spaces and tabs, a `//` comment's
    line and a `/* */` comment, in the middle of a line, in a skipped side, after a use's `(` and
    `,` and in the middle of an argument (FTEF-14.45), in a macro's body (FTEF-14.46), in an
    `#includelist` (FTEF-14.41), after `DONT_COMPILE_THIS_FILE` and on the first line of an included
    file with and without spaces before it (FTEF-14.52);
  - 10 bodies with directive lines under 11 settings of F303 (FTEF-14.46);
  - `#pragma line` in 17 forms, with `__LINE__` and `__LINESTR__` (FTEF-14.43), and 36 other pragmas
    (FTEF-14.70);
  - 12 programs whose code a `\` joins to a line holding a directive's text, as code and as a
    macro's argument, and after a `//` comment's `\` or a blank line (FTEF-14.53);
  - 101 projects of several files, whose `#include`s are found beside the compiled file and in
    include directories (FTEF-14.40). There a case is the file `progs.src` lists, by a name that may
    hold a directory, with the files beside it.

  Numbers outside -2^31 to 2^31 - 1 are left out, since C leaves their conversion to `int` undefined
  (QC-13.10). Under FTEQCC the profile's binding is read from qc-sema's lowering of the text the
  preprocessor makes. The oracles' outcomes are recorded in
  `xtask/fixtures/oracles/builtin-outcomes.json`, which `cargo test -p xtask` checks the profile
  against on every host. The run of 2026-10-21 (macOS arm64) made 12788 cases:
  - 12674 agree.
  - 68 differ as QC-27.9 says. The vanilla profile refuses `#0`, `#-0`, `#0.0` and `#-5`, which id's
    `qcc` takes (QC-13.4), alone or given twice.
  - 31 differ as FTEF-14.47 says. They are an `#eof` after a file's first byte, where FTEQCC
    crashes, and `#merge` and `#datafile`, whose files FTEQCC opens.
  - 13 differ as FTE-23.11 says: a macro or `#__LINE__` gives `f` a number.
  - 2 differ as FTEF-13.8 says: the two strings FTEQCC never finishes.
- **FTE-23.16** A `#` before a macro that stands for a number, `#define N 5` and `void() f =
  #N;`, initialises `f` with `5`, which FTEQCC cannot cast to a function: the error `E0213`
  "Cannot cast from float to void()" (`dialect-fteqcc.md` FTEF-19.31), as for `#__LINE__`, the
  line number. A string (`#define N "ex_a"`) FTEQCC casts with the warning `W0220` "Implicit
  cast from string to void()" and makes no builtin function, as this profile makes none; the
  differential reads that as accepted with no builtin number.

## FTE-24 The output format

**Source:** `qccmain.c`, `QCC_WriteData`, fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

### Behaviour

- **FTE-24.1** On the standard target a program is written in FTE's 32-bit layout (PROGS-20) when
  either of these holds:
  - It has more than 65530 globals (`else if (numpr_globals > 65530) ... outputsttype =
    PST_FTE32;`).
  - A statement whose first operand is no symbol, a `GOTO`'s offset, is past `0x7fff` either way
    (`if (!statements[i].a.sym && ((int)statements[i].a.ofs > 0x7fff || (int)statements[i].a.ofs <
    -0x7fff)) break;`). The test is written three times for `a`, so an `IF`'s or `IFNOT`'s offset in
    `b` is never tested.

  Otherwise it is written in version 6. Statements, globals and definitions are the same either way.
- **FTE-24.2** In version 6 each operand is written as its low 16 bits, `statements16[i].a =
  (unsigned short)PRLittleShort((unsigned short)a);`, so a global from 32768 to 65530 is
  written where id's `short` reads it as that global less 65536 (FTEQCC prints "Globals exceeds
  32k - an enhanced QCVM will be required" and writes the file).
- **FTE-24.3** On the FTE targets (`QCF_FTE`, `QCF_FTEH2`, `QCF_FTEDEBUG`) and QSS's (`QCF_QSS`) a
  program is written in version 7 (PROGS-19): `progs.version = PROG_EXTENDEDVERSION;`. It is in the
  32-bit layout when FTE-24.1's reasons hold, `PROG_SECONDARYVERSION32`. Else it is in the 16-bit
  one, `progs.secondaryversion = PROG_SECONDARYVERSION16;`, whose operands are unsigned
  (PROGS-19.2). Each operand is written as its low 16 bits, as FTE-24.2's cast writes version 6's.
  So a jump back, whose offset is negative, is written as 65536 plus its offset. On DarkPlaces'
  target (`QCF_DARKPLACES`) the 16-bit layout stays version 6, `if (qcc_targetformat ==
  QCF_DARKPLACES) progs.version = PROG_VERSION;`. A statement of an opcode beyond id's (FTEF-25) is
  written by its number in either.
- **FTE-24.4** On the Hexen II formats (`QCF_HEXEN2`, `QCF_UHEXEN2`, `QCF_FTEH2`) each `OP_CALL1H`
  to `OP_CALL8H` is written as `OP_CALL1` to `OP_CALL8`, which in Hexen II take their first two
  arguments as operands (`else if (statements[i].op >= OP_CALL1H && statements[i].op <= OP_CALL8H)
  statements[i].op = statements[i].op - OP_CALL1H + OP_CALL1;` in `QCC_WriteData`). An `OP_CALL1` to
  `OP_CALL8` generated as such is "Target switching produced incompatible instructions", which this
  compiler refuses. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qccmain.c`, `QCC_WriteData`; checked against the pinned FTEQCC's output on the `h2`
  and `fteh2` targets (2026-11-19).
- **FTE-24.5** On uHexen2's target (`QCF_UHEXEN2`) a program is always written in uHexen2's
  layout (H2-1.2), `case QCF_UHEXEN2: debugtarget = false; outputsttype = PST_UHEXEN2;`, and on
  Hexen II's (`QCF_HEXEN2`) when it has more than 65530 globals, `if (qcc_targetformat ==
  QCF_HEXEN2) { ... outputsttype = PST_UHEXEN2; }`; a large function on Hexen II's target still
  makes FTE's 32-bit layout (FTE-24.1). The layout is version 7 with `progs.secondaryversion =
  PROG_SECONDARYUHEXEN2;`, `UH27`, and FTE's 32-bit records but for each statement's op and
  each definition's type, written in the high half of its first word: `statements32[i].op =
  PRLittleLong(statements[i].op<<16);`, `qcc_globals[i].type = PRLittleLong
  (qcc_globals[i].type<<16);` and the same for the fields.
- **FTE-24.6** On the Hexen II formats the text whose CRC the header carries (PROGS-5.1) starts
  with HCC's comment, not qcc's: `if (qcc_targetformat == QCF_HEXEN2 || qcc_targetformat ==
  QCF_UHEXEN2 || qcc_targetformat == QCF_FTEH2) EAT_CRC("generated by hcc, do not modify");
  else EAT_CRC("file generated by qcc, do not modify");` in `QCC_PR_WriteProgdefs`, so Hexen
  II's system definitions get the CRC Hexen II's engine requires (H2-1.1).
- **FTE-24.7** `WriteBodylessFuncs` writes the bodyless function table (PROGS-21.2), by which an
  engine links a program to the functions of the programs it adds (FTEVM-24.5). It holds the name of
  each `extern` function (`if (d->isextern)`), in the order they are first declared, when either of
  these holds:
  - A statement reads the function (`if (!d->used || ...) continue;`). A call in a branch that is
    never taken makes no statement. An initial value, as in `var void() g = f;`, is no statement.
  - The function is declared `__used`.

  Only version 7 has the table. On the other targets an `extern` function is an error (FTEF-22.5).
  Checked against the pinned FTEQCC's output (2026-12-30).
