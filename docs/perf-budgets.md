# Performance budgets

QuakeC Studio has to be fast like Zed (PRIN-5) and show a saved change in the running game in
about a second (ENG-13). This document turns those targets into budgets with numbers, names the
benchmark that measures each one, and lists the machines the numbers hold on. TEST-8 in
[`testing.md`](testing.md) makes them part of every layer's readiness bar.

## The budgets

`cargo xtask bench` reads the table between the `perf-budgets` markers, so keep its shape:

- one row per budget;
- the benchmark name in backticks;
- the budget as a number and a unit (`ns`, `us`, `ms` or `s`);
- the statistic as `median`, `p95` or `p99`;
- the status as `pending` or `active`.

<!-- perf-budgets -->
| Benchmark | Requirement | Budget | Statistic | Filled in by | Status |
| --- | --- | --- | --- | --- | --- |
| `open_project_and_type` | PRIN-5 | 1 s | p95 | [#714](https://github.com/quakecstudio/editor/issues/714) P2-166 | active |
| `keystroke` | PRIN-5 | 8.33 ms | p99 | [#714](https://github.com/quakecstudio/editor/issues/714) P2-166 | active |
| `keystroke_split_fold_wrap` | PRIN-5 | 8.33 ms | p99 | [#809](https://github.com/quakecstudio/editor/issues/809) P4-32 | active |
| `check_after_typing` | PRIN-5 | 8.33 ms | p99 | [#758](https://github.com/quakecstudio/editor/issues/758) P3-35 | active |
| `entities_outliner` | UI-3 | 8.33 ms | p99 | [#101](https://github.com/quakecstudio/editor/issues/101) P3-13 | active |
| `id1_recompile` | PRIN-5 | 200 ms | median | [#67](https://github.com/quakecstudio/editor/issues/67) P2-11 | active |
| `save_to_game` | ENG-13 | 1 s | p95 | [#100](https://github.com/quakecstudio/editor/issues/100) P3-12 | active |
| `frame_e1m1` | ENG-17 | 383 us | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `server_frame_e1m1` | ENG-17 | 1 ms | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `quakec_e1m1` | ENG-17 | 500 us | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `map_load_e1m1` | ENG-17 | 1 s | median | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `frame_mg1` | ENG-17 | 3.62 ms | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `server_frame_mg1` | ENG-17 | 1 ms | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `quakec_mg1` | ENG-17 | 500 us | p99 | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `map_load_mg1` | ENG-17 | 1 s | median | [#444](https://github.com/quakecstudio/editor/issues/444) P3-29 | active |
| `play_from_here_e1m1` | MAP-13 | 6 s | median | [#928](https://github.com/quakecstudio/editor/issues/928) P6-37 | active |
| `region_compile_e1m1` | MAP-15 | 1.2 s | median | [#178](https://github.com/quakecstudio/editor/issues/178) P7-03 | active |
| `full_compile_e1m1` | MAP-18 | 8 s | median | [#179](https://github.com/quakecstudio/editor/issues/179) P7-04 | active |
| `light_dirt_e1m1` | MAP-21 | 2 s | median | [#980](https://github.com/quakecstudio/editor/issues/980) L-23 | active |
| `light_bounce_e1m1` | MAP-21 | 9 s | median | [#980](https://github.com/quakecstudio/editor/issues/980) L-23 | active |
| `textured_view_e1m1` | MAP-17 | 50 ms | median | [#964](https://github.com/quakecstudio/editor/issues/964) P7-13 | active |
<!-- /perf-budgets -->

- **`open_project_and_type`:** open a 50,000-line QuakeC project in the editor and type the first
  character, from launch to that character on screen. At most 1 s at the 95th percentile. The
  benchmark runs the app headless, as its tests do, so it times everything but the renderer;
  the `editor_bench` example measures it in a window on each reference machine.
- **`keystroke`:** one keystroke in the code editor with semantic highlighting on, from the key
  event to the next presented frame. At most one frame at 120 Hz, 8.33 ms, at the 99th
  percentile, the same threshold as the UI framework spike ([#10](https://github.com/quakecstudio/editor/issues/10)).
- **`keystroke_split_fold_wrap`:** `keystroke` with the editor split right, every block of the
  file folded and soft wrap on (UI-16): the same budget, so folding, splitting and wrapping
  cost the editor no frame.
- **`check_after_typing`:** the one frame that sends the editor's text to the project once typing
  has paused for the editor's settle time (0.3 s), on the same 50,000-line project. The check itself
  runs on a thread of its own. The frame takes its problems, symbols and highlighting when they
  arrive. P3-35 (decided by Justin on 2026-11-09) did this after the check held 100 ms on the frame
  on no runner. So the frame's budget is one frame's: at most 8.33 ms at the 99th percentile, each
  sample one frame, as `keystroke`'s are. It was 100 ms at the 95th percentile while the check ran
  on the frame (P2-166, decided by Justin on 2026-11-04).
- **`entities_outliner`:** one frame of the Entities outliner over 2,000 live edicts (P3-13,
  "Stays responsive with 2,000 live edicts"), grouped by classname and filtered, a different
  filter each frame, laid out and painted headless. At most one frame at 120 Hz, 8.33 ms, at
  the 99th percentile, as `keystroke`: the outliner is drawn every frame while the game runs.
- **`id1_recompile`:** edit one function in id1-sized QuakeC and rebuild `progs.dat`
  incrementally. Median under 200 ms.
- **`save_to_game`:** save a QuakeC file in the editor until the change is visible in a **windowed**
  engine: compile, reload and the next rendered frame. p95 is at most 1.0 s **on each of macOS,
  Windows and Linux**. It is measured with real windowed engines, not only the headless preview host
  ([#93](https://github.com/quakecstudio/editor/issues/93)). The benchmark needs a display and an
  engine, so it is measured on the reference machines below; the CI runners have neither. With
  `QS_BENCH_GAME` naming a game root holding `id1`, `cargo xtask bench` builds the release preview
  host and the benchmark plays a copy of id 1.01's QuakeC on e1m1 in its window. Each iteration
  makes `id1_recompile`'s edit to `W_FireAxe`, or takes it back, saves, and times `preview.reload`
  (the build and the reload, BRIDGE-4.8) and a `screenshot`, which the host answers once it has
  drawn the next frame. Without `QS_BENCH_GAME` the benchmark is a placeholder and the row is judged
  as pending; on a reference machine it refuses to run without one. ref-mac, GOG install,
  2026-11-06: p95 77.04 ms.

- **The routes (`frame_*`, `server_frame_*`, `quakec_*`, `map_load_*`):** the preview host runs as
  players' engines do (ENG-17), on two routes: id1's e1m1 from `QS_BENCH_GAME`, and the rerelease's
  mg1 hub from `QS_BENCH_RERELEASE`, a game root holding `id1` and `mg1`. Each route stands at its
  start, so the server frames are the map's own with the player idle. The release host runs once per
  route with `--timerefresh <eye>`:
  - It loads the map (`map_load_*`).
  - It runs a second of server frames. Each is timed (`server_frame_*`), with the wall time inside
    QuakeC in it (`quakec_*`).
  - It draws id's `timerefresh` 16 times offscreen at 1280 by 800. That is `R_TimeRefresh_f`: 128
    frames turning through a circle, no server frame between them. Each pass is finished on the GPU
    and timed whole. Its mean frame is one sample (`frame_*`), as QuakeSpasm's `timerefresh` reports
    it.

  Offscreen nothing holds the CPU back to the GPU. So a frame's own submit time would leave the
  GPU's work out. Each measurement is one criterion sample, so the percentiles are the measurements'
  own, not averages. With a route's variable unset its benchmarks are placeholders and the rows are
  judged as pending; on a reference machine they refuse to run. The eyes: e1m1 `480 -352 110`, the
  hub `0 -1920 46`.
- **`play_from_here_e1m1`:** Play from here's compile of an id1-sized map (MAP-13, P6-12):
  LibreQuake's `lq-e1m1.map`, which `cargo xtask bench` fetches from the corpus and names in
  `QS_BENCH_MAP`. It goes through the extended qbsp and then the quick light, which leaves out dirt
  and bounce (LIGHT-8.8). The qbsp gets a WAD of blank textures of the map's names, which `cargo
  xtask bench` writes and names in `QS_BENCH_WAD`. The workbench compiles a map with its WADs in the
  same way. With none, the BSP has no sky and no surface lights to light. Median within 6 s, which
  leaves 4 s of P6-12's 10 s from click to playing for the preview host to start and load it.
- **`region_compile_e1m1`:** a region compile of one room of the same map (MAP-15, P7-03). The map
  is cut to the box 320 units across each way, 128 down and 256 up from its player start, and sealed
  with `skip` (MAP-16). It is then compiled and lit as `play_from_here_e1m1`. Median within 1.2 s, a
  fifth of `play_from_here_e1m1`'s budget: P7-03 asks a region compile of one room to be at least
  five times faster than the whole map's.
- **`full_compile_e1m1`:** a full compile of the same map (MAP-18, P7-04), as the background full
  compile runs it after Play from here (P7-02):
  - the extended qbsp;
  - full vis at level 2 from its `PRT2` portal file (VIS-7);
  - full light with extra sampling.

  Median within 8 s; 9.03 s on the reference Mac (Apple M5, 10 cores) on 2026-11-17, over the
  budget: the BSP takes 2.08 s, vis 1.03 s and light 5.5 s (LIGHT-14.9, LIGHT-20.7). ericw-tools'
  qbsp, vis and light with `-extra` take 2.25 s, 1.18 s and 10.3 s on the same machine and map, 13.7
  s in all. The budget was set while the extended dialect's light was id's and the benchmark
  compiled the map with no WAD; it is not raised: a port is to be at least as fast as what it ports
  (#979, #980).
- **`light_dirt_e1m1`:** the fast light of the same map with dirt and no bounce (LIGHT-19,
  L-23), on the BSP the extended qbsp gives. Median within 2 s; 1.14 s on ref-mac on
  2026-11-17.
- **`light_bounce_e1m1`:** the fast light of the same map with bounce and no dirt (LIGHT-20,
  L-23). Median within 9 s; 4.47 s on ref-mac on 2026-11-17.
- **`textured_view_e1m1`:** the map editor's textured view after an edit (P7-13): lq-e1m1's
  scene built again and every brush face laid out as the mesh the renderer draws, as each edit
  rebuilds it before the next frame. At most 50 ms at the median, a few frames, so an edit shows
  textured at once; 10.4 ms on ref-mac on 2026-11-15. The GPU upload and the frame are the
  renderer's, as for the map view.

## The memory budgets

A program that keeps more memory than it needs, or keeps a little more each time a person saves, is
slow in a way no time budget shows (TEST-13). `cargo xtask bench` reads the table between the
`memory-budgets` markers as it reads the one above, with two differences:

- The budget is a size: a number and `B`, `KiB` or `MiB`.
- The statistic is one of these:
  - `peak`: the most heap one operation holds at once.
  - `growth`: the heap a soak gains from its tenth round to its last. A soak repeats one operation.
    The rounds before the tenth fill caches that stay full.
  - `growth per round`: the same, divided by the rounds between. It is for an operation that is meant
    to keep something each time.

<!-- memory-budgets -->
| Benchmark | Requirement | Budget | Statistic | Filled in by | Status |
| --- | --- | --- | --- | --- | --- |
| `peak_open_project` | TEST-13 | 240 MiB | peak | [#1487](https://github.com/quakecstudio/editor/issues/1487) L-261 | active |
| `peak_loaded_e1m1` | TEST-13 | 80 MiB | peak | [#1487](https://github.com/quakecstudio/editor/issues/1487) L-261 | active |
| `peak_loaded_mg1` | TEST-13 | 500 MiB | peak | [#1487](https://github.com/quakecstudio/editor/issues/1487) L-261 | active |
| `peak_full_compile_e1m1` | TEST-13 | 1000 MiB | peak | [#1487](https://github.com/quakecstudio/editor/issues/1487) L-261 | active |
| `soak_reload` | TEST-13 | 32 KiB | growth | [#1488](https://github.com/quakecstudio/editor/issues/1488) L-262 | active |
| `soak_map_change` | TEST-13 | 16 KiB | growth | [#1488](https://github.com/quakecstudio/editor/issues/1488) L-262 | active |
| `soak_open_project` | TEST-13 | 0 B | growth | [#1489](https://github.com/quakecstudio/editor/issues/1489) L-263 | active |
| `soak_type_undo` | TEST-13 | 0 B | growth | [#1489](https://github.com/quakecstudio/editor/issues/1489) L-263 | active |
| `soak_language_server` | TEST-13 | 0 B | growth | [#1489](https://github.com/quakecstudio/editor/issues/1489) L-263 | active |
| `soak_agent_session` | TEST-13 | 5 KiB | growth per round | [#1489](https://github.com/quakecstudio/editor/issues/1489) L-263 | active |
| `soak_map_edit` | TEST-13 | 4 KiB | growth per round | [#1495](https://github.com/quakecstudio/editor/issues/1495) L-266 | active |
<!-- /memory-budgets -->

- **`peak_open_project`:** the 50,000-line project of `open_project_and_type` opened in the app with
  no window, a file of it shown, and the project checked.
- **`peak_loaded_e1m1` and `peak_loaded_mg1`:** the preview host's game with the map loaded and a
  second of server frames run, nothing drawn. The first plays the game `QS_BENCH_GAME` names and the
  second the one `QS_BENCH_RERELEASE` names. Without its game a row is judged as pending.
- **`peak_full_compile_e1m1`:** the compile that `full_compile_e1m1` times.
- **`soak_reload`:** id 1.01's QuakeC on LibreQuake's start map, 1,000 rounds. Each round makes
  `id1_recompile`'s edit or takes it back, compiles, reloads the progs in the running game, and runs
  and draws a frame.
- **`soak_map_change`:** deathmatch with four bots, 100 rounds. Each round runs a
  second of server frames, changes to the other of LibreQuake's `start` and `lq_e0m1` and draws a frame.
  So the count is of a level that has just begun. What a level holds later depends on what its bots have
  seen.

  The Vulkan driver's memory allocator has tables that double once, in a round that differs from run
  to run. So before the first level, and in each of the ten rounds that are not counted, 8,192 small
  buffers are made and freed. The tables then have their last size before the count begins.
- **`soak_open_project`:** the app with no window opens the 50,000-line project and a small one in
  turn, 200 rounds.
- **`soak_type_undo`:** a line typed in the 50,000-line project, the check after typing taken, then
  the line undone and checked, 1,000 rounds.
- **`soak_language_server`:** the language server on the 50,000-line project, 1,000 rounds. Each
  round sends an edit, then asks for completion, hover and references at the edit.
- **`soak_agent_session`:** one agent's run, its replies written in the benchmark, 200 turns. Each
  turn edits a file and compiles, and then the edit is accepted and a checkpoint is taken.
- **`soak_map_edit`:** LibreQuake's e2m5 open in a session, one brush of its world moved each round, 100
  rounds. Each move leaves an undo step (ADR-0035).

### How the heap is counted

The measurements are in `crates/qs-bench/benches/memory.rs`. Its global allocator is `peak_alloc`,
which adds up the bytes the program takes and frees, and keeps the most it held. It is a dependency
of `qs-bench` alone, so no program that ships counts anything. Each row runs in a process of its own,
so no row finds a cache that another has filled.

Two things are not in the count:

- **The GPU's memory.** The two soaks that draw also hold the renderer to its count of texture views,
  buffers and bind groups, those dropped and not yet freed included, as wgpu counts them. The count after each round must be the one the same
  map had in the first ten rounds.
- **What a library takes from the system by itself**, such as a graphics driver.

A `peak` is judged as a time is: against its budget on a reference machine, and against the last
passing run on every machine. A soak is held to its budget on every machine, because what an operation
keeps does not depend on how fast the machine is.

`cargo xtask bench soak` runs the soaks alone, 20 rounds each, and `cargo xtask ci` runs it. It then
runs each one again with `--leaking`, which keeps something of every round: each old progs, each old
bot graph, or a few KiB. That run must fail its row, so a soak that could not see a leak fails the
check.

### Where the peaks' budgets come from

Each peak was measured ten times on ref-mac (Apple M5, 24 GB) on 2026-12-22. The ten counts of each
row are the same to the byte, so the spread is 0%. That holds for the compile too, which runs on every
core. Each budget is the measurement and about 15% more, and is Justin's to change:

| Row | Peak, ten runs | Left when it ends |
| --- | --- | --- |
| `peak_open_project` | 205.7 MiB | 115 KiB |
| `peak_loaded_e1m1` | 66.3 MiB | 6 KiB |
| `peak_loaded_mg1` | 432.6 MiB | 6 KiB |
| `peak_full_compile_e1m1` | 874.7 MiB | 45 KiB |

What is left is what a process makes once and keeps, such as a table built when it is first read.

### What the soaks found

| Soak | Found |
| --- | --- |
| `soak_reload` | No leak. On ref-mac the heap after 1,000 rounds is the heap after 20, to the byte, and one buffer of 592 B grows after the tenth round. On Linux it is the same to the byte after 100, 500, 1,000, 2,000 and 4,000 rounds (2026-12-23, `ubuntu-latest`). There it first grows by 11 KiB, and once by 15.5 KiB from a tenth round that held less. dhat finds that growth in the lists of barriers that wgpu-hal's Vulkan encoders keep to use again, and with nothing drawn it is 592 B. So the budget is 32 KiB, which over 1,000 rounds is a leak of 33 B a round. |
| `soak_map_change` | No leak. On ref-mac the heap after 100 rounds is the heap after ten, to the byte (2026-12-25). |
| `soak_open_project`, `soak_type_undo`, `soak_language_server` | No leak, and no growth at all. |
| `soak_agent_session` | No leak. The run keeps its conversation, about 4.2 KiB a turn here, and drops the oldest of it at 80% of the model's context (P4-31). Without the run, the session holds the same bytes after 20, 60 and 200 turns. |
| `soak_map_edit` | A step kept a copy of the whole map, 25 MB for this one. It now keeps 2.7 KB a move, so 100 moves keep 0.24 MB (2026-12-23, ref-mac). |

The editor's undo and the commands' undo have no limit, as Zed's has none
([ADR-0035](adr/0035-undo-history-limit.md)). A step keeps what the edit changed, and the steps of a
file go when it is closed.

The first measurement of `peak_loaded_mg1` found something that was no leak: 1,531 MB, of which 1,082
MB were the PVS rows of the hub's 65,000 leaves, all unpacked when the map loads. The server now
unpacks a leaf's row when it reads it, as id's `Mod_LeafPVS` does. The peak is 454 MB. The rows are
held to the BSP's own by `each_leafs_row_is_the_maps` in `crates/qs-sim/src/messages/pvs.rs`.

### QuakeSpasm's numbers

ENG-17 holds the frame time to QuakeSpasm's on the same route and machine. QuakeSpasm is built by
hand at `sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` and run only on the reference
machines, never in CI (ADR-0005). It runs windowed at 1280 by 800 with `-nosound` and `vid_vsync 0`.
With the map loaded, `setpos` goes to the route's start, then `timerefresh` runs five times
(Quake/gl_rmisc.c: the 128 frames drawn, then `glFinish`, timed together). Three runs each, on
ref-mac (Apple M5, 24 GB, macOS 27.2), 2026-11-06, seconds per 128 frames:

| Route | Runs | Median | Slowest |
| --- | --- | --- | --- |
| e1m1 | 0.047 0.025 0.024 0.020 0.018, 0.049 0.020 0.025 0.020 0.019, 0.041 0.024 0.019 0.018 0.024 | 0.024 | 0.049 |
| mg1 hub (protocol 666) | 0.344 0.436 0.429 0.410 0.433, 0.300 0.383 0.372 0.375 0.419, 0.311 0.463 0.445 0.448 0.445 | 0.419 | 0.463 |

The first pass of each run is the slowest; QuakeSpasm reports no per-frame times. Each `frame_*`
budget is QuakeSpasm's slowest pass as a mean frame: 0.049 s / 128 = 383 us and 0.463 s / 128 = 3.62
ms. The margin our engine is allowed is none. The 99th percentile of our 16 passes' mean frames is
the slowest pass, and so the first, cold one. It must be within QuakeSpasm's slowest pass, which is
its first too. Our run on the same day: e1m1 p99 0.172 ms a frame, the hub p99 2.43 ms.

For a server frame, its QuakeC or a map load, QuakeSpasm has no finer clock than `host_speeds`,
which prints whole milliseconds. So those budgets are ours:

- a server frame within 1 ms and its QuakeC within 0.5 ms at the 99th percentile, a fourteenth of
  the 72 Hz tick;
- a map loaded within ENG-13's second.

Measured the same day: server frames p99 0.54 ms (e1m1) and 0.49 ms (hub), QuakeC p99 0.10 ms and
0.04 ms, loads 0.02 s and 0.69 s. The mg3 and Arcane Dimensions routes, and the Windows and Linux
reference machines, are measured in P4-24.

## How the harness works

The benchmarks are in `crates/qs-bench/benches/budgets.rs`, one criterion benchmark per row of the
first table, all in the criterion group `budgets`. A test in `xtask` fails when a row has no benchmark of the same
name.

`cargo xtask bench` (or `make bench`):

1. fetches id 1.01 into the asset cache for `id1_recompile` (`cargo xtask corpus fetch
   id-1.01`; offline once cached), then runs the benchmarks with `cargo bench --package qs-bench
   --bench budgets`, with `QS_BENCH_ID1` naming that directory, writing criterion's output to a
   fresh `target/xtask/bench/criterion/`;
2. reads each benchmark's samples and computes the median, p95 and p99 time per iteration
   (nearest rank over criterion's samples);
3. for each **active** row, fails if the row's statistic is over its budget on a reference
   machine (`QS_BENCH_HOST` set to `ref-mac`, `ref-windows` or `ref-linux`), or more than 10%
   slower than the last passing run recorded on the same host. Another host, a CI runner among
   them, is judged by the 10% rule alone: the budgets are the modder's, and hold on the
   reference machines (decided by Justin on 2026-11-04 for P2-166);
4. appends the run to the JSON history, passed or not, and prints the results.

`pending` rows still run, so every budget's benchmark exists and is exercised. But they are neither
checked nor compared. Their body is a placeholder until the issue in "Filled in by" measures the
real operation and changes the row to `active` in the same PR.

Options:

- `--history <path>` uses another history file. The default is `target/bench/history.json`.
- `--accept` records an intended slowdown: regressions are reported but do not fail the run,
  and the run becomes the new baseline. Over-budget results still fail.
- `cargo xtask bench history` prints every recorded run.

In GitHub Actions each failure is also printed as an `::error` annotation, so a regression shows
on the pull request.

### The history

Each run records the time, the commit, the host, whether it passed, and per benchmark its
status, budget, statistic, sample count and median, p95 and p99 in nanoseconds. Runs compare
only with earlier runs from the same host, because numbers from different machines are not
comparable. The host key is `QS_BENCH_HOST` if it is set, otherwise the OS, architecture and CPU
model; set `QS_BENCH_HOST` to name a reference machine (for example `ref-mac`) or a CI runner
class whose CPU model varies from run to run.

### Percentiles and samples

Criterion times batches of iterations, so the percentiles are over its per-sample averages. For an
operation that takes milliseconds or more, a sample is one or a few iterations and the percentile
is close to the per-event one. For a fast operation whose tail matters (`keystroke`), averaging
hides the slow events, so its benchmark must make each sample reflect single events rather than
an average of many, and say how in its doc comment.

## The Game tab against the window

The game runs either in the IDE's Game tab or in a window of its own. Both run the same code for a frame
(`Viewer::frame`). This was measured once, on 2026-11-16, on an Apple M-series Mac with LibreQuake's
`lq_e0m1` (ENG-10, [#1001](https://github.com/quakecstudio/editor/issues/1001)):

| Where the game runs | Average frame | Longest frame | Measured with |
| --- | --- | --- | --- |
| In the Game tab, the whole IDE window drawn and read back | 3.68 ms | 8.02 ms | `cargo run --release -p quakec-studio --example embedded_game`, 300 frames |
| In its own window, without the work of the GPU | 0.02 ms | 1.27 ms | `quakec-engine --benchmark 5` |

The two rows do not measure the same work, so they do not compare with each other. Each is well inside a
frame at 72 Hz, 13.9 ms.

## Test hardware

The budgets must hold on the three reference machines from the design doc's UI acceptance test,
one per OS:

| Host key | Machine | OS |
| --- | --- | --- |
| `ref-mac` | Apple M-series Mac (M1 or later) | macOS, current release |
| `ref-windows` | mid-range Windows laptop | Windows 11 |
| `ref-linux` | Linux desktop or laptop | a current distribution under Wayland |

The history records each host's CPU model and core count, so the exact machine behind every
number is in the data. [#134](https://github.com/quakecstudio/editor/issues/134) (P4-23) measures
every budget on these machines for the MVP and writes `docs/gates/perf-mvp.md`.

### In CI

The `Benchmarks` workflow ([`.github/workflows/bench.yml`](../.github/workflows/bench.yml)) runs
`cargo xtask bench` on a GitHub-hosted Linux runner every Monday and on demand (Actions, Run
workflow), with `QS_BENCH_HOST` set to the runner class (`ci-Linux-X64`). It restores the history
saved by the last run on `main` from the Actions cache, prints the history, uploads it as the
`bench-history` artifact, and saves it back to the cache only from `main`. A regression or
over-budget result fails the run with an error annotation.

It does not run on pull requests or in the merge queue, and it is not a required check: CI stays
lean until there is product code to measure, and shared runners vary too much for a 10% threshold
to block merges. Pull requests still compile the benchmarks, in the `Clippy` job
(`--all-targets`). The runners' absolute numbers do not decide whether a budget is met; the
reference machines do.
