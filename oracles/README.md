# Oracles

The C programs that prove QuakeC Studio agrees with id's code: id's VM as a headless trace
runner, id's qcc, and a pinned FTEQCC for the rerelease QuakeC, which id's qcc cannot compile.
They are test tools, run in CI and by `make oracles` through `cargo xtask oracles` (LIC-3,
LIC-8, COMP-7), and are never part of the shipped app or needed to build it: nothing in the
Cargo workspace depends on them, `cargo build` never compiles them, and only `xtask` knows they
exist (ARCH-2: the Rust side talks to them through files and their exit status).

| Oracle | What it is | Binary |
| --- | --- | --- |
| VM oracle | id's `WinQuake/pr_exec.c` in a host that implements [`docs/spec/differential.md`](../docs/spec/differential.md) and writes the trace of [`docs/spec/trace.md`](../docs/spec/trace.md) | `target/oracles/bin/vm-oracle` |
| Engine oracle | id's server, `WinQuake/sv_*.c` and what it runs on, whole, played headless from a script, writing a frame record per server frame (TRACE-4.11) | `target/oracles/bin/engine-oracle` |
| qcc | id's QuakeC compiler, `qcc/` of Quake-Tools, built unchanged | `target/oracles/bin/qcc` |
| View oracle | id's whole engine, `WinQuake/` with the software renderer, the client and the mixer, headless with our system, video and sound drivers (`engine/view_host.c`), playing a view script and writing its shots and sound (VIEWDIFF) | `target/oracles/bin/view-oracle` |
| Hexen II view oracle | uHexen2's whole engine, its software renderer, client, server and mixer, headless with our system, video and sound drivers (`hexen2/view_host.c`), playing a view script and writing its shots and sound (VIEWDIFF-7) | `target/oracles/bin/hexen2-view-oracle` |
| FTE oracle | FTEQW's virtual machine, the rest of `engine/qclib/` of fte-team/fteqw, unchanged, running one program and writing what each statement changed (FTEVM) | `target/oracles/bin/fte-oracle` |
| FTE server | FTEQW's own dedicated server, unchanged, running a small program on a map and printing what its builtins did | `target/oracles/bin/fte-server` |
| FTEQCC | The command-line compiler in `engine/qclib/` of fte-team/fteqw, built unchanged without zlib | `target/oracles/bin/fteqcc` |

The map tool oracles (below) are built apart from these, by `cargo xtask oracles maps`.

## Sources

No third-party code is committed (LIC-7). [`sources.toml`](sources.toml) pins every file the
build uses to a commit and to its SHA-256: id's files to the upstreams in
[`docs/porting.md`](../docs/porting.md#upstreams), FTEQCC's to the fteqw commit that
[`progs.md`](../docs/spec/progs.md) and [`lno.md`](../docs/spec/lno.md) cite; `cargo xtask oracles` downloads each from `raw.githubusercontent.com` and refuses a
file whose SHA-256 differs. The files are kept in `target/oracles/src/`, one directory per
upstream. The VM oracle's upstream, `quake`, never fetches id's `quakedef.h`:
[`vm/quakedef.h`](vm/quakedef.h) stands in for it, and `pr_exec.c` would find id's beside it
first. The engine oracle compiles id's files with id's own headers, so they are a second
upstream of the same commit, `quake-engine`, in a directory of their own.

The VM oracle compiles `WinQuake/pr_exec.c` whole, and the id functions listed under
`[[extract]]` in `sources.toml`, which the build copies unchanged out of the fetched files into
generated files under `target/oracles/build/`. Those are the functions the mock engine runs
exactly as id's server does (DIFF-1.3): spawning a map (`ED_LoadFromFile`, `ED_ParseEdict`,
`ED_Alloc`, `ED_Free`), thinking (`SV_RunThink`, `SV_Physics_Pusher`), message writing, and the
builtins whose behaviour [`builtins.md`](../docs/spec/builtins.md) takes from id unchanged.

This directory holds only our code, all GPL-3.0-or-later:

| File | What it does |
| --- | --- |
| [`vm/quakedef.h`](vm/quakedef.h) | The declarations id's code needs, with id's names, and the build's redirections below |
| [`vm/host.c`](vm/host.c) | The command line, memory, loading a progs, the run wrapper and statement hook, errors |
| [`trace/trace.c`](trace/trace.c) | The binary trace encoder (TRACE-5) and change sets (TRACE-3), from the spec alone, which the VM and engine oracles share; each build gives it its own `oracle.h` |
| [`vm/scenario.c`](vm/scenario.c) | Scenarios (DIFF-2), the map (DIFF-3), clients (DIFF-4), frames (DIFF-5), the end (DIFF-8) |
| [`vm/engine.c`](vm/engine.c) | The mock engine: settings, buffers, model bounds, linking, the empty world, `rand`, map keys |
| [`vm/builtins.c`](vm/builtins.c) | The builtin table, the builtins that are ours, and the vector stubs |
| [`qcc/compat.h`](qcc/compat.h), [`qcc/win32/`](qcc/win32) | What qcc needs to compile on a C99 compiler and on Windows, included around its files |

The builtins that are ours rather than id's, and why: `ftos`, `vtos` and the joined text of
`bprint` and the others (BUILTIN-7.5, BUILTIN-7.6, where id's buffers overflow or C libraries
differ); `error` and `objerror` (the error record carries the joined text, DIFF-8.2); `break`
(BUILTIN-16.3); `lightstyle`'s range check (BUILTIN-12.6), before id's `PF_lightstyle`;
`WriteString` and `WriteEntity`, which read the destination first (BUILTIN-2.10);
`traceline`'s collision, `checkclient`, `aim`, `droptofloor`, `walkmove` and `movetogoal`
(DIFF-7); and `dprint`, `eprint`, `coredump`, `traceon` and `traceoff`, which only print.
`ED_ParseEpair` is ours for EDICT-8.3.

## Building

```bash
cargo xtask oracles                 # build all three, then run every VM vector, scenario number vector, probe and scenario test through the VM oracle, and the builtin differential
cargo xtask oracles build           # build only; prints where the binaries are
cargo xtask oracles builtins [--record] # build, then run only the builtin differential (FTEQCC and the rerelease, below); --record writes its fixture
cargo xtask oracles fte [--record]  # build, then run FTE's opcodes in FTEQW's virtual machine and in ours (The FTE oracle, below); --record writes its vectors
cargo xtask oracles fte-server [--record] # build, then run small programs in FTEQW's own server and in ours (The FTE server, below); --record writes what FTE's printed
cargo xtask oracles scenarios [<name>...] # build, then run only the scenario tests, or the ones named
cargo xtask oracles fuzz <target | all> [--time <s>] # build and run the libFuzzer targets (Fuzzing, below)
cargo xtask oracles id101 <dir>     # also compile id's QuakeC 1.01 with qcc and trace it
cargo xtask oracles rerelease <dir> # also compile the six rerelease codebases with FTEQCC
cargo xtask oracles json <trace>    # print a binary trace as JSON Lines (TRACE-6)
```

It needs `curl` and the system C compiler, which xtask finds with the `cc` crate: Xcode's
command line tools on macOS, `cc` (GCC or Clang) on Linux, Visual Studio's C compiler on Windows
(found without a developer prompt). `CC` overrides the choice. A stamp of every input
(`sources.toml`, this directory, the compiler and its flags) lets an unchanged build skip the
compile; CI caches `target/oracles/src` and `target/oracles/bin` on that basis.

Every file is compiled as [`vm.md`](../docs/spec/vm.md) "Reference build" requires:
`-fno-strict-aliasing` (VM-5.1, VM-10.2) and `-ffp-contract=off` (VM-5.2), at `-O2`, as C99 with
GNU extensions. `-fsigned-char` makes `char` signed on every host, as on x86, which BUILTIN-10.2
and id's `COM_Parse` assume. MSVC's `char` is signed, it does not optimise on strict aliasing,
and under `/fp:precise` it does not contract. Our files are compiled with every warning an error;
id's and FTEQCC's with warnings off.

The VM-9.2 vectors convert out-of-range floats to integers, which only x86 does as the spec
fixes; on another host (macOS on Apple silicon) their failures are reported as expected
divergences (DIFF-10.1). CI runs the oracle on x86-64 Linux and Windows, where they must pass.

## The VM oracle

```text
vm-oracle [--console] scenario <scenario> <trace>
vm-oracle [--console] vector <progs.dat> <init> <trace>
```

`scenario` runs a scenario file of DIFF-2 and writes its trace. `vector` runs one program of
[`docs/spec/vectors/vm/`](../docs/spec/vectors/vm/README.md) in the vectors' environment (three
edicts in use out of `LIMIT_MAX_EDICTS`, the stub builtins), with initial values from an init
file that xtask writes:

```text
edicts 3
maxclients <n>                # optional: client slots with no player, 0 to 16
seed <n>                      # optional: the random state of DIFF-6.2, 1 when absent
loading                       # optional: the server is loading
builtins engine               # optional: the scenario table of id's builtins, not the stubs
entry 1
global <slot> bits <hex> | entity <n> | pointer <n> <field>
field <edict> <field> bits <hex> | entity <n> | pointer <n> <field>
host clock <seconds> | run <function> | think <edict> <seconds> | push <edict> <seconds>
host physics <seconds> <count> | frame <seconds> <count> | edict <n> <slot>
```

Every number is the one its line takes, or the file is refused: an integer is an optional `-`
and decimal digits (DIFF-2.7), in range (`edicts` 1 to 600, `seed` 0 to 4294967295, a slot,
field or edict within the progs and the edicts in use, a count at least 1, an entity or
pointer whose value fits in an `int`); `<hex>` is one to eight hexadecimal digits; `<seconds>`
is a number as DIFF-2.8 writes it. A NUL byte, a line of 512 bytes or more, or a line of more
than eight words is refused too.

Entity and pointer values are resolved by the oracle, since they depend on its edict layout.
Without `host` lines the oracle runs the entry function once; with them it does what they say,
in order, as the vectors' README describes: set the clock, run a function, run id's
`SV_RunThink` or `SV_Physics_Pusher` on one edict, run physics or server frames as scenario mode
does, or write the entity value of id's `EDICT_NUM(n)` to a global. An error ends the actions. At
the end it prints the call depth and the local stack in use (`depth=0 localstack=2`), which the
vectors' `after:` lines check, and on a second line the bytes of the unreliable datagram in hex
(`datagram=40ff00c0`), which their `datagram:` lines check. `--console` copies the console to
standard error.

The exit status is 0 when the run was traced, QuakeC errors included (they are error records);
2 when the command line, scenario or progs is refused, before any trace is written; 3 when a file
cannot be written; 4 when id's code crashed on undefined behaviour, after writing the records so
far (DIFF-10.1).

### Scenario tests

The scenario tests in [`xtask/src/oracles/scenarios/`](../xtask/src/oracles/scenarios.rs) hold
the oracle's own C to the specs it implements. Each builds a small progs (with `qc-progs`) and
the scenario, map or init file around it, runs the VM oracle, and checks what
[`differential.md`](../docs/spec/differential.md) and [`trace.md`](../docs/spec/trace.md) say
the run does: the exit status, and records and values of the trace, which `qc-trace`'s strict
decoder must read and encode back to the same bytes. Each cites the statements it pins
(`// spec DIFF-5.6: ...`). They cover every refusal of DIFF-2.9 and of the progs (DIFF-3.1),
every exit status above, the setup of the map, clients and frames, every mock builtin of
DIFF-6 and DIFF-7, the errors and shutdown of DIFF-8, and the records and binary form of the
trace. `cargo xtask oracles` runs them after the vectors and probes, so CI runs them on Linux,
macOS and Windows; the cases that write a trace to `/dev/full` run on Linux only.

xtask's own tests replay what the oracle gave, without building it:
[`xtask/fixtures/oracles/`](../xtask/fixtures/oracles/record.py) records each vector's trace
and each scenario test's exit status, output and traces, except the few traces over 8 KiB, and
`cargo test -p xtask` checks every vector and case against them. After changing a vector or a
case, run `cargo xtask oracles`, then `python3 xtask/fixtures/oracles/record.py`.

### How the VM is observed

`pr_exec.c` is compiled byte for byte as fetched, and the build defines `QS_PR_EXEC`, under which
[`vm/quakedef.h`](vm/quakedef.h) redirects three of its identifiers and nothing else:

- `pr_trace`, the statement trace flag, becomes a call to the oracle's hook. `PR_ExecuteProgram`
  tests the flag after each statement becomes current and before it executes, so the hook sees
  every statement, with `pr_xfunction` and `pr_xstatement` set; it reads as false, so id's
  statement printing never runs (the flag changes nothing the trace records, DIFF-6.7). The
  hook writes each statement's step record when the next one becomes current, when the run
  returns, or before a runaway loop's error record (TRACE-4.2, TRACE-4.7).
- `pr_stack`, the call stack, becomes storage the oracle owns with one spare frame. On a stack
  overflow `PR_StackTrace` writes the frame one past the end; in id's 32-bit build that lands
  in a local stack slot nothing reads again, and here it would land on whatever the linker
  placed next.
- `strcmp` returns the difference of the first differing bytes, read as unsigned, which is
  what glibc and macOS return and what VM-7.2 fixes for `NE_S`. C fixes only the sign, and the
  Windows C runtime returns -1 and 1.

Calls into QuakeC from the host and from builtins go through a wrapper that writes the run and
exit records (TRACE-4.1, TRACE-4.5). id's `Host_Error` and `Sys_Error` are the oracle's: they
write the error record (TRACE-4.6 to TRACE-4.8, DIFF-8.1, DIFF-8.2) and return to the host,
which shuts the server down as DIFF-8.3 says. `PR_RunError` is id's; its message is the last
console line it prints before calling `Host_Error ("Program error")`.

### Argument checks

id's builtins read entity, string and field values without checking them. The specs fix what a
bad one does, and the oracle makes the same checks as `qc-builtins`, with the messages of
DIFF-6.6:

- An entity value must name an edict (EDICT-1.9): a whole, non-negative number of edicts below
  `LIMIT_MAX_EDICTS`, in use or not; any other is `invalid entity` (BUILTIN-2.7).
- A string value must be inside the string table or exactly the value of an engine string
  (BUILTIN-2.8); any other is `invalid string` (BUILTIN-2.5). A field index outside the
  progs's fields is `invalid field` (BUILTIN-8.3).
- Each check is made where id's code reads the value (BUILTIN-2.9): `quakedef.h` replaces
  `G_EDICT`, `PROG_TO_EDICT`, `G_STRING` and `E_STRING` (and so `G_EDICTNUM`) with checked forms
  in every file but `pr_exec.c`, and in the file of id's `pr_cmds.c` functions, which the build
  marks with `QS_EXTRACTED_PR_CMDS`, it checks the `model` text `PF_makestatic` passes to
  `SV_ModelIndex`. A builtin's earlier writes stand, and `find` checks the field of each edict
  it examines and no other (BUILTIN-8.8).
- `WriteString` and `WriteEntity` are ours: id's pass `WriteDest()` and the value as arguments
  of one call, whose order C leaves to the compiler, and BUILTIN-2.10 reads the destination
  first.
- `vtos` prints a NaN or an infinity component as `ftos` does (BUILTIN-7.7).

The vectors in [`builtins.txt`](../docs/spec/vectors/vm/builtins.txt) run id's builtins
(`builtins: engine`) and pin each of these; `cargo xtask oracles` runs them with the others.

## The engine oracle

```text
engine-oracle [--console] <script> <trace> [<engine word>...]
cargo xtask oracles engine <script> <trace> [--expect <jsonl>] [--record <jsonl>] [-- <engine word>...]
```

id's server as id's dedicated server runs it, from the `quake-engine` files whole: `sv_main.c`,
`sv_phys.c`, `sv_move.c`, `sv_user.c`, `world.c`, `model.c`, `pr_edict.c`, `pr_exec.c`,
`pr_cmds.c`, `common.c`, `cvar.c`, `cmd.c`, `zone.c`, `mathlib.c`, `crc.c` and `host_cmd.c`,
with the functions of `host.c` and `view.c` the server calls copied unchanged
(`[[extract]]` with `oracle = "engine"`). [`engine/engine.c`](engine/engine.c) is the host,
ours: `Host_Init` for a dedicated server with the slots id's `Host_FindMaxClients` gives
(`-listen [n]`, one without it, copied unchanged), quake.rc's `stuffcmds` before the map so a
`+<command>` word runs, `Host_ServerFrame` as the build without `FPS_20` has it, the console,
files and a clock that only the frames move. The network is the script's local clients, one by
default: each connects in the first frame (`NET_CheckNewConnections`), sends `prespawn`,
`spawn` and `begin` as id's client does, and from then on a `clc_move` each frame, written with
id's `MSG_Write*` as `CL_SendMove` writes it, so id's `SV_ReadClientMove` reads the angles, the
moves, the buttons and the impulse. What the server sends back is not read: the
trace is of the server's state. The client's, renderer's and menu's functions the server names
are empty, and [`engine/extracted.h`](engine/extracted.h) declares what the copied functions
read at their files' scope.

The hunk is one static block of 64 MiB, so the progs' strings, the strings `ED_NewString` makes
and id's static string buffers are all within 32 bits of `pr_strings` on a 64-bit host. id's
filesystem builds paths in buffers of `MAX_OSPATH` (128) bytes without a check, so a `-basedir`
of more than 56 bytes is refused rather than overrun.

The script, one command a line, `#` a comment:

```text
engine <word>        # a word of the engine's command line, after those given after <trace>
map <name>           # the map to start (Host_Map_f)
frametime <seconds>  # each server frame's host_frametime, 1/72 by default
players <n>          # the local clients, 1 to 16, each connecting in the first frame; 1 by default
move [#<k>] <pitch> <yaw> <roll> <forward> <side> <up> <buttons> <impulse>
cmd [#<k>] <text>    # a console command client k sends (clc_stringcmd), in the next frame
console <text>       # a line typed at the server's console (Cbuf_AddText), run in the next frame
frames <n>           # run n server frames with the current move; the impulse goes once
```

`engine`, `map`, `frametime` and `players` come before the frames. `#<k>` names local client k,
from 1, on a `move` or `cmd` line; without it the line is the first client's. Client k after the
first sends the name `player<k>` (DIFF-16.7). A script with more players than the server's slots
is refused (exit status 2) rather than read past `svs.clients`. The trace is the header, then for each
frame a frame record holding what the frame changed, after frame 0, the state the map loaded to
(TRACE-4.12), with a string record before it for each
engine string that is new or whose text changed (TRACE-4.10). A QuakeC run error ends the trace
with an error record, exit status 0; a refused script or command line is exit status 2, an I/O
failure 3, and id's `Sys_Error` 4.

`cargo xtask oracles engine` builds the oracles, runs the script twice and checks that the two
traces are the same bytes and that `qc-trace` reads them as an engine trace (frame records
numbered from 1, string records, and an error record last). Engine string values are offsets
into the oracle's memory, so they differ from one build to another: `--expect` compares the
trace's canonical form, each engine string value numbered by when its first string record comes
(from `0xffff0000`), with a canonical trace recorded with `--record`. String records are written
only for slots the progs declares as strings, so an engine string left in an untyped slot (the
return value, a parameter, a temporary) keeps its raw offset; a route that leaves one there
differs between builds, and the check fails on it rather than passing. id's calls to `rand` go to
the VM oracle's generator (DIFF-6.2, `engine/rand.h`), so the random numbers are the same on every
OS, and each frame runs `_Host_Frame`'s steps for a local server: `rand`, the time, the console,
the client's move, `Host_ServerFrame` and `host_time`. [`engine/routes/start.route`](engine/routes/start.route)
walks, turns, jumps, fires and changes weapon through LibreQuake's start map, and
`start.expected.jsonl` beside it is its recording; CI's Test Assets jobs play it on Linux, macOS
and Windows against that recording (`docs/ci.md`). [`engine/routes/coop.route`](engine/routes/coop.route)
plays two players in coop on the start map and [`deathmatch.route`](engine/routes/deathmatch.route)
four in deathmatch on LibreQuake's `lqdm11`, which the `librequake-deathmatch` asset puts beside
the lite paks; `sim-diff` plays both in the same jobs.

`cargo xtask sim-diff <route> [--map <name>]... [-- <engine word>...]` plays a route through
the engine oracle and through `qs-sim` and compares the two states after the map loads and
after every frame: every named global and every named field of every edict, each read by its
type, so entities compare as edict numbers and strings as their text (DIFF-16). The first
frame that differs fails the run with up to 12 of its differences, each with its edict and
classname. `--map` plays the route on other maps; CI plays the start route on LibreQuake's start
map, the nightly Differential run on every LibreQuake map, and id1's maps are played by hand
from an install, for example `-- -basedir /path/to/quake`.

## The QuakeWorld server oracle

```text
qwsv-oracle [--console] <script> <trace> <signon> [<engine word>...]
cargo xtask oracles engine --game quakeworld <script> <trace> [--expect <jsonl>] [--record <jsonl>] [-- -basedir <dir> ...]
```

id's QuakeWorld server, qwsv, compiled whole from the `quake-engine` files with `SERVERONLY`
defined, as id's makefile builds it: `QW/server`'s `pr_cmds.c`, `pr_edict.c`, `pr_exec.c`,
`sv_init.c`, `sv_main.c`, `sv_ents.c`, `sv_send.c`, `sv_move.c`, `sv_phys.c`, `sv_user.c`,
`sv_ccmds.c`, `sv_nchan.c`, `world.c` and `model.c`, and the `QW/client` files it shares:
`cmd.c`, `common.c`, `crc.c`, `cvar.c`, `mathlib.c`, `md4.c`, `zone.c`, `pmove.c`, `pmovetst.c`
and `net_chan.c` (L-93). id's files need `-fcommon`, since their headers define globals in every
file that includes them, and `md4.c` is compiled with `__alpha__` defined: its `UINT4`, "a four
byte word", is `unsigned long int` except on the Alpha, id's one 64-bit platform, so on a host
whose `long` has eight bytes the other branch computes a different MD4 and with it a different
map checksum, which the client sends with `prespawn`. [`qwsv/qwsv.c`](qwsv/qwsv.c) is the host, ours, in place of
`sys_unix.c` and `net_udp.c`: `SV_Init` with `+map <map>` after the command line, `SV_Frame`
each frame with a clock that only the frames move, the console, and the network as the script's
local clients, whose packets go to inboxes in memory rather than a socket.

Each local client is the client's side of id's protocol, as `QW/client`'s `cl_main.c`,
`cl_parse.c`, `cl_input.c` and `skin.c` speak it, on id's own `Netchan_*`: `getchallenge`,
`connect` with the userinfo `name`, `topcolor`, `bottomcolor`, `rate`, `msg` and `noaim`, then
`new`, the sound and model lists page by page, `setinfo pmodel` and `emodel` with the checksums
of the server's player and eyes models, `prespawn` with the map's checksum, `spawn`, and
`begin` once the server's `skins` command comes. From then on it sends a `clc_move` each frame as
`CL_SendCmd` writes it: the last three moves, each a delta from the one before, and the
sequence's CRC. Each client runs a frame with each server frame, as one whose `cl_maxfps` is the
server's frame rate, so a `frametime` outside 1/72 to 1/30 is a cadence id's client, which keeps
to 30 to 72 frames a second, does not run at. A reliable message without the reply a client
waits for, what the server sends every client or the answer to a `cmd`, is passed over. Client 1 is named `player` and client k after it `player<k>`. The trace is the
server's state, as the engine oracle's is, and `<signon>` gets one line for each command a
client's packet carried to the server, `<frame> <client> <command>` (`connect` for the
connection), so that a simulation that has no network can be given the same commands in the
same frames.

[`qwsv/compat.h`](qwsv/compat.h), included before each of id's files, sends `rand` to the VM
oracle's generator (DIFF-6.2), `memcpy` to a forward copy, since `Cbuf_Execute` copies
overlapping ranges with it, and `strcmp` to the byte difference VM-7.2 fixes for `NE_S`, which
`QW/server/pr_exec.c` stores and C leaves to the library (glibc on arm64 and macOS return
different numbers for the same strings).

The script is the engine oracle's, with up to the server's `maxclients` players (8 unless an
`engine` line sets it, at most 32): `engine`, `map`, `frametime` and `players` before the frames,
then `move`, `cmd`, `console` and `frames`, `#<k>` naming a client. A map the server cannot load,
which id's `SV_Init` would replace with `start`, a `cmd` before the client has connected, and more
`cmd` text before a frame than the reliable message holds are refused. Exit statuses are the
engine oracle's.

id's server reads `id1` and then `qw` from its base folder, in buffers of `MAX_OSPATH` bytes, so
a long `-basedir` is refused, and `cargo xtask oracles engine --game quakeworld` runs it in a
folder under `target/oracles/work`, one for each base folder, whose `id1` links to the one under
the `-basedir` it is given and whose `qw` links to id's QuakeWorld QuakeC in the asset cache,
which holds id's compiled `qwprogs.dat` (`cargo xtask corpus fetch quakeworld`), with `-basedir
.`. It checks the two runs' signon schedules agree too, and `--expect` and `--record` read and
write the schedule beside the canonical trace, with the extension `signon`.
[`qwsv/routes/start.route`](qwsv/routes/start.route) signs on and then plays the engine oracle's
start route through LibreQuake's start map; `start.expected.jsonl` and `start.expected.signon`
beside it are its recording, and CI's Test Assets jobs play it on Linux, macOS and Windows
against them (`docs/ci.md`). `cargo xtask sim-diff --game quakeworld` plays the same route
through qwsv and `qs-sim`, their clients sending each command in the frame qwsv's sent it
(QW-8.5) and each move with it (QW-11), over a modelled netchan whose packets and rate choke
match qwsv's (QW-12, QW-13).

## The Hexen II server oracle

```text
hexen2-oracle [--console] <script> <trace> [<engine word>...]
cargo xtask oracles engine --game hexen2 <script> <trace> [--expect <jsonl>] [--record <jsonl>] -- -basedir <dir> [...]
cargo xtask sim-diff --game hexen2 <route> -- -basedir <dir>
```

uHexen2's server (`sezero/uhexen2`, the `uhexen2` upstream in [`sources.toml`](sources.toml)),
compiled whole as its dedicated server h2ded is built, with `SERVERONLY` defined, but for the
places listed below where the listen game plays differently:
`engine/hexen2`'s `sv_main.c`, `sv_effect.c`, `sv_move.c`, `sv_phys.c`, `sv_user.c`, `world.c`
and `server/host_cmd.c`, `engine/h2shared`'s `pr_cmds.c`, `pr_edict.c`, `pr_exec.c`,
`sv_model.c`, `common.c`, `quakefs.c`, `cmd.c`, `cvar.c`, `zone.c` and the rest of
`HEXEN2_FILES` in `xtask/src/oracles.rs`, and `common`'s string and CRC files (L-91).
[`hexen2/hexen2.c`](hexen2/hexen2.c) is the host, ours, in place of `sys_unix.c`, `host.c` and the
network: the memory, a clock that only the frames move, the console, the command line, and the
script's local clients. What `server/host.c` does that the server relies on (`SV_DropClient`,
`Host_ShutdownServer`, `Host_ClearMemory`, the level-state file functions and the client
printing) is copied unchanged from the pinned commit by the `[[extract]]` entry for `hexen2`.

The host plays the listen game, not h2ded: `Host_FindMaxClients`' slots (1, or `-listen [n]`),
`SV_SpawnServer`'s two settle frames, then each frame `_Host_Frame`'s `rand ()`, the time, the
console, the clients' messages and `Host_ServerFrame`. Each local client answers its signon as
Hexen II's `CL_SignonReply` does: `prespawn` in frame 2; its name, `playerclass <n>` of
`+_cl_playerclass` (1 without it), its colour and `spawn` in frame 3; `begin` in frame 4; then the
route's moves (DIFF-16.9). uHexen2's `SV_SpawnServer` reads alias and sprite models only for the
client; the host loads each precached model's bounds the way the listen game's `Mod_ForName`
does, so `setmodel` sizes an entity as the game does (H2-10.5).

h2ded plays differently from the listen game in four more places. The oracle takes the listen
game's side in each:

- `pr_edict.c` is compiled without `SERVERONLY`. Only then are a single player's entities left out
  by class (H2-13.8), and the progs given `cl_playerclass` (H2-13.19).
- `lightstylevalue` answers with the client's animated light, from `R_AnimateLight` of `r_light.c`.
- `Mod_PointInLeaf` is `model.c`'s. A point on a plane is behind it there, and in front of it in
  h2ded's `sv_model.c` (BSP-21.1).
- `playerclass` is `Host_Class_f` of the listen game's `host_cmd.c`. At the console it sets
  `_cl_playerclass` and is forwarded to the server (H2-13.18). h2ded's does nothing there.

`sim-diff` compares one level. A route that walks through an exit fails at the frame that loads the
next level: `demo1.route` on `meso1` does so at frame 274.

[`hexen2/compat.h`](hexen2/compat.h), included before each of uHexen2's files, sends `rand` to
the VM oracle's generator (DIFF-6.2) and makes `RAND_MAX` that generator's 0x7fff: uHexen2 scales
each draw by the C library's `RAND_MAX`, 0x7fff on the Windows Raven built the game on and
0x7fffffff on macOS and Linux (H2-3.7).

The oracle runs in a directory `cargo xtask` makes under `target/oracles/work`, whose `data1`
holds copies of the install's files, since uHexen2's filesystem writes a level's `.gip` state
into the game folder; the install named by `-basedir` is only read. The trace is the server's
state, as the engine oracle's is. `oracles/hexen2/routes/demo1.route` plays `demo1`; `sim-diff`
on it compares each frame with `qs-sim`.

uHexen2's own HexenC, `gamecode/hc/h2` at the pinned commit, is the check that our compiler
builds Hexen II's game: `cargo xtask codegen-corpus --option -Thexen2 <gamecode/hc/h2>` compiles
it, and with that `progs.dat` loose in a copy of the install's `data1` (which uHexen2 reads before
its paks), `cargo xtask oracles engine --game hexen2` on `demo1.route` and `sim-diff` on the same
copy run the route. On 2026-12-10 every float field of every entity agreed on all 540 frames
with the run of the shipped 1.11 `PROGS.DAT` and with that of uHexen2's own `hcc` build of the
same source, compared field by field from each run's `--record`, and `sim-diff` reported all 540
frames the same in uHexen2 and `qs-sim`.

## The Hexen II view oracle

```text
hexen2-view-oracle <script> <audio> [<engine word>...]
cargo xtask view-diff --game hexen2 [--map <name>]... -- -basedir <dir> [-portals]
```

uHexen2's whole engine (L-124): the software build of its `h2` target, `SOFTOBJS` and
`COMMONOBJS` of `engine/hexen2/Makefile`, with the null CD, music and MIDI drivers, compiled
unchanged with uHexen2's own headers; `HEXEN2_VIEW_FILES` in `xtask/src/oracles.rs` lists the 83
files. [`hexen2/view_host.c`](hexen2/view_host.c) plays what `sys_unix.c`, `vid_sdl.c`,
`in_sdl.c`, `net_bsd.c` and `snd_sys.c` do: a 320 by 240 frame buffer written out as a PPM
through the palette last set, no input, the loopback network alone, and a 16-bit stereo sound
card at 11025 Hz whose buffer is copied out as it plays, as [`engine/view_host.c`](engine/view_host.c)
does for id's engine. It reads the view script of VIEWDIFF-1. The clock moves 1/72 of a second a
frame and a millisecond each time it is read inside one, since `NET_Connect`'s search for local
servers waits 1.5 seconds on it (VIEWDIFF-7.1).

`compat.h` sends `rand` to the VM oracle's generator as for the server oracle; the client's files
that call it (`HEXEN2_VIEW_CLIENT_FILES`) draw from a generator of their own, so the server's
draws are the server oracle's (VIEWDIFF-2.3). `cargo xtask view-diff --game hexen2` runs it in
the map's folder under `target/view-diff` with `-basedir` the copy of `data1` the server oracle
reads under `target/oracles/work`, so nothing it writes reaches the install.

## The FTE oracle

```text
fte-oracle [--console] <progs.dat> <values> <trace>
cargo xtask oracles fte [--record] [--programs <n>] [--seed <n>]
```

FTEQW's own virtual machine: the files of `engine/qclib/` that `FTE_FILES` in
`xtask/src/oracles.rs` lists, compiled unchanged. The compiler's files are among them because the
virtual machine calls them. `NO_ZLIB` leaves out compressed files. `StateOp`, `CStateOp`,
`CWStateOp` and `ThinkTimeOp` are copied unchanged from `engine/server/pr_cmds.c` by the
`[[extract]]` entry for `fte`. It is not built on Windows.

| File | What it does |
| --- | --- |
| [`fte/fte.c`](fte/fte.c) | The host: loads a program, sets the values it starts with, and runs one function |
| [`fte/execloop16d.h`](fte/execloop16d.h), [`fte/execloop32d.h`](fte/execloop32d.h), [`fte/execloop32.h`](fte/execloop32.h) | The files `pr_exec.c` includes under `SEPARATEINCLUDES`. They call the host before each statement and then include FTE's `execloop.h` |
| [`fte/compat.h`](fte/compat.h) | Included before each of FTE's files: `rand` is the VM oracle's generator |
| [`fte/quakedef.h`](fte/quakedef.h) | What the four functions of `pr_cmds.c` read |
| [`fte/oracle.h`](fte/oracle.h) | The names the trace writer uses |

`cargo xtask oracles fte` runs the `fte-differential` program of `crates/qs-differential`. It
compares what each statement changed in FTEQW's machine and in ours, on two kinds of program:

- the vectors of [`docs/spec/vectors/fte-vm/`](../docs/spec/vectors/fte-vm/README.md);
- random programs, some of which use pointers and indexes that are wrong. FTE itself crashes on a
  few of those, and they are left out.

`cargo xtask differential` runs it too.

## The FTE server

```text
cargo xtask oracles fte-server [--record] [--only <name>]
```

FTEQW's own dedicated server: the C files that `FILES` in `xtask/src/oracles/fte_server.rs` lists,
compiled unchanged with `SERVERONLY`, as its Makefile builds it. `NO_ZLIB` and `NO_GNUTLS` leave out
what needs a library. We add no file of our own to it. It is not built on Windows.

The command runs the `fte-server-differential` program of `crates/qs-differential`. For each program
of [`docs/spec/vectors/fte-server/`](../docs/spec/vectors/fte-server/README.md), it does these steps
in order:

1. It compiles the program and the map with our compilers.
2. It runs both in FTE's server, in a folder under `target/oracles/work/fte-server`. That server
   opens no connection: `net_enabled` is 0 and `sv_public` is -1.
3. It compares what FTE's server printed with the recording, or writes the recording with `--record`.
4. It runs both in our server, played as FTE, and compares what that printed with FTE's.

`cargo xtask differential` runs it too.

## FTEQCC and the rerelease

FTEQCC is built from the files of the `qcc` target of `engine/qclib/Makefile` (`QCC_OBJS`,
`COMMON_OBJS` and `TUI_OBJS`), with `NO_ZLIB` defined so it needs no library beyond the C
runtime; without zlib it cannot read or write compressed archives, which compiling a
`progs.src` never needs. On Windows the build also defines `strcasecmp` as `_stricmp`, the
Windows C runtime's name for the POSIX function `qcc_pr_comp.c` calls. Its `engine/qclib/LICENSE` is the GPL version 2 text and its files
carry no "or later" grant, so it is only ever run as a separate program, never linked with
anything of ours.

`cargo xtask oracles rerelease <dir>` compiles the six codebases of id's
`quake-rerelease-qc` (corpus ids `rerelease`, `rerelease-hipnotic`, `rerelease-rogue`,
`rerelease-mg1`, `rerelease-ctf` and `rerelease-mg3`), each a directory of `<dir>` as
`cargo xtask corpus fetch <id>` writes it. Each is copied to
`target/oracles/work/rerelease/<id>/src` and compiled there with

```text
fteqcc -Tid -flno -o ../progs.dat
```

- `-Tid` selects FTEQCC's `QCF_STANDARD` target: version 6 progs, where FTEQCC refuses every
  opcode from `OP_MULSTORE_F` on (`qcc_pr_comp.c`, `QCC_OPCodeValidForTarget`), so only id's
  opcodes 0 to 65 can be written. All six compile under it, so P1-02 and P1-10 need not cover
  any extra opcode. The check also reads every statement and fails on any opcode above 65.
- `-flno` writes `progs.lno` beside `progs.dat` ([`lno.md`](../docs/spec/lno.md) LNO-1.1,
  LNO-1.4). With no `-O` option FTEQCC already writes it, since the `filenames` optimisation
  that suppresses it is off; the flag keeps it written should that default change. These are
  the FTEQCC `.lno` files the `qc-lno` corpus (P1-28) reads.
- `-o ../progs.dat` overrides the output each `progs.src` names (`../qsrc/ctf/progs.dat`,
  `progs.dat`, `#output "../progs.dat"`), so every codebase writes to the same place.
- `rerelease-mg3` alone adds `-Fautoproto`: it uses functions and constants before declaring
  them (`ai.qc` uses `CORPSE_FLAG_A` from `monsters/mg3_hknight_infected.qc`), which FTEQCC
  accepts only when it collects prototypes first. The flag changes the order of definitions in
  the output, so the other codebases are compiled without it.

`progs.dat` and `progs.lno` are copied to `target/oracles/rerelease/<id>/`, the oracle
artifacts later differential tests read. The check requires each progs.dat to load with
`qc-progs` as version 6 with vanilla opcodes only, each `.lno` to have LNO-2's header with the
progs's four counts and exactly one line per statement (LNO-3.1, LNO-3.3), and both to have the
SHA-256 recorded in `xtask/src/oracles/rerelease.rs`. The progs.dat's digest is taken with the
bytes between the header and the first table zeroed, because FTEQCC writes its copyright text
there (`qccmain.c`, `QCC_WriteData`) and, unless the source sets `#copyright`, that text holds the
date of the compile and of the FTEQCC build. When the artifacts already have the recorded
digests, as after a CI cache hit, they are checked without compiling again. CI runs this in the
Linux `Test Assets` job and caches `target/oracles/rerelease` on `oracles/`, the xtask oracle
code and `corpus/manifest.toml`.

### The builtin differential

[`xtask/src/oracles/builtins.rs`](../xtask/src/oracles/builtins.rs) compiles every builtin
initialiser of a cross product (`#` and `:`; every number, string and name form; engine names;
each function declarator; every pairing of two initialisers of one function) with FTEQCC under
the FTEQCC profile and with id's qcc under the vanilla profile, each as a one-file
`progs.src` in `target/oracles/work/builtins`, and compares what each compiler did (the
builtin number and engine name it wrote, a redeclaration error, another error) with what the
profile reads ([`dialect-fteqcc-rerelease.md`](../docs/spec/dialect-fteqcc-rerelease.md)
FTE-23.12). The oracles' outcomes are recorded in
[`xtask/fixtures/oracles/builtin-outcomes.json`](../xtask/fixtures/oracles/builtin-outcomes.json):
`cargo xtask oracles` fails when an oracle gives another outcome than the recording, and
`cargo test -p xtask` checks the profiles against the recording on every host without the
oracles. After changing the cross product, run `cargo xtask oracles builtins --record`.

## The map tool oracles

id's map tools and ericw-tools, for the map compiler differential (P6-03, P6-07, MAP-11).
`cargo xtask oracles maps` builds them and compiles [`maps/room.map`](maps/room.map), a sealed
room with a player start, a light and a door and no WAD, with each set in turn (qbsp, then vis,
then light), checking that every tool succeeds and leaves a BSP29 file. They are built only
there, never by `cargo xtask oracles` or `cargo build`, and run in CI only in the nightly
Differential workflow's "Map tool oracles" job; Linux and macOS only.

| Oracle | What it is | Binaries |
| --- | --- | --- |
| id's map tools | `qutils/QBSP`, `qutils/VIS` and `qutils/LIGHT` of Quake-Tools with `qutils/COMMON`'s `cmdlib.c`, `mathlib.c` and `bspfile.c`, built unchanged with the system C compiler and the flags above; `vec_t` is `float`, as id built them | `target/oracles/bin/qbsp`, `vis`, `light` |
| ericw-tools | ericwa/ericw-tools at the commit [`map.md`](../docs/spec/map.md) cites, with the `fmt`, `jsoncpp`, `nanobench` and `pareto` submodules at the commits it records, built with CMake (tests, documentation and the light preview off) | `target/oracles/bin/ericw-qbsp`, `ericw-vis`, `ericw-light` |

[`maps.toml`](maps.toml) pins every input: qutils' files by commit and SHA-256 as `sources.toml`
pins id's, and ericw-tools and each submodule as a GitHub archive of the commit by the SHA-256
of the files inside it (`tree`), which holds if GitHub regenerates the archive's bytes; a member
outside the archive's directory is refused. `qutils/` is read and run, never ported, until the license review rules on it
([`docs/porting.md`](../docs/porting.md#upstreams), P4-22). Its files are named in upper case and
include each other in lower case, so the build copies them to lower-case names under
`target/oracles/build/maps/` first; [`maps/compat.h`](maps/compat.h) is included before each, as
`qcc/compat.h` is for qcc. ericw-tools needs CMake, a C++20 compiler, TBB and Embree 4: Homebrew's
`cmake`, `tbb` and `embree` on macOS, and `cmake`, `libtbb-dev` and `libembree-dev` on Ubuntu,
which the CI job installs. A stamp of `maps.toml`, `maps/compat.h`, the C compiler and CMake's
version skips an unchanged build; after upgrading TBB or Embree, delete
`target/oracles/bin/maps-stamp`. Each run compiles the room in an emptied directory, so a tool
that writes nothing fails.

## The model tool oracle

id's modelgen, for the model maker's differential (L-47, [MDL-8](../docs/spec/mdl.md)).
`cargo xtask oracles models` builds `qutils/MODELGEN/MODELGEN.C` with `qutils/COMMON`'s
`cmdlib.c`, `mathlib.c`, `scriplib.c`, `trilib.c` and `lbmlib.c`, unchanged, as the map tools
are built and from the same pins ([`maps.toml`](maps.toml)), to `target/oracles/bin/modelgen`.
It then makes 1000 scripts (`--rounds` for another number), each from its number: a base of 2
to 19 triangles over a pool of points, one to three frame entries of the same triangles moved,
some of them groups, one or two skins, and for two in three an origin, a scale and an eye
position; now and then a triangle has no area. Each script's files are written as modelgen
reads them (Alias `.tri` triangle files, a 320 by 200 `PBM ` picture and the script) under
`target/oracles/models-work/quake/id1`, modelgen is run on them, and `qs-mdl`'s `Grab::build`
is given the same triangles. The two must write the same model, or both refuse the script.

Two kinds of byte modelgen writes are whatever its stack held, and are set to 0 in its file
before the two are compared: what follows the NUL of a frame's name, and the
`lightnormalindex` of a frame's and a group's bounds (MDL-7.3). It runs in CI in the nightly
Differential workflow's "Map tool oracles" job; Linux and macOS only.

## The GMQCC oracle

GMQCC, for the GMQCC dialect's code generation (L-90). `cargo xtask oracles gmqcc` fetches
graphitemaster/gmqcc at the commit [`docs/porting.md`](../docs/porting.md#upstreams) pins, as
GitHub's archive of the commit checked by the SHA-256 of the files inside it
([`gmqcc.toml`](gmqcc.toml), as `maps.toml` pins ericw-tools), and builds `gmqcc` (`GSRCS` of
its `Makefile`) and `qcvm` (`QSRCS`) unchanged with the system C++ compiler (`CXX`, else `c++`)
at `-std=c++14 -O2 -fno-exceptions -fno-rtti`: C++14, not the `Makefile`'s C++11, because
`exec.cpp` calls `std::vector<bool>::emplace_back`. They go to `target/oracles/bin/gmqcc` and
`qcvm`; a stamp of the pin, the flags and the compiler's version skips an unchanged build.
Linux and macOS only. Nothing of GMQCC is committed; its MIT notice is
[`crates/qc-codegen/LICENSE-gmqcc.txt`](../crates/qc-codegen/LICENSE-gmqcc.txt).

It then runs the GMQCC tests differential. Each template in the archive's `tests/` whose `T:` is
`-execute` names a program (`I:`), the compiler's arguments (`C:`) and `qcvm`'s (`E:`); as
GMQCC's `test.cpp` does, the program is compiled after `tests/defs.qh` unless `F: -no-defs`,
once by `gmqcc` and once by qc-codegen (the dialect `-std=` names, id's when none, and `C:` as
the command line), and both are run by `qcvm`. What each prints, and its exit status, must be
the same, unless [`gmqcc/divergences.toml`](gmqcc/divergences.toml) lists the test with the
spec statement that says why; a listed test that prints the same fails the run, so the list
only shrinks.

## Readiness

The oracles' C is the C tools layer's own code, and the readiness bar of
[`docs/testing.md`](../docs/testing.md) applies to it as to a crate:

- **Spec sections:** DIFF-1, DIFF-2, DIFF-3, DIFF-4, DIFF-5, DIFF-6, DIFF-7, DIFF-8, DIFF-10,
  TRACE-1, TRACE-2, TRACE-3, TRACE-4 and TRACE-5: the statements the VM oracle and its driver
  in `xtask/src/oracles/` implement. Comparing two traces and counting their statements is
  the differential runner's work, not the oracle's.
- **Lines and branches:** the VM oracle built with clang's source-based coverage
  (`QS_ORACLE_COVERAGE`), run on every vector, number vector and probe (`cargo xtask oracles`)
  and on the id 1.01 scenarios (`cargo xtask oracles id101`, from the corpus under
  `QS_TEST_ASSETS`), counting the files of this directory and not id's. It needs clang and the
  `llvm-profdata` and `llvm-cov` of the same LLVM (`CC`, `QS_ORACLE_LLVM_PROFDATA` and
  `QS_ORACLE_LLVM_COV` choose them; on macOS `xcrun` finds Xcode's). They are not
  `LLVM_PROFDATA` and `LLVM_COV`, which cargo-llvm-cov reads for the Rust crates measured in the
  same run.
- **Flakes:** `cargo xtask oracles`, 20 times on each OS after one build.
- **Mutation:** an exception. The bar's
  mutation tool, cargo-mutants (TEST-2), mutates Rust only. The C is held instead by tests
  whose expectations are written from the spec without it: every vector, scenario number,
  probe and scenario test states the trace or exit status the spec gives, so a fault in the C
  fails one of them. The Rust that drives the oracles is in `xtask`, which cargo-mutants
  measures.
- **Fuzzing:** every reader of a file has a target (Fuzzing, below); TEST-5's day of fuzzing is
  `cargo xtask oracles fuzz all --time 86400`, whose result the readiness review records.

## Fuzzing

[`vm/fuzz.c`](vm/fuzz.c) holds a libFuzzer target for each of the VM oracle's readers of a
file: `scenario` (the scenario file, DIFF-2), `init` (vector mode's init file, read against a
small progs) and `progs` (the progs loader of DIFF-3.1 and EDICT-3.5, with the header CRC checked
and without). `cargo xtask oracles fuzz <target | all> --time <seconds>` builds each, the whole
oracle compiled with the address and undefined-behaviour sanitizers (not the alignment check:
id's edicts sit at multiples of the edict size, which a 64-bit host does not align to 8) and
linked with libFuzzer, so it needs a clang that has libFuzzer (`CC`: Linux's clang with its
runtime package, or Homebrew's LLVM on macOS, whose own clang has none). Each target's corpus is
`target/oracles/fuzz/<target>/corpus`, seeded from the inputs the scenario tests and the VM
vectors write, and an input that fails is kept in `artifacts/`. The nightly `Fuzz` workflow runs
each for 10 minutes. The readers set their state back to its defaults before each file, which is
what lets one process read file after file.

A finding becomes a scenario test or probe that runs through the built oracle: the first runs
found a progs whose edict size overflowed an `int`, which EDICT-3.5 now refuses
(`progs-too-many-fields`).

The vectors' own parser, in `xtask`, has a cargo-fuzz target, `xtask-vectors`, in
[`fuzz/`](../fuzz), which `cargo xtask fuzz` runs with the others.
