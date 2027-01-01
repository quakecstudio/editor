# Vanilla builtins

Prefix: `BUILTIN` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes every builtin of id's engine, numbers 1 to 78:

- its QuakeC prototype;
- how it reads its arguments and writes its result;
- what it changes in the edicts, the globals and the engine;
- how it fails;
- whether it can be mocked faithfully without an engine.

Source: [id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`, the WinQuake tree built without `QUAKE2`, `GLQUAKE` or
`IDGODS`: `WinQuake/pr_cmds.c` (`pr_builtin` and the `PF_` functions) with the functions they call
in `sv_move.c`, `sv_main.c`, `world.c`, `mathlib.c`, `common.c`, `cvar.c`, `cmd.c`, `host.c`,
`console.c`, `model.c` and `pr_edict.c`. The prototypes are id's 1.01 QuakeC, `qcc/v101qc/defs.qc`
in [id-Software/Quake-Tools](https://github.com/id-Software/Quake-Tools) at commit
`c0d1b91c74eb654365ac7755bc837e497caaca73`, cross-checked against the 2021 rerelease's
`quakec/defs.qc` (BUILTIN-17).

Implemented by `qc-builtins` (P1-16); [`differential.md`](differential.md) defines
the deterministic mock behaviour both VMs share. This spec does not repeat what other specs
state:

- how a builtin is called, the argument count and the table bound: [`vm.md`](vm.md) VM-14,
  [`limits.md`](limits.md) LIMIT-5;
- what a runtime error does: VM-19;
- the parameter and return slots: [`progs.md`](progs.md) PROGS-18; value encodings: PROGS-17;
- edict allocation, freeing and the system globals and fields, with who writes each:
  [`edicts.md`](edicts.md) EDICT-6, EDICT-7, EDICT-11, EDICT-12;
- precache and edict limits: LIMIT-6.

The collision, movement and visibility code these builtins call (`SV_Move`, `SV_movestep`,
`SV_CheckBottom`, `SV_LinkEdict`, the PVS) belongs to the server simulation (`qs-sim`, P3-24) and
its engine spec (P3). This spec states what each builtin asks of it and what it writes back. A
statement no test cites yet is listed in [`coverage-baseline.tsv`](coverage-baseline.tsv)
([`README.md`](README.md)).

Notation: `PARM0` to `PARM7` are the parameter slots `OFS_PARM0` to `OFS_PARM7`; `RETURN` is
`OFS_RETURN`. "The float in PARM1" reads slot 7 as an f32 (PROGS-17.1). `self` is the edict the
global `self` names. A cited C function is in `WinQuake/pr_cmds.c` unless the statement names
another file.

## BUILTIN-1 The builtin table

**Source:** `WinQuake/pr_cmds.c`, `pr_builtin`, `pr_numbuiltins`, `PF_Fixme`;
`WinQuake/pr_exec.c`, `PR_ExecuteProgram`, `OP_CALL0` to `OP_CALL8`.

A progs declares a builtin as a function whose `first_statement` is minus its number
(PROGS-10.2), as qcc writes for `= #n` in `defs.qc`. The number is the only link: the
engine never looks at the function's name or parameter list.

### Behaviour

- **BUILTIN-1.1** id's table has the 79 entries numbered 0 to 78 (LIMIT-5.1). The builtin with
  number `n` is the C function in the table of BUILTIN-5 for `n`, whatever the progs calls the
  function.
- **BUILTIN-1.2** Numbers 5, 33, 39, 42, 50, 60 to 66 and 71 have no builtin: the table holds
  `PF_Fixme` there, and calling one fails with the runtime error `unimplemented bulitin`
  (id's spelling). Number 0 cannot be called (LIMIT-5.2); 79 and above fail as LIMIT-5.1 says.
- **BUILTIN-1.3** A builtin reads its parameters from the parameter slots whatever the argument
  count of the call (VM-14.1): a parameter the call did not supply is whatever the slot held
  (VM-14.6). Only the builtins that join their string parameters (BUILTIN-7.3) read the
  argument count.
- **BUILTIN-1.4** A builtin that returns a value writes it to `RETURN` (one slot, or three for
  a vector). A builtin that returns nothing leaves the return slots unchanged unless a statement
  below says otherwise; unlike a QuakeC function (VM-16.2), it does not clear them.
- **BUILTIN-1.5** A builtin runs to completion within the call statement: no frame is pushed
  (VM-14.7). The builtins that call back into QuakeC (`walkmove` and `movetogoal`, through
  touch functions) do so as nested runs (VM-18).
- **BUILTIN-1.6** A builtin that fails may already have written globals, fields or engine
  state; where it has, the statement below says what is written before the check.

## BUILTIN-2 Reading arguments

**Source:** `WinQuake/progs.h`, `G_FLOAT`, `G_INT`, `G_EDICT`, `G_EDICTNUM`, `G_VECTOR`,
`G_STRING`, `PROG_TO_EDICT`; `WinQuake/pr_edict.c`, `NUM_FOR_EDICT`.

### Behaviour

- **BUILTIN-2.1** A float argument used as an integer (a channel, a style, a destination, a
  byte to write) is converted by C's float-to-int conversion, which truncates toward zero:
  1.9 is 1 and -1.9 is -1.
- **BUILTIN-2.2** A float outside the range of a 32-bit int, or a NaN, makes that conversion
  undefined in C. This spec fixes the answer as the x86 one (`cvttss2si`, `cvttsd2si`): the
  result is -2147483648 (0x80000000). Every conversion in this file follows this rule.
- **BUILTIN-2.3** **Withdrawn** 2026-10-16: it said the builtin fails before it writes
  anything, but the check is made where id's code reads the value (BUILTIN-2.9), after
  whatever the builtin writes first; replaced by BUILTIN-2.7.
- **BUILTIN-2.4** An entity argument read with `G_EDICTNUM` (or passed to `NUM_FOR_EDICT`)
  fails with the fatal error `NUM_FOR_EDICT: bad pointer` (BUILTIN-3.3) when its edict number
  is not less than `num_edicts` (EDICT-1.7). The statements below say which builtins do this.
- **BUILTIN-2.5** A string argument is the text at the string value (PROGS-17.2, EDICT-13.1),
  read up to its NUL. A value that is neither inside the string table nor an engine-made
  string reads other memory, which is undefined in C; this spec fixes the answer: the builtin
  fails with a runtime error (VM-19.7).
- **BUILTIN-2.6** A builtin that keeps a string argument (`setmodel`, the precache builtins,
  `lightstyle`) keeps the reference, not a copy of the text, so it sees later changes to that
  text, such as a new `ftos` result (BUILTIN-7.4).
- **BUILTIN-2.7** An entity value a builtin reads with `G_EDICT`, `G_EDICTNUM` or
  `PROG_TO_EDICT`, from a parameter, a global (`self`, `msg_entity`) or a field (`goalentity`,
  `enemy`), is not checked by id's code: `PROG_TO_EDICT` adds it to the start of the edict
  array. A value that names no edict (EDICT-1.9) makes the builtin read or write memory that is
  not an edict, which is undefined in C. This spec fixes the answer: the builtin fails with a
  runtime error (VM-19.7) where it reads the value (BUILTIN-2.9). A value that names an edict
  passes, even one at or above `num_edicts` or a free one.
- **BUILTIN-2.8** A string value is valid when it is from 0 to `numstrings - 1`, an offset into
  the string table (including one into the middle of a string, PROGS-11.3), or exactly the
  value of an engine-made string (EDICT-13.1, BUILTIN-7.4). Every other value is BUILTIN-2.5's
  invalid string: a negative one, `numstrings` or more outside the engine-made strings, and one
  that points past the start of an engine-made string's text, whose number depends on where the
  engine put that text (EDICT-13.3). A valid value's text is read up to its NUL (PROGS-11.1).
- **BUILTIN-2.9** The entity check of BUILTIN-2.7, the string check of BUILTIN-2.5 and BUILTIN-2.8,
  and the field check of BUILTIN-8.3 are made where id's code reads the value. That is at each
  `G_EDICT`, `G_EDICTNUM`, `PROG_TO_EDICT`, `G_STRING` and `E_STRING` and at `makestatic`'s read of
  `model` (BUILTIN-12.8), in the order id's code reads them. So a builtin that fails one has already
  done what id's code does before that read: `changelevel` has recorded that it was issued
  (BUILTIN-11.6) and `makestatic` has appended `svc_spawnstatic`. A value the builtin does not read
  is not checked: `changelevel` reads no string once one was issued, and `find` reads the field of
  only the edicts it examines (BUILTIN-8.8). Of two bad values, the one read first decides the
  error: `setmodel(e, m)` reads `e` before `m`. `G_EDICTNUM` checks the entity before
  `NUM_FOR_EDICT` (BUILTIN-2.4) does, so a value that names no edict is the runtime error and a
  value that names an edict at or above `num_edicts` is the fatal error.
- **BUILTIN-2.10** `WriteString(to, s)` and `WriteEntity(to, e)` read the destination (`WriteDest`,
  BUILTIN-13.1) and the value as two arguments of one C call (`MSG_WriteString (WriteDest(),
  G_STRING(OFS_PARM1))`, `MSG_WriteShort (WriteDest(), G_EDICTNUM(OFS_PARM1))`). C leaves the order
  in which a call's arguments are evaluated unspecified. So which of two failures comes first
  depends on the compiler. This spec fixes the answer: the destination is read first, so with a bad
  destination and a bad value the error is the destination's.

## BUILTIN-3 Kinds of failure

**Source:** `WinQuake/pr_exec.c`, `PR_RunError`; `WinQuake/host.c`, `Host_Error`;
`WinQuake/sys_*.c`, `Sys_Error`; `WinQuake/pr_cmds.c`, `PF_error`, `PF_objerror`, `PF_break`.

### Behaviour

- **BUILTIN-3.1** A **runtime error** is `PR_RunError` with the message given: VM-19.1,
  VM-19.2 and VM-19.6 say what they do.
- **BUILTIN-3.2** A **host error** is a call to `Host_Error ("Program error")` without
  `PR_RunError`: the aborted runs never continue (VM-19.2) and the server shuts down, but no
  statement or call stack is printed and the call depth is not reset to 0, unlike VM-19.1.
  The shutdown runs `ClientDisconnect` for every spawned client (`Host_ShutdownServer`,
  `SV_DropClient`), and those runs start at the depth the error left. Only `error` and
  `objerror` raise it.
- **BUILTIN-3.3** A **fatal error** is `Sys_Error`: the engine prints the message and exits.
  In QuakeC Studio it ends the run with a typed error carrying the message, as a runtime error
  does, and nothing after it runs.
- **BUILTIN-3.4** A **console message** is text printed to the server console (`Con_Printf`)
  after which the builtin returns normally; the run continues.

## BUILTIN-4 Mock classes

How faithfully a builtin can be reproduced without id's engine, for `qc-builtins` (P1-16) and
the differential runner (P1-27). Each builtin's class is in the table of BUILTIN-5.

### Behaviour

- **BUILTIN-4.1** Class **pure**: the builtin reads and writes only the VM state (globals,
  edicts, the builtins' string buffers) and, for `random`, a random source. A mock that
  implements its statements is exact.
- **BUILTIN-4.2** Class **state**: the builtin also reads or writes engine state that a fixture can
  hold as plain data:
  - the precache lists and the bounds of each precached model;
  - the lightstyles and the cvars;
  - the client slots with their spawn parms;
  - the server's `maxclients`, its state (loading or active), its clock and the `changelevel` flag.

  A mock with that fixture is exact for everything QuakeC can observe.
- **BUILTIN-4.3** Class **output**: the builtin's effect outside the VM is output only: bytes
  appended to a network message buffer, console text, or text for a command buffer. A mock
  records the output, and is exact for everything QuakeC can observe, including the failures
  that depend on buffer sizes when it keeps the sizes of BUILTIN-13.
- **BUILTIN-4.4** Class **world**: the builtin needs the map's collision hulls, the area tree
  of linked edicts or the PVS. It cannot be mocked faithfully without the server simulation
  (`qs-sim`, P3-24); `qc-builtins` marks it engine-only, and [`differential.md`](differential.md) says
  what the deterministic mock returns instead.

## BUILTIN-5 Numbers, names and prototypes

**Source:** `WinQuake/pr_cmds.c`, `pr_builtin`; `qcc/v101qc/defs.qc` (Quake-Tools@`c0d1b91`).

### Behaviour

- **BUILTIN-5.1** The vanilla builtins are numbers 1 to 78 in the table below. The prototype
  is the one in id's 1.01 `defs.qc`; the C function is the `pr_builtin` entry for that number;
  the class is BUILTIN-4's; the section is where its behaviour is specified. Numbers marked
  "none" are `PF_Fixme` (BUILTIN-1.2).
- **BUILTIN-5.2** Three numbers have two names in `defs.qc` and one C function each:
  `precache_model2` (75) is `PF_precache_model`, `precache_sound2` (76) is
  `PF_precache_sound` and `precache_file2` (77) is `PF_precache_file`. id's comment on 76:
  "precache_sound2 is different only for qcc".

| # | Name | Prototype (1.01 `defs.qc`) | C function | Class | Section |
| --- | --- | --- | --- | --- | --- |
| 1 | `makevectors` | `void(vector ang)` | `PF_makevectors` | pure | BUILTIN-6 |
| 2 | `setorigin` | `void(entity e, vector o)` | `PF_setorigin` | state | BUILTIN-9 |
| 3 | `setmodel` | `void(entity e, string m)` | `PF_setmodel` | state | BUILTIN-9 |
| 4 | `setsize` | `void(entity e, vector min, vector max)` | `PF_setsize` | state | BUILTIN-9 |
| 5 | none (`setabssize` in id's comment) | | `PF_Fixme` | | BUILTIN-1 |
| 6 | `break` | `void()` | `PF_break` | pure | BUILTIN-16 |
| 7 | `random` | `float()` | `PF_random` | pure | BUILTIN-6 |
| 8 | `sound` | `void(entity e, float chan, string samp, float vol, float atten)` | `PF_sound` | output | BUILTIN-12 |
| 9 | `normalize` | `vector(vector v)` | `PF_normalize` | pure | BUILTIN-6 |
| 10 | `error` | `void(string e)` | `PF_error` | pure | BUILTIN-16 |
| 11 | `objerror` | `void(string e)` | `PF_objerror` | pure | BUILTIN-16 |
| 12 | `vlen` | `float(vector v)` | `PF_vlen` | pure | BUILTIN-6 |
| 13 | `vectoyaw` | `float(vector v)` | `PF_vectoyaw` | pure | BUILTIN-6 |
| 14 | `spawn` | `entity()` | `PF_Spawn` | pure | BUILTIN-8 |
| 15 | `remove` | `void(entity e)` | `PF_Remove` | pure | BUILTIN-8 |
| 16 | `traceline` | `void(vector v1, vector v2, float nomonsters, entity forent)` | `PF_traceline` | world | BUILTIN-14 |
| 17 | `checkclient` | `entity()` | `PF_checkclient` | world | BUILTIN-14 |
| 18 | `find` | `entity(entity start, .string fld, string match)` | `PF_Find` | pure | BUILTIN-8 |
| 19 | `precache_sound` | `string(string s)` | `PF_precache_sound` | state | BUILTIN-10 |
| 20 | `precache_model` | `string(string s)` | `PF_precache_model` | state | BUILTIN-10 |
| 21 | `stuffcmd` | `void(entity client, string s)` | `PF_stuffcmd` | output | BUILTIN-11 |
| 22 | `findradius` | `entity(vector org, float rad)` | `PF_findradius` | pure | BUILTIN-8 |
| 23 | `bprint` | `void(string s)` | `PF_bprint` | output | BUILTIN-11 |
| 24 | `sprint` | `void(entity client, string s)` | `PF_sprint` | output | BUILTIN-11 |
| 25 | `dprint` | `void(string s)` | `PF_dprint` | output | BUILTIN-11 |
| 26 | `ftos` | `string(float f)` | `PF_ftos` | pure | BUILTIN-7 |
| 27 | `vtos` | `string(vector v)` | `PF_vtos` | pure | BUILTIN-7 |
| 28 | `coredump` | `void()` | `PF_coredump` | output | BUILTIN-16 |
| 29 | `traceon` | `void()` | `PF_traceon` | pure | BUILTIN-16 |
| 30 | `traceoff` | `void()` | `PF_traceoff` | pure | BUILTIN-16 |
| 31 | `eprint` | `void(entity e)` | `PF_eprint` | output | BUILTIN-16 |
| 32 | `walkmove` | `float(float yaw, float dist)` | `PF_walkmove` | world | BUILTIN-15 |
| 33 | none | | `PF_Fixme` | | BUILTIN-1 |
| 34 | `droptofloor` | `float(float yaw, float dist)` | `PF_droptofloor` | world | BUILTIN-15 |
| 35 | `lightstyle` | `void(float style, string value)` | `PF_lightstyle` | output | BUILTIN-12 |
| 36 | `rint` | `float(float v)` | `PF_rint` | pure | BUILTIN-6 |
| 37 | `floor` | `float(float v)` | `PF_floor` | pure | BUILTIN-6 |
| 38 | `ceil` | `float(float v)` | `PF_ceil` | pure | BUILTIN-6 |
| 39 | none | | `PF_Fixme` | | BUILTIN-1 |
| 40 | `checkbottom` | `float(entity e)` | `PF_checkbottom` | world | BUILTIN-14 |
| 41 | `pointcontents` | `float(vector v)` | `PF_pointcontents` | world | BUILTIN-14 |
| 42 | none | | `PF_Fixme` | | BUILTIN-1 |
| 43 | `fabs` | `float(float f)` | `PF_fabs` | pure | BUILTIN-6 |
| 44 | `aim` | `vector(entity e, float speed)` | `PF_aim` | world | BUILTIN-14 |
| 45 | `cvar` | `float(string s)` | `PF_cvar` | state | BUILTIN-11 |
| 46 | `localcmd` | `void(string s)` | `PF_localcmd` | output | BUILTIN-11 |
| 47 | `nextent` | `entity(entity e)` | `PF_nextent` | pure | BUILTIN-8 |
| 48 | `particle` | `void(vector o, vector d, float color, float count)` | `PF_particle` | output | BUILTIN-12 |
| 49 | `ChangeYaw` | `void()` | `PF_changeyaw` | pure | BUILTIN-15 |
| 50 | none | | `PF_Fixme` | | BUILTIN-1 |
| 51 | `vectoangles` | `vector(vector v)` | `PF_vectoangles` | pure | BUILTIN-6 |
| 52 | `WriteByte` | `void(float to, float f)` | `PF_WriteByte` | output | BUILTIN-13 |
| 53 | `WriteChar` | `void(float to, float f)` | `PF_WriteChar` | output | BUILTIN-13 |
| 54 | `WriteShort` | `void(float to, float f)` | `PF_WriteShort` | output | BUILTIN-13 |
| 55 | `WriteLong` | `void(float to, float f)` | `PF_WriteLong` | output | BUILTIN-13 |
| 56 | `WriteCoord` | `void(float to, float f)` | `PF_WriteCoord` | output | BUILTIN-13 |
| 57 | `WriteAngle` | `void(float to, float f)` | `PF_WriteAngle` | output | BUILTIN-13 |
| 58 | `WriteString` | `void(float to, string s)` | `PF_WriteString` | output | BUILTIN-13 |
| 59 | `WriteEntity` | `void(float to, entity s)` | `PF_WriteEntity` | output | BUILTIN-13 |
| 60 to 66 | none (the `bWrite*` lines in `defs.qc` are commented out) | | `PF_Fixme` | | BUILTIN-1 |
| 67 | `movetogoal` | `void(float step)` | `SV_MoveToGoal` (`sv_move.c`) | world | BUILTIN-15 |
| 68 | `precache_file` | `string(string s)` | `PF_precache_file` | pure | BUILTIN-10 |
| 69 | `makestatic` | `void(entity e)` | `PF_makestatic` | output | BUILTIN-12 |
| 70 | `changelevel` | `void(string s)` | `PF_changelevel` | state | BUILTIN-11 |
| 71 | none | | `PF_Fixme` | | BUILTIN-1 |
| 72 | `cvar_set` | `void(string var, string val)` | `PF_cvar_set` | state | BUILTIN-11 |
| 73 | `centerprint` | `void(entity client, string s)` | `PF_centerprint` | output | BUILTIN-11 |
| 74 | `ambientsound` | `void(vector pos, string samp, float vol, float atten)` | `PF_ambientsound` | output | BUILTIN-12 |
| 75 | `precache_model2` | `string(string s)` | `PF_precache_model` | state | BUILTIN-10 |
| 76 | `precache_sound2` | `string(string s)` | `PF_precache_sound` | state | BUILTIN-10 |
| 77 | `precache_file2` | `string(string s)` | `PF_precache_file` | pure | BUILTIN-10 |
| 78 | `setspawnparms` | `void(entity e)` | `PF_setspawnparms` | state | BUILTIN-8 |

## BUILTIN-6 Math

**Source:** `PF_makevectors`, `PF_normalize`, `PF_vlen`, `PF_vectoyaw`, `PF_vectoangles`,
`PF_random`, `PF_rint`, `PF_floor`, `PF_ceil`, `PF_fabs`; `WinQuake/mathlib.c`,
`AngleVectors`.

The arithmetic is C's: `float` operations round to f32, a `double` constant such as `M_PI`
or `0.5` makes the expression double, and the result is rounded to f32 when it is stored. The
statements give each expression as id writes it, because that decides the last bit.

### Behaviour

- **BUILTIN-6.1** `makevectors(ang)` writes the globals `v_forward`, `v_right` and `v_up` and
  nothing else. With `angle = (f32)(a * (M_PI*2/360))` computed in double for each component
  `a`, and `sy`, `cy`, `sp`, `cp`, `sr`, `cr` the f32 sine and cosine (computed in double) of
  the yaw (`ang_y`), pitch (`ang_x`) and roll (`ang_z`) angles, in f32 arithmetic:
  `v_forward = (cp*cy, cp*sy, -sp)`,
  `v_right = (-1*sr*sp*cy + -1*cr*-sy, -1*sr*sp*sy + -1*cr*cy, -1*sr*cp)`,
  `v_up = (cr*sp*cy + -sr*-sy, cr*sp*sy + -sr*cy, cr*cp)`. Zero angles give
  `v_forward = '1 0 -0'`: the sign of a zero is kept.
- **BUILTIN-6.2** `vlen(v)` returns `(f32)sqrt(x*x + y*y + z*z)`, the sum in f32 and the square
  root in double.
- **BUILTIN-6.3** `normalize(v)` computes the length as `vlen` does. If it is 0 the result is
  `'0 0 0'`; otherwise it computes `inv = (f32)(1/len)` and returns `(x*inv, y*inv, z*inv)` in
  f32. A vector whose squared components all underflow to 0 in f32 has length 0, so a very
  short vector also gives `'0 0 0'`.
- **BUILTIN-6.4** `vectoyaw(v)` returns 0 when `v_x` and `v_y` are both 0 (either sign).
  Otherwise it computes `atan2(v_y, v_x) * 180 / M_PI` in double, truncates it toward zero to an
  integer, and adds 360 if the result is negative: the result is a whole number from 0 to 359,
  and -179.4 degrees gives 181, not 180.
- **BUILTIN-6.5** `vectoangles(v)` returns `'pitch yaw 0'`. When `v_x` and `v_y` are both 0 the
  yaw is 0 and the pitch is 90 if `v_z > 0` and 270 otherwise, so `'0 0 0'` gives `'270 0 0'`.
  Otherwise the yaw is `vectoyaw`'s, and the pitch is
  `atan2(v_z, (f32)sqrt(v_x*v_x + v_y*v_y))` in degrees, truncated toward zero, plus 360 if
  negative.
- **BUILTIN-6.6** `random()` returns `(rand() & 0x7fff) / (f32)0x7fff`: one of the 32768
  values `k / 32767` for `k` from 0 to 32767, so both 0 and 1 can be returned (id's comment
  "0<= num < 1" is wrong). Each call takes one number from the C library's `rand`, which the
  engine also uses elsewhere (`movetogoal`, BUILTIN-15.6); the sequence is the C library's and
  is not part of this spec. A mock takes the 15-bit values from an injected source.
- **BUILTIN-6.7** `rint(f)` returns `(int)(f + 0.5)` when `f > 0` and `(int)(f - 0.5)`
  otherwise, the sum in double and the conversion truncating (BUILTIN-2.1, BUILTIN-2.2): halves
  round away from zero (2.5 gives 3, -2.5 gives -3), and 0 and -0 give +0.
- **BUILTIN-6.8** `floor(f)` and `ceil(f)` return C's `floor` and `ceil` of `f` (in double,
  exact) rounded to f32, so the sign of a zero is kept: `ceil(-0.5)` is -0. `fabs(f)` returns
  `f` with the sign bit cleared.
- **BUILTIN-6.9** `sin`, `cos`, `atan2` and `sqrt` are the C library's, in double. `sqrt` is
  exact; the others can differ in the last bit of the double between C libraries, which almost
  never survives the rounding to f32. This spec takes the results of the reference build (the
  oracle's C library on x86-64, P1-11); a mock uses Rust's `f64` functions, and a vector where
  they disagree after rounding is listed in `differential.md` as an expected difference.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BUILTIN_RANDOM_MASK` | 0x7fff (32767) | `PF_random`: `(rand ()&0x7fff) / ((float)0x7fff)` |

## BUILTIN-7 Strings

**Source:** `PF_ftos`, `PF_vtos`, `PF_VarString`, `pr_string_temp`.

### Behaviour

- **BUILTIN-7.1** `ftos(f)` returns `f` as decimal text:
  - When `f == (int)f` (BUILTIN-2.2 for the conversion) it is `printf("%d", (int)f)`, so 1 gives `1`
    and -0 gives `0`.
  - Otherwise it is `printf("%5.1f", f)`: one decimal, rounded as C's `printf` rounds the exact
    binary value, right aligned in at least 5 characters. So 0.5 gives `  0.5` and 1.25 gives `
    1.2`.
- **BUILTIN-7.2** `vtos(v)` returns `printf("'%5.1f %5.1f %5.1f'", v_x, v_y, v_z)`: `'0 0 0'`
  gives `'  0.0   0.0   0.0'`, with the single quotes.
- **BUILTIN-7.3** `error`, `objerror`, `bprint` and `dprint` use the text of every string
  parameter from PARM0 to the last one the call supplied, joined with nothing between; `sprint`
  and `centerprint` do the same from PARM1. The argument count decides how many (VM-14.1): a
  call with more arguments than the prototype prints them all, and one with none gives empty
  text.
- **BUILTIN-7.4** `ftos` and `vtos` write their text into one engine buffer and return a string
  value for it (an engine-made string, EDICT-13.1). Every call returns the same value. So the text
  of an earlier result changes when either builtin is called again. A mock keeps one such buffer.
- **BUILTIN-7.5** id's buffers have fixed sizes: 128 bytes for `ftos` and `vtos`, 256 for the
  joined text of BUILTIN-7.3. Text longer than the buffer overflows it, which is undefined in C;
  `vtos` reaches it only with components of magnitude about 1e38 (130 characters for three
  `-3.4e38`). This spec fixes the answer: the text is never truncated, and the result is the
  full text.
- **BUILTIN-7.6** `ftos` of a NaN or an infinity is printed by the C library, and C libraries
  differ (MSVC's text is not C99's). This spec fixes the answer as `  nan` for every NaN,
  `  inf` and ` -inf`.
- **BUILTIN-7.7** `vtos` prints each component the way `ftos` prints a value that is not whole
  (BUILTIN-7.2), and a NaN or infinite component, which `%5.1f` leaves to the C library as
  BUILTIN-7.6 says, as `  nan` for every NaN, `  inf` and ` -inf`: `vtos` of a vector whose
  components are a NaN, an infinity and minus infinity is `'  nan   inf  -inf'`.

## BUILTIN-8 Entities

**Source:** `PF_Spawn`, `PF_Remove`, `PF_Find`, `PF_nextent`, `PF_findradius`,
`PF_setspawnparms`; `WinQuake/pr_edict.c`, `ED_Alloc`, `ED_Free`; `WinQuake/mathlib.c`,
`Length`.

### Behaviour

- **BUILTIN-8.1** `spawn()` allocates an edict by EDICT-6 and returns it, failing as EDICT-6.2
  says when none is left (a fatal error, BUILTIN-3.3).
- **BUILTIN-8.2** `remove(e)` frees `e` by EDICT-7. It refuses nothing: the world, a client
  edict and an edict that is already free are freed too (EDICT-4.6, EDICT-7.4).
- **BUILTIN-8.3** `find(start, fld, match)` looks at edicts from `start`'s number plus 1 up to
  `num_edicts - 1`, skips free ones, and returns the first whose string field `fld` has the same
  text as `match` (byte comparison, `strcmp`); it returns the world when none does. The world
  itself is never examined, and a field value of 0 is the empty string, so `match` `""` finds
  edicts whose field is unset. `start` is read with `G_EDICTNUM` (BUILTIN-2.4); `fld` is a
  field index used without a check, which is undefined in C outside `0` to `entityfields - 1`
  and fails with a runtime error in this spec (VM-11.4).
- **BUILTIN-8.4** `nextent(e)` returns the first edict after `e`, by number, that is not free,
  and the world when it reaches `num_edicts`. `nextent(world)` starts at edict 1, so client
  edicts are included. `e` is read with `G_EDICTNUM`.
- **BUILTIN-8.5** `findradius(org, rad)` looks at edicts 1 to `num_edicts - 1` in order, skipping
  those that are free or whose `solid` is `SOLID_NOT` (0). For each other edict it computes, per
  axis, `d = org - (origin + (mins + maxs) * 0.5)` with `mins + maxs` in f32 and the rest in double,
  rounded to f32, and the length of `d` as `vlen` does. The edict is included unless that length is
  greater than `rad`. So one exactly at `rad` is included, and none is when `rad` is a NaN.
- **BUILTIN-8.6** `findradius` links the included edicts through their `chain` field in
  reverse order of number: it returns the last one included, whose `chain` is the one included
  before it, and so on, and the first one included has `chain` world. It returns the world
  when none is included. The `chain` of an edict not included is not changed.
- **BUILTIN-8.7** `setspawnparms(e)` copies the 16 saved spawn parms of `e`'s client slot to the
  globals `parm1` to `parm16` (EDICT-11.9). `e` goes through `NUM_FOR_EDICT` (BUILTIN-2.4); an
  edict number outside 1 to `maxclients` fails with the runtime error `Entity is not a client`.
  It does not check that a player is connected to that slot.
- **BUILTIN-8.8** `find` reads `start` (BUILTIN-2.4), then `match`. Then, for each edict it examines
  (BUILTIN-8.3), it reads the field `fld` with `E_STRING` before comparing. It checks that `fld` is
  a field slot (`invalid field`, BUILTIN-8.3) and that the field's value is a valid string
  (BUILTIN-2.8; `invalid string`). So:
  - It fails at the first examined edict whose field value is not a valid string, even when a later
    edict would match.
  - It returns a match found before such an edict.
  - When it examines no edict (`start` is the last edict in use, or every edict after it is free) it
    checks neither `fld` nor any field value.

  id's checks for a null `match` (`PF_Find: bad search string`) and a null field text never fire: a
  string value never gives a null pointer.

## BUILTIN-9 Placing entities

**Source:** `PF_setorigin`, `PF_setsize`, `PF_setmodel`, `SetMinMaxSize`;
`WinQuake/world.c`, `SV_LinkEdict`; `WinQuake/model.c`, `Mod_LoadAliasModel`,
`Mod_LoadSpriteModel`, `Mod_LoadSubmodels`, `Mod_LoadBrushModel`.

### Behaviour

- **BUILTIN-9.1** `setorigin(e, o)` sets `e`'s `origin` to `o` and links `e` into the area tree
  without touching triggers, which writes `absmin` and `absmax` as EDICT-12.2 says (not for the
  world or a free edict). Linking without triggers runs no QuakeC.
- **BUILTIN-9.2** `setsize(e, min, max)` fails with the runtime error `backwards mins/maxs`
  when `min` is greater than `max` on any axis, checked x, y, z, before writing anything; a NaN
  component passes the check. Otherwise it sets `mins` to `min`, `maxs` to `max` and `size` to
  `max - min` (f32), and links `e` as `setorigin` does. The box is never rotated: id's
  `rotate` argument is forced to false ("FIXME: implement rotation properly again").
- **BUILTIN-9.3** `setmodel(e, m)` looks for `m`'s text in the model precache list from entry 0
  and fails with the runtime error `no precache: <m>` followed by a newline when it is not
  there. Entry 0 is the empty string, so `setmodel(e, "")` finds entry 0.
- **BUILTIN-9.4** It then sets `e`'s `model` to the string value `m` itself (not the list's copy,
  BUILTIN-2.6) and `modelindex` to the entry number. It sets the size as `setsize` does from the
  model's bounds:
  - For entry 0, or an entry with no loaded model, they are `'0 0 0'` for both.
  - For an alias model (`.mdl`) they are `'-16 -16 -16'` and `'16 16 16'`.
  - For a sprite (`.spr`) they are `-w/2` to `w/2` on x and y and `-h/2` to `h/2` on z, from its
    largest frame width `w` and height `h` in integer arithmetic (an odd width loses its half).
  - For the world (entry 1) and its submodels (`*1`, `*2`, ...) they are the bounds stored in the
    BSP file, widened by 1 on each side by `Mod_LoadSubmodels`.

  A model's bounds never trip `backwards mins/maxs`.

## BUILTIN-10 Precaching

**Source:** `PF_precache_sound`, `PF_precache_model`, `PF_precache_file`,
`PR_CheckEmptyString`; `WinQuake/sv_main.c`, `SV_SpawnServer`; `WinQuake/model.c`,
`Mod_ForName`, `Mod_LoadModel`.

### Behaviour

- **BUILTIN-10.1** `precache_sound(s)` and `precache_model(s)` fail with the runtime error
  `PF_Precache_*: Precache can only be done in spawn functions` unless the server is loading:
  from the start of `SV_SpawnServer` until the map's entities have spawned (EDICT-8). The
  check comes first.
- **BUILTIN-10.2** They then set `RETURN` to `s` (the same string value). They fail with the runtime
  error `Bad string` when the first byte of `s` is a space or below, read as a signed `char` as on
  x86. So an empty string, one starting with a control character or a space, and one starting with a
  byte from 0x80 to 0xFF all fail.
- **BUILTIN-10.3** They look through the list from entry 0: a name already there does nothing;
  otherwise `s` (the reference, BUILTIN-2.6) goes in the first unused entry. A full list fails as
  LIMIT-6.2 says. When the map starts, the sound list holds only entry 0 (the empty string). The
  model list holds entry 0, the world model `maps/<map>.bsp` in entry 1 and its submodels `*1`,
  `*2`, ... after it. So precaching any of those names does nothing.
- **BUILTIN-10.4** `precache_model` loads a newly added model at once; a file that cannot be
  found is the fatal error `Mod_NumForName: <s> not found`. `precache_sound` does not load
  anything.
- **BUILTIN-10.5** `precache_file(s)` sets `RETURN` to `s` and does nothing else, at any time;
  id's comment: "precache_file is only used to copy files with qcc, it does nothing".
- **BUILTIN-10.6** `precache_model2`, `precache_sound2` and `precache_file2` behave exactly as
  `precache_model`, `precache_sound` and `precache_file` (BUILTIN-5.2).

## BUILTIN-11 Printing, commands and settings

**Source:** `PF_bprint`, `PF_sprint`, `PF_centerprint`, `PF_dprint`, `PF_stuffcmd`,
`PF_localcmd`, `PF_changelevel`, `PF_cvar`, `PF_cvar_set`; `WinQuake/host.c`,
`SV_BroadcastPrintf`, `Host_ClientCommands`; `WinQuake/console.c`, `Con_DPrintf`;
`WinQuake/cmd.c`, `Cbuf_AddText`; `WinQuake/cvar.c`, `Cvar_VariableValue`, `Cvar_Set`;
`WinQuake/common.c`, `Q_atof`; `WinQuake/protocol.h`.

### Behaviour

- **BUILTIN-11.1** `bprint(s)` appends `svc_print` (8) and the joined text (BUILTIN-7.3) with
  its NUL to the reliable message of every client slot that is active and spawned.
- **BUILTIN-11.2** `sprint(client, s)` and `centerprint(client, s)` read `client` with
  `G_EDICTNUM` (BUILTIN-2.4). When its number is outside 1 to `maxclients` they print the
  console message `tried to sprint to a non-client` (both builtins) and return. Otherwise they
  append `svc_print` (8) or `svc_centerprint` (26), then the joined text from PARM1 with its
  NUL, to that slot's reliable message, whether or not a player is connected to it.
- **BUILTIN-11.3** `dprint(s)` prints the joined text to the console only when the `developer`
  setting is non-zero, and does nothing otherwise.
- **BUILTIN-11.4** `stuffcmd(client, s)` reads `client` with `G_EDICTNUM`; a number outside 1 to
  `maxclients` fails with the runtime error `Parm 0 not a client`. Otherwise it appends
  `svc_stufftext` (9) and `s` with its NUL to that slot's reliable message, connected or not;
  the client runs the text as console commands. No newline is added.
- **BUILTIN-11.5** `localcmd(s)` appends `s`, without its NUL and without adding a newline, to
  the server's own command buffer (8192 bytes), which the host runs later, not during the call.
  If the buffer's contents plus `s` would reach 8192 bytes it prints the console message
  `Cbuf_AddText: overflow` and drops `s`.
- **BUILTIN-11.6** `changelevel(s)` does nothing if a `changelevel` was already issued since
  the map started. Otherwise it records that one was, and appends `changelevel <s>` and a
  newline to the command buffer as `localcmd` does; the level changes when the host next runs
  its command buffer, not during the call.
- **BUILTIN-11.7** `cvar(s)` returns the value of the setting named `s`, or 0 when there is no such
  setting. The value is the setting's text converted by `Q_atof`. That reads an optional `-`, then
  one of:
  - a hexadecimal number after `0x` or `0X`;
  - the code of the character after a `'`;
  - decimal digits with at most one `.`.

  It stops at the first other character. It takes no exponent and no leading spaces (`"1e3"` is 1,
  `" 5"` is 0).
- **BUILTIN-11.8** `cvar_set(var, val)` sets the setting named `var` to the text `val` and its
  value to `Q_atof(val)`. An unknown name prints the console message
  `Cvar_Set: variable <var> not found` and changes nothing. When the setting is a server
  setting, the text changed and the server is active, it also broadcasts
  `"<var>" changed to "<val>"` and a newline as `bprint` does.

## BUILTIN-12 Sounds, particles, lightstyles and static entities

**Source:** `PF_sound`, `PF_ambientsound`, `PF_particle`, `PF_lightstyle`, `PF_makestatic`;
`WinQuake/sv_main.c`, `SV_StartSound`, `SV_StartParticle`, `SV_ModelIndex`;
`WinQuake/protocol.h`; `WinQuake/sound.h`.

### Behaviour

- **BUILTIN-12.1** `sound(e, chan, samp, vol, atten)` converts `chan` to an integer (BUILTIN-2.1)
  and `vol * 255` (f32) to an integer volume. It fails with these fatal errors, checked in this
  order:
  - `SV_StartSound: volume = <volume>` when the volume is outside 0 to 255;
  - `SV_StartSound: attenuation = <atten>` when `atten` is outside 0 to 4;
  - `SV_StartSound: channel = <chan>` when the channel is outside 0 to 7.

  A NaN `atten` passes its check.
- **BUILTIN-12.2** Then, when the unreliable datagram (BUILTIN-13.3) holds more than
  `MAX_DATAGRAM - 16` (1008) bytes, the sound is dropped silently. When `samp` is not in the
  sound precache list, looked up from entry 1, it prints the console message
  `SV_StartSound: <samp> not precacheed` (id's spelling) and returns. `e` goes through
  `NUM_FOR_EDICT` (BUILTIN-2.4) after these checks.
- **BUILTIN-12.3** Otherwise it appends to the unreliable datagram: The message is:
  - `svc_sound` (6);
  - a byte of flags, 1 when the volume is not 255 and 2 when `atten` is not 1.0;
  - the volume as a byte if flag 1;
  - `atten * 64` as a byte if flag 2 (its low 8 bits, BUILTIN-13.2, so an `atten` of 4 is sent as
    0);
  - a short `(edict number << 3) | channel`;
  - the sound's precache entry as a byte;
  - three coordinates (BUILTIN-13.2), the centre of `e`, `origin + 0.5 * (mins + maxs)` per axis.
- **BUILTIN-12.4** `ambientsound(pos, samp, vol, atten)` looks for `samp` in the sound precache
  list from entry 0; when it is not there it prints the console message `no precache: <samp>`
  and returns. Otherwise it appends to the signon buffer: `svc_spawnstaticsound` (29), three
  coordinates of `pos`, the entry number as a byte, `vol * 255` as a byte and `atten * 64` as a
  byte. Every map's client receives the signon buffer when it connects.
- **BUILTIN-12.5** `particle(o, d, color, count)` does nothing when the unreliable datagram holds
  more than 1008 bytes. Otherwise it appends `svc_particle` (18), three coordinates of `o`, for
  each axis of `d` the integer `(int)(d * 16)` clamped to -128 to 127 as a char, then `count`
  as a byte and `color` as a byte, both converted by BUILTIN-2.1.
- **BUILTIN-12.6** `lightstyle(style, value)` converts `style` to an integer and stores `value` (the
  reference, BUILTIN-2.6) as that lightstyle. id does not check the style number against
  `LIMIT_MAX_LIGHTSTYLES` (64). So a number outside 0 to 63 writes outside the array, which is
  undefined in C. This spec fixes the answer: it fails with a runtime error (VM-19.7) before storing
  anything.
- **BUILTIN-12.7** When the server is active, `lightstyle` also appends `svc_lightstyle` (12),
  the style as a char and `value` with its NUL to the reliable message of every client slot
  that is active or spawned. While the map loads it only stores the style, which clients get
  when they connect.
- **BUILTIN-12.8** `makestatic(e)` appends to the signon buffer: The message is:
  - `svc_spawnstatic` (20);
  - the model's precache entry as a byte, found by the text of `e`'s `model` (0 for an empty model,
    and the fatal error `SV_ModelIndex: model <model> not precached` when the text is not in the
    list);
  - `frame`, `colormap` and `skin` as bytes;
  - then for x, y and z in turn the coordinate of `origin` and the angle of `angles` (BUILTIN-13.2).

  Then it frees `e` (EDICT-7.5).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BUILTIN_SVC_SOUND` | 6 | `WinQuake/protocol.h`, `svc_sound` |
| `BUILTIN_SVC_PRINT` | 8 | `WinQuake/protocol.h`, `svc_print` |
| `BUILTIN_SVC_STUFFTEXT` | 9 | `WinQuake/protocol.h`, `svc_stufftext` |
| `BUILTIN_SVC_LIGHTSTYLE` | 12 | `WinQuake/protocol.h`, `svc_lightstyle` |
| `BUILTIN_SVC_PARTICLE` | 18 | `WinQuake/protocol.h`, `svc_particle` |
| `BUILTIN_SVC_SPAWNSTATIC` | 20 | `WinQuake/protocol.h`, `svc_spawnstatic` |
| `BUILTIN_SVC_CENTERPRINT` | 26 | `WinQuake/protocol.h`, `svc_centerprint` |
| `BUILTIN_SVC_SPAWNSTATICSOUND` | 29 | `WinQuake/protocol.h`, `svc_spawnstaticsound` |
| `BUILTIN_SND_VOLUME` | 1 | `WinQuake/protocol.h`, `SND_VOLUME` |
| `BUILTIN_SND_ATTENUATION` | 2 | `WinQuake/protocol.h`, `SND_ATTENUATION` |
| `BUILTIN_DEFAULT_SOUND_VOLUME` | 255 | `WinQuake/sound.h`, `DEFAULT_SOUND_PACKET_VOLUME` |
| `BUILTIN_DEFAULT_SOUND_ATTENUATION` | 1.0 | `WinQuake/sound.h`, `DEFAULT_SOUND_PACKET_ATTENUATION` |
| `BUILTIN_DATAGRAM_SLACK` | 16 | `WinQuake/sv_main.c`, `SV_StartSound` and `SV_StartParticle`: `sv.datagram.cursize > MAX_DATAGRAM-16` |

## BUILTIN-13 Network messages

**Source:** `PF_WriteByte` to `PF_WriteEntity`, `WriteDest`; `WinQuake/common.c`,
`MSG_WriteChar`, `MSG_WriteByte`, `MSG_WriteShort`, `MSG_WriteLong`, `MSG_WriteCoord`,
`MSG_WriteAngle`, `MSG_WriteString`, `SZ_GetSpace`; `WinQuake/server.h`; `WinQuake/sv_main.c`,
`SV_ConnectClient`, `SV_SendClientMessages`.

### Behaviour

- **BUILTIN-13.1** The `Write*` builtins convert `to` to an integer and append to:
  - 0 (`MSG_BROADCAST`): the unreliable datagram.
  - 1 (`MSG_ONE`): the reliable message of the client slot of the edict in the global `msg_entity`.
    That goes through `NUM_FOR_EDICT` (BUILTIN-2.4) and fails with the runtime error `WriteDest: not
    a client` when its number is outside 1 to `maxclients`.
  - 2 (`MSG_ALL`): the reliable datagram.
  - 3 (`MSG_INIT`): the signon buffer.

  Any other value fails with the runtime error `WriteDest: bad destination`.
- **BUILTIN-13.2** The value is written little-endian: They write:
  - `WriteByte` and `WriteChar`, the low 8 bits of the integer conversion of `f` (BUILTIN-2.1);
  - `WriteShort`, the low 16 bits, and `WriteLong`, all 32;
  - `WriteCoord`, the low 16 bits of `(int)(f * 8)`, the product in f32;
  - `WriteAngle`, `((int)f * 256 / 360) & 255` in integer arithmetic, so the angle is truncated to
    whole degrees first and the division truncates toward zero (-90 gives 192);
  - `WriteString`, the text and its NUL;
  - `WriteEntity`, the edict number of `s` (through `NUM_FOR_EDICT`, BUILTIN-2.4) as a short.

  No value is range checked: `PARANOID` is off.
- **BUILTIN-13.3** The unreliable datagram and the reliable datagram are `LIMIT_MAX_DATAGRAM`
  (1024) bytes and the signon buffer is 8192; they are cleared for each map (the datagrams
  also after each frame's updates are sent). A write that does not fit is the fatal error
  `SZ_GetSpace: overflow without allowoverflow set`.
- **BUILTIN-13.4** A client slot's reliable message is `LIMIT_MAX_MSGLEN` (8000) bytes and may
  overflow. A write that does not fit prints the console message `SZ_GetSpace: overflow`, empties
  the message, marks it overflowed and then writes. The server drops that client when it next sends
  updates. The run continues.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BUILTIN_MSG_BROADCAST` | 0 | `WinQuake/pr_cmds.c`, `MSG_BROADCAST`: "unreliable to all" |
| `BUILTIN_MSG_ONE` | 1 | `WinQuake/pr_cmds.c`, `MSG_ONE`: "reliable to one (msg_entity)" |
| `BUILTIN_MSG_ALL` | 2 | `WinQuake/pr_cmds.c`, `MSG_ALL`: "reliable to all" |
| `BUILTIN_MSG_INIT` | 3 | `WinQuake/pr_cmds.c`, `MSG_INIT`: "write to the init string" |
| `BUILTIN_SIGNON_SIZE` | 8192 | `WinQuake/server.h`, `server_t`, `signon_buf[8192]` |
| `BUILTIN_CMD_TEXT_SIZE` | 8192 | `WinQuake/cmd.c`, `Cbuf_Init`: `SZ_Alloc (&cmd_text, 8192)` |

## BUILTIN-14 World queries

**Source:** `PF_traceline`, `PF_checkclient`, `PF_newcheckclient`, `PF_pointcontents`,
`PF_checkbottom`, `PF_aim`; `WinQuake/world.c`, `SV_Move`, `SV_ClipToLinks`,
`SV_PointContents`; `WinQuake/world.h`; `WinQuake/sv_move.c`, `SV_CheckBottom`.

### Behaviour

- **BUILTIN-14.1** `traceline(v1, v2, nomonsters, forent)` traces a point from `v1` to `v2` through
  the world and the linked edicts whose `solid` is not `SOLID_NOT`. It ignores `forent`, every edict
  whose `owner` is `forent`, `forent`'s own `owner`, and, when `forent`'s `size_x` is not 0, every
  edict whose `size_x` is 0. `forent` is never "none": when it is the world, every edict whose
  `owner` is the world (0) is ignored, so only the map and edicts with an owner can be hit.
  `nomonsters` is converted to an integer:
  - 1 (`MOVE_NOMONSTERS`) also ignores every edict whose `solid` is not `SOLID_BSP`.
  - 2 (`MOVE_MISSILE`) traces a box of `'-15 -15 -15'` to `'15 15 15'` instead of a point against
    edicts whose `flags` have `FL_MONSTER` (32).
  - Any other value is a normal trace.
- **BUILTIN-14.2** `traceline` writes all nine `trace_*` globals (EDICT-11.11): `trace_allsolid`,
  `trace_startsolid`, `trace_inopen` and `trace_inwater` as 0 or 1, `trace_fraction`,
  `trace_endpos`, `trace_plane_normal`, `trace_plane_dist`, and `trace_ent`, the edict hit or
  the world when nothing was hit. It returns nothing; the 1.01 prototype `void(...)` agrees.
- **BUILTIN-14.3** `checkclient()` returns a client edict that `self` might see, or the world. When
  at least 0.1 seconds of server time have passed since it last chose, it chooses again. Starting
  after the last choice, it cycles through client edicts 1 to `maxclients`. It takes the first that
  is not free, has `health` above 0 and has no `FL_NOTARGET` (128) in `flags`, or the last choice
  again if no other qualifies. It stores the PVS at that client's `origin + view_ofs`. It returns
  the world when the chosen edict is free or its `health` is 0 or less, or when the leaf at `self`'s
  `origin + view_ofs` is not in the stored PVS; otherwise the chosen edict.
- **BUILTIN-14.4** `pointcontents(v)` returns the contents of the world model's point hull at
  `v`: `CONTENTS_EMPTY` (-1), `CONTENTS_SOLID` (-2), `CONTENTS_WATER` (-3), `CONTENTS_SLIME`
  (-4), `CONTENTS_LAVA` (-5) or `CONTENTS_SKY` (-6). The current contents -9 to -14 are
  returned as `CONTENTS_WATER`. Entities are not considered.
- **BUILTIN-14.5** `checkbottom(e)` returns 1 when `SV_CheckBottom` finds `e`'s bounding box
  supported and 0 otherwise. It is supported in either case:
  - The world is solid 1 unit below each bottom corner.
  - Traces down from the bottom centre and from each bottom corner all hit within 36 units (two
    steps), and no corner's floor is more than 18 units (`BUILTIN_STEPSIZE`) below the centre's.

  It writes nothing.
- **BUILTIN-14.6** `aim(e, speed)` ignores `speed` and returns a direction for `e` to shoot along,
  reading `v_forward`, the `teamplay` and `sv_aim` (0.93) settings and the `takedamage` and `team`
  fields: `v_forward` itself when a trace from `e`'s origin plus 20 units up along `v_forward` for
  2048 units hits an edict with `takedamage` `DAMAGE_AIM` (2) that is not a teammate. Otherwise it
  picks among the edicts with `takedamage` `DAMAGE_AIM` other than `e` and its teammates. Of those a
  trace to the centre reaches, it takes the one whose centre has the largest dot product with
  `v_forward` from that start point, at least `sv_aim`. It scales `v_forward` by the dot product of
  `v_forward` with the difference of the two edicts' `origin`s. It returns that with its z replaced
  by that difference's z, normalized. With no such edict it returns `v_forward`. It writes nothing.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BUILTIN_MOVE_NORMAL` | 0 | `WinQuake/world.h`, `MOVE_NORMAL` |
| `BUILTIN_MOVE_NOMONSTERS` | 1 | `WinQuake/world.h`, `MOVE_NOMONSTERS` |
| `BUILTIN_MOVE_MISSILE` | 2 | `WinQuake/world.h`, `MOVE_MISSILE` |
| `BUILTIN_CHECKCLIENT_INTERVAL` | 0.1 | `PF_checkclient`: `sv.time - sv.lastchecktime >= 0.1` |
| `BUILTIN_STEPSIZE` | 18 | `WinQuake/sv_move.c`, `STEPSIZE` |
| `BUILTIN_SV_AIM_DEFAULT` | 0.93 | `PF_aim`, `cvar_t sv_aim = {"sv_aim", "0.93"}` |

## BUILTIN-15 Movement

**Source:** `PF_walkmove`, `PF_droptofloor`, `PF_changeyaw`; `WinQuake/sv_move.c`,
`SV_movestep`, `SV_MoveToGoal`, `SV_StepDirection`, `SV_NewChaseDir`, `SV_CloseEnough`;
`WinQuake/mathlib.c`, `anglemod`.

### Behaviour

- **BUILTIN-15.1** `walkmove(yaw, dist)` acts on `self`. When `self`'s `flags`, converted to an
  integer, has none of `FL_ONGROUND` (512), `FL_FLY` (1) and `FL_SWIM` (2), it returns 0 and changes
  nothing. Otherwise it tries to move `self` by `(cos(y) * dist, sin(y) * dist, 0)` with `y =
  (f32)(yaw * M_PI * 2 / 360)`. It steps up and down stairs (18 units) and refuses to walk off an
  edge. Flying and swimming monsters adjust height toward their `enemy`. It returns 1 if it moved
  and 0 if not.
- **BUILTIN-15.2** A successful `walkmove` writes `origin`, may write `groundentity` and clear
  `FL_PARTIALGROUND` (EDICT-12.13, EDICT-12.18), and relinks `self` touching triggers, which
  can run their `touch` functions as nested runs (BUILTIN-1.5). After the move it restores the
  global `self` and the current function to what they were before; it does not restore
  `other` or any other global a touch function changed.
- **BUILTIN-15.3** `droptofloor()` acts on `self` and ignores its parameters (the 1.01
  prototype declares two; the rerelease's declares none). It traces `self`'s box from `origin`
  to 256 units below, as a normal move ignoring `self`. When the trace is all in solid or hits
  nothing it returns 0 and changes nothing. Otherwise it sets `origin` to the end of the trace,
  links `self` without touching triggers, sets `FL_ONGROUND` in `flags`, sets `groundentity`
  to the edict hit (the world for the map) and returns 1.
- **BUILTIN-15.4** `ChangeYaw()` turns `self`'s yaw toward `ideal_yaw` by at most `yaw_speed`,
  in f32: `current = anglemod(angles_y)`; if `current == ideal_yaw` it changes nothing.
  Otherwise `move = ideal_yaw - current`, minus 360 when `ideal_yaw > current` and
  `move >= 180`, plus 360 when `ideal_yaw <= current` and `move <= -180`; then clamped to
  `yaw_speed` when positive and to `-yaw_speed` when not; and `angles_y` becomes
  `anglemod(current + move)`.
- **BUILTIN-15.5** `anglemod(a)` is `(360.0/65536) * ((int)(a * (65536/360.0)) & 65535)` in double,
  rounded to f32. The angle is wrapped to 0 up to 360 and truncated toward zero to a multiple of
  360/65536 degrees. So `ChangeYaw` can leave `angles_y` a little short of `ideal_yaw` (20 becomes
  19.995117). It can also change it even when it is already equal to `ideal_yaw` unless `ideal_yaw`
  is such a multiple.
- **BUILTIN-15.6** `movetogoal(step)` acts on `self` and its `goalentity`. When `self` is not on the
  ground, flying or swimming (as `walkmove` checks) it writes 0 to `RETURN` and changes nothing
  else. When `self`'s `enemy` is not the world and `self`'s `absmin` and `absmax` widened by `step`
  overlap the goal's, it does nothing. Otherwise it tries a step of `step` toward `ideal_yaw`,
  unless `rand() & 3` is 1. When it did not try or the step failed, it chooses a new direction
  toward the goal. It tries the eight 45-degree headings in an order that also uses `rand()`, and
  sets `ideal_yaw` to the heading taken. Each try sets `ideal_yaw`, turns `self` as `ChangeYaw`
  does, steps as `walkmove` does without touching triggers, keeps the step only if `angles_y -
  ideal_yaw` after the turn is not strictly between 45 and 315, and then relinks `self` touching
  triggers. It writes `angles`, `ideal_yaw`, `origin`, `groundentity` and `flags` (EDICT-12.20).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BUILTIN_DROPTOFLOOR_DEPTH` | 256 | `PF_droptofloor`: `end[2] -= 256` |
| `BUILTIN_ANGLEMOD_STEPS` | 65536 | `WinQuake/mathlib.c`, `anglemod` |

## BUILTIN-16 Errors and debugging

**Source:** `PF_error`, `PF_objerror`, `PF_break`, `PF_coredump`, `PF_traceon`, `PF_traceoff`,
`PF_eprint`; `WinQuake/pr_edict.c`, `ED_Print`, `ED_PrintNum`, `ED_PrintEdicts`.

### Behaviour

- **BUILTIN-16.1** `error(s)` prints `======SERVER ERROR in <function>:`, a newline, the joined
  text (BUILTIN-7.3) and a newline, where `<function>` is the name of the QuakeC function that
  called it; then it prints `self` as `eprint` does and raises a host error (BUILTIN-3.2).
- **BUILTIN-16.2** `objerror(s)` prints `======OBJECT ERROR in <function>:` and the text in the
  same way, prints `self`, frees `self` (EDICT-7.5), then raises a host error. id's comment
  says "the level can continue", but the code stops the server as `error` does.
- **BUILTIN-16.3** `break()` prints the console message `break statement` and then writes to
  address -4 ("dump to debugger"), which crashes the engine. This spec fixes the answer: after
  the message it is the fatal error `break statement` (BUILTIN-3.3).
- **BUILTIN-16.4** `traceon()` and `traceoff()` set and clear the VM's statement trace flag
  (VM-2.3, VM-18.3). They change no global or field.
- **BUILTIN-16.5** `eprint(e)` prints `e`'s fields to the console as `ED_Print` formats them,
  and `coredump()` prints `num_edicts` and then every edict from 0 to
  `num_edicts - 1` the same way. `e` goes through `NUM_FOR_EDICT` (BUILTIN-2.4). The text is
  not part of this spec; they change nothing QuakeC can observe.

## BUILTIN-17 The rerelease's prototypes

**Source:** `quakec/defs.qc` in
[id-Software/quake-rerelease-qc](https://github.com/id-Software/quake-rerelease-qc) at commit
`634eefab09a77eb7b5f5ca7078ba3d8784a91142` (corpus source `quake-rerelease-qc`, sha256
`7694c006223ec43f05b923c8fe7691a6ed8298141d1562d98d6c86162de6129d`).

### Behaviour

- **BUILTIN-17.1** For every number from 1 to 78 that the rerelease's `defs.qc` declares, it
  uses the name and number of BUILTIN-5, and the same prototype except as BUILTIN-17.2 and
  BUILTIN-17.3 say. It leaves 5, 33, 39, 42, 50, 60 to 66 and 71 undeclared, as the 1.01
  `defs.qc` does.
- **BUILTIN-17.2** The rerelease declares `droptofloor` as `float()`, where 1.01 declares
  `float(float yaw, float dist)`; the builtin ignores its parameters either way (BUILTIN-15.3).
  It declares `dprint` (25) as `void(string s, ...)`, which BUILTIN-7.3 already handles.
- **BUILTIN-17.3** The rerelease declares no builtin with number 23, 24 or 73: `bprint`,
  `sprint` and `centerprint` are `#0:ex_bprint`, `#0:ex_sprint` and `#0:ex_centerprint`,
  variadic extension builtins the rerelease's engine finds by name. Its other `#0:ex_*`
  builtins and `checkextension` (`#99`) are not vanilla and are not in this spec; the engine
  target database (P2-04) covers them.

## BUILTIN-18 vkQuake's profile

**Source:** [Novum/vkQuake](https://github.com/Novum/vkQuake) at commit
`27789d7333a46674474d871137bb71e056719628`: `Quake/pr_exec.c` (`PR_ExecuteProgram`),
`Quake/pr_ext.c` (`PF_Fixme`, `PR_EnableExtensions`, `extensionbuiltins`) and
`Quake/quakedef.h` (`MAX_SOUNDS`, `MAX_MODELS`). Ported under ADR-0018; each file's header
grants "version 2 of the License, or (at your option) any later version".

The compiler differential runs a mod written for an engine with extension builtins under this
profile (DIFF-12.19); everything else runs under id's.

### Behaviour

- **BUILTIN-18.1** Every builtin number reaches the dispatch (VM-14.7): `PR_ExecuteProgram`
  calls builtin 0, `PF_Fixme`, for a number past its table ("if (i >= qcvm->numbuiltins) i =
  0; // just invoke the fixme builtin."), and `PF_Fixme` looks the number up among the
  extension builtins. id's numbers keep id's builtins (BUILTIN-6 to BUILTIN-16): the profile
  changes which numbers exist and the precache limits, not what id's builtins do.
- **BUILTIN-18.2** A number that has no builtin fails as `PF_Fixme` does when no extension has
  the number: `PR_RunError ("unimplemented builtin #%i - %s", binum, funcname)`, where
  `funcname` is the name of the function the `CALL` called. This holds for id's gaps
  (BUILTIN-1.2) too, which vkQuake's table fills with `PF_Fixme`.
- **BUILTIN-18.3** The precache lists hold `MAX_SOUNDS` 2048 sounds and `MAX_MODELS` 8192
  models ("#define MAX_MODELS 8192 // johnfitz -- was 256", "#define MAX_SOUNDS 2048 //
  johnfitz -- was 256"), in place of LIMIT-6.2's 256 each.
- **BUILTIN-18.4** **Withdrawn** 2026-11-06: it said the mock keeps no player info string, which
  stopped holding once `clientcommand` and `setinfo` read and decode one; replaced by
  BUILTIN-18.29.
- **BUILTIN-18.5** `clientstat(num, type, fld)` (#232) and `globalstat(num, type, name)` (#233)
  are `PF_clientstat` and `PF_globalstat`: they choose what the server sends a client as stat
  `num` (`PR_CustomStat`), which no builtin reads back, so they change nothing QuakeC sees.
  `globalstat` reads `name` with `G_STRING`, so a value that is no string is the mock's
  string error (BUILTIN-2.8); `clientstat` reads `fld` with `G_INT`.
- **BUILTIN-18.6** `registercvar(name, value)` (#93) is `PF_registercvar`, which makes the
  setting `name` with `Cvar_Create` unless it exists, so `cvar` then reads it. The value it
  gives a new setting is read from the first parameter again: "const char *value =
  (qcvm->argc > 1) ? G_STRING (OFS_PARM0) : \"\";", so `registercvar("x", "5")` makes `x`
  with the text `x`, and a call with one argument makes it empty. An existing setting is
  unchanged.
- **BUILTIN-18.7** `strftime(uselocaltime, format, ...)` (#478) is `PF_strftime`, which writes
  `format` with C's `strftime` at `time (NULL)` into a new temporary string. The wall clock would
  make two runs differ, so the mock's time is fixed, as its random source is (DIFF-6.2): 1970-01-01
  00:00:00 UTC, a Thursday, for local and UTC time alike. Each conversion is its text at that
  instant (`%Y` `1970`, `%m` `01`, `%d` `01`, `%H` `00`, `%z` `+0000`, `%Z` `GMT`, `%a` `Thu` and so
  on, the C and POSIX conversions). `%%` is `%`, and any other `%` sequence is kept as written. A
  text that does not fit vkQuake's `STRINGTEMP_LENGTH` (1024 bytes) with its terminator is empty, as
  `strftime` then returns 0. The result is a new engine string (EDICT-13.1).
- **BUILTIN-18.8** `sprintf(format, ...)` (#627) is `PF_sprintf`, `PF_sprintf_internal (format, 1,
  ...)` into a 1024-byte temporary string, the result a new engine string. It reads each directive
  as vkQuake does:
  - an argument position `N$`;
  - the flags `#0- +` (a width written with a leading `0` also sets `0`);
  - a width and a precision that `*` or `*N$` take from a float argument (a negative width
    left-justifies);
  - the letters `h` (a float argument), `l` and `L` (an integer one) and `q` (64 bits).

  An argument is a float unless a letter, `%i` or `%p` makes it an integer, and one not passed is 0
  or the empty string. The conversions are:
  - `%d`, `%i`, `%o`, `%u`, `%x`, `%X`, `%e`, `%E`, `%f`, `%F`, `%g`, `%G`, `%c` and `%s` are
    written as glibc's `printf` writes them (a negative NaN as `-nan`).
  - `%p` and `%P` are `%x` and `%X` zero-padded to 8.
  - `%v` and `%V` are a vector's three components as `%g` or `%G` with spaces between.
  - `%S` is the string in double quotes. When it has a line break or quote it has a leading `\` and
    `\n`, `\r` and `\"` escaped.

  A float converted to an integer is truncated as x86-64's `cvttsd2si` does, `INT64_MIN` out of
  range. `%%` is `%`. A `.` with no number or `*` after it, a `*N` with no `$`, and any other letter
  (`%I` among them) end the text there. The text stops at 1023 bytes, and a `%c` of 0 ends its own
  directive's text at the NUL. A string argument that is no string is the mock's string error
  (BUILTIN-2.8).
- **BUILTIN-18.9** `strzone(s, ...)` (#118) is `PF_strzone`: every argument the call passed,
  read with `G_STRING`, joined into a new engine string that it remembers as zoned.
  `strunzone(s)` (#119) is `PF_strunzone`: it reads `s` with `G_STRING`, does nothing for 0
  ("don't bug out if they gave a null string"), and frees a zoned string with
  `PR_ClearEngineString`, after which the value is no string, as vkQuake's `PR_GetString` then
  refuses it ("attempt to get a non-existant string"): the mock's string error (BUILTIN-2.8). A
  string `strzone` did not make, or one already freed, is left as it is ("string wasn't
  strzoned" is only a console warning). A freed value is not reused.
- **BUILTIN-18.10** **Withdrawn** 2026-11-06: it made every `fopen` open nothing, which stopped
  holding once the mock keeps the files QuakeC writes; replaced by BUILTIN-18.36.
- **BUILTIN-18.11** `cvar_string(name)` (#448) is `PF_cvar_string`:
  - For a known setting it is a new temporary string holding its text (`var->string` for server
    QuakeC), cut to 1023 bytes.
  - For `game`, when no setting has the name, it is the game's directory names (`COM_GetGameNames`),
    which for the mock's game is `id1`.
  - For any other name it is 0, the null string.
- **BUILTIN-18.12** **Withdrawn** 2026-11-06: it gave a client's name and colours as the fixed
  texts a client enters with, which stopped holding once `setinfo` and `forceinfokey` change
  them; replaced by BUILTIN-18.30.
- **BUILTIN-18.13** `print(s, ...)` (#339) is `PF_print`, which writes each argument the call
  passed, read with `G_STRING`, to the console. The mock has no console, so it reads and checks
  them, as `dprint` does (BUILTIN-11.3).
- **BUILTIN-18.14** `checkextension(name)` (#99) is `PF_checkextension`. It is 0 for a name not in
  vkQuake's `qcextensions` list. For one in it, the setting `pr_ext_NAME` in lower case is made with
  `1` unless it exists (`Cvar_Create`), and the answer is 1 unless that setting is 0. The entries
  with a support check (`DP_ENT_ALPHA`, `DP_ENT_COLORMOD`, `DP_ENT_SCALE`, the particle ones) pass
  it under the server's defaults: protocol RMQ, `PEXT2_SUPPORTED_SERVER` with
  `PEXT2_REPLACEMENTDELTAS` (`Quake/protocol.h`), `r_fteparticles` 1 and `cl_nopext` 0, so every
  name in the list is supported.
- **BUILTIN-18.15** `min(a, b, ...)` (#94) and `max(a, b, ...)` (#95) are `PF_min` and `PF_max`:
  the first argument, replaced by each later one the call passed for which `r > v` (`r < v`)
  holds, so a NaN is the answer only when it comes first. `bound(min, value, max)` (#96) is
  `PF_bound`: `value` set to `max` when above it, then to `min` when below it, so `min` wins
  when the two cross.
- **BUILTIN-18.16** `strtolower(s)` (#480) and `strtoupper(s)` (#481) are `PF_strtolower` and
  `PF_strtoupper`: a new temporary string of `s`'s bytes through `q_tolower` (`q_toupper`),
  which change only ASCII letters, up to 1023 of them.
- **BUILTIN-18.17** `strconv(ccase, redalpha, rednum, s, ...)` (#224) is `PF_strconv`: the strings
  from the fourth argument on, joined (`PF_VarString (3)`; the mock has no localisation file, so
  each is itself), up to 1023 bytes, each byte converted as `chrconv_number`, `chrchar_alpha` and
  `chrconv_punct` convert it. A digit in one of the four digit rows (`0` to `9` plus 0, 128, 98 or
  -30) moves to the row `rednum` names:
  - 1 is white.
  - 2 is red.
  - 3 is the special row at -30.
  - 4 is the one at 98.
  - Any other is its own.

  A letter keeps its place in the alphabet; `ccase` 1 makes it lower case and 2 upper; `redalpha` 1
  makes it white, 2 red, 5 red on even positions and 6 red on odd ones, any other its own colour.
  Any other byte is kept when `redalpha` is 0 or its low 7 bits are below 16, else moved to the
  white or red half by `redalpha` 1 or 2. The arguments are read as `G_FLOAT` and `(int)`
  (BUILTIN-2.2).
- **BUILTIN-18.18** `num_for_edict(e)` (#512) is `PF_num_for_edict`: "G_FLOAT (OFS_RETURN) =
  G_EDICTNUM (OFS_PARM0);", the edict's number, and `NUM_FOR_EDICT`'s error for a value that
  is no edict (BUILTIN-2.7).
- **BUILTIN-18.19** **Withdrawn** 2026-11-04: it said a hexadecimal number is exact up to 13
  digits, but C rounds it correctly at any length (#717); replaced by BUILTIN-18.25.
- **BUILTIN-18.20** `clienttype(e)` (#455) is `PF_clienttype`: `e` is read through `G_EDICT` and
  `NUM_FOR_EDICT` (BUILTIN-2.7). The answers are:
  - 3, `CLIENTTYPE_NOTACLIENT`, for an edict that is no client slot (`i >= svs.maxclients`, the
    world among them, as `NUM_FOR_EDICT (ed) - 1` wraps);
  - 1, `CLIENTTYPE_REAL`, for an active client with a connection, which every client of the mock is
    (DIFF-4.1);
  - 0, `CLIENTTYPE_DISCONNECTED`, for an empty slot.
- **BUILTIN-18.21** `strlen(s)` (#114) is `PF_strlen`, `s`'s length in bytes. `strcat(s, ...)`
  (#115) is `PF_strcat`. Each argument the call passed is read with `G_STRING` and appended with
  `q_strlcat` into a 1024-byte temporary string. It stops after the first that does not fit ("if (s
  >= STRINGTEMP_LENGTH) ... break;"). So the text is cut to 1023 bytes and no later argument is
  read. `substring(s, start, length)` (#116) is `PF_substring`, with `start` and `length` read as
  `G_FLOAT` and `(int)` (BUILTIN-2.2):
  - A negative `start` counts from the end (`slen + start`). A `start` still negative becomes 0.
  - A negative `length` ends that far from the end (`slen - start + (length + 1)`).
  - A `start` at or past the end or a `length` of 0 or less gives the empty string.
  - Otherwise it is up to `length` bytes from `start`, at most 1023.
- **BUILTIN-18.22** `strncmp(a, b, len, aofs, bofs)` (#228) is `PF_strncmp`: with two arguments
  glibc's `strcmp (a, b)`; with more, `strncmp (a + aofs, b, len)`, where `aofs` defaults to 0
  and becomes `strlen (a)` when negative or past it, and `bofs` is read but not used ("bofs =
  strlen (b);" changes nothing compared). The answer is the difference of the first bytes that
  differ, as unsigned chars, or 0. `strcasecmp(a, b)` (#229) and `strncasecmp(a, b, len, aofs,
  bofs)` (#230) are both `PF_strncasecmp`, the same with QuakeSpasm's `q_strcasecmp` and
  `q_strncasecmp` (`Quake/common.c`): ASCII letters lowered, and the answer `c1 - c2` of the
  first `char`s that differ or where `a` ends, which x86 signs, so a byte from 128 up counts
  as negative. A negative `len` is past any string. `strstrofs(s, sub, firstofs)` (#221) is
  `PF_strstrofs`: -1 when `firstofs` is not 0 and is negative or past `strlen (s)`; else the
  offset in `s` of `sub` found from `firstofs` (an empty `sub` at `firstofs`), or -1.
- **BUILTIN-18.23** `tokenize(s)` (#441) and `tokenize_console(s)` (#514) are `PF_Tokenize` and
  `PF_tokenize_console`, both `tokenizeqc (G_STRING (OFS_PARM0), ...)` (its `dpfuckage` flag is read
  by nothing). The engine's one token list (`qctoken`, `MAXQCTOKENS` 64) is emptied. Then while it
  holds fewer than 64:
  - The bytes up to `' '` are passed over as unsigned chars (`*(const unsigned char *)str <= ' '`).
  - The word's start is noted, and `COM_Parse` reads the word, its end the byte `COM_Parse` stopped
    at.

  The text's end, or a `NULL` from `COM_Parse`, ends the list. The count is returned as a float.
  `COM_Parse` is `COM_ParseEx (data, CPE_NOTRUNC)` (`Quake/common.c`):
  - White space is a byte `c = *data` with `c <= ' '`, `char` being signed, so a byte from 0x80 up
    is white space too.
  - `//` comments to the line's end and `/* */` comments are passed over. The text's end there
    returns `NULL`.
  - A `"` reads to the next `"` or the end.
  - `{`, `}`, `(`, `)`, `'` and `:` are a word of one byte.
  - Any other word runs to a byte that is one of `{ } ( ) '` or not above 32 (`:` is not a stop, "so
    that ip:port works").
  - A word past `COM_PARSE_MAX_TOKEN_SIZE - 1` bytes (4095) returns `NULL`.

  `argv(n)` (#442) is `PF_ArgV`: `n` read as `(int) G_FLOAT`, a negative one counting from the end
  (`idx += qctoken_count`), and the token's text in a temporary string (`q_strlcpy` into
  `STRINGTEMP_LENGTH` 1024, so at most 1023 bytes), or 0, the null string, outside the list.
  `argv_start_index(n)` (#515) and `argv_end_index(n)` (#516) are `PF_argv_start_index` and
  `PF_argv_end_index`: the token's start or end as a float, or -1. The list stays until the next
  tokenize; the compiler differential restores the engine before each call (DIFF-12.20).
- **BUILTIN-18.24** `tokenizebyseparator(s, separator, ...)` (#479) is `PF_tokenizebyseparator`. The
  separators are the arguments after `s` (`qcvm->argc - 1`, at most 7). The list is emptied and,
  unless `s` is empty, `s` is scanned a byte at a time:
  - A token from the last start is made at the end of `s`, and where a separator's bytes start
    (`strncmp (str, sep[s], seplen[s])`, the first that does). The scan then moves past the
    separator.
  - When the text goes on and the list holds fewer than 64, the next token starts there. Otherwise
    the scan ends.
  - The scan always moves one byte on (`str++`), so the byte after a separator never starts one:

  `a,,b` split at `,` is `a` and `,b`, and `a,` is `a` alone. The count is returned as a float.
  Source: Novum/vkQuake@27789d7333a46674474d871137bb71e056719628, `Quake/pr_ext.c`, `tokenizeqc`,
  `PF_Tokenize`, `PF_tokenize_console`, `PF_tokenizebyseparator`, `PF_ArgV`, `PF_argv_start_index`,
  `PF_argv_end_index`; `Quake/common.c`, `COM_ParseEx`.
- **BUILTIN-18.25** `stof(s)` (#81) is `PF_stof`, "G_FLOAT (OFS_RETURN) = atof (G_STRING
  (OFS_PARM0));": C's `atof`, `strtod` of the longest prefix that is a number, rounded to a float.
  After white space and an optional sign it reads one of these, and with none it is 0:
  - a decimal number with an optional point and an exponent taken only when a digit follows its `e`
    and sign;
  - a hexadecimal one after `0x` with an optional `p` exponent;
  - `inf`, `infinity` or `nan` in any case.

  A decimal number is rounded correctly, as glibc's `strtod` does, and so is a hexadecimal one,
  whatever its digits and exponent: C99 (N1256) 7.20.1.3 paragraph 5, "If the subject sequence has
  the hexadecimal form and FLT_RADIX is a power of 2, the value resulting from the conversion is
  correctly rounded." So `0x1.` and 300 `0` digits then `p0` is 1, and `0x1.000001000000081` is the
  double `0x1.0000010000001p+0`, whose float is `0x1.000002p+0`. This is not `Q_atof`
  (BUILTIN-11.7), which `cvar` uses.
- **BUILTIN-18.26** A run executes at most `VKQUAKE_RUNAWAY` statements, 0x1000000, in place
  of LIMIT-4.1's 99999: `PR_ExecuteProgram` counts up from 0 and fails before the statement
  that brings its count above it, "if (++profile > 0x1000000) // spike -- was decimal 100000,
  0x10000000 in QSS" then `PR_RunError ("runaway loop error")`. So its counter in LIMIT-4.3's
  terms starts from 0x1000001.
- **BUILTIN-18.27** Each client slot has a userinfo string of `\key\value` pairs,
  `SERVER_INFO_STRING_SIZE` 8192 bytes with its zero, and the name and colours decoded from it. A
  client enters with `\name\player\topcolor\0\bottomcolor\0`, named `player` with colours 0
  (DIFF-4.1), what the mock's client would send. `SV_UpdateInfo` of a key on player slot `n`
  (`Quake/cl_main.c`) reads the key's old value (`Info_GetKey` into 1024 bytes). When the new one
  differs, it sets it with `Info_SetKey` (`Quake/common.c`). That removes the old pair, then for a
  value that is not empty appends `\key\value`. It appends nothing when the key is empty, either
  holds a `\`, or the string would reach the size less one. It then decodes the string
  (`SV_DecodeUserInfo`): `top` and `bot` are `atoi` of `topcolor` and `bottomcolor` (each read into
  64 bytes), "& 15", and 13 when above
  13. Then "client->edict->v.team = bot + 1;" and "client->colors = (top << 4) | bot;". The name is
  `name`, `unnamed` when it is empty. When it differs from the kept name it is kept, cut to 31 bytes
  (`name[32]`), and `netname` is set to a new engine string of it. So a name over 31 bytes is set
  again at every decode. The network messages it sends are not kept (DIFF-6.5). `atoi` is glibc's:
  white space, a sign, digits, a value past a `long` that `long`'s limit, then its low 32 bits as
  C's `(int)` on x86-64.
- **BUILTIN-18.28** `clientcommand(e, s)` (#440) is `PF_clientcommand`: `e` through `G_EDICT`
  (BUILTIN-2.7) and `NUM_FOR_EDICT` (BUILTIN-2.9), `s` through `G_STRING`; for an edict whose
  slot is an active client, "Cmd_ExecuteString (str, src_client);", and otherwise only a console
  message. `Cmd_TokenizeString` reads the words `COM_Parse` reads up to the first line feed, at
  most 80, each cut to 1023 bytes, and the first is matched without case. From a client only a
  command registered with `Cmd_AddCommand_ClientCommand` runs ("if (src == src_client &&
  cmd->srctype != src_client)" prints and runs nothing), and `Quake/host_cmd.c` registers two:
  `serverinfo`, which prints, and `setinfo` (`Host_Setinfo_f`), which with exactly two
  arguments and a key not starting with `*` is `SV_UpdateInfo` of the client's own slot
  (BUILTIN-18.27), and otherwise prints. So `color`, `say` and every other command do nothing
  from `clientcommand`.
- **BUILTIN-18.29** `forceinfokey(player, key, value)` (#213) is `PF_sv_forceinfokey`: the
  player through `G_EDICTNUM` (BUILTIN-2.7), the key and value through `G_STRING`, then
  `SV_UpdateInfo`. On the world a cvar registered with `CVAR_SERVERINFO` (`fraglimit`,
  `timelimit`, `teamplay` and `noexit` in `Quake/host.c`) is set with `Cvar_Set`, which `cvar`
  reads back, and any other key goes to the server's info string, which no builtin the mock
  ports reads. On slot 1 to `maxclients`, active or not, the key is set in that slot's userinfo
  as BUILTIN-18.27 says, a `*` key included. Past `maxclients` nothing changes.
- **BUILTIN-18.30** `infokey(e, key)` (#80) is `PF_infokey_s`, which reads `e` with `G_EDICTNUM`
  (BUILTIN-2.7) and `key` with `G_STRING`. On the world, `*version` is `ENGINE_NAME_AND_VER`,
  `vkQuake 1.37.1` (`Quake/quakever.h`). On an active client: The keys are:
  - `ip` is its socket's address, `LOCAL` for the local loop (`Quake/net_loop.c`), which every
    client of the mock is.
  - `ping` is `%f` of its average ping, `0.000000`, as the mock's clients never ping.
  - `protocol` is `rmq999`, vkQuake's default protocol.
  - `name` is the client's name.
  - `topcolor` and `bottomcolor` are `%u` of "client->colors >> 4" and "client->colors & 15"
    (BUILTIN-18.27).
  - `team` is `t` and "(client->colors & 15) + 1".
  - `*VIP` and `*spectator` are empty and `csqcactive` is `0`.

  Any other key, and any key on an edict that is no active client, is 0, the null string. A text is
  a new temporary string.
- **BUILTIN-18.31** `sin(x)` (#60) is `PF_Sin`, "sin (G_FLOAT (OFS_PARM0))", and `pow(a, b)`
  (#97) `PF_pow`, "pow (G_FLOAT (OFS_PARM0), G_FLOAT (OFS_PARM1))": C's functions of the
  floats as `double`s, rounded to a float. `mod(a, n)` (#245) is `PF_mod`: 0 when `n` is 0,
  else "a - (n * (int)(a / n))" in float, `(int)` as BUILTIN-2.1 and BUILTIN-2.2 say.
- **BUILTIN-18.32** `str2chr(s, ofs)` (#222) is `PF_str2chr`: `ofs` is `(int)` of the second
  parameter when the call passed one, else 0. A negative `ofs` has the length added. The answer is 0
  when `ofs` is not 0 and is negative or past the length. Else it is the byte at `ofs`, unsigned,
  the terminator at the length. `chr2str(c, ...)` (#223) is `PF_chr2str`. It goes through each
  argument the call passed, while the text is shorter than `STRINGTEMP_LENGTH - 6` (1018) bytes. The
  code `u` is C's `(unsigned int)` of the float (on x86-64 the low 32 bits of a 64-bit truncation, 0
  for a NaN or a value past 64 bits). The byte is `u` for `0xe000` to `0xe0ff` (its low byte) and
  for a code below 256 (`qc_isascii`), else `?`. A zero byte ends the text. The text is a new
  temporary string.
- **BUILTIN-18.33** `strpad(pad, s, ...)` (#225) is `PF_strpad`. The text is the strings from the
  second joined (`PF_VarString (1)`):
  - For a negative `pad`, `-pad` less the length spaces, 0 to 1023, come before the text.
  - For a positive one, the text comes first, cut to 1023 bytes, then `pad` (at most 1023) less the
    length spaces, never fewer than 0.

  `strreplace(search, replace, subject)` (#484) is `PF_strreplace`: for an empty `search`,
  `subject`; else `subject` from the left, each place `search` starts replaced by `replace` and
  every other byte copied, while the result is shorter than `STRINGTEMP_LENGTH - replacelen - 2`
  bytes.
- **BUILTIN-18.34** `uri_escape(s)` (#510) is `PF_uri_escape`: letters, digits, `.`, `-` and `_`
  copied and any other byte written as `%` and two upper-case hexadecimal digits, while the result
  is shorter than 1020 bytes. `uri_unescape(s)` (#511) is `PF_uri_unescape`. While the result is
  shorter than 1022 bytes, a `%` and two hexadecimal digits of either case is the byte they name.
  Any other byte, a `%` without two digits among them, is copied. A `%00` ends the text.
- **BUILTIN-18.35** `wasfreed(e)` (#353) is `PF_WasFreed`: `e` through `G_EDICT` (BUILTIN-2.7),
  then 1 when the edict is free and 0 when not.
- **BUILTIN-18.36** **Withdrawn** 2026-12-31: it gave a program only the files that QuakeC wrote in
  the same run. Replaced by BUILTIN-18.52.
- **BUILTIN-18.37** **Withdrawn** 2026-12-31: it did not say that the end of a program closes its
  files. Replaced by BUILTIN-18.53.
- **BUILTIN-18.38** **Withdrawn** 2026-12-31: it found only the files that QuakeC wrote. Replaced by
  BUILTIN-18.54.
- **BUILTIN-18.39** The string buffers are `NUMSTRINGBUFS` 64 lists of strings, a slot of which may
  be a hole; a handle is the buffer's number plus 1 (`BUFSTRBASE`), and a handle is read as C reads
  the float less 1: `unsigned int` (the low 32 bits of a 64-bit truncation) for `buf_del`,
  `bufstr_get` and `bufstr_add`, `(int)` for `buf_getsize`, a number of 64 or more being no buffer.
  `buf_create(type)` (#460, `PF_buf_create`) takes the type `string` when the call passed none, else
  reads it with `G_STRING`. For a type other than `string` in any case, or with every buffer in use,
  it is -1. Else it is the first buffer not in use, empty, as a handle. `buf_del(handle)` (#461)
  frees the buffer. `buf_getsize(handle)` (#462) is how many slots the buffer uses, holes among
  them; for a buffer not in use it writes no return value, so the caller reads what `OFS_RETURN`
  held. `bufstr_get(handle, index)` (#466) is the string at `index`, as `unsigned int`, as a new
  temporary string cut to 1023 bytes, and 0 for a hole, an index past the end or a buffer not in
  use. `bufstr_add(handle, s, order)` (#468) reads `s` with `G_STRING`. On a buffer in use it puts
  it at the end when `(int)order` is not 0, and otherwise in the first hole or at the end, and
  returns the index. On a buffer not in use it writes no return value.
- **BUILTIN-18.40** vkQuake's message buffers: the unreliable and reliable datagrams and the
  multicast buffer are `MAX_DATAGRAM` 64000 bytes ("#define MAX_DATAGRAM 64000 // max length of
  unreliable message //johnfitz -- was 1024"), and each signon buffer `SIGNON_SIZE` 31500; a write
  that does not fit is `SZ_GetSpace`'s fatal error, as BUILTIN-13.3 says. `WriteDest` also takes
  `MSG_EXT_MULTICAST` (4) and `MSG_EXT_ENTITY` (5), both the multicast buffer. The server runs
  `PROTOCOL_RMQ` with `PRFL_SHORTANGLE` and a four-byte coordinate (`PRFL_INT32COORD`, or
  `PRFL_FLOATCOORD` with the protocol extensions), so `WriteAngle` writes 2 bytes and `WriteCoord`
  4. `multicast(org, to)` (#82) is `PF_multicast`. It reads the origin through `G_VECTOR`, `to`
  through `(int)` and `msg_entity` through `NUM_FOR_EDICT` (BUILTIN-2.9). Then `SV_Multicast` sends
  the buffer to the clients `to` names, which the mock does not keep (DIFF-6.5). `MULTICAST_INIT`
  (8) is the exception. It first reserves its size in the signon buffers (`SV_ReserveSignonSpace`: a
  new, empty buffer when it does not fit in the last, a 257th being the fatal error
  `SV_AddSignonBuffer overflow`) and writes it there. Every kind then empties the multicast buffer.
  A `Write*` to `MSG_INIT` writes the last signon buffer without reserving.
- **BUILTIN-18.41** vkQuake's `sound(e, chan, samp, vol, atten)` (#8) is `PF_sound` then
  `SV_StartSound`: It reads `e` through `G_EDICT` (BUILTIN-2.7), `chan` through `(int)`, `samp`
  through `G_STRING`, and the volume `(int)(vol * 255)`. In order:
  - An empty sample does nothing.
  - The host errors of BUILTIN-12.1 are raised for a volume below 0 (one above 255 is 255), an
    attenuation outside 0 to 4 and a channel outside 0 to 255 (vkQuake's range).
  - A sample not in the sound list from entry 1 does nothing.
  - `e` is read through `NUM_FOR_EDICT`.

  The message goes to each spawned client's own datagram, which the mock does not keep. `particle(o,
  d, color, count)` (#48) is `PF_particle` then `SV_StartParticle`: dropped when the datagram holds
  more than 64000 less 18 bytes, else 18 bytes (the four-byte coordinates of BUILTIN-18.40).
  `ambientsound` (#74) keeps the sound for clients that connect later, so it writes no signon
  buffer, and `makestatic(e)` (#69) reads `e` through `G_EDICT`, keeps its state in the static
  entity list and frees it, writing no signon buffer. The mock does not read the extension fields
  `SV_BuildEntityState` reads for that state; `tag_entity`, read through `NUM_FOR_EDICT` when it is
  not 0, is the one whose bad value would be an error.
- **BUILTIN-18.42** `tracebox(v1, mins, maxs, v2, nomonsters, ent)` (#90) is `PF_tracebox`. It reads
  the four vectors through `G_VECTOR`, `nomonsters` through `G_FLOAT` and `ent` through `G_EDICT`.
  Then a start or end with a NaN in it is set to 0 0 0 in its parameter ("v1[0] = v1[1] = v1[2] =
  0"). The trace is the mock's, which hits nothing (DIFF-7.1): `trace_allsolid` and
  `trace_startsolid` 0, `trace_fraction` 1, `trace_inwater` 0, `trace_inopen` 1, `trace_endpos` the
  end, the plane 0, and `trace_ent` the world.
- **BUILTIN-18.43** `dropclient(e)` (#453) is `PF_dropclient`: `e` through `G_EDICT` and
  `NUM_FOR_EDICT`; for an active client, `SV_DropClient (false)`: `ClientDisconnect` runs with
  `self` the client, an error in it ending every run (VM-18.4), and `self` is put back; then
  the slot is no longer active and its name is empty ("host_client->name[0] = 0;"). For any
  other edict nothing happens.
- **BUILTIN-18.44** `uri_get(...)` (#513) is `PF_uri_get`, "G_VECTORSET (OFS_RETURN, 0, 0, 0);":
  it reads no parameter, starts no request and returns 0 0 0.
- **BUILTIN-18.45** `spawnclient()` (#454) is `PF_spawnclient`. From the last slot down ("`for (i =
  svs.maxclients; i-- > 0;)`"), the first not active is taken. It gets no connection ("botclients
  have no net connection, obviously."), and is connected with `SV_ConnectClient` (NET-7.4) and
  marked spawned. Its edict is cleared, `colormap` its number, `team` its bottom colour + 1 and
  `netname` its name. The edict is returned. With every slot active it returns the world. Such a
  client is a bot (NET-7.3), and `clienttype` of it is 2, `CLIENTTYPE_BOT`. The server simulation
  implements it under vkQuake's profile; the mock has no slots to fill.
- **BUILTIN-18.46** `dropclient(e)` (#453) is `PF_dropclient`: for an active client slot's edict
  `SV_DropClient (false)` (NET-7.9) with `host_client` the slot, put back after; anything else
  is passed over. The server simulation drops the slot so under vkQuake's profile.
- **BUILTIN-18.47** The statements above say what the mock answers, for a program run on its own. A
  program played on the server simulation under vkQuake's profile is told of that server, and
  BUILTIN-18.48, BUILTIN-18.50, BUILTIN-18.51 and BUILTIN-18.55 change its answers. Its messages are
  the server's (NET-1.2, NET-6.5):
  - The datagrams and the multicast buffer hold the protocol's size when that is less than
    vkQuake's 64000 bytes.
  - There is one signon buffer, of the protocol's size. A write that does not fit in it is
    `SZ_GetSpace`'s fatal error, not a new buffer.
  - The bytes used are those the server has written, so a coordinate or an angle counts as many
    as the protocol sends.

  The effects of BUILTIN-18.41 go in those messages. This differs from vkQuake, which keeps them for
  each client. Every client here is sent the same ones:
  - `sound` goes in the unreliable datagram as BUILTIN-12.3 and NET-6.7 write it. It is dropped when
    the datagram has less than 22 bytes left ("`client->datagram.maxsize - 22`"). A channel of 8 or
    more sets `SND_LARGEENTITY` ("`if (ent >= 8192 || channel >= 8)`"), so protocol 15 does not
    send it.
  - `particle` is dropped when the datagram has less than 18 bytes left.
  - `ambientsound` and `makestatic` go in the signon buffer, as BUILTIN-12.4 and BUILTIN-12.8 write
    them for id's engine.
- **BUILTIN-18.48** `multicast(org, to)` on a played server is `SV_Multicast`. `to` is a
  `multicast_t`:
  - `MULTICAST_ALL_U` (0) and `MULTICAST_PHS_U` (1) go in the unreliable datagram, for every client.
    vkQuake sends the PHS kinds to all: "we don't support phs".
  - `MULTICAST_PVS_U` (2) goes in the datagram of each active client that can see the origin. Those
    are the clients whose leaf is in the PVS of the origin's leaf, and those in leaf 0.
  - `MULTICAST_ALL_R` (3), `MULTICAST_PHS_R` (4) and `MULTICAST_PVS_R` (5) are the same three in the
    reliable messages.
  - `MULTICAST_ONE_U` (6) and `MULTICAST_ONE_R` (7) go to the active client that `msg_entity` names,
    in its datagram or its reliable message. For any other edict nothing is sent.
  - `MULTICAST_INIT` (8) goes in the signon buffer. Once the map has loaded it goes to every client's
    reliable message too ("and send to players that are already on").
  - Any other number sends nothing.

  Every kind then empties the multicast buffer. A client's own datagram is "simply ignored on
  overflow". It follows the server's datagram in the client's packet when it fits there, and it is
  emptied every frame.
- **BUILTIN-18.49** **Withdrawn** 2026-12-31: it said that a played server has no files for a
  program to write. Replaced by BUILTIN-18.55.
- **BUILTIN-18.50** On a played server a client's info is the server's. It is read before `infokey`,
  `forceinfokey` and `clientcommand` run:
  - `name`, `topcolor`, `bottomcolor` and `team` are from the client's name and colours as the player
    set them.
  - `ping` is `%f` of its average ping in seconds, the sum of its 16 ping times divided by 16.
  - `protocol` is `quake` for 15, `fitz666` for 666 and `rmq999` for 999.

  A name or a colour that `forceinfokey` or `setinfo` changes is the client's from then on. Every
  active client is sent `svc_updatename` or `svc_updatecolors`, as `SV_UpdateInfo` sends them, and
  only when it changed. `cvar_string("game")` is `COM_GetGameNames (true)`: `id1`, then each game
  folder in the order added, joined by `;`.
- **BUILTIN-18.51** On a played server `tracebox` traces the box through the map and its entities,
  as `traceline` traces a point (BUILTIN-14.1), and sets the trace globals (BUILTIN-14.2). A NaN in
  the start or the end makes it 0 0 0 as in BUILTIN-18.42.
- **BUILTIN-18.52** `fopen(name, mode)` (#110) is `PF_fopen`: `name` through `G_STRING`, the mode
  through `(int)`, and -1 ("assume failure") unless a file opens. `QC_FixFileName` refuses an empty
  name and one holding `:`, `\` or `..` or starting with `/`. Otherwise the file is `data/<name>`,
  and a read may also fall back to `<name>` itself. The exception is a name whose extension is `cfg`
  in any case, outside `configs/`, `particles/`, `huds/` and `models/`. The extension is
  `COM_FileGetExtension`'s: the bytes after the last `.` that is not the name's last byte, none when
  they hold a `/`. Mode 0 reads, mode 1 appends and mode 2 writes; any other
  mode opens nothing. A file opened is given the lowest free slot, and the handle is the slot plus 1
  (`QC_FILE_BASE`).

  The files are those of the game that runs, as its search path finds them (FS-1). A program that
  runs on its own starts with none, and has those that it wrote. Writing and appending make the file
  at once in the game's own folder and empty it, because vkQuake appends with `w+b`. The handle is -1
  when the file cannot be written. Ours makes the folder `data` when it is missing. vkQuake does not,
  so there `fopen` fails until someone makes it.
- **BUILTIN-18.53** `fgets(handle)` (#112), `fputs(handle, s, ...)` (#113) and `fclose(handle)`
  (#111) are `PF_fgets`, `PF_fputs` and `PF_fclose`. The slot is C's `size_t` of the float less 1,
  so a handle from just above 0 to below 2 is the first, and one that is not an open file does
  nothing but warn. `fgets` on a file open to read gives the next line as a new string. That is its
  bytes up to a line feed or the end, less a carriage return at its end. At most the first 1023 of
  them are given (`s` stops at the buffer's last byte, which the terminator then overwrites). It is
  0 when nothing is left, and on any other handle 0. `fputs` joins the strings from the second
  (`PF_VarString (1)`, each checked) and, on a file open to write or append, writes them. What a
  file is written is in it once it is closed, as stdio's buffer holds a short write, and a read sees
  the file as it was when it was opened. `fclose` closes the file. The end of the program closes
  those that it left open (`PF_frikfile_shutdown`), so the next level's program reads what this one
  wrote.
- **BUILTIN-18.54** `whichpack(name)` (#503) is `PF_whichpack`: when `COM_FileExists` finds the
  name, its search path's directory without the base directory and leading slashes, such as `id1`,
  as a new string; else 0. A file in a pack gives the folder that the pack is in. For a program that
  runs on its own the folder is `id1`.
- **BUILTIN-18.55** On a played server `checkextension` is 1 only for an extension whose whole
  behaviour the server has. This differs from vkQuake, which has all of BUILTIN-18.14's. The setting
  `pr_ext_NAME` still turns one off. The extensions are:
  - `DP_QC_CVAR_STRING`, `DP_QC_MINMAXBOUND`, `DP_QC_MULTIPLETEMPSTRINGS`, `DP_QC_SPRINTF`,
    `DP_QC_STRING_CASE_FUNCTIONS`, `DP_QC_TOKENIZEBYSEPARATOR`, `DP_QC_TRACEBOX`,
    `DP_QC_URI_ESCAPE`, `DP_QC_WHICHPACK`, `DP_REGISTERCVAR`, `DP_SV_BOTCLIENT`, `DP_SV_DROPCLIENT`,
    `FRIK_FILE`, `FTE_FORCEINFOKEY`, `FTE_QC_INFOKEY` and `FTE_QC_MULTICAST`.
  - `DP_ENT_ALPHA` under protocols 666 and 999.
  - `DP_ENT_SCALE` under protocol 999.
- **BUILTIN-18.56** `stov(s)` (#117) is `PF_stov`: the vector of C's `atof` of the first three words
  that `COM_Parse` reads from `s` (BUILTIN-18.23). A word that is missing, or that starts with no
  number, is 0. `'` is a word of its own, so the x of `'1 2 3'` is 0 and its y is 1.

## Test vectors

### Math and strings

Checked on 2026-10-16 by a local harness, built with Apple clang 21 at `-O0 -ffp-contract=off
-fno-strict-aliasing` on arm64 macOS. It holds the bodies of `PF_makevectors` (through
`AngleVectors`), `PF_normalize`, `PF_vlen`, `PF_vectoyaw`, `PF_vectoangles`, `PF_ftos`, `PF_vtos`,
`PF_rint`, `PF_floor`, `PF_ceil`, `PF_fabs`, `PF_changeyaw` and `anglemod`. They are copied
unchanged from `WinQuake/pr_cmds.c` and `WinQuake/mathlib.c` at the pinned commit, with the global
and parameter accesses replaced by arguments and results. No row converts an out-of-range float to
an integer, so they do not depend on BUILTIN-2.2. Floats are printed with 9 significant digits.

Since P1-32 every row of this table and the next is a vector in
[`vectors/vm/math.txt`](vectors/vm/math.txt), one per input, which `cargo xtask oracles` runs
through the VM oracle on Linux, macOS and Windows in CI; on 2026-10-16 all 78 passed on macOS
arm64. The oracle runs id's `PF_` functions and `anglemod` from the pinned commit, and its own
`ftos` and `vtos` (BUILTIN-7.5 to BUILTIN-7.7). A string result is compared by `EQ_S` with the
vector's own text. `anglemod` has no builtin of its own: its rows run `ChangeYaw` with
`yaw_speed` 0 and an `ideal_yaw` the angle is not at, which stores `anglemod(anglemod(a))`, the
same value for each of these angles. The `random` row runs with the random states 2433918595 and
3889997443, whose first `rand() & 0x7fff` (DIFF-6.2) is 32767 and 1.

| Input | Output | Statements |
| --- | --- | --- |
| `ftos(0)`, `ftos(-0)`, `ftos(1)`, `ftos(-5)` | `0`, `0`, `1`, `-5` | BUILTIN-7.1 |
| `ftos(0.5)`, `ftos(1.25)`, `ftos(1.35)`, `ftos(0.05)`, `ftos(-0.04)` | `  0.5`, `  1.2`, `  1.4`, `  0.1`, ` -0.0` | BUILTIN-7.1 |
| `ftos(123456.7)`, `ftos(16777216)`, `ftos(2147483520)`, `ftos(-2147483648)` | `123456.7`, `16777216`, `2147483520`, `-2147483648` | BUILTIN-7.1 |
| `vtos('0 0 0')`, `vtos('1 -2 3.5')` | `'  0.0   0.0   0.0'`, `'  1.0  -2.0   3.5'` | BUILTIN-7.2 |
| `vtos` of three `-3.4028235e38` | 130 characters, each component `-340282346638528859811704183484516925440.0` | BUILTIN-7.5 |
| `rint` of 0, -0, 0.5, -0.5, 1.5, 2.5, -2.5, 0.49999997, -1.7, 3.2 | 0, 0, 1, -1, 2, 3, -3, 0, -2, 3 | BUILTIN-6.7 |
| `floor(-0.5)`, `ceil(-0.5)`, `ceil(1.2)`, `floor(1.8)`, `fabs(-0)` | -1, -0, 2, 1, 0 | BUILTIN-6.8 |
| `vlen('3 4 0')`, `vlen('1 1 1')`, `vlen('0 0 0')` | 5, 1.73205078, 0 | BUILTIN-6.2 |
| `normalize('3 4 0')`, `normalize('1 1 1')`, `normalize('0 0 -2')`, `normalize('0 0 0')` | `'0.600000024 0.800000012 0'`, `'0.577350259 0.577350259 0.577350259'`, `'0 0 -1'`, `'0 0 0'` | BUILTIN-6.3 |
| `vectoyaw` of `'1 0 0'`, `'0 1 0'`, `'-1 0 0'`, `'0 -1 0'`, `'1 -1 0'`, `'1 0.01 0'`, `'-1 -0.01 0'`, `'0 0 5'` | 0, 90, 180, 270, 315, 0, 181, 0 | BUILTIN-6.4 |
| `vectoangles` of `'0 0 1'`, `'0 0 -1'`, `'0 0 0'`, `'1 0 1'`, `'1 0 -1'`, `'-3 4 5'` | `'90 0 0'`, `'270 0 0'`, `'270 0 0'`, `'45 0 0'`, `'315 0 0'`, `'45 126 0'` | BUILTIN-6.5 |
| `makevectors('0 0 0')` | forward `'1 0 -0'`, right `'0 -1 -0'`, up `'0 0 1'` | BUILTIN-6.1 |
| `makevectors('0 90 0')` | forward `'-4.37113883e-08 1 -0'`, right `'1 4.37113883e-08 -0'`, up `'0 0 1'` | BUILTIN-6.1 |
| `makevectors('0 360 0')` | forward `'1 1.74845553e-07 -0'`, right `'1.74845553e-07 -1 -0'`, up `'0 0 1'` | BUILTIN-6.1 |
| `makevectors('30 45 0')` | forward `'0.612372398 0.612372398 -0.5'`, right `'0.707106769 -0.707106769 -0'`, up `'0.353553385 0.353553385 0.866025388'` | BUILTIN-6.1 |
| `makevectors('-45 180 10')` | forward `'-0.707106769 -6.18172393e-08 0.707106769'`, right `'-0.122787893 0.98480773 -0.122787803'`, up `'0.696364224 0.173648238 0.696364224'` | BUILTIN-6.1 |
| `anglemod` of 0, 20, -90, 360, 45.5, -0.001, 720.5 | 0, 19.9951172, 270, 0, 45.4998779, 0, 0.49987793 | BUILTIN-15.5 |
| `ChangeYaw`, `angles_y` 0, `ideal_yaw` 90, `yaw_speed` 20 | `angles_y` 19.9951172 | BUILTIN-15.4, BUILTIN-15.5 |
| `ChangeYaw`, `angles_y` 0, `ideal_yaw` 270, `yaw_speed` 20 | 340.004883 | BUILTIN-15.4 |
| `ChangeYaw`, `angles_y` 350, `ideal_yaw` 10, `yaw_speed` 45 | 9.99755859 | BUILTIN-15.4 |
| `ChangeYaw`, `angles_y` -30, `ideal_yaw` 0, `yaw_speed` 10 | 339.99939 | BUILTIN-15.4 |
| `ChangeYaw`, `angles_y` 90, `ideal_yaw` 90, `yaw_speed` 20 | 90, unchanged | BUILTIN-15.4 |
| `ChangeYaw`, `angles_y` 45.5, `ideal_yaw` 45.5, `yaw_speed` 0 | 45.4998779 | BUILTIN-15.5 |
| `random()` with `rand() & 0x7fff` of 32767, 1 | 1, 3.05185094e-05 | BUILTIN-6.6 |

These rows follow from BUILTIN-2.2 and BUILTIN-7.6 and were not run by the local harness,
because the local host is not x86 (an arm64 build saturates the conversion instead). The oracle
runs them on every host: its `ftos` converts with BUILTIN-2.2's rule wherever it runs, and the
`WriteAngle` and `WriteCoord` inputs are in the range of `int`. Their bytes are checked in the
unreliable datagram (`MSG_BROADCAST`, the vectors' `datagram:`).

| Input | Output | Statements |
| --- | --- | --- |
| `ftos(1e10)` | `10000000000.0` | BUILTIN-7.1, BUILTIN-2.2 |
| `ftos(2147483648)` | `2147483648.0` (an arm64 build prints `2147483647`) | BUILTIN-7.1, BUILTIN-2.2 |
| `ftos` of a NaN, an infinity, minus infinity | `  nan`, `  inf`, ` -inf` | BUILTIN-7.6 |
| `WriteAngle` of 90, 359.9, -1, -90 | bytes 64, 255, 0, 192 | BUILTIN-13.2 |
| `WriteCoord(1.06)` | short 8 (`(int)8.48`) | BUILTIN-13.2 |

### Argument checks

The vectors in [`vectors/vm/builtins.txt`](vectors/vm/builtins.txt) run id's builtins on small
programs (`builtins: engine`, format in the vectors' [README](vectors/vm/README.md)). Checked on
2026-10-16 by `cargo xtask oracles` on macOS arm64: the VM oracle, which compiles the `PF_`
functions of `WinQuake/pr_cmds.c` at the pinned commit with the checked accessors of BUILTIN-2.9
and its own `vtos`, `WriteString` and `WriteEntity`, passed all 26. In the table `e10` is edict
10 with three edicts in use, and the string table is `""` and `"ab"` (`numstrings` 4).

| Input | Output | Statements |
| --- | --- | --- |
| `setorigin(e10, '1 2 3')`, then load `e10.origin` | no error; `'1 2 3'` | EDICT-1.9, BUILTIN-2.7 |
| `setorigin` of edict 600, of the value 4, of -1 | `invalid entity` | EDICT-1.9, BUILTIN-2.7 |
| `ChangeYaw()` with `self` edict 600; `WriteByte(MSG_ONE, 0)` with `msg_entity` 4 | `invalid entity` | BUILTIN-2.7 |
| `nextent(4)`; `nextent(e10)` | `invalid entity`; `NUM_FOR_EDICT: bad pointer` | BUILTIN-2.9, BUILTIN-2.4 |
| `cvar` of offsets 0 and 3; of 4 and -1 | no error; `invalid string` | BUILTIN-2.8, BUILTIN-2.5 |
| `cvar(vtos('1.5 0 0'))` | no error | BUILTIN-2.8 |
| `precache_file(9999)` | returns 9999, no error | BUILTIN-2.9 |
| `makestatic(e1)` with `e1.model` 9999 | `invalid string` | BUILTIN-2.9 |
| `changelevel("ab")`, then `changelevel(9999)` | no error | BUILTIN-2.9 |
| `setmodel(4, 9999)` | `invalid entity` | BUILTIN-2.9 |
| `WriteString(5, 9999)`, `WriteEntity(5, 4)` | `WriteDest: bad destination` | BUILTIN-2.10 |
| `WriteString(MSG_BROADCAST, 9999)`; `WriteEntity(MSG_BROADCAST, e10)` | `invalid string`; `NUM_FOR_EDICT: bad pointer` | BUILTIN-2.10, BUILTIN-2.9 |
| `find(world, 105, "ab")`, `e1.105` 9999, `e2.105` `"ab"` | `invalid string` | BUILTIN-8.8 |
| `find(world, 105, "ab")`, `e1.105` `"ab"`, `e2.105` 9999 | `e1` | BUILTIN-8.8 |
| `find(world, 9999, "ab")` | `invalid field` | BUILTIN-8.8, BUILTIN-8.3 |
| `find(e2, 9999, "ab")`; `remove(e2)`, then `find(e1, 9999, "ab")` | the world, both times | BUILTIN-8.8 |
| `vtos` of NaN, infinity, minus infinity | `'  nan   inf  -inf'` | BUILTIN-7.7 |
| `vtos` of the NaN `ffc00000`, 1.5, -2 | `'  nan   1.5  -2.0'` | BUILTIN-7.7 |

A string value that points past the start of an engine-made string (BUILTIN-2.8) has no
vector: its number depends on where each runner puts the text.

### Numbers and prototypes

The table of BUILTIN-5 was checked on 2026-10-16 in two ways:

- The entries of `pr_builtin` at the pinned commit were numbered with the `QUAKE2` branch removed.
  That gives 79 entries with `PF_Fixme` at 0, 5, 33, 39, 42, 50, 60 to 66 and 71.
- Every `= #n` line of the 1.01 `defs.qc` (sha256 `6197249e...`, corpus source `quake-tools`) and
  the rerelease's `quakec/defs.qc` (sha256 `7694c006...`) was compared with it.

Every number matches its C function. The only differences between the two files are those of
BUILTIN-17.2 and BUILTIN-17.3.

The rest of this spec is behaviour of the running server. It was written from the source at
the pinned commit and is checked against id's engine by the server simulation differential
suite once the engine oracle exists (P3-25); until then its vectors are the statements
themselves.
