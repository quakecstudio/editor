# quakec-engine

The game in its own window, served to the IDE over the bridge (ADR-0004, P3-02).
The binary is the command line and the log; the game itself is the library
[`qs-game`](../../crates/qs-game/README.md), which the IDE also runs in its own window (ADR-0028).
The docs call it the preview host; its binary is `quakec-engine` (ADR-0006), shipped beside
`quakec-studio`, which looks for it there.

It loads a map from the user's install through the game filesystem (`qs-vfs`), runs the
server in `qs-sim`, reads the server's messages with `qs-client` and draws the scene and HUD
with `qs-render`. With `-bridge PATH` it waits for the IDE on that Unix socket and serves
`docs/spec/bridge-protocol.md` (BRIDGE-1 to BRIDGE-7) between two server frames.

```bash
cargo run --release -p quakec-engine -- -basedir <game root> [-game <dir>] [-kpf <QuakeEX.kpf>] \
    [-bridge <socket>] [map]
```

clap reads the command line. `-basedir`, `-game`, `-kpf` and `-bridge` are written with one
dash because ADR-0008 launches every engine, this one included, with `-basedir <run root>
-game <mod>`; the host gives those four words their second dash before clap reads them, so
`--basedir` works too, and every other option takes two. `-game` is a single directory name. `-kpf` reads the rerelease's localization from that
archive instead of the game root. The map defaults to `start`; Hexen II
(`--definition hexen2`) with no map opens at its main menu with no level running (H2-27.11).

W, A, S and D move, Space jumps, Q and E swim, Shift runs, the mouse button fires, 1 to 8
change weapons, and a click in the window captures the mouse to look around (Escape frees it). `--fly` is a free camera, `--benchmark <seconds>`
measures the frame rate (P2-152), `--timerefresh <x> <y> <z>` runs id's `timerefresh` from
that eye with no window and prints the timings `cargo xtask bench` reads (P3-29),
`--look glquake` draws GLQuake's look and `--look uhexen2` uHexen2's GL build's instead of
the game's own, QuakeSpasm's for Quake and uHexen2's for Hexen II (REND-13, H2-28), `--gamma <value>`
corrects the palette as GLQuake's `-gamma` does, `--position <x> <y>` opens the window on a chosen display,
and `--help` lists every option. `--headless` (with `-bridge`) opens no window and no sound
device (P3-05): it runs frames of 1/72 of a second and serves the bridge between them, its
random sources starting at the engine's fixed state so a run is the same each time, and draws
`screenshot` offscreen at 1280 by 800 on a GPU device with no window (`qs_render::Offscreen`).
With no device it leaves `screenshot` out of its capabilities (BRIDGE-2.6). It is what
`cargo xtask bridge-client` runs in CI on Linux, macOS and Windows.

**Coop, deathmatch, local players and bots (ADR-0031, L-86).** `-listen [n]` gives the server
`n` slots and `deathmatch` 1 (NET-7.1); `--coop` sets `coop` 1 and `deathmatch` 0 instead.
`--players <n>`, 1 to 4, joins that many local players, each to its own slot through a
loopback connection in the host's process: the first plays in the window (or the IDE's Game
tab), each other one in a window of its own titled `QuakeC Studio preview: player <n>`, with
its own keys and mouse, the same bindings, and its own view, status bar and notify lines. A
key in a player's window runs its binding as that player's console line, so a command it
forwards goes to that player's slot (NET-7.12); the console and the menus are the first
player's. Closing a player's window drops that player from the game (NET-7.9). `--bots <n>`
types `addbot` that many times as the first map starts, with `--bot-skill <0-3>` when given
(BOT-9.3). The IDE's toolbar chooses all of these with its play options. `--skill <0-3>` starts
the new game at that skill, the `skill` setting set before the first map spawns (DIFF-3.2, L-245);
the IDE's Play gives the skill its map view's filter shows.
`--definition quakeworld` plays id's QuakeWorld instead (QW-1, QW-14): the server reads
`qwprogs.dat` before `progs.dat` and runs QuakeWorld's server, each local player is a
QuakeWorld client that signs on over the frames, bots join as local clients, and the server
has QuakeWorld's 8 slots unless `-listen` says otherwise.

**Docking (P3-11, ENG-9).** The IDE opens the window beside its own with `--position` and
`--size`, then keeps it there with `window/place` (BRIDGE-4.10). It sends a new frame when the
IDE's window moves, is resized or changes focus, and asks for the window to stay above others
while the IDE has the focus. The geometry is in `qs_workbench::dock`. The window goes to the
right of the IDE's when the screen has room for at least 480 points, else over its top right
corner below the toolbar. On macOS, Windows and X11 the host moves, sizes and raises its
window. **On Wayland** the compositor places windows and a client can neither move nor raise
its own, so the host leaves `window/place` out of its capabilities and the window stays where
the compositor put it; the IDE's toolbar then says the game is in its own window. A headless
host has no window to place.

The bridge offers `inspect`, `reload` (the progs loaded again over the running map, its globals
and fields migrated by name and type, WORLD-10), `pause`, `resume`, `step` (a frame, or a QuakeC statement, `in`,
`over` or `out`), `breakpoint/set`, `breakpoint/clear`, `evaluate`, `field/set`,
`entity/spawn`, `entity/edit`, `entity/remove`, `player/spawn_at`, `pick`, `screenshot`,
`console`, `input` (buttons held, a turn, an impulse, as the player's keys give them) and
`advance` (whole host frames run on the stopped clock, as fast as they go headless; AGPLAY-1)
and `state` (the state digest an agent reads: the level, the status bar's numbers, the player
and the entities near it; AGPLAY-2), `advance`'s `until` (frames that stop when the player
dies, is hurt, a level changes or ends, the player is near a point or an edict, an edict is
removed or a field holds a value) and `checkpoint` and `restore` (a named copy of the running
game kept and put back; AGPLAY-3), `goto` (the player walked to a point or an edict along the
bots' route, holding its buttons; AGPLAY-4), the digest's `view` (the places of the bots'
route and the turbulent surfaces in the player's sight, and the places visited; AGPLAY-5),
and sends `progs/loaded`, `map/loaded`, `edict/spawned`, `edict/changed`,
`edict/removed`, `qc/error`, `breakpoint/hit`, `state/changed` and `console/line`. The QuakeC
debugger stops a frame before a statement and goes on by replaying the frame from a copy of
the world taken before it (WORLD-9); `progs.lno` beside the progs gives it files and lines.
`console` runs id's console (PHYS-13): its commands, aliases and settings, the commands it
forwards to the server, and `map`, `changelevel`, `restart`, `save`, `load` and `quit`, which
the host carries out, saving to `<basedir>/<game>/<name>.sav`. `record <name> [<map> [track]]`
and `stop` record a demo to `<basedir>/<game>/<name>.dem`, and `playdemo <name>` and
`timedemo <name>` play one from the game's files, in whichever protocol it was recorded
(CLIENT-10): the demo's map is loaded, the demo plays over it with the server standing still,
and the map played before starts again when it ends. `pause` holds a playing demo, `stopdemo`
stops it, and `startdemos <name>...` and `demos` list and play a loop of them. The commands' conformance tests
are in `crates/qs-game/src/game/tests.rs`.

- **Layer:** apps.
- **Spec sections:** none of its own. It is the binary of `qs-game`, whose README lists the
  sections the game implements; the bridge it serves is
  [BRIDGE-1 to BRIDGE-7](../../docs/spec/bridge-protocol.md).

**The embedded view against the docked window (ENG-10, #1001).** On an Apple M-series Mac,
2026-11-16, LibreQuake's `lq_e0m1`: the IDE's whole window with the game in its Game tab, each
frame drawn on the device and read back, took 3.68 ms a frame on average and 8.02 ms at the
longest over 300 frames (`cargo run --release -p quakec-studio --example embedded_game`); the
docked window's own work was 0.02 ms a frame on average and 1.27 ms at the longest
(`quakec-engine --benchmark 5`, which does not count the GPU). Both run the same frame code
(`Viewer::frame`), which draws the server frame it just ran, and both are well inside one
72 Hz frame of 13.9 ms, so the embedded view is never a frame behind the docked window.
