# Differential harness

Prefix: `DIFF` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how a QuakeC program is run twice, once in id's VM and once in QuakeC Studio's, so that
the two traces can be compared statement by statement. It covers:

- the scenario both runs read;
- the deterministic mock engine both sides implement around their VM (the world and edicts at map
  start, the clients, the server frames that call QuakeC, and every builtin);
- how a scenario ends;
- when two traces count as equal;
- which divergences are expected;
- how statement coverage is measured from the traces.

Two programs implement this page independently. The oracle runner
([#35](https://github.com/quakecstudio/editor/issues/35), P1-11) is a C program around id's
`WinQuake/pr_exec.c`; QuakeC Studio's runner ([#37](https://github.com/quakecstudio/editor/issues/37),
P1-13) drives `qc-vm` ([#34](https://github.com/quakecstudio/editor/issues/34)) with `qc-edict`
([#33](https://github.com/quakecstudio/editor/issues/33)) and the mock engine of `qc-builtins`
([#40](https://github.com/quakecstudio/editor/issues/40), P1-16). Neither links the other's
code. Implemented by `qc-builtins` (the mock engine) and the runner (P1-13).

Most of the mock engine is a design of this project, not a port. The statements marked **Source:**
this project are decisions. They are made so that two independent implementations produce the same
trace and the trace exercises as much QuakeC as possible. Where the mock does what id's server does,
the section cites the function, in [id-Software/Quake](https://github.com/id-Software/Quake) at
commit `bf4ac424ce754894ac8f1dae6a3981954bc9852d`, the WinQuake tree built without `QUAKE2`,
`GLQUAKE` or `IDGODS`. The trace format is [`trace.md`](trace.md); what the VM does is
[`vm.md`](vm.md); edicts, map spawning and the engine's entry points are [`edicts.md`](edicts.md);
the builtins are [`builtins.md`](builtins.md); limits are [`limits.md`](limits.md). This page does
not repeat them. The oracle's scenario tests (`xtask/src/oracles/scenarios/`, run through the built
oracle by `cargo xtask oracles`) cite DIFF-1 to DIFF-8 and DIFF-10, and `crates/qs-tests` checks the
vectors of DIFF-2.7 to DIFF-2.9; the tests of `qs-differential` cite DIFF-9 and DIFF-11, which
compare and count traces. The tests of `qc-builtins` and `qs-differential` cite the statements they
implement as well.

"The clock" is the server clock `sv.time`, a C `double`; "(f32)x" is `x` rounded to the
nearest `f32`, as C's assignment of a `double` to a `float` rounds it.

## DIFF-1 The two runners

**Source:** this project; the VM is `WinQuake/pr_exec.c`, `PR_ExecuteProgram`.

### Behaviour

- **DIFF-1.1** A differential run executes one scenario (DIFF-2) in the oracle runner, whose
  VM is id's `PR_ExecuteProgram`, and in QuakeC Studio's runner, whose VM is `qc-vm`. Each
  writes one trace ([`trace.md`](trace.md)) of the whole scenario, and the two traces are
  compared by DIFF-9. Neither program links, calls or generates code from the other: this page
  and the specs it cites are the whole contract between them.
- **DIFF-1.2** The oracle's VM is `WinQuake/pr_exec.c` compiled unchanged, built as [`vm.md`](vm.md)
  "Reference build" requires. Everything around it is the mock engine of this page, written by each
  side on its own:
  - the edicts;
  - the system globals;
  - the builtin table (`pr_builtins`, 79 entries);
  - the host that calls `PR_ExecuteProgram`;
  - the `Host_Error` and `Sys_Error` that `PR_RunError` and the builtins call.
- **DIFF-1.3** This page or [`edicts.md`](edicts.md) and [`builtins.md`](builtins.md) may say the
  mock does what an id function does. The oracle may then compile that function from the pinned
  commit (for example `ED_Alloc`, `ED_Free`, `ED_LoadFromFile`, `SV_RunThink` or a class pure `PF_`
  function). QuakeC Studio uses its own port. Where those specs fix an answer that id's C leaves
  undefined or platform-dependent (BUILTIN-2.5, BUILTIN-2.7, BUILTIN-2.10, BUILTIN-7.5, BUILTIN-7.6,
  BUILTIN-7.7, BUILTIN-8.3, BUILTIN-12.6, BUILTIN-16.3, EDICT-8.3), both mocks implement the fixed
  answer, so for that case the oracle does not run id's code. The float to integer conversion of
  BUILTIN-2.2 is the exception: its fixed answer is what id's code gives on x86, so the oracle may
  use C's conversion. `pr_exec.c` is never changed, so the VM's own undefined cases stay id's and
  are expected divergences (DIFF-10.1).
- **DIFF-1.4** A run is deterministic: its trace depends only on the scenario's files. It
  reads no clock, environment variable, system random source or file the scenario does not
  name, and running the same scenario twice in the same program writes the same bytes.
- **DIFF-1.5** The mock engine stands in for id's server; it does not model it. Nothing moves
  and nothing collides (DIFF-5.8, DIFF-7), so a scenario shows that the two VMs execute the
  same QuakeC the same way, not that a mod behaves as it does in Quake. The server simulation
  (`qs-sim`, [#238](https://github.com/quakecstudio/editor/issues/238)) is checked against id's
  engine by its own suite ([#239](https://github.com/quakecstudio/editor/issues/239)).

## DIFF-2 Scenarios

**Source:** this project.

A scenario is a small text file naming a progs, a map's entities and the settings of one run.
The runner of P1-13 writes scenarios for each corpus codebase; both runners read them.

### Behaviour

- **DIFF-2.1** A scenario file is lines of bytes ended by a line feed, or a carriage return and
  a line feed. A `#` and everything after it on the line is a comment. A line that is empty
  after removing the comment, spaces and tabs is skipped. Every other line is a directive: a
  key, then its arguments, separated by one or more spaces or tabs. A path is relative to the
  directory holding the scenario file and cannot contain a space, a tab or a `#`.
- **DIFF-2.2** The directives are:

  | Key | Arguments | Default | Meaning |
  | --- | --- | --- | --- |
  | `progs` | path | none: required | The progs.dat to run |
  | `entities` | path | the one entity `{ "classname" "worldspawn" }` | The map's entities (DIFF-2.5) |
  | `map` | name | `test` (`DIFF_DEFAULT_MAP`) | The map's name, 1 to 63 bytes from `a` to `z`, `0` to `9` and `_` |
  | `maxclients` | integer 1 to 16 | 1 | The number of client slots (EDICT-5.1) |
  | `clients` | integer 0 to `maxclients` | 0 | How many players enter (DIFF-4) |
  | `submodels` | integer 0 to 254 | 0 | How many brush models the map has: `*1` to `*n` |
  | `model` | name, then six numbers | | The bounds of a model: mins x y z, then maxs x y z (DIFF-6.3) |
  | `cvar` | name, text | | A setting and its text (DIFF-2.4) |
  | `frames` | integer 0 to 1000000 | 100 (`DIFF_DEFAULT_FRAMES`) | How many server frames run after the clients enter |
  | `frametime` | seconds, greater than 0 and at most 1 | 0.1 (`DIFF_DEFAULT_FRAMETIME`) | The length of each server frame |
  | `seed` | integer 0 to 4294967295 | 1 (`DIFF_DEFAULT_SEED`) | The random state (DIFF-6.2) |
  | `input` | frame, edict, field, values | | A client input (DIFF-4.3) |
  | `command` | frame, edict, words | | A string command a client sends (DIFF-2.10, DIFF-4.4) |

  `model`, `cvar`, `input` and `command` may appear any number of times; every other key at
  most once.
- **DIFF-2.3** **Withdrawn** 2026-10-16: it did not say which texts are numbers, so the two
  runners could read one scenario differently: C's `strtod` and Rust's `f64` parsing both
  accept `+0.1` and `inf`, and `strtod` accepts hexadecimal; replaced by DIFF-2.7 (integers),
  DIFF-2.8 (numbers) and DIFF-2.9 (refusal).
- **DIFF-2.4** The mock's settings are these four and each name a `cvar` line gives:
  - `skill` with the text `1`;
  - `deathmatch`, `coop` and `teamplay`, each with the text `0`.

  A `cvar` line for one of the four replaces its text, and a later line for a name replaces an
  earlier one. A setting's value is its text read by `Q_atof` (BUILTIN-11.7). There are no other
  settings: `cvar` of any other name returns 0 and `cvar_set` of it changes nothing (BUILTIN-11.8).
- **DIFF-2.5** The entities file holds the text of a BSP entity lump, read as
  `ED_LoadFromFile` reads it (EDICT-8), byte for byte, with a NUL after its last byte. How the
  runner makes it, for example from a `.map` file with the brushes removed, is not part of this
  spec: both runners read the same file.
- **DIFF-2.6** An `input` line is `input <frame> <edict> <field> <values>`: `<frame>` from 1 to
  `frames`; `<edict>` from 1 to `clients`; `<field>` one of `button0` and `button2` with one
  value, 0 or 1, `impulse` with one integer from 1 to 255, or `v_angle` with three numbers.
- **DIFF-2.7** An integer is an optional `-` followed by one or more of the digits `0` to `9`, and
  nothing else: no `+`, no `.`, no exponent. The integers are the arguments DIFF-2.2 and DIFF-2.6
  call so, and the values of `button0`, `button2` and `impulse`. Its value is the digits read in
  base 10, leading zeros included, and a value outside the argument's range is refused.
- **DIFF-2.8** A number (the argument of `frametime`, the six of `model` and the three of `v_angle`)
  is, in order:
  - an optional `-`;
  - one or more digits, with at most one `.` before, among or after them;
  - optionally an exponent: `e` or `E`, then an optional `+` or `-`, then one or more digits.

  Nothing else is a number: not a leading `+`, `inf`, `infinity` or `nan` in any case, hexadecimal,
  or a `.` without a digit. `frametime` is the `double` nearest the exact decimal value of the text.
  A `model` or `v_angle` number is the `f32` nearest it. Ties go to even, and each is rounded once
  (never through `double` on the way to `f32`). A value whose magnitude rounds below the smallest
  subnormal is a zero with the text's sign. A `model` or `v_angle` number whose nearest `f32` is
  infinite is refused, so every number a scenario gives is finite; `frametime` is refused unless its
  `double` is greater than 0 and at most 1.
- **DIFF-2.9** A scenario with any of these is refused before anything runs, and no trace is
  written:
  - an unknown key;
  - a missing or extra argument;
  - a value that is not an integer or a number as DIFF-2.7 and DIFF-2.8 say or is out of range;
  - a repeated key that may appear once;
  - a model name repeated;
  - no `progs`.
- **DIFF-2.10** A `command` line is `command <frame> <edict> <word>...`: `<frame>` from 1 to
  `frames`, `<edict>` from 1 to `clients`, then one or more words. The command is the words joined
  by one space. So a run of spaces or tabs between two words becomes one space and a command cannot
  hold a `#` (DIFF-2.1). A line holds at most 16 words, so a command at most 13. A command with no
  word, a frame or edict out of range, or a word holding a NUL byte is refused (DIFF-2.9).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `DIFF_DEFAULT_MAP` | `test` | This spec |
| `DIFF_DEFAULT_FRAMES` | 100 | This spec: ten seconds at the default frame length |
| `DIFF_DEFAULT_FRAMETIME` | 0.1 (a `double`) | This spec; the length of the settle frames, `EDICT_SETTLE_FRAMETIME` |
| `DIFF_DEFAULT_SEED` | 1 | This spec |

### Example

```text
# id 1.01 on a LibreQuake start map, one player who fires and picks up every weapon.
progs     progs.dat
entities  start.ent
map       start
submodels 12
cvar      skill 2
clients   1
frames    300
input     10  1 impulse 9
input     20  1 button0 1
input     40  1 button0 0
input     50  1 v_angle 0 90 0
```

## DIFF-3 Setting up the map

**Source:** `WinQuake/sv_main.c`, `SV_SpawnServer`; `WinQuake/pr_edict.c`, `PR_LoadProgs`,
`ED_LoadFromFile`; `WinQuake/host.c`, `Host_ClearMemory`.

The mock performs the steps of `SV_SpawnServer` that QuakeC can observe, in its order, with
the map's BSP replaced by the scenario.

### Behaviour

- **DIFF-3.1** The runner loads the progs by [`progs.md`](progs.md) with the header CRC
  checked (PROGS-3). A progs that is refused, or that has fewer than 92 global slots or 105
  field slots (EDICT-2.4, EDICT-3.3), ends the scenario with that error before the trace
  header: no trace is written.
- **DIFF-3.2** The runner then writes the trace header (TRACE-1.3, TRACE-2.1), and sets the engine
  state:
  - The setting `deathmatch` becomes `0` when the value of `coop` is non-zero.
  - The skill is `(int)(skill + 0.5)` clamped to 0 to 3 and becomes the value of `skill`.
  - The 600 edicts are all zero with none free and `freetime` 0 (EDICT-1.8).
  - `num_edicts` is `maxclients + 1`.
  - The clock is 1.0.
  - The server is loading.
  - No `changelevel` has been issued.
  - No client slot is active.
  - The 64 lightstyles hold no string.
  - The three message buffers of DIFF-6.5 are empty.
  - `checkclient`'s last choice and its time are 0 (DIFF-7.3).
  - The random state is the seed (DIFF-6.2).
- **DIFF-3.3** The sound precache list holds only entry 0, the empty string. The model precache
  list holds entry 0, the empty string; entry 1, `maps/<map>.bsp`; and entries 2 to
  `submodels + 1`, the names `*1` to `*<submodels>` (BUILTIN-10.3).
- **DIFF-3.4** The world's fields are set by EDICT-4.1, its `model` an engine string with the
  text `maps/<map>.bsp`. Then the globals of EDICT-11.4: `coop` to the value of the `coop`
  setting when it is non-zero, and otherwise `deathmatch` to the value of the `deathmatch`
  setting; `mapname` to an engine string with the text `<map>`; `serverflags` to 0. These
  writes, and `time` set to 1 by EDICT-8.1, appear in the change set of the trace's first run
  record (TRACE-4.1), after the string records of their engine strings (TRACE-4.10).
- **DIFF-3.5** The map's entities are spawned from the entities file by EDICT-8, using the
  value of the `deathmatch` setting and the skill of DIFF-3.2 for EDICT-8.4. Each spawn
  function is a run. The messages EDICT-8 prints are console output and are not compared.
- **DIFF-3.6** The server then becomes active and runs the two settle frames of EDICT-8.9 as
  physics frames of 0.1 seconds (DIFF-5.3), without setting `frametime`, emptying a buffer or
  clearing muzzle flashes. Then the clients enter (DIFF-4), then `frames` server frames run
  (DIFF-5.1), and the scenario ends.
- **DIFF-3.7** A scenario that ends normally runs no more QuakeC: no `ClientDisconnect`, no
  `SetChangeParms`. What the host writes after the trace's last record, such as the last
  frame's muzzle-flash clearing, is in no change set and is not compared.
- **DIFF-3.8** Each engine string (EDICT-13.1) gets a value outside the string table, by
  EDICT-13.3, and a string record when its text is set (TRACE-4.10). Its number is each
  runner's own; DIFF-9.4 compares the text.
- **DIFF-3.9** DIFF-3.8 holds for the strings a builtin sets as for the host's: `ftos` and `vtos`
  write their one buffer (BUILTIN-7.4) and return its value. So a call whose text differs from that
  value's latest string record writes a string record before the `CALL`'s step record. That step's
  change set first shows the value in `OFS_RETURN`. A call that sets the same text again writes
  none, as the oracle's `qs_emit_string_records` skips an unchanged text (`oracles/vm/host.c`).
  Without the record the value has no text in its trace (TRACE-7.3), and DIFF-9.4 compares the two
  runners' different numbers as bits.

## DIFF-4 Clients

**Source:** `WinQuake/sv_main.c`, `SV_ConnectClient`; `WinQuake/host_cmd.c`, `Host_Spawn_f`,
`Host_Begin_f`; `WinQuake/sv_user.c`, `SV_ReadClientMove`;
Novum/vkQuake@27789d7333a46674474d871137bb71e056719628 `Quake/sv_user.c`,
`SV_ReadClientMessage`.

In id's engine a player connects over the network after the map has started. The mock lets
`clients` players enter at once, after the settle frames, so that the client code of a progs
runs; it reads no network input other than the scenario's `input` and `command` lines.

vkQuake hands a client's string command to the progs; `SV_ReadClientMessage` reads, for a
`clc_stringcmd`:

```c
if (q_strncasecmp (s, "spawn", 5) && q_strncasecmp (s, "begin", 5) && q_strncasecmp (s, "prespawn", 8) && qcvm->extfuncs.SV_ParseClientCommand)
{
	...
	G_INT (OFS_PARM0) = PR_SetEngineString (s);
	pr_global_struct->time = qcvm->time;
	pr_global_struct->self = EDICT_TO_PROG (host_client->edict);
	PR_ExecuteProgram (qcvm->extfuncs.SV_ParseClientCommand);
	...
}
else
	Cmd_ExecuteString (s, src_client);
```

### Behaviour

- **DIFF-4.1** Client slots 0 to `clients - 1` enter in order. For each, as `SV_ConnectClient` does:
  run `SetNewParms`, with nothing set before it (EDICT-9.1), then copy the globals `parm1` to
  `parm16` into the slot's spawn parms. Then, as `Host_Spawn_f` does:
  - Set every field of the slot's edict to 0 without changing its free flag.
  - Set `colormap` to the edict's number, `team` to 1 (the colours are 0, EDICT-5.2) and `netname`
    to an engine string with the text `player` (`DIFF_CLIENT_NAME`).
  - Copy the spawn parms to `parm1` to `parm16`.
  - Set `time` to (f32)clock and `self` to the edict.
  - Run `ClientConnect`.
  - Then run `PutClientInServer` with nothing set between the two.
- **DIFF-4.2** A slot whose player has entered is active and spawned from then on: it counts
  as connected for the builtins (BUILTIN-11, BUILTIN-12.7), the physics frame (DIFF-5.4) and
  `checkclient` (DIFF-7.3). The other slots never have a player.
- **DIFF-4.3** At the start of server frame `k` (DIFF-5.1), the `input` lines for frame `k`
  are applied in file order to their edict, as `SV_ReadClientMove` stores a move: `button0` and
  `button2` set that field to the value, `impulse` sets `impulse` to the value, and `v_angle`
  sets its three slots to the three values. Nothing else of client input runs: no
  `SV_ClientThink`, so no field other than these is written.
- **DIFF-4.4** After the `input` lines of frame `k`, its `command` lines run in file order, as
  vkQuake's `SV_ReadClientMessage` runs a `clc_stringcmd`. This is when the progs has a function
  named `SV_ParseClientCommand` and the command does not start, in any case, with `spawn`, `begin`
  or `prespawn`. `PARM0` is then set to an engine string holding the command, `time` to (f32)clock
  and `self` to the client's edict, and the function runs. The mock has no console commands, so
  where vkQuake calls `Cmd_ExecuteString` nothing runs. An error in the function ends the scenario
  as an error in a frame does (DIFF-8).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `DIFF_CLIENT_NAME` | `player` | This spec |

## DIFF-5 Server frames

**Source:** `WinQuake/host.c`, `Host_ServerFrame` (the branch without `FPS_20`);
`WinQuake/sv_phys.c`, `SV_Physics`, `SV_Physics_Client`, `SV_Physics_Pusher`, `SV_PushMove`,
`SV_RunThink`, `SV_Physics_Toss`; `WinQuake/sv_main.c`, `SV_ClearDatagram`,
`SV_SendClientMessages`, `SV_UpdateToReliableMessages`, `SV_CleanupEnts`; `WinQuake/world.c`,
`SV_LinkEdict`.

The mock keeps every call into QuakeC that a frame of id's server makes without a map (the
order of [`edicts.md`](edicts.md) EDICT-9 and EDICT-10) and drops the movement.

### Behaviour

- **DIFF-5.1** A server frame of length `T` (the `frametime` directive) does these in order:
  - It sets the global `frametime` to (f32)`T`.
  - It empties the unreliable datagram.
  - It applies the frame's input (DIFF-4.3) and runs its commands (DIFF-4.4).
  - It runs a physics frame of length `T` (DIFF-5.3), never paused.
  - It empties the reliable datagram.
  - It clears `EF_MUZZLEFLASH` in `effects` on edicts 1 to `num_edicts - 1` (EDICT-10.7), converting
    `effects` to an integer and back (BUILTIN-2.1, BUILTIN-2.2).
- **DIFF-5.2** Server frames are numbered from 1. Frame `k` starts with the clock at 1.0 plus
  0.1 twice (the settle frames) plus `T` `k - 1` times, each addition made in `double` at the
  end of a physics frame (DIFF-5.3), so about 1.2 when frame 1 starts.
- **DIFF-5.3** A physics frame of length `T`, as `SV_Physics`: set `self` and `other` to the world
  and `time` to (f32)clock, and run `StartFrame`. Then these are done for `i` from 0 while `i` is
  less than `num_edicts`, read again after each edict:
  - Skip edict `i` if it is free.
  - Link it (DIFF-5.7) if `force_retouch` is not 0.
  - Give it its turn.

  The turn is the first of these that applies:
  - an edict from 1 to `maxclients` by DIFF-5.4;
  - one whose `movetype` equals 7 (`MOVETYPE_PUSH`) by DIFF-5.5;
  - one whose `movetype` equals 0, 8, 4, 6, 10, 5 or 9 by thinking (DIFF-5.6) and nothing else;
  - otherwise the fatal error `SV_Physics: bad movetype <n>`, `<n>` the integer conversion of
    `movetype`.

  The comparisons are of floats, so a `movetype` of 7.5 is a bad movetype. After the last edict,
  when `force_retouch` is not 0 it is decreased by 1 in `f32`; then the clock advances by `T`.
- **DIFF-5.4** A client edict's turn does nothing when its slot has no player. Otherwise, as
  `SV_Physics_Client` without the move: set `time` to (f32)clock and `self` to the edict and run
  `PlayerPreThink`. Then, by the integer conversion of `movetype`:
  - 0, 3, 5 or 8 thinks (DIFF-5.6) and ends the turn if the edict is then free.
  - 6 or 10 thinks and goes on even if the edict is then free, because `SV_Physics_Toss` returns
    into the turn.
  - Any other value is the fatal error `SV_Physics_client: bad movetype <n>`.

  Then link the edict (DIFF-5.7), set `time` to (f32)clock and `self` to the edict, and run
  `PlayerPostThink`.
- **DIFF-5.5** A `MOVETYPE_PUSH` edict's turn, the world's included, is `SV_Physics_Pusher` with
  `SV_PushMove` reduced to its branch for a pusher with zero velocity, whatever the velocity is. In
  `f32`:
  - `oldltime` is `ltime` and `thinktime` is `nextthink`.
  - If `thinktime` is less than `ltime + T` (in `double`), `movetime` is `thinktime - ltime`, or 0
    if that is negative.
  - Otherwise `movetime` is (f32)`T`.
  - If `movetime` is not 0, `ltime` becomes `ltime + movetime`.

  Then if `thinktime` is greater than `oldltime` and not greater than `ltime`, set `nextthink` to 0,
  `time` to (f32)clock, `self` to the edict and `other` to the world, and run `think`. Nothing moves
  or is pushed, and `solid` is not changed.
- **DIFF-5.6** Thinking is `SV_RunThink` (EDICT-10.3). It happens when `nextthink` is greater than 0
  and not greater than `clock + T` (in `double`):
  - Set `time` to `nextthink`, or to (f32)clock if `nextthink` is less than the clock.
  - Then set `nextthink` to 0, `self` to the edict and `other` to the world.
  - Run `think`.

  A `nextthink` of exactly (f32)`(clock + T)` can be just above `clock + T` and then waits a frame.
- **DIFF-5.7** Linking an edict, from a turn or a builtin, is `SV_LinkEdict` without the area tree.
  For an edict that is not the world and not free it writes `absmin` and `absmax` by EDICT-12.2. It
  runs no `touch` function, even where id's call would touch triggers.
- **DIFF-5.8** The mock frame leaves out everything that needs the map or another entity's
  box: client movement (`SV_ClientThink`), gravity, `SV_CheckVelocity`, water checks, the
  moves of every movetype, pushing and blocking, trigger and impact touches and `blocked`
  functions, and the client updates. So `origin`, `velocity`, `angles`, `groundentity`,
  `flags`, `waterlevel` and the other fields of EDICT-12 that physics writes change only when
  QuakeC or a builtin writes them; `touch` and `blocked` are never called; and nothing runs
  `ClientKill`, `SetChangeParms` or `ClientDisconnect` except DIFF-8.3.

## DIFF-6 Mock builtins

**Source:** this project, with the builtins of [`builtins.md`](builtins.md);
`WinQuake/pr_cmds.c`, `PF_random`; `WinQuake/sv_main.c`, `SV_StartSound`,
`SV_StartParticle`; `WinQuake/common.c`, `SZ_GetSpace`.

### Behaviour

- **DIFF-6.1** The mock's builtin table has the numbers 0 to 78 of BUILTIN-5. The builtins behave
  so:
  - Those of class pure, state and output (BUILTIN-4) behave as [`builtins.md`](builtins.md) says.
    The engine state of DIFF-2 to DIFF-5 and DIFF-6.3 to DIFF-6.5 is the fixture BUILTIN-4.2 names.
  - The class world builtins behave as DIFF-7 says.
  - The numbers with no builtin fail as BUILTIN-1.2 says.
- **DIFF-6.2** The C library's `rand` is replaced by a 32-bit unsigned state, which starts at
  the scenario's seed: each call sets the state to `state * 1103515245 + 12345` modulo 2^32
  and returns `(state >> 16) & 0x7fff`. `random` (BUILTIN-6.6) is the only mock builtin that
  calls it, once per call.
- **DIFF-6.3** `precache_model` never fails to load a model (BUILTIN-10.4's fatal error does not
  happen). The bounds of a model list entry, for `setmodel` (BUILTIN-9.4), are:
  - for entry 0, `'0 0 0'` and `'0 0 0'`;
  - for a name given by a `model` directive, its bounds;
  - for any other name ending in the four bytes `.mdl`, `'-16 -16 -16'` and `'16 16 16'`;
  - for every other name, the world, the submodels and sprites among them, `'0 0 0'` and `'0 0 0'`.
- **DIFF-6.4** The command buffer that `localcmd` and `changelevel` append to (BUILTIN-11.5,
  BUILTIN-11.6) is never run: no command executes and the map never changes. `changelevel`
  still records that it was issued.
- **DIFF-6.5** The mock keeps the size in bytes of three buffers and nothing else of the
  output: the unreliable datagram (`MSG_BROADCAST`, `sound`, `particle`), the reliable datagram
  (`MSG_ALL`), each of `LIMIT_MAX_DATAGRAM` bytes, and the signon buffer (`MSG_INIT`,
  `ambientsound`, `makestatic`) of `BUILTIN_SIGNON_SIZE` bytes. It counts what BUILTIN-11 to
  BUILTIN-13 append, so it drops a sound or particle and fails with
  `SZ_GetSpace: overflow without allowoverflow set` where id's buffers would (BUILTIN-12.2,
  BUILTIN-12.5, BUILTIN-13.3). A client slot's reliable message is not kept, never overflows
  and never drops the client. No output, console text included, is compared.
- **DIFF-6.6** The errors that builtins.md fixes where id's C is undefined are runtime errors
  (VM-19.7) with these messages in the mock, so both mocks write the same error record:
  `invalid entity` (BUILTIN-2.7), `invalid string` (BUILTIN-2.5), `invalid field`
  (BUILTIN-8.3) and `invalid lightstyle` (BUILTIN-12.6).
- **DIFF-6.7** No mock builtin starts a nested run: `walkmove` and `movetogoal` touch nothing
  (DIFF-7.7, DIFF-7.8). `traceon` and `traceoff` change only the trace flag (BUILTIN-16.4),
  which does not change what a runner writes to the trace.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `DIFF_RAND_MULTIPLIER` | 1103515245 | This spec |
| `DIFF_RAND_INCREMENT` | 12345 | This spec |

## DIFF-7 Mock world builtins

**Source:** this project; the arguments, globals and fields are those of `WinQuake/pr_cmds.c`,
`PF_traceline`, `PF_checkclient`, `PF_newcheckclient`, `PF_checkbottom`, `PF_pointcontents`,
`PF_aim`, `PF_droptofloor`, `PF_walkmove`, and `WinQuake/sv_move.c`, `SV_MoveToGoal`,
`SV_StepDirection`.

The class world builtins (BUILTIN-4.4) answer as if the map were empty space with a floor
just under every entity: no trace hits anything, every point is visible from every other,
and every step succeeds. Each reads its entity arguments, and `self` where id's reads it,
with BUILTIN-2.7's check (BUILTIN-2.9), except that `checkclient` does not read `self`
(DIFF-7.3).

### Behaviour

- **DIFF-7.1** `traceline(v1, v2, nomonsters, forent)` writes `trace_allsolid` 0,
  `trace_startsolid` 0, `trace_fraction` 1, `trace_endpos` a copy of the three slots of PARM1,
  `trace_plane_normal` `'0 0 0'`, `trace_plane_dist` 0, `trace_ent` the world,
  `trace_inopen` 1 and `trace_inwater` 0, and nothing else.
- **DIFF-7.2** `pointcontents(v)` returns -1 (`CONTENTS_EMPTY`).
- **DIFF-7.3** `checkclient()` chooses as `PF_checkclient` and `PF_newcheckclient` do, with no PVS.
  It chooses when the clock minus the time of the last choice (both `double`, 0 at map start) is at
  least 0.1 (`BUILTIN_CHECKCLIENT_INTERVAL`):
  - It takes `check`, the last choice clamped to 1 to `maxclients`.
  - It looks at edicts from `check + 1` (from 1 when `check` is `maxclients`), wrapping from
    `maxclients + 1` to 1 and stopping at `check`.
  - The choice is the first that is not free, has `health` above 0 and has no `FL_NOTARGET` (128) in
    its `flags` converted to an integer. It is `check` when none qualifies.
  - Its time is the clock.

  It returns the world when the chosen edict is free or its `health` is 0 or less, and the chosen
  edict otherwise. It does not read `self`.
- **DIFF-7.4** `checkbottom(e)` returns 1. `aim(e, speed)` returns a copy of the three slots of
  `v_forward`.
- **DIFF-7.5** `droptofloor()` leaves `self`'s `origin` as it is, links `self` (DIFF-5.7), sets
  `flags` to the integer conversion of `flags` with `FL_ONGROUND` (512) set, converted back
  to a float, sets `groundentity` to the world, and returns 1.
- **DIFF-7.6** The step of `walkmove` and `movetogoal` along a yaw `a` by a distance `d` is:
  `y = (f32)(a * M_PI * 2 / 360)` computed in `double`; `move_x = (f32)(cos(y) * d)` and
  `move_y = (f32)(sin(y) * d)`, in `double`; and `origin_x` and `origin_y` of `self` become
  `origin_x + move_x` and `origin_y + move_y` in `f32`. `origin_z` is not written.
- **DIFF-7.7** `walkmove(yaw, dist)` returns 0 and changes nothing when `self`'s `flags`,
  converted to an integer, has none of `FL_ONGROUND` (512), `FL_FLY` (1) and `FL_SWIM` (2).
  Otherwise it steps along `yaw` by `dist` (DIFF-7.6), links `self` (DIFF-5.7) and returns 1.
  It writes no other field.
- **DIFF-7.8** `movetogoal(step)` writes 0 to `RETURN` and changes nothing else when `self`'s
  `flags` has none of the three flags of DIFF-7.7. Otherwise it turns `self` as `ChangeYaw`
  does (BUILTIN-15.4); computes the step along `ideal_yaw` by `step` (DIFF-7.6), applied only
  when `angles_y - ideal_yaw` (`f32`) is not strictly between 45 and 315; links `self`
  (DIFF-5.7); and writes nothing to `RETURN`. It does not read `goalentity` or `enemy`, and
  does not call `rand`.

## DIFF-8 Errors and the end of a scenario

**Source:** `WinQuake/pr_exec.c`, `PR_RunError`, `PR_ExecuteProgram`; `WinQuake/host.c`,
`Host_Error`, `Host_ShutdownServer`, `SV_DropClient`, `Host_Shutdown`;
`WinQuake/sys_linux.c`, `Sys_Error`; `WinQuake/pr_cmds.c`, `PF_error`, `PF_objerror`.

### Behaviour

- **DIFF-8.1** Every error writes an error record (TRACE-4.6): a runtime error (BUILTIN-3.1), a
  host error (BUILTIN-3.2, and VM-2.1 raised by `PR_ExecuteProgram`) and a fatal error
  (BUILTIN-3.3). For an error raised by a statement or by the builtin it called, the function
  and statement are TRACE-4.7's, which for a builtin is the `CALL`. For an error the host
  raises outside any run (DIFF-5.3's and DIFF-5.4's bad movetype, EDICT-8.8's parse errors,
  `ED_ParseEdict: parse error`, `ED_Alloc: no free edicts` while spawning the map), the
  function is 0 and the statement is -1.
- **DIFF-8.2** The message is the error's text: for a runtime error, the message `PR_RunError`
  is given (TRACE-4.8); for `error` and `objerror`, the joined text of BUILTIN-7.3, not id's
  `Program error`; for VM-2.1, `PR_ExecuteProgram: NULL function`; for a fatal error, the text
  `Sys_Error` is given.
- **DIFF-8.3** After a runtime or host error, when the server is active (from the settle frames on),
  the host shuts the server down as `Host_ShutdownServer` does. For each client slot in order whose
  player has entered, it does these (EDICT-9.2):
  - It saves `self` and sets `self` to the slot's edict.
  - It runs `ClientDisconnect` and restores `self`.

  Then the scenario ends. While the map is loading the server is not active, and the scenario ends
  after the error record.
- **DIFF-8.4** The shutdown's runs start where the error left the VM. After a runtime error the
  call depth is 0 (VM-19.1); after a host error it is still the depth at the error, since
  neither `Host_Error` nor `PF_error` resets it (BUILTIN-3.2, VM-2.1). Either way the local
  stack keeps the slots the aborted functions saved (VM-19.6). Each `ClientDisconnect` run
  takes that depth as its exit depth (VM-2.3), so after `error` called 30 calls deep its first
  QC call reaches `LIMIT_MAX_STACK_DEPTH` and fails with `stack overflow`.
- **DIFF-8.5** An error during the shutdown writes its error record and ends the scenario at
  once: id's `Host_Error` is then entered a second time and calls
  `Sys_Error ("Host_Error: recursively entered")`, so the later slots' `ClientDisconnect` does
  not run.
- **DIFF-8.6** A fatal error writes its error record and ends the scenario with no shutdown:
  `Sys_Error` prints, calls `Host_Shutdown`, which runs no QuakeC, and exits.

## DIFF-9 Comparing two traces

**Source:** this project; the rules for reading values are [`trace.md`](trace.md) TRACE-7.

[`trace.md`](trace.md) left open when two traces count as equal. Values in the trace are raw
32-bit patterns and the trace does not say which type a slot holds (PROGS-12.2), while entity
and pointer values (EDICT-1.3) and engine string values (EDICT-13.3) differ between runners.
So a pair of values is compared under every reading that could make them agree.

### Behaviour

- **DIFF-9.1** Two traces of one scenario are equal when all of these hold:
  - Their headers have the same version, `progs_crc`, `entityfields` and `numstrings` (`edict_size`
    and `field_offset` may differ).
  - They have the same number of change-carrying records (TRACE-3).
  - Each pair of corresponding change-carrying records, the `n`th of each, agrees by DIFF-9.2 and
    DIFF-9.3.

  String records are not paired with each other; they are used only to read values (TRACE-7.3).
- **DIFF-9.2** Corresponding records have the same tag, and: run records the same function;
  step records the same function, statement, opcode and builtin number, or both no builtin;
  error records the same function, statement and message, byte for byte.
- **DIFF-9.3** After each pair, every global slot and every field (edict number and field slot)
  listed in either record's change set has equivalent values in the two traces (DIFF-9.4). A trace's
  value of a slot at a record is the value in the latest change set up to and including that record
  that lists the slot. If none does, it is the progs file's value for a global (PROGS-12.1) and 0
  for a field (TRACE-3.4).
- **DIFF-9.4** A value `a` of trace A and `b` of trace B are equivalent by the first rule that
  applies:
  - Each may be an engine string of its trace (a value from outside 0 to `numstrings - 1` with a
    string record before the record being compared, TRACE-7.3). They are then equivalent exactly
    when the latest texts are the same bytes.
  - They are equivalent when their bits are equal.
  - They are equivalent when both are NaNs (VM-4.3).
  - They are equivalent when both name the same edict `n` below `LIMIT_MAX_EDICTS` by TRACE-7.1,
    each through its own trace's header.
  - They are equivalent when both name the same field slot of the same edict `n` below
    `LIMIT_MAX_EDICTS` by TRACE-7.2, each through its own trace's header.
- **DIFF-9.5** The first divergence is the first pair of corresponding records that fails
  DIFF-9.2 or DIFF-9.3, or, when one trace has fewer change-carrying records, the first record
  the shorter one lacks. Comparison stops there. A divergence in a run record's change set is a
  difference in the host's own writes, which are the mock engine's (TRACE-4.1), not the VM's.
- **DIFF-9.6** A divergence that DIFF-10.1 lists is reported as expected; any other is a
  failure.

The readings can accept a pair whose meanings differ when the numbers line up by chance: two
string offsets that happen to read as the same edict number through two different edict sizes.
That needs a defect that moves a value by exactly the difference of the two layouts, and the
cost of the other choice, reporting every string offset that is a multiple of an edict size
as a divergence, is higher. When both headers have the same `edict_size` and `field_offset`,
the entity and pointer readings agree exactly when the bits do, and only the string and NaN
rules remain.

## DIFF-10 Expected divergences

**Source:** this project; each row cites the statement that makes the divergence deliberate.

### Behaviour

- **DIFF-10.1** These are the expected divergences between the oracle and QuakeC Studio:

  | Statements | Where it shows | What the runner does |
  | --- | --- | --- |
  | VM-1.4, VM-2.2 (the host error of VM-2.1), VM-2.4, VM-3.3, VM-7.3, VM-11.4, VM-12.5, VM-14.3, VM-15.6 (VM-19.7) | QuakeC Studio's trace has an error record where id's C is undefined; the oracle may crash, write elsewhere or go on | Reports the scenario as expected when the traces agree up to that error record; nothing after it is compared |
  | PROGS-15.6, EDICT-2.4, EDICT-3.3 | QuakeC Studio refuses a progs that id's loader accepts (DIFF-3.1) | Reports the progs as refused; there is nothing to compare |
  | VM-9.2, BUILTIN-2.2 | An oracle on a host that is not x86 converts a NaN, an infinity or an out-of-range float to an integer differently (arm64 saturates) | Expected at a `BITAND` or `BITOR` step, or a `CALL` to a builtin that converts a float, only when the oracle's host is not x86; the reference oracle runs on x86-64 (P1-11) |
  | BUILTIN-6.9 | `sin`, `cos` and `atan2` differ in the last bit between C libraries | Expected in the values written by `makevectors`, `vectoyaw`, `vectoangles`, `walkmove` and `movetogoal` when the two runners use different C libraries |

- **DIFF-10.2** NaN payloads (VM-4.3), the edict header size (EDICT-1.3) and engine string
  numbers (EDICT-13.3) are not divergences: DIFF-9.4 compares through them.
- **DIFF-10.3** No other divergence is expected. One that DIFF-10.1 does not list is a defect in
  `qc-vm`, `qc-edict`, the mock engine or the oracle runner, and is fixed there. A row is added
  only with a statement elsewhere in `docs/spec/` that makes the divergence deliberate and gives
  its reason ([`../porting.md`](../porting.md)).

## DIFF-11 Statement coverage

**Source:** this project; statement 0 is reserved (PROGS-1.5, VM-3.5).

The hard bar of [`../testing.md`](../testing.md) (TEST-6) for this suite is zero divergences on each
corpus codebase. Statement coverage is measured and reported, not gated against a flat 90%. The mock
engine does not drive the running world (DIFF-5.8, DIFF-1.5), so most of a Quake progs is
unreachable under it. Running-world statement coverage is `qs-sim`'s, measured by its own suite
([#239](https://github.com/quakecstudio/editor/issues/239)). This is
[ADR-0013](../adr/0013-differential-coverage-bar.md). DIFF-11.1 to DIFF-11.3 are how the runner
measures and reports coverage.

### Behaviour

- **DIFF-11.1** A statement is executed in a trace when a step record has its index. The
  statements of a progs are 1 to `numstatements - 1`.
- **DIFF-11.2** The statement coverage of a progs over a set of scenarios is the number of
  distinct statements executed in any of their traces divided by `numstatements - 1`. It is
  measured on QuakeC Studio's traces, counting only the records before the first divergence of
  each, so a statement counts only once both VMs agree on it.
- **DIFF-11.3** For the report, a QC function's statements are those from its `first_statement` up
  to, not including, the next larger `first_statement` of a QC function (`first_statement` above 0).
  For the last it is up to `numstatements`. A statement before the first QC function belongs to
  none.

## DIFF-12 The compiler differential

**Source:** this project. The requirement is COMP-4 (`plan/requirements.yaml`), verbatim:
"Correctness = same globals and edicts as id's VM running qcc output; byte-identical output not
a goal". The oracle compiler is id's `qcc` (COMP-7).

The compiler differential (P2-09, [#65](https://github.com/quakecstudio/editor/issues/65)) runs
two progs compiled from one codebase, the first by id's `qcc` and the second by `qc-codegen`, in
`qc-vm` with the mock engine of this page, and compares what they do. Both run in QuakeC
Studio's VM, so it tests the compiler, not the VM: the VM differential (DIFF-1 to DIFF-11) is
what holds `qc-vm` to id's. A scenario's frames reach only part of a progs (DIFF-11, ADR-0013),
so instead every QuakeC function is called directly, many times, from a world the scenario sets
up. Implemented by `qs-differential` (`calls` module, `compiler-diff` binary) and
`cargo xtask compiler-diff`.

### Behaviour

- **DIFF-12.1** **Withdrawn** 2026-10-30: it ran no scenario frame, so no player joined a team,
  moved or picked anything up before the calls; replaced by DIFF-12.17. Each progs is loaded
  (DIFF-3.1) and set up as a world for each scenario of the VM differential's corpus set
  (`qs-differential`'s `runner::scenarios`). The map's entities are spawned and the settle frames
  run (DIFF-3), and the scenario's clients enter (DIFF-4). No scenario frame runs. A progs that is
  refused, or a setup that ends in an error in either progs, stops the run with an error. The two
  worlds are then compared as DIFF-12.3 compares two calls; a difference there is the run's one
  divergence, and no function is called.
- **DIFF-12.2** Every function of the first progs with a body (`first_statement` above 0) is
  called in `rounds` rounds, each from the world as the setup left it, through
  `PR_ExecuteProgram` (EDICT-9.1). The second progs' call is to its function of the same name.
  Round `r` of the function named `n` draws its context with SplitMix64 seeded by the FNV-1a
  hash of `n` followed by `r` as four little-endian bytes, so a run is deterministic
  (DIFF-1.4). The context is drawn from the first progs' world and written into each world by
  name:
  - `self` is a client one time in four and `other` one time in two, else an edict in use;
  - each parameter by the type of its definition: a vector for a three-slot parameter, an
    entity, a string, else a float;
  - with a share by `r % 4` of 0, 1 in 16, 1 in 4 and 1 in 2, each float, vector, entity or
    string field of `self`, `other`, each entity parameter and, one time in four, the world;
  - with a quarter of that share, each float or string global named in the definitions whose
    value in the progs is 0;
  - the server is loading (VM-12.2, BUILTIN-10.1) when `r % 8` is 7, else active.

  An entity is an edict in use, a client one time in three. A string is a new engine string
  (EDICT-13.1) with a text taken half the time from the string constants the called function's
  statements name and half from every string constant of the progs with `""`, `"player"` and `"1"`.
  A float is a third of the time a float constant the called function's statements name. A third of
  the time it is one of the progs' (a float global whose value is not 0). Otherwise it is one of
  these:

  - a whole number from -1 to 10;
  - a product of two powers of two up to 2^23;
  - a 24-bit mask;
  - a whole number below 1000;
  - a fraction in thousandths;
  - a negative whole number above -1000.

  A constant is a global slot that a definition of type float or string names and whose value in the
  progs is not 0; the called function's statements are those of DIFF-11.3.
- **DIFF-12.3** Two calls agree when all of these hold:
  - They end the same way (both return, or both stop with the same run error message).
  - They call the same builtins in the same order.
  - They leave the mock engine in the same state (precaches, lightstyles, buffers, command buffer,
    engine strings, the random source).
  - They leave the same values in every named global and in every named field of every edict in use,
    with the same edicts free.

  A named global is a global definition whose name is not empty and not `IMMEDIATE`, taken in
  definition order; a named field is the first field definition of each name. The two progs must
  name the same globals in the same order and the same fields, or they differ in their definitions.
  A value is compared through its definition's type:
  - a string by its text (an engine string's, else the progs' string at that offset);
  - a function by its name;
  - a vector by its three slots;
  - an entity by its edict's number (its bits divided by the progs' edict size, as two progs with
    other fields have other edict sizes);
  - a field by the name of the field at its slot (as two progs may lay their fields out in another
    order);
  - a float or pointer, or an entity or field value that names none, by its bits.

  When the two progs have the same global and field definitions, functions and strings, two worlds
  whose global and field slots hold the same bits agree without that reading.
- **DIFF-12.4** When the two progs have the same statements, two calls agree only if they also
  execute the same statements in the same order (each with its function and builtin).
- **DIFF-12.5** The coverage of a codebase is the number of distinct statements of the first
  progs executed by its setups and calls in any scenario, divided by `numstatements - 1`
  (DIFF-11.1). A codebase passes with no divergence between the two progs and a coverage of at
  least 90% (TEST-6).
- **DIFF-12.6** **Withdrawn** 2026-11-03: it compiled with `qc-codegen` with `--opt fold` off and
  on, but the option is removed (QC-27.20). Replaced by DIFF-12.29. `cargo xtask compiler-diff`
  compiles each vanilla corpus codebase (`id-1.01`) with id's `qcc` and with `qc-codegen` with
  `--opt fold` off and on (QC-27.20), and compares `qcc`'s progs with each of the two. `--fast`,
  which CI runs on every change, makes 32 rounds. `--full`, which the nightly differential workflow
  runs, makes 128 over exactly one codebase, named on the command line, since one full run takes up
  to an hour. The workflow runs one job per codebase in parallel, and a local run names the codebase
  it is after. Each codebase's progs and results table are under `target/compiler-diff/<id>/`.
- **DIFF-12.29** `cargo xtask compiler-diff` compiles each vanilla corpus codebase (`id-1.01`) with
  id's `qcc` and with `qc-codegen`, and compares the two progs. `--fast`, which CI runs on every
  change, makes 32 rounds. `--full`, which the nightly differential workflow runs, makes 128 over
  exactly one codebase, named on the command line, since one full run takes up to an hour. The
  workflow runs one job per codebase in parallel, and a local run names the codebase it is after.
  Each codebase's progs and results table are under `target/compiler-diff/<id>/`.
- **DIFF-12.7** When the two progs' definitions, functions or strings differ, a call's return value
  is compared too, since the return slot is named by neither. A version 6 progs does not record a
  function's return type. So the slot's first word is read as a float, a string, an entity and a
  function. The two agree when any reading does: the same bits, the same text, the same edict, or
  the same function. Any word whose value is an offset into the string table reads as a string, so
  the text reading cannot be preferred to the bits. Two different strings at one offset of two
  string tables then agree by their bits. That is the accepted risk of this rule, for the return
  slot and for a va_list element (DIFF-12.23) alike. A vector's other two words are compared only
  through the globals and fields they are stored to. A QuakeC function of the first progs that the
  second has no QuakeC function of the same name for is a divergence. The k-th function of a name in
  the first progs is paired with the k-th of that name in the second: FTEQCC names the accessor of
  every local array `tab` `ArrayGet*tab` (FTE-13.8), and crmod7 has seven, each read with its own; a
  name the second progs gives fewer functions leaves the rest missing.
- **DIFF-12.8** **Withdrawn** 2026-10-30: it compared the five rerelease codebases besides
  `rerelease` only when a run named them, until each passed; four pass and the nightly run
  compares them; replaced by DIFF-12.14. `cargo xtask compiler-diff --full` also compares the rerelease (COMP-8):
  `rerelease` is compiled with the pinned FTEQCC as `cargo xtask oracles rerelease` compiles it,
  the oracle progs, and with `qc-codegen` in the FTEQCC dialect, with `--opt fold` off and on,
  and each pair is held to DIFF-12.5's bar. The other five rerelease codebases are compared when
  a run names them, Dawn of the Machine with `-Fautoproto`'s prototypes as FTEQCC is given it
  (FTE-1.2), and each joins the nightly set once it passes. Every pair compared adds a row to
  the results table `target/compiler-diff/summary.md`: the codebase, the oracle's progs and
  ours, the divergences, the statements executed, and whether it passes; the nightly
  differential workflow publishes it as the run's summary.
- **DIFF-12.9** **Withdrawn** 2026-10-30: it wrote a global by name to its first definition of any
  type, so a drawn float went to a field global FTEQCC's `size_x` shares (`rerelease-mg3`);
  replaced by DIFF-12.11. When the first progs is the pinned FTEQCC's (DIFF-12.8), its definitions are
  compared with ours by these rules, which replace DIFF-12.3's same names in the same order.
  FTEQCC names fewer globals: `QCC_WriteData` writes no definition nothing uses (`if (def->strip
  || !def->symbolheader->used) { ... continue; }`), no vector component, and no local of a function
  whose locals it overlaps (`if (def->scope && !def->isstatic && !def->scope->privatelocals)
  continue;`), and `QCC_FinaliseDef` gives a symbol nothing uses no slot (`if
  (!def->symbolheader->used) { ... return; }`), so a definition it writes for one is at slot 0. So:

  - (1) The fields must have the same names, as DIFF-12.3 says.
  - (2) A global of either progs inside a QuakeC function's locals (from `parm_start`, `locals`
    slots) is a local and is not compared. The exception is a function definition whose value is a
    QuakeC function of its name, as a state's `[frame, next]` declares `next` inside the body. An
    `ArrayGet*NAME` or `ArraySet*NAME` made inside a body is a global below the body's block
    (FTE-21.9). Several functions share such a name, one for each `for` statement that subscripts a
    local array (FTEF-19.78), and the one judged is the function the slot holds.
  - (3) Every other named global of the first progs at a slot other than 0 must be found among ours
    in the same order, the next one of its name, and is compared with it. Ours may name more.

  FTEQCC also gives named constants of one value one slot. So, for either oracle, DIFF-12.2's draw
  leaves out a float or string global whose slot another float or string definition names, or slot
  0. The progs of id 1.01, qcc's and ours, have no such global. The draw writes a global by name to
  its first definition outside every QuakeC function's locals, else to its first, for either oracle.
  And two calls that both stop with `runaway loop error` (VM-2.3) agree, with nothing else compared:
  where a loop is stopped depends on how many statements each pass takes, which two compilers need
  not share.
- **DIFF-12.10** A global whose definition has FTEQCC's struct or union type, `ev_struct` (14) or
  `ev_union` (15) in `progslib.h`'s `etype_t`, is not compared, in either progs. It is an element of
  an array of structs (`dialect-fteqcc-rerelease.md` FTE-13.19), whose first word is its first
  member's. That word is compared by that member's own definition and type. Reading it by its bits
  would compare a string's place in each string table.
- **DIFF-12.11** When the first progs is the pinned FTEQCC's (DIFF-12.30), its definitions are
  compared with ours by these rules, which replace DIFF-12.3's same names in the same order.
  FTEQCC names fewer globals: `QCC_WriteData` writes no definition nothing uses (`if (def->strip
  || !def->symbolheader->used) { ... continue; }`), no vector component, and no local of a function
  whose locals it overlaps (`if (def->scope && !def->isstatic && !def->scope->privatelocals)
  continue;`), and `QCC_FinaliseDef` gives a symbol nothing uses no slot (`if
  (!def->symbolheader->used) { ... return; }`), so a definition it writes for one is at slot 0. So:

  - (1) The fields must have the same names, as DIFF-12.3 says.
  - (2) A global of either progs inside a QuakeC function's locals (from `parm_start`, `locals`
    slots) is a local and is not compared. The exception is a function definition whose value is a
    QuakeC function of its name, as a state's `[frame, next]` declares `next` inside the body. An
    `ArrayGet*NAME` or `ArraySet*NAME` made inside a body is a global below the body's block
    (FTE-21.9). Several functions share such a name, one for each `for` statement that subscripts a
    local array (FTEF-19.78), and the one judged is the function the slot holds.
  - (3) Every other named global of the first progs at a slot other than 0 must be found among ours
    in the same order, the next one of its name, and is compared with it. Ours may name more.

  FTEQCC also gives named constants of one value one slot. So, for either oracle, DIFF-12.2's draw
  leaves out a float or string global whose slot another float or string definition names, or slot
  0. The progs of id 1.01, qcc's and ours, have no such global. The draw writes a global by name, a
  float or a string, to its first float or string definition outside every QuakeC function's locals,
  else to its first, for either oracle. So a float drawn for a local `size` is not written to the
  field global `size`, a slot FTEQCC's `size_x` shares. And two calls that both stop with `runaway
  loop error` (VM-2.3) agree, with nothing else compared: where a loop is stopped depends on how
  many statements each pass takes, which two compilers need not share.
- **DIFF-12.12** Before each call, in both progs, the parameter slots past the parameters drawn for
  it, up to the eighth, are set to 0. A variadic function copies every slot
  (`dialect-fteqcc-rerelease.md` FTE-18.6). What earlier calls left in a slot no parameter takes
  depends on which statements each compiler emitted, as `rerelease-mg3`'s `float(...) SUB_True`
  showed.
- **DIFF-12.13** With `--uncovered <file>`, `compiler-diff` writes, for each QuakeC function of the
  first progs, the statements of its body no call executed. They are `<unexecuted>\t<of>\t<name>`
  lines, most unexecuted first. A function's body runs from its first statement to the next
  function's. A codebase's coverage (DIFF-12.5) is raised from this list.
- **DIFF-12.14** **Withdrawn** 2026-11-03: it compiled with `qc-codegen` with `--opt fold` off and
  on, but the option is removed (QC-27.20). Replaced by DIFF-12.30. `cargo xtask compiler-diff
  --full` also compares the rerelease codebases (COMP-8). Each is compiled two ways, and each pair
  is held to DIFF-12.5's bar:
  - with the pinned FTEQCC as `cargo xtask oracles rerelease` compiles it, the oracle progs;
  - with `qc-codegen` in the FTEQCC dialect, with `--opt fold` off and on.

  The codebases are: `rerelease`, Scourge of Armagon, Dissolution of Eternity, Dimension of the
  Past, Dawn of the Machine and Capture the Flag. Dawn of the Machine has `-Fautoproto`'s prototypes
  as FTEQCC is given it (FTE-1.2). Capture the Flag's calls reach 90% of its statements with the
  draws of DIFF-12.21 and DIFF-12.22. Every pair compared adds a row to the codebase's results table
  `target/compiler-diff/<id>/summary.md`: the codebase, the oracle's progs and ours, the
  divergences, the statements executed, and whether it passes; the nightly differential workflow
  publishes each job's table as the run's summary.
- **DIFF-12.30** `cargo xtask compiler-diff --full` also compares the rerelease codebases (COMP-8):
  each is compiled with the pinned FTEQCC as `cargo xtask oracles rerelease` compiles it, the oracle
  progs, and with `qc-codegen` in the FTEQCC dialect, and each pair is held to DIFF-12.5's bar:
  `rerelease`, Scourge of Armagon, Dissolution of Eternity, Dimension of the Past, Dawn of the
  Machine and Capture the Flag. Dawn of the Machine has `-Fautoproto`'s prototypes as FTEQCC is
  given it (FTE-1.2). Capture the Flag's calls reach 90% of its statements with the draws of
  DIFF-12.21 and DIFF-12.22. Every pair compared adds a row to the codebase's results table
  `target/compiler-diff/<id>/summary.md`: the codebase, the oracle's progs and ours, the
  divergences, the statements executed, and whether it passes; the nightly differential workflow
  publishes each job's table as the run's summary.
- **DIFF-12.31** `compiler-diff --game quakeworld` reads both progs as QuakeWorld's (`qwprogs.dat`,
  QW-1.5) and runs them in the QuakeWorld world. The progs' CRC is checked against QuakeWorld's. The
  system globals and fields the harness reads and sets are QuakeWorld's slots. The fields QuakeWorld
  lacks (`v_angle`'s Quake slot, `absmin`, `absmax`, `effects` among them) are passed over.
  `--gamedir <dir>` sets the serverinfo key `*gamedir` to `dir` as QuakeWorld's `gamedir` command
  does (QW-15.3), for a mod such as Team Fortress that refuses to run without it; Quake has no such
  key, so `--gamedir` without `--game quakeworld` is refused. With no `--game` both are Quake's and
  nothing else changes.
- **DIFF-12.18** `cargo xtask compiler-diff --full` also compares the corpus mods the pinned FTEQCC
  compiles with `-Tid` (COMP-8): Copper, Arcane Dimensions, librequake, crmod7, QC Conduit and SWAB.
  Each is compiled with the flags of DIFF-12.30 in a copy of its directory, and with `qc-codegen` in
  the FTEQCC dialect. Of a codebase with several modules it is its server module `progs.src`, as
  FTEQCC compiles that one with no `-srcfile`. Each pair is compared as a rerelease codebase is,
  with the FTEQCC rules of DIFF-12.11, and held to DIFF-12.5's bar. A mod at the bar is in the
  nightly set; one not yet at it is compared when a run names it. These two have no divergence but
  fall short of the bar over 128 rounds:
  - Arcane Dimensions' calls reach 89.1% of its statements. The rest are behind precaches after the
    spawn functions, which only a loading round admits (DIFF-12.2), and CSQC drawing builtins the
    mock does not have.
  - crmod7 reaches 69.0%. Its `worldspawn` scenario ends in both progs at "Can not find an
    'info_player_deathmatch' spawnpoint on this map!" (DIFF-12.20). Its match, team and client paths
    want a connected client and a running match the scenarios do not set up.

  Both are measured on 2026-11-02 after DIFF-12.23 and the DIFF-12.22 draws.
- **DIFF-12.15** One time in two, `self` for a call is drawn from the edicts in use whose named
  fields of function type hold the function called, when any does. That is as the engine calls a
  `think`, `touch` or `use` with its own edict as `self`. Otherwise it is drawn as DIFF-12.2 draws
  it. The edicts are found in the first progs' world after the setup, by edict, each listed once. So
  a flag's `touch` runs with the flag as `self` (`rerelease-ctf`'s `TeamCaptureFlagTouch`).
- **DIFF-12.16** A function whose body still has statements no call executed after its `rounds`
  rounds is called in a further batch of a quarter as many rounds. It is drawn as any round is
  (DIFF-12.2, round numbers going on from `rounds`). Batches go on as long as the batch before
  reached at least one statement of its body no earlier call had, up to `EXTRA_ROUNDS` (4) times
  `rounds` in all. The calls stay deterministic, and a function whose body every call already covers
  costs no more.
- **DIFF-12.17** **Withdrawn** 2026-10-31: it stopped the run when a setup ended in an error in
  either progs, even when both ended in the same one, which a mod that refuses a scenario's
  map does (crmod7 needs a deathmatch start, P2-150). Replaced by DIFF-12.20.
- **DIFF-12.20** Each progs is loaded (DIFF-3.1) and set up as a world for each scenario of the VM
  differential's corpus set (`qs-differential`'s `runner::scenarios`):
  - The map's entities are spawned and the settle frames run (DIFF-3).
  - The scenario's clients enter (DIFF-4).
  - The scenario's frames run with its inputs (DIFF-5.1).

  So the calls start from a world the game has played: players on teams, items taken, monsters
  awake. A progs that is refused stops the run with an error. A setup that both progs end in the
  same error, a frame's included, is compared as two calls that end in it are (DIFF-12.3). It
  agrees, and the scenario has no calls and adds no statements. One that only one progs ends in an
  error, or that the two end in different errors, stops the run with an error. The two worlds are
  then compared as DIFF-12.3 compares two calls, the statements and builtins of every frame with
  them; a difference there is the run's one divergence, and no function is called.
- **DIFF-12.21** After the share's draws of a round above 0 of four (DIFF-12.2), the fields and
  variables the called function's own statements name are drawn too, each one time in two:
  - For `self`, `other`, each entity parameter and, when the round drew it, the world, it draws the
    field of each field global an operand of the body's statements names, by the field's type.
  - It draws each float or string variable an operand names that DIFF-12.2 draws at all. A variable
    is a global at a slot other than 0 whose value in the progs is 0.

  The values are drawn as DIFF-12.2 draws them, from the function's own constants first. So a call
  reaches the branches its own conditions guard, which a share of every field seldom sets together.
  Examples are a flag's `think` with `self.cnt` carried and `self.owner` a player, and an obituary
  with the weapon and the water type its texts name (`rerelease-ctf`'s `TeamCaptureFlagThink` and
  `ClientObituary`, P2-157). The draws stay deterministic (DIFF-1.4), and a function whose
  statements name no field or variable draws as before.
- **DIFF-12.22** A field, variable or parameter DIFF-12.21 draws takes, one time in two, a value the
  called function's own statements compare it with, when they compare it with one of its type;
  otherwise it is drawn as DIFF-12.2 draws it. The compared values are read from the body's
  statements. A field a `LOAD` reads into a slot, a float or string variable, or a parameter of the
  call is a name. A `STORE` of a name carries it to the slot stored to. Then:
  - An `EQ`, `NE`, `LT`, `GT`, `LE` or `GE` of a name and a float or string constant gives the name
    the constant.
  - An ordering, `LT`, `GT`, `LE` or `GE`, with a float constant gives it one less and one more as
    well, since a strict ordering holds on neither side at the constant itself.
  - An ordering with a zero global such as `FALSE`, a global at 0 that no `IMMEDIATE` names, gives
    it 0, -1 and 1 (Arcane Dimensions' `breakable_cache` runs only for `self.style > FALSE &&
    self.style < BTYPE_CUSTOM`). An ordering with a field, variable or parameter pairs the two as
    any comparison of two names does.
  - A `BITAND` or `BITOR` of a name and a constant gives it the constant and 0.
  - An `IF`, `IFNOT` or `NOT` of a name gives it 0 and 1, `""` and `world`.
  - An `EQ_E` or `NE_E` of a name gives it `world`.
  - An `EQ`, `NE` or ordering of two names pairs them. After the draws the second of a pair takes
    the first's value one time in two, for each edict the first was drawn for, or as a variable.

  A constant is a global at a slot whose value is not 0 or whose first definition is `IMMEDIATE`. So
  `rerelease-ctf`'s `TeamCaptureFlagTouch` runs with `other.team` equal to `other.lastteam` and
  `self.cnt` at one of the flag states its body names, and `ClientObituary` with
  `attacker.classname` one of the texts it compares it with. The draws stay deterministic
  (DIFF-1.4).
- **DIFF-12.23** FTEQCC's variadic buffer is the globals `__va_list[N]` a variadic function copies
  its unnamed arguments to (FTE-18.6). It is typed as vectors in the progs (`ty=3`) and holds an
  argument of any type in each element. One may be a string's offset, which two progs with different
  string tables never share. Two elements agree when their first word agrees under DIFF-12.7's
  readings and their other two words hold the same bits. So crmod7's `score_check_sudden_death`,
  which passes strings on to a variadic, is no divergence by its `__va_list[1]`.
- **DIFF-12.24** FTEQCC's getter and setter of an array, `ArrayGet*NAME` and `ArraySet*NAME`
  (FTEF-19.78), are a tree over the index: `QCC_PR_ArrayRecurseDivideRegular` and
  `QCC_PR_ArraySetRecurseDivide` split `min..max` at `mid = min + (max-min)/2` with `LT_F index,
  mid+1` while `max-min > 4`. Each leaf of one or two elements tests `LT_F index, min+1` and returns
  or stores element `min`. With `flag_boundchecks` (`defaultflag`, so on) the getter first jumps on
  `index < 0` (`OP_IF_I` of `OP_LT_F index, 0`) to an `error` call after the tree. An index past the
  last leaf also falls through to that. The `GE_F numslots` test is only in the commented-out
  `vectortrick` branch. A round's draws reach one leaf each, so a large array's accessor stays
  mostly unexecuted. After its rounds, an accessor (a function whose name starts with `ArrayGet*` or
  `ArraySet*`) is called once more for each index from -1 up to the array's size, with that index as
  the first parameter. The size is the largest float constant its statements compare its first
  parameter with (a constant as DIFF-12.22 reads one). Each call is from the context of the round
  numbered from the rounds' cap on (DIFF-12.16), the cap plus the index's position. So a
  divergence's round names its index as well as its context. Every index is called: each reaches a
  leaf of its own, and the error call after the tree is never reached by an index in range. An
  accessor whose statements compare the index with no constant gets no such calls. So crmod7's
  `ArrayGet*warpmap` and the others of its large arrays, half of its unexecuted statements, run
  every leaf. Source: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e,
  `engine/qclib/qcc_pr_comp.c`, `QCC_PR_EmitArrayGetFunction`, `QCC_PR_ArrayRecurseDivideRegular`,
  `QCC_PR_EmitArraySetFunction`, `QCC_PR_ArraySetRecurseDivide`; `engine/qclib/qccmain.c`, the
  `boundchecks` entry of `compiler_flag`.
- **DIFF-12.25** A function may call a precache builtin (`precache_sound`, `precache_model`,
  `precache_file` or their `2` forms, BUILTIN-10), or call a function that does, through any depth
  of calls. It runs with the server loading in every round but the eighth, which runs it active, the
  reverse of every other function (DIFF-12.2). The game runs a spawn function only while it loads,
  and the mock refuses a precache outside it (BUILTIN-10.1). That ended seven calls in eight at the
  function's first precache. What follows stayed unexecuted, Arcane Dimensions' spawn functions
  among them.
- **DIFF-12.26** In the compiler differential the mock engine may meet a builtin number its
  profile's dispatch does not implement, within the profile's table. It runs it as a call that does
  nothing and returns 0, counted among the builtins called (DIFF-12.3), instead of the engine's
  `PF_Fixme` error (BUILTIN-1.2, BUILTIN-18.2). The table is:
  - every number under vkQuake's profile for Quake, which has no limit;
  - otherwise a number below the game's table, 79 for Quake (LIMIT-5.1) and 83 for QuakeWorld
    (QW-3.1). Past it the VM's `BadBuiltin` stands (VM-13.4, BUILTIN-18.1).

  The differential compares two compilers. A mod's function written for another engine's builtins
  then runs to its end in both progs, such as the CSQC drawing of Arcane Dimensions' `Hud_Draw*`
  compiled into its server module. The VM differential (DIFF-1 to DIFF-11) keeps the error.
- **DIFF-12.27** The variables DIFF-12.2 and DIFF-12.21 draw include the entity globals. Each is a
  global of entity type at a slot other than 0 whose value in the progs is 0, alone at its slot,
  other than `self`, `other` and `world`, which every call sets. Each is drawn as DIFF-12.2 draws an
  entity: an edict in use, a client one time in three. A mod keeps its state in entity globals,
  crmod7 its `boss`, `team_first_place` and `crmod_qtag_it`, and a function guarded by `if
  (crmod_qtag_it == world) return;` never ran past the guard while only float and string variables
  were drawn. An entity variable is a name whose compared values DIFF-12.22 records too: `EQ_E` and
  `NE_E` with it pair it with the other operand when that is a name (another variable, a parameter
  or a field read), and mark the world among its values; `self`, `other` and `world` are no names.
- **DIFF-12.28** A pair (DIFF-12.22) passes a drawn value from one name to the other only when both
  are fields, or both variables, of one drawn type. Each name is kept with what it names (a field
  read, a variable or a parameter). The statements may give one name a parameter and a field alike,
  as crmod7's entity parameter `client` and its string field `.client`. It would otherwise copy an
  entity's number into a string field, which each progs reads as a different offset of its own
  string table. That is a difference of the drawing and not of the compilers.
- **DIFF-12.19** The corpus mods written for an engine with extension builtins are crmod7 and Arcane
  Dimensions. They are set up and called with the mock engine under vkQuake's profile (BUILTIN-18).
  crmod7 calls extension builtins while it sets up its world, and Arcane Dimensions precaches more
  sounds than id's engine holds (LIMIT-6.2). Their worlds are set up with vkQuake's runaway count
  (BUILTIN-18.26, LIMIT-4.3), since crmod7's `say` command and its map-name lookups run more
  statements in one call than id's 99999. The drawn calls (DIFF-12.2) then run under id's. A drawn
  argument often makes a loop that would run vkQuake's 0x1000000 statements before it fails. Every
  other codebase runs under id's.

## DIFF-13 The FTEQCC grammar differential

**Source:** this project (P2-141, [#616](https://github.com/quakecstudio/editor/issues/616)),
approved by Justin on 2026-10-20. The oracle is the pinned FTEQCC (`docs/porting.md`).

- **DIFF-13.1** `cargo xtask oracles grammar` generates 1000 FTEQCC programs from a fixed seed
  (`xtask/src/oracles/grammar/generate.rs`). They have:
  - globals with every qualifier of FTEF-15.1 in both its spellings, and constants;
  - functions in the `=` and C forms and as prototypes;
  - fields, typedefs, enums and enumflags, structs and unions;
  - classes with fields, methods defined after them and virtual and nonvirtual methods written in
    them;
  - accessors with a getter and a setter;
  - bodies of locals, assignments, calls, `if`, `while`, `do`, `for`, `switch` with cases, ranges
    and a default, `break`, `continue`, `?:` and `++`.

  Each program is mutated by one token in 35 percent of cases, deleted, doubled or followed by a
  stray punctuation mark, so that rejections are compared too.
- **DIFF-13.2** Each program is compiled by the pinned FTEQCC (`-Tid`, from a `progs.src` that
  lists it) and read by the FTEQCC profile. They agree when both accept it, or both reject it
  and the profile reports FTEQCC's first error message, which names the diagnostic code, among
  its own errors. Where each puts the error is not compared: FTEQCC stops at its first error,
  and the profile's recovery reads on. Any other outcome is a difference, which fails the run.
- **DIFF-13.3** A difference is expected, and counted under the statement that explains it,
  when the program has more `{` than `}` and the profile ends a body with "expected }, found
  TOKEN": FTEQCC reads a body that lost its `}` to the end of the file, and the profile's
  recovery ends it at the next declaration line, so that a lost brace damages no declaration
  after it (FTEF-18.34). No other difference is expected.
- **DIFF-13.4** The programs and FTEQCC's outcomes are recorded in
  `xtask/fixtures/oracles/grammar-outcomes.json` (`--record`); `cargo test -p xtask` and
  `cargo xtask oracles --recorded` compare the profile with the recording without the oracle,
  and a program the generator no longer makes as recorded fails until it is recorded again.

## DIFF-14 The generated-program differential

**Source:** this project (P2-153, [#649](https://github.com/quakecstudio/editor/issues/649)).
The oracle is the pinned FTEQCC (`docs/porting.md`); the comparison is DIFF-12's.

- **DIFF-14.1** `crates/qs-differential/src/source.rs` makes a QuakeC program from a seed and a
  number, the same text for the same pair. It has:
  - the system globals and fields, and the entry points of EDICT-9.1;
  - the builtins `error`, `vlen`, `normalize`, `vectoyaw`, `rint`, `floor`, `ceil`, `fabs`, `ftos`
    and `vtos`;
  - one to three globals of each basic type, a field of each, and one to three float constants;
  - in half the programs an `enum`, a float array of four and a string array of three, a struct of a
    float, a vector and a string with a global of it;
  - one to six functions.

  Each function has:
  - up to three parameters, the last float one with a default in some, `...` in some;
  - up to three locals, each stored its type's zero before any statement reads it (VM-15.7: a local
    starts with what its slot held, which the two layouts need not share);
  - one to six statements and a `return` of its type.

  The statements, nested to two levels, are:
  - assignments and compound assignments (`+=`, `-=`, `*=`, `|=`, `&=`);
  - field stores through `self`, `world` or an entity value;
  - element stores by a value index masked into the array;
  - `++` and `--`;
  - `if` and `if`-`else`;
  - `while`, `do`-`while` and `for`, each bounded by a counter `n` the function keeps;
  - `switch` on a name with cases, `break` and a `default`;
  - `break` and `continue` in a loop;
  - expression statements.

  The expressions, nested to three levels, are:
  - arithmetic, comparisons, `&&` and `||`, `&` and `|`, `!`, negation and `?:`;
  - vector components `.x` to `.z`, dot products and vector scales;
  - element and struct member reads;
  - builtin calls, and calls of the program's earlier functions with arguments of their parameters'
    types;
  - leaves: names in scope, fields of `self` and `world`, float, vector and string literals and
    constants.

  Every form is counted by its name in [`FORMS`], and a run reports any form fewer than one program
  in a hundred used. A `switch` value is a name, not a comparison, since FTEQCC types a comparison
  as a bool a float case does not match ("Implicit type mismatch. Needed bool, got float."). A
  vector component is written `(v).x`, since `(v)_x` is no component. No call of `random` or of the
  engine's state is made, so both progs' calls end the same way. Every literal and constant has a
  magnitude under 1024. A product, quotient, dot product or vector scale of two constant operands
  takes `gst.a`, or `gst.v`, as its second operand instead. A constant operand is one made only of
  literals, constants, enum items, `floor` and `ceil`, which FTEQCC folds. So a folded constant is a
  sum, comparison or bit operation of small values, since FTEQCC folds constants in C: `(int)` of an
  infinity or of a value past `int`'s range is the platform's (`INT_MIN` on x86, `INT_MAX` on
  arm64), so `'4 8388608 403' * '66 32768 8' & 3` would index one element on CI's x86-64 oracle and
  another on an arm64 one.
- **DIFF-14.2** **Withdrawn** 2026-11-03: it compiled with the pinned FTEQCC only and failed
  on every divergence, before the fixed FTEQCC of ADR-0020's tier 3; replaced by DIFF-14.8.
- **DIFF-14.3** The short run, 200 programs of seed 1, runs in the `Test Assets (linux)` job
  of every pull request after the fast compiler differential; the long run, 10000 programs of
  seed 1, is a job of the nightly Differential workflow.
- **DIFF-14.4** **Withdrawn** 2026-11-03: it named the defects fixed, DIFF-14.6 and DIFF-14.7,
  so each new fix changed it. Replaced by DIFF-14.12. The oracles include a second FTEQCC,
  `fteqcc-fixed`, built from the pinned tree with each defect of DIFF-14.6 and DIFF-14.7 fixed
  in `engine/qclib/qcc_pr_comp.c` and nothing else changed (ADR-0020, tier 3). The fixes are
  texts the build replaces (`xtask/src/oracles/defects.rs`); a fix whose text the pinned file
  does not hold exactly as often as it says stops the build, so a changed upstream cannot build
  an unfixed oracle. Each generated program is compiled by it as well as by the pinned FTEQCC.
- **DIFF-14.5** A generated program's pinned FTEQCC progs may diverge from ours. It passes, as an
  FTEQCC defect proved, when the fixed FTEQCC's progs agrees with ours on every call. It fails when
  the fixed FTEQCC's progs diverges from ours, also where the pinned one agrees, since a fix must
  change nothing but its defect. A defect of qc-codegen therefore still fails the run: ours then
  diverges from both.
- **DIFF-14.6** FTEQCC defect: a `?:` whose arms are one word has its result in a one-word
  local named `ternary` (`QCC_PR_DummyDef(r.cast=val.cast, "ternary", pr_scope, 0, ...)` in
  `QCC_PR_RefExpression`), and `opt_assignments` folds the statement that made an arm into it.
  An arm `(e.v).x` is `LOAD_V` into a temporary (FTE-9.3), so the fold makes the `LOAD_V`
  write three words from the local, the two globals after it included: another local, or the
  first local of the next function's block (FTE-21.9). Generated programs 555 and 1108 of seed
  1 read a value it overwrote. The fix makes a one-word arm's local a vector, three words of
  storage, read and written as the arm's type.
- **DIFF-14.7** FTEQCC defect: `QCC_PR_StatementFlags` frees a statement's operands before it takes
  its result's temporary (`QCC_GetTemp`), so a vector result can take the slot of an operand.
  `MUL_VF` and `MUL_FV` read their float operand again for each component (VM-5.4). So `v * (w *
  f).x` reads, for its second and third components, the word its first one wrote. Generated program
  1230 of seed 1 does. The fix frees the operands of `MUL_VF`, `MUL_FV`, `MUL_VI` and `MUL_IV`, the
  opcodes that read a word operand after writing a result word, only after their result's temporary
  is taken.
- **DIFF-14.8** **Withdrawn** 2026-11-03: it compiled with `qc-codegen` with `--opt fold` off and
  on, but the option is removed (QC-27.20). Replaced by DIFF-14.9. `cargo xtask compiler-diff
  --generated <count> [--seed <n>]` does these in turn:
  - It writes the programs `0` to `count - 1` of the seed, 1 unless given, under
    `target/compiler-diff/generated/<seed>/<n>/` with a `progs.src` naming `t.qc`.
  - It compiles each with the pinned FTEQCC (`-Tid -srcfile progs.src`), with the fixed FTEQCC of
    DIFF-14.4 and with `qc-codegen` in the FTEQCC dialect with `--opt fold` off and on.
  - It lists the pairs in `pairs.tsv`.
  - It has the `compiler-diff` binary compare every pair in one process (`--pairs`) with the fast
    rounds of DIFF-12.6.

  A pair passes when no call diverges, or as DIFF-14.5 allows: a generated program's calls need not
  reach 90% of its statements, since every function of it is called directly and a bounded loop is
  left by its counter. The run fails on any of these:
  - a divergence DIFF-14.5 does not allow;
  - a program FTEQCC rejects, which is a defect of the generator;
  - a program the pinned FTEQCC compiles and the fixed one rejects, which is a defect of a fix;
  - a program FTEQCC compiles and `qc-codegen` refuses, which is a defect of the compiler;
  - a form used by fewer than one program in a hundred.

  Each failure names the program's directory, whose `t.qc` is the case to keep.
- **DIFF-14.9** `cargo xtask compiler-diff --generated <count> [--seed <n>]` does these in turn:
  - It writes the programs `0` to `count - 1` of the seed, 1 unless given, under
    `target/compiler-diff/generated/<seed>/<n>/` with a `progs.src` naming `t.qc`.
  - It compiles each with the pinned FTEQCC (`-Tid -srcfile progs.src`), with the fixed FTEQCC of
    DIFF-14.12 and with `qc-codegen` in the FTEQCC dialect.
  - It lists the pairs in `pairs.tsv`.
  - It has the `compiler-diff` binary compare every pair in one process (`--pairs`) with the fast
    rounds of DIFF-12.29.

  A pair passes when no call diverges, or as DIFF-14.5 allows: a generated program's calls need not
  reach 90% of its statements, since every function of it is called directly and a bounded loop is
  left by its counter. The run fails on any of these:
  - a divergence DIFF-14.5 does not allow;
  - a program FTEQCC rejects, which is a defect of the generator;
  - a program the pinned FTEQCC compiles and the fixed one rejects, which is a defect of a fix;
  - a program FTEQCC compiles and `qc-codegen` refuses, which is a defect of the compiler;
  - a form used by fewer than one program in a hundred.

  Each failure names the program's directory, whose `t.qc` is the case to keep.
- **DIFF-14.10** FTEQCC defect: a constant `if` whose stripped arm makes no label is parsed and
  then rewound with `QCC_UngenerateStatements(oldnumst)` (`QCC_PR_ParseStatement`), which
  forgets every `case` recorded at or after the statement it rewinds to (`if (pr_cases[i] >=
  newstatementcount)`). A `case` whose first statement is that `if` was recorded at exactly that
  statement, so its label is forgotten and the `switch` never reaches it, though its statements
  stay. Generated program 2269 of seed 1 has such a `case 2:`. The fix forgets only the labels
  after that statement.
- **DIFF-14.11** FTEQCC defect: `QCC_CollapseStore` folds a store into the statement before it
  when that statement wrote the stored temporary at the same offset (`opt_assignments`),
  whatever the width of the statement's result. A store of a vector's first word, `f = (u +
  v).x`, makes the `ADD_V` write its three words from `f`, the two globals after it included.
  Generated program 6294 of seed 1 reads a string global it overwrote. The fix does not fold
  when the statement's result type (`type_c`) is wider than the stored type.
- **DIFF-14.12** The oracles include a second FTEQCC, `fteqcc-fixed`, built from the pinned tree
  with each FTEQCC defect a statement of DIFF-14 names fixed in `engine/qclib/qcc_pr_comp.c` and
  nothing else changed (ADR-0020, tier 3). The fixes are texts the build replaces
  (`xtask/src/oracles/defects.rs`); a fix whose text the pinned file does not hold exactly as
  often as it says stops the build, so a changed upstream cannot build an unfixed oracle. Each
  generated program is compiled by it as well as by the pinned FTEQCC.
- **DIFF-14.13** FTEQCC defect: `a &~= b` of floats is Raven's `a (-) b`. It applies where `a` is
  not a field and the target has `OP_BITCLRSTORE_F` (Hexen II's `OP_BITCLR`, `b = (int)b &
  ~((int)a)`, H2-3.8). FTEQCC swaps the operands (`var_c = var_b; var_b = var_a; var_a = var_c;`)
  and emits the store opcode. That leaves `var_c`, the mask, the statement's result
  (`QCC_PR_StatementFlags`, `case OP_BITCLR_F`). The assignment then stores the mask into `a`.
  `serverflags (-) 4` on `-Thexen2` is `BITCLRSTORE_F 4, serverflags, 4; STORE_F 4, serverflags`,
  which leaves `serverflags` 4 where Raven's `hcc` clears the bit. The fix sets `var_c` to the
  cleared target before the `break`, so the statement is `BITCLRSTORE_F 4, serverflags, serverflags`
  and the store writes `serverflags` back to itself; ours compiles the same.
- **DIFF-14.14** FTEQCC defect: two rows of `pr_opcodes[]` for `__uint64` are spelled `<`:
  `{7, "<", "LE_U64", ...}` and `{7, "<", "LT_U64", ...}`. Both cost the same, so the one that
  `qsort` puts first is taken (FTEF-23.1). Where that is `OP_LE_U64`, `a < b` is true of two equal
  values. The fix gives `OP_LE_U64`'s row a spelling that no program can write. So a `<` takes
  `OP_LT_U64`, as ours does (FTEF-23.12). A `<=` has no `__uint64` row, and the fix adds none.
- **DIFF-14.15** `cargo xtask compiler-diff --fast` also compares the statements that copy a call's
  value (`dialect-fteqcc-rerelease.md` FTE-18.5). The program is
  `vectors/dialect-fteqcc-rerelease/call-values.qc`, which makes two calls in one expression for
  each type a function returns. The run does these in turn, for the target `fte_5768` and for `id`:
  - It compiles the program with the pinned FTEQCC and with `qc-codegen`.
  - It pairs the functions of the two progs by name.
  - It compares each statement's opcode, and which words of the return global its operands name. The
    compilers lay out the other globals differently, so those operands are not compared.

  A function that differs, or that one progs lacks, fails the run.

## DIFF-15 The per-function differential

**Source:** this project (P2-153, [#649](https://github.com/quakecstudio/editor/issues/649)).
The oracle is the pinned FTEQCC (`docs/porting.md`); the comparison is DIFF-12's.

- **DIFF-15.1** **Withdrawn** 2026-11-04: it cut one program per function, which, once every cut
  kept the world's setup (DIFF-15.8), compiled nearly the whole codebase once per function;
  replaced by DIFF-15.7.
- **DIFF-15.2** **Withdrawn** 2026-11-04: it kept the functions for one function; replaced by
  DIFF-15.8, which keeps them for a group.
- **DIFF-15.3** Each cut program is compiled in a copy of the codebase's directory by the fixed
  FTEQCC (DIFF-14.12) and the pinned FTEQCC with the arguments the codebase is compiled with
  (DIFF-12.30, DIFF-12.18), and by `qc-codegen` in the FTEQCC dialect. A cut either FTEQCC
  refuses is a defect of the cut, and one `qc-codegen` refuses when FTEQCC compiled it is a
  divergence; either fails the run, its function named and what the compiler printed kept in
  `failed/<function>.log`.
- **DIFF-15.4** **Withdrawn** 2026-11-04: it called one function per cut in 256 rounds; replaced
  by DIFF-15.9, a group per cut in the nightly 128.
- **DIFF-15.5** Each run adds the statements of the pinned FTEQCC's progs its calls and its world's
  setup executed to the `--executed` file as `<name>\t<offset>` lines. The name is of the function
  whose body holds the statement, a body running from its first statement to the next function's.
  The offset is the statement's from that first statement. The coverage of the per-function runs of
  a codebase is a number of statements divided by `numstatements - 1` (DIFF-11.1). Both are of the
  codebase's whole progs, compiled by the pinned FTEQCC. A statement counts when the file lists its
  offset in its body with that body's function's name.
- **DIFF-15.6** A codebase passes when no cut failed (DIFF-15.3), no run diverged (DIFF-15.4),
  and its coverage (DIFF-15.5) is at least DIFF-12.5's 90%, crmod7 its accepted 87.7% (#661);
  decided by Justin on 2026-11-04 for #649.

- **DIFF-15.7** `cargo xtask compiler-diff --functions <codebase>...` cuts the functions of a
  codebase the pinned FTEQCC compiles (a rerelease codebase or a corpus mod) into programs. Each is
  for a group of 64, in the order their bodies are found. A group's program is the codebase's files,
  every declaration kept. The body of every function at file level is emptied to `{}` but those of
  the functions DIFF-15.8 keeps. A body is found from the semantic model's parse of each compiled
  file's expansion, its block located in a source file (QC-9.7). These are never emptied:
  - a body whose block is not one span of one file from `{` to `}` with each `#if`, `#ifdef` and
    `#ifndef` in it closed by an `#endif` in it (a body a macro writes, or one a directive splits);
  - the body of a `__wrap` or `__accumulate` definition.

  The reason for the second is this: FTEQCC refuses a wrapper that does not call `prior` ("Wrapper
  function ... does not refer to its prior function"). An emptied function that returns a value
  returns nothing, which FTEQCC warns of (Q206) and both compilers compile.
- **DIFF-15.8** The functions kept for a group are:
  - the group's functions;
  - the functions the setup of each scenario of DIFF-12.20 runs in the codebase's whole progs, which
    the `compiler-diff` binary's `--setup-functions <progs>` lists: the spawn functions of the map's
    entities, `worldspawn` among them, the client functions and the frames' functions;
  - every function any of them calls by name, through any depth of calls.

  So each call starts from the world a whole-codebase run starts from. With the setup's bodies
  emptied, `worldspawn` precaches nothing, the mock refuses `setmodel` and `sound`, and no entity
  holds the functions a `touch` or `think` names (DIFF-12.15). The calls of a function are read from
  the codebase's progs compiled by the pinned FTEQCC. Each is the function whose index is held by
  the global a `CALL0` to `CALL8` of its body calls. A call through a variable or a field, whose
  global holds no function, keeps none. So the function such a call reaches is emptied in the cut
  and called empty.
- **DIFF-15.9** The `compiler-diff` binary's `--function-pairs <file> --executed <file>` reads
  lines. Each has the group's functions separated by commas, the pinned FTEQCC's progs, ours and the
  fixed FTEQCC's. It calls only those functions, from the world of each scenario of DIFF-12.20, as a
  whole-codebase run calls every function. Each is called in `FUNCTION_ROUNDS` rounds, DIFF-12.29's
  nightly 128, with DIFF-12.16's further batches. It compares the calls as DIFF-12.3 and DIFF-12.11
  say, and treats a divergence the fixed FTEQCC agrees with as DIFF-14.5 says. The xtask compiles as
  many groups' programs at once as the machine runs threads, and passes them to one run of the
  binary.
- **DIFF-15.10** With `--shard k/n`, `--functions` runs only the groups whose place in the list of
  DIFF-15.7, counting from 0, leaves `k` over when divided by `n`. It passes when no cut failed and
  no run diverged, its coverage not held to the bar. `--merge <executed>...` with `--functions` and
  one codebase holds the statements its files list, together, to DIFF-15.6's bar, as the coverage of
  one run over every group (DIFF-15.5): a statement two shards reached counts once. The nightly runs
  a codebase whose run does not finish within one CI job's six hours as shards whose lists are
  merged.
- **DIFF-15.11** FTEQCC's getters and setters of arrays (`ArrayGet*NAME`, `ArraySet*NAME`,
  FTEF-19.78) are the body of no function of the source. So a group of DIFF-15.7 also names, after
  its functions, each accessor one of them calls by name (DIFF-15.8) that no group before it names.
  The accessors no function of any group calls are named in groups of 64 of their own after the
  others, in the order of their names. A group's program keeps the bodies that subscript the array,
  so both compilers write the accessor. DIFF-15.9's call of it runs DIFF-12.24's call for every
  index of its array, which the functions that happen to index it do not reach. An accessor is the
  same in every program that has it, so it is called in one. An accessor named in a group whose
  program has none of that name is not called. The statements DIFF-15.5 counts are named by function
  and offset, so of several accessors of one name, those of arrays local to different functions, the
  first group's is the one called and the statements it executed count for each.

## Test vectors

### Scenario numbers

id's code is silent here: the scenario format is this project's, so DIFF-2.7 and DIFF-2.8 are our
decision. They take the decimal forms that C's `strtod` and `strtof` and Rust's `f64` and `f32`
parsing read alike. They refuse these, so that every number in a trace's inputs is finite:

- what only one of them reads (hexadecimal, for `strtod`);
- what no runner should need: a leading `+`, `inf` and `nan`, and a value that rounds to an infinite
  `f32`.

`.1` and `5.` stay numbers because both libraries read them the same way and the oracle has accepted
them since P1-11. Each runner checks the syntax first, then converts with its library.

[`vectors/scenario/numbers.txt`](vectors/scenario/numbers.txt) has 107 vectors, each a text
in the place of a `frames`, `frametime`, `model` or `v_angle` argument with the value it is
read as or `refused`; its [README](vectors/scenario/README.md) has the format. `cargo xtask
oracles` runs each through the VM oracle in CI, which must refuse exactly the `refused` ones;
`scenario_numbers` in `crates/qs-tests` checks the verdicts and the values from Rust. On
2026-10-16 all 107 passed through the oracle on macOS arm64. The edges:

| Text | Read as | Statement |
| --- | --- | --- |
| `frames 0100`, `frames -0` | 100, 0 | DIFF-2.7 |
| `frames 0000000000000000001`, `frames -0000000000000000000` | 1, 0: leading zeros, however many | DIFF-2.7 |
| `frames +1`, `frames 1.0`, `frames 1e2` | refused | DIFF-2.7 |
| `frametime .1`, `frametime 100e-3` | the `double` nearest 0.1, `0x3fb999999999999a` | DIFF-2.8 |
| `frametime 1.0000000000000001` | 1 (the nearest `double`), so accepted | DIFF-2.8 |
| `frametime 1.0000000000000002`, `frametime 1e-400` | refused: above 1, and rounds to 0 | DIFF-2.8 |
| `+0.1`, `inf`, `nan`, `0x1p-4`, `.`, `1e`, `1e1.5` | refused | DIFF-2.8 |
| `model 1.000000059604644775390625001` | `0x3f800001`: rounded once; through `double` it would be `0x3f800000` | DIFF-2.8 |
| `model 340282356779733661637539395458142568447` | `0x7f7fffff`, the largest `f32` | DIFF-2.8 |
| `model 340282356779733661637539395458142568448`, `model 1e39` | refused: the nearest `f32` is infinite | DIFF-2.8 |
| `model 1e-46`, `model -1e-46` | `0x00000000`, `0x80000000` | DIFF-2.8 |

### Scenario bytes

DIFF-2.1 makes a scenario lines of bytes, so a NUL byte is a byte of its line: it ends neither the
line nor the file, and what follows it is read. What a NUL byte in a word means follows from the
statements that word falls under. A key holding one is unknown, and an integer, number or map name
holding one is not one (DIFF-2.2, DIFF-2.7, DIFF-2.8), so each is refused (DIFF-2.9); a path holding
one names no file, so the runner cannot read it. A `model` or `cvar` name holding one is a name, but
one no QuakeC string gives, since QuakeC's strings end at their first NUL. The bounds or setting it
names are never used, and two such names differ when their bytes do. A `cvar` text holding one has
the value `Q_atof` reads from it, which stops at the NUL (DIFF-2.4). `cargo xtask oracles` runs
these cases through the VM oracle (`xtask/src/oracles/probes.rs`).

### Frames and thinking

Checked on 2026-10-16 by a local harness, built with Apple clang 21 at `-O0 -ffp-contract=off
-fno-strict-aliasing` on arm64 macOS. It held:

- `SV_RunThink` and `SV_Physics_Pusher` copied unchanged from `WinQuake/sv_phys.c` at the pinned
  commit;
- the zero-velocity branch of `SV_PushMove` (the whole of the mock's, DIFF-5.5);
- stubs for `PR_ExecuteProgram`, `sv` and `pr_global_struct`.

The frame length is 0.1; floats are printed with 9 significant digits.

Since P1-32 every row of this table and the next is a vector in
[`vectors/vm/frames.txt`](vectors/vm/frames.txt), which `cargo xtask oracles` runs through the VM
oracle on Linux, macOS and Windows in CI. The host sets the clock and calls id's `SV_RunThink` and
`SV_Physics_Pusher`, compiled from the pinned commit, on one edict, or runs the oracle's physics and
server frames. The trace shows what changed. On 2026-10-16 all 15 passed on macOS arm64.

| Input | Output | Statements |
| --- | --- | --- |
| Think, clock 1, `nextthink` 1.05 | runs; `time` 1.04999995, `nextthink` 0 | DIFF-5.6 |
| Think, clock 1, `nextthink` 1.1 (f32 1.10000002) | does not run: above `clock + 0.1` | DIFF-5.6 |
| Think, clock 1.2000000000000002, `nextthink` 1.3 | runs; `time` 1.29999995 | DIFF-5.6 |
| Think, clock 1, `nextthink` 0.5 | runs; `time` 1 | DIFF-5.6 |
| Think, clock 1, `nextthink` 0 or -1 | does not run | DIFF-5.6 |
| Pusher, clock 5, `ltime` 0, `nextthink` 0.05 | `ltime` 0.0500000007; runs with `time` 5 | DIFF-5.5 |
| Pusher, clock 5, `ltime` 0, `nextthink` 0 | `ltime` 0; does not run | DIFF-5.5 |
| Pusher, clock 5, `ltime` 0.3, `nextthink` 0.25 | `ltime` 0.300000012; does not run, now or later | DIFF-5.5 |
| Pusher, clock 5, `ltime` 0, `nextthink` 0.1 | `ltime` 0.100000001; runs | DIFF-5.5 |
| Pusher, clock 5, `ltime` 0, `nextthink` 2 | `ltime` 0.100000001; does not run | DIFF-5.5 |
| Clock after the settle frames | 1.2000000000000002; `time` 1.20000005 (`3f99999a`) | DIFF-5.2, DIFF-3.6 |
| Clock after 100 frames of 0.1 | 11.199999999999978; `time` 11.1999998 (`41333333`) | DIFF-5.2 |
| `frametime` for 0.1 | `3dcccccd` | DIFF-5.1 |

### Random numbers

Computed by the same harness from DIFF-6.2 with seed 1, and `random` as `PF_random` computes it,
`(r & 0x7fff) / ((float)0x7fff)` in `f32`:

| Call | `rand` | `random` | Statements |
| --- | --- | --- | --- |
| 1 | 16838 | 0.513870656 (`3f038d07`) | DIFF-6.2 |
| 2 | 5758 | 0.175725579 (`3e33f168`) | DIFF-6.2 |
| 3 | 10113 | 0.308633685 (`3e9e053c`) | DIFF-6.2 |
| 4 | 17515 | 0.534531713 (`3f08d712`) | DIFF-6.2 |

### Equivalence

Derived from DIFF-9.4 and TRACE-7, with 105 field slots: trace A has `edict_size` 516 and
`field_offset` 96 (the 32-bit layout), trace B 528 and 108 (the 64-bit one, EDICT-1.3), and
both have `numstrings` 1000.

| A | B | Equivalent | Why |
| --- | --- | --- | --- |
| 1032 | 1056 | yes | edict 2 in both |
| 1032 | 1032 | yes | equal bits |
| 1548 | 1056 | no | edict 3 against edict 2 |
| 1312 | 1348 | yes | `nextthink` (field 46) of edict 2 in both |
| `7fc00000` | `ffc00000` | yes | both NaNs |
| `80000000` | `00000000` | no | -0 against +0 |
| 2000 with text `1` | 70000 with text `1` | yes | engine strings, same text |
| 2000 with text `1` | 70000 with text `2` | no | engine strings, different text |
| 500 | 500 | yes | equal bits: an offset into the string table |

## DIFF-16 The server simulation differential

**Source:** this project (P3-25, [#239](https://github.com/quakecstudio/editor/issues/239)). The
oracle is the engine oracle (P3-23, TRACE-4.11, TRACE-4.12): id's server from the pinned commit.

- **DIFF-16.1** `cargo xtask sim-diff <route> [-- <engine word>...]` plays one route, in the engine
  oracle's script form (`oracles/README.md`, "The engine oracle"), through the engine oracle and
  through `qs-sim`, on the same game directory, map, progs and frame time. `qs-sim` loads the map
  and settles it, running the progs as it is with id's builtin table, as id's server does. The
  client connects as PHYS-10.7 says and the oracle's local client does:
  - in frame 1 it connects;
  - in frame 2 it sends `prespawn`;
  - in frame 3 it sends its name, colour and `spawn`;
  - in frame 4 it sends `begin`.

  From frame 5 each frame takes the route's move, the move's impulse sent once. The two are compared
  a frame at a time, as each produces it.
- **DIFF-16.2** The state compared is every named global, but a vector's `_x`, `_y` and `_z` and the
  functions' and fields' own definitions. It is also every named field of every edict below
  `num_edicts`, free or not. Each is read by its definition's type:
  - a float and a vector by their bits;
  - an entity as the edict it names (the oracle's by its own edict size);
  - a string as its text (the oracle's from the progs' string table or its string records);
  - a field and a function by name.

  Slots no definition names (the return value, the parameters, the temporaries) are not compared, a
  deliberate choice. Their entity and engine string values are offsets into each program's memory,
  which differ between id's 64-bit build and the 32-bit layout `qs-sim` models (EDICT-1.1). Nothing
  says which of their values are entities or strings.
- **DIFF-16.3** The states are compared after the map loads (frame 0) and after each server
  frame. An edict past one side's `num_edicts` reads as all zeros on that side.
- **DIFF-16.4** The first frame with a difference fails the run, and the comparison stops there. The
  frame and at most 12 of its differences are reported, globals first and then edict by edict. Each
  is the global, or the edict, its classname and its field, with both values.
- **DIFF-16.5** `--map <name>`, repeated, plays the route on each map named in turn: the same script
  with its `map` line replaced. The run passes when every map does. CI's Test Assets jobs play
  `oracles/engine/routes/start.route` on LibreQuake's start map on Linux, macOS and Windows. The
  nightly Differential run plays it on every map of LibreQuake's lite asset. id1's maps and the
  rerelease's, which no CI job has, are played by hand from an install.
- **DIFF-16.6** A route's `console <text>` line is typed at the server's console. The oracle adds
  the text and a line feed to the command buffer (`Cbuf_AddText`) and `qs-sim` to its console
  (PHYS-13.1). Both run it in the next frame, before its server frame, as `_Host_Frame` runs
  `Cbuf_Execute`. The oracle has no client of its own, so a command the client's console forwards
  (PHYS-13.4) does not run there. A command the host carries out (PHYS-13.6) is left to the preview
  host. `oracles/engine/routes/console.route` plays the console's settings, aliases, `wait`, `exec`
  and debug prints through both. CI's Test Assets jobs play it on LibreQuake's start map.
- **DIFF-16.7** A route's `players <n>`, 1 to 16 and before the frames, gives it n local clients, 1
  without it. Each connects in frame 1, in order, each to the first free slot (the oracle's
  `NET_CheckNewConnections` offers every one, and `SV_CheckForNewClients` takes them all). Each
  answers its signon as DIFF-16.1's client does. Its name is `player` for the first and `player<k>`
  for client k after it (NET-7.13). `#<k>` before a `move` or `cmd` line's rest names client k, from
  1; without it the line is the first client's. Each client sends its own move each frame from frame
  5, its impulse once. A `#<k>` past the route's players is refused on its line, as is a `players`
  line after a step, and more players than the server has slots stops both before the first frame,
  where id's `SV_CheckForNewClients` would stop with "no free clients".
  `oracles/engine/routes/coop.route` plays two players in coop on LibreQuake's start map, and
  `deathmatch.route` four on its `lqdm11`, who move, fire and frag; CI's Test Assets jobs play both.
- **DIFF-16.8** The engine words, the route's `engine` lines and those after `--`, choose the slots
  and the settings on both sides, read in the oracle's order: the words after `--`, then the route's
  `engine` lines. The oracle runs id's `Host_FindMaxClients`. So `-dedicated [n]` and then `-listen
  [n]` give n slots (8 with no number or one below 1, at most 16) and `deathmatch` 1 for more than
  one. It runs quake.rc's `stuffcmds` before the map, which runs each `+<name> <value>` such as
  `+coop 1`. `qs-sim` loads the map with the same slots and settings (BOT-9.2's reading). Both make
  `deathmatch` 0 under coop (`SV_SpawnServer`, DIFF-3.2). A `+` word with no value after it, or
  naming a console command such as `+exec`, which `stuffcmds` would run as a command, is refused
  before either side plays.
- **DIFF-16.9** A Hexen II route's client sends `playerclass <n>` between its name and colour in
  frame 3, so the player spawns with that class. n is the `_cl_playerclass` setting (1 unless an
  engine word sets it). Hexen II's `CL_SignonReply` sends `cl_playerclass.integer` (H2-13.6) and the
  Hexen II oracle's client does the same.
