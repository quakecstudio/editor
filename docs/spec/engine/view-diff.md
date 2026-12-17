# The view differential

Prefix: `VIEWDIFF` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how the preview host's frames and sound are held to id's engine (ENG-15, P3-28). The view
oracle, `oracles/engine/view_host.c`, runs id's whole engine headless: the software renderer, the
client and the mixer of `WinQuake/` at id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`.
`quakec-engine --view-script` runs ours on the same script, and `cargo xtask view-diff` compares
what they write. Implemented by `oracles/engine/view_host.c`, `oracles/hexen2/view_host.c`,
`apps/quakec-engine` and `xtask/src/view_diff.rs`.

The two renderers are not the same program: id's draws 8-bit colour through its colour map,
ours draws QuakeSpasm's look on the GPU (REND-13). The comparison asks whether a frame shows
the same place, lit the same way, and whether the sound is the same sound at the same level,
within tolerances recorded per map; it is not an exact match.

## VIEWDIFF-1 The script

**Source:** ours: `oracles/engine/view_host.c`, `main`; `crates/qs-game/src/view_script.rs`.

### Behaviour

- **VIEWDIFF-1.1** A script is lines of text. Blank lines and lines starting with `#` are skipped.
  The first other line is `map <name>`, a name with no space, which both engines load. The host
  loads it as its map. The oracle loads it through id's `map` command, on a line of its own
  (`Cmd_Exec_f` inserts a file as it is, and the rerelease's `quake.rc` ends without a newline, so a
  command after it would run on into its last `alias`).
- **VIEWDIFF-1.2** **Withdrawn** 2026-11-13: it gave the lines both engines read; the host's
  also reads `fog <density>`. Replaced by VIEWDIFF-1.4.
- **VIEWDIFF-1.3** The sound mixed while the script runs is written to the second file as 16-bit
  little-endian samples, left and right interleaved, at 11025 Hz (`SND_ORACLE_SPEED`). The oracle's
  is what a sound card would have played by each frame's clock. Ours is what our mixer painted.
- **VIEWDIFF-1.4** Each line after it is one of:
  - `frames <n>`, n frames of 1/72 of a second, n a number from 0;
  - `place <x> <y> <z> <pitch> <yaw>`, five finite numbers: the player moved there looking that way
    with no velocity and `fixangle` set, as the host's `player/spawn_at` does;
  - `shot <file>`, the view written to the file as a binary PPM (`P6`, 8 bits a channel);
  - `toggleconsole` and `togglemenu`, the console and the main menu opened or closed as those
    commands do (CON-4.8, MENU-1.1).

  The host also reads `fog <density>`, one finite number, as QuakeSpasm's `fog` command with one
  argument (REND-10.6); the oracle refuses it, since id's engine has no fog. Any other line refuses
  the script.
- **VIEWDIFF-1.5** The host and Hexen II's oracle also read `key <name>` and `hud`; id's view oracle
  refuses both. `key` presses and lets go a key: `enter`, `escape`, `uparrow`, `downarrow`,
  `leftarrow` or `rightarrow` in any case (`Key_StringToKeynum`'s names), or one letter or digit,
  read in lower case as `Key_Event` passes it to the menus; anything else refuses the script. The
  oracle presses the `key` lines in a row at the next other line. A key may open
  `SCR_ModalMessage`'s prompt, which waits in `Sys_SendKeyEvents` until it is answered. The key
  after it then answers it, as a player's next key would. A prompt the script leaves waiting is an
  error. The host gives each key to its menus as they are when the line is read; with no menu open,
  Escape opens the main menu, as `Key_Event` does, and any other key refuses the script. A level the
  keys start, as a new game's `map demo1`, is loaded by both as the game loads it, and the steps
  after it run on it. `hud` draws the whole status bar and the weapon from the next shot on: the
  oracle sets `viewsize 100` and `r_drawviewmodel 1`, and the host draws its status bar at 100 with
  the weapon, as its configuration sets it. The host works out its status bar at every frame, as its
  window does and as the oracle's `Sbar_Draw` runs at every frame it draws. At a view size of 130
  the bar is worked out below the screen. So the bar and its health chain (H2-23.3) have moved as
  far at a shot. Each `key` and `hud` draws, as a `place` does (VIEWDIFF-2.4), so the menus and the
  bar they show can be shot.

## VIEWDIFF-2 Drawing the view

**Source:** ours: `oracles/engine/view_host.c`, `VID_Init`; `crates/qs-game/src/headless.rs`,
`view_script`.

### Behaviour

- **VIEWDIFF-2.1** Both draw the view at 320 by 240, square pixels at 4:3. The oracle's video driver
  sets `vid.aspect` to 1, and the host draws offscreen at that size. So the field of view is 90
  across in both (REND-13.6 widens nothing at 4:3).
- **VIEWDIFF-2.2** Only the 3D view is compared: the oracle sets `viewsize 120`, `crosshair
  0`, `r_drawviewmodel 0` and `con_notifytime 0` at each `place`, after whatever the game's
  configuration set, and the host draws no status bar, centre print or weapon. The view's
  colour shift is drawn in both.
- **VIEWDIFF-2.3** id's code calls the C library's `rand` through the generator of DIFF-6.2
  (`oracles/engine/rand.c`), so the oracle's frames are the same on every OS. In id's engine the
  client and the server draw from the one `rand`. So every particle or sound the client starts moves
  the server's sequence. The oracle gives the client's files that call it (`cl_main.c`,
  `cl_parse.c`, `cl_tent.c`, `menu.c`, `r_part.c`, `snd_dma.c`) the same generator from its own
  state, so the server draws what the server oracle draws (DIFF-16), as qs-sim does.
- **VIEWDIFF-2.4** The oracle draws the view only from a `place` to the `shot` after it, keeping
  `block_drawing` set otherwise, as `vid_win.c` does while the game is switched away. id's C span
  drawer is the `nonintel` path of `d_scan.c`, used without `id386`. It reads outside a surface's
  texture on some of `end`'s frames before the player is placed (`D_DrawSpans8`, found with
  AddressSanitizer). The shipped x86 builds, which drew spans in assembly, did not reach this
  undefined behaviour. `V_CalcRefdef` smooths the eye's height only in the frames it draws, at most
  12 units behind and catching up at 80 a second, so a route waits a quarter of a second after each
  `place` before its `shot` (VIEWDIFF-5.4).
- **VIEWDIFF-2.5** The oracle plays no demos at start: it sets `cls.demonum` to -1, so `quake.rc`'s
  `startdemos` plays none (`Host_Startdemos_f`: "`if (!sv.active && cls.demonum != -1 &&
  !cls.demoplayback)`"). A demo the
  engine cannot play, as the rerelease's are to id's, raises an error that drops the rest of
  that frame's commands.
- **VIEWDIFF-2.6** The view oracle is built on Linux and macOS only. On Windows id's files take
  their `_WIN32` paths, which include `winquake.h`: it includes `<ddraw.h>`, `<dsound.h>` and
  SciTech's `<mgraph.h>` and declares the DirectSound buffer `snd_dma.c` reads, drivers the
  Windows SDK and the pinned sources do not provide. `cargo xtask view-diff` refuses to run
  there.

## VIEWDIFF-3 Comparing frames

**Source:** ours: `xtask/src/view_diff.rs`, `compare_frames`.

### Behaviour

- **VIEWDIFF-3.1** Each frame's pixels become luma, `0.299 r + 0.587 g + 0.114 b`, averaged
  over 4 by 4 blocks: an 80 by 60 grid, so a texel's filtering or a polygon edge one pixel
  over does not count.
- **VIEWDIFF-3.2** The frame's difference is the mean of the blocks' absolute differences,
  from 0 to 255, and its brightness is the ratio of our mean luma to the oracle's, 1 when the
  oracle's is 0 and ours is too.
- **VIEWDIFF-3.3** A frame passes when its difference is at most the map's `frame` tolerance
  and its brightness is within the map's `brightness` tolerance of 1 (VIEWDIFF-5). Frames of
  different sizes, or a file that is not a binary PPM, fail.

## VIEWDIFF-4 Comparing sound

**Source:** ours: `xtask/src/view_diff.rs`, `compare_sound`.

### Behaviour

- **VIEWDIFF-4.1** Each recording becomes the root mean square of its samples, both channels,
  in windows of a quarter of a second (2756 frames), and the last 12 windows are compared: the
  route's last three seconds, the player standing still. What comes before, the map loading
  and the player being moved, is left out: the oracle's sound starts when the engine does,
  ours when the map loads, and id's engine plays a sound as it starts.
- **VIEWDIFF-4.2** When both are silent the sound passes; when one is, it fails. A recording
  shorter than the 12 windows fails.
- **VIEWDIFF-4.3** Otherwise the windows both have are compared, ours shifted against the oracle's
  by up to two windows either way. The difference at a shift is the sum of the windows' absolute
  differences over the sum of the oracle's. The sound's difference is the least over the shifts. It
  passes when that is at most the map's `sound` tolerance (VIEWDIFF-5). The shift allows for the
  engines loading a map in different times and for our mixer painting a tenth of a second ahead
  (SND-5.1); a sound one starts at random and the other does not is not allowed for: id's client and
  server draw from one generator (VIEWDIFF-2.3), ours each from its own.

## VIEWDIFF-5 Tolerances

**Source:** ours: measured with `cargo xtask view-diff` on ref-mac; `xtask/src/view_diff.rs`
reads the table between the `view-diff` markers.

### Behaviour

- **VIEWDIFF-5.1** **Withdrawn** 2026-11-09: it gave each route two shots; P3-34 adds the
  main menu and the console. Replaced by VIEWDIFF-5.4.
- **VIEWDIFF-5.2** A map's tolerances are its row of the table, else the `*` row's. A row says
  why the map's differs from the `*` row.
- **VIEWDIFF-5.3** A map may have a monster, an entity whose class starts `monster_`, within 1000
  units of the start. Its sound is then not compared, but its frames still are. 1000 is as far as an
  idle sound carries, `SND_NOMINAL_CLIP_DIST` over an attenuation of 1 (SND-3.2). The two servers
  start at different frames: id's runs while its client signs on over the loopback, and ours has the
  player in at once. So a monster's random choice to idle falls at another time in each, and no
  shift lines them up. On e1m8, e2m4, e3m3, e3m4, e4m5, e4m7 and `end` the sounds that differed were
  logged from the host: monsters' `idle` sounds.
- **VIEWDIFF-5.4** **Withdrawn** 2026-11-13: its route left the host drawing the fog a map's
  worldspawn sets, which id's engine does not draw; replaced by VIEWDIFF-5.6.
- **VIEWDIFF-5.5** The menu's and the console's shots are held to their own tolerances, not the
  map's. The host draws them in QuakeSpasm's look (REND-13.8): the view behind the menu faded by
  black at 0.5, and the console's background at `scr_conalpha` 0.5 with its text at the frame's size
  (CON-5). id's software engine fades the view darker and draws the console opaque. The menu's shot
  fits within a difference of 32 and a brightness within 0.6 of 1, the console's within 22 and 0.3.
  On LibreQuake's maps, Linux and macOS alike, the menu measured differences of 20 to 28.5 at
  brightnesses of 1.18 to 1.56, and the console 7.8 to 19.3 at 0.75 to 1.05 (Differential run
  42690189343). They catch a menu or console not drawn, not a small fault in how either is drawn,
  which the menu's and the console's own tests pin (MENU, CON).
- **VIEWDIFF-5.6** **Withdrawn** 2026-12-08: its route shot the console after half a second, which
  the host's console, sliding at QuakeSpasm's speed scaled to the frame's height since REND-13.13,
  takes a second to come down in; replaced by VIEWDIFF-5.7.
- **VIEWDIFF-5.7** Each route is a map's start. Its steps are:
  - On the host's side first `fog 0`, so that it draws without the fog a map's worldspawn sets
    (REND-10). id's engine does not have that fog, and QuakeSpasm's look also blends it over the sky
    (REND-8.1).
  - Three seconds of frames, so that the sounds each client hears before the player's view is its
    listener are over.
  - The player placed at the map's first `info_player_start` at its `angle`, a quarter of a second,
    a shot.
  - The player turned the other way, a quarter of a second, a shot.
  - The player placed at the start again, the main menu opened (`togglemenu`), a quarter of a
    second, a shot, the menu closed.
  - The player placed again, the console opened (`toggleconsole`), a second and a quarter, a shot,
    the console closed.
  - A second of frames so the menu's sounds are over.
  - Three seconds of frames for the sound.

  The second and a quarter lets both consoles come down to half the 240-line frame. id's does at
  `scr_conspeed`'s 300 lines a second (CON-3.1) in 0.4 s. The host's does at QuakeSpasm's 300 times
  240/600, 120 lines a second (REND-13.13), in 1 s. Each shot follows a `place`, after which alone
  the oracle draws (VIEWDIFF-2.4), and the place leaves the console up in the oracle.

<!-- view-diff -->
| Map | Frame | Brightness | Sound | Why |
| --- | --- | --- | --- | --- |
| `*` | 6 | 0.15 | 0.35 | |
| `lq_e0m1` | 12 | 0.15 | 0.35 | LibreQuake: the sky fills both shots, id's point-sampled, ours filtered `GL_LINEAR` (REND-3.3) (9.2 and 0.93 measured) |
| `start` | 6 | 0.2 | 0.35 | the rerelease's start shows its skybox through the ahead shot's ceiling, which id's engine does not read (REND-8; 1.16 measured; id1's start 1.02 to 1.04) |
| `e3m1` | 6 | 0.85 | 0.35 | a flickering light fills the ahead shot, its style at another phase (1.79 measured) |
| `e4m4` | 6 | 0.15 | 0.5 | an ambient sound near the start, 0.37 to 0.41 measured |
| `e4m7` | 14 | 0.15 | 0.35 | the behind shot looks at a scrolling texture at another position (11.4 measured) |
| `end` | 8 | 0.15 | 0.35 | the water's surface moves (6.8 measured) |
<!-- /view-diff -->

## VIEWDIFF-6 The later engines' ports

**Source:** ours: `xtask/src/view_diff.rs`, `main`; the ports of
[ADR-0026](../../adr/0026-preview-host-later-engine-improvements.md) (L-21): REND-1.16, REND-2.7,
REND-5.8, REND-14, NET-6 and CLIENT-9. Measured with `cargo xtask view-diff` on LibreQuake lite
on macOS, 2026-11-20.

### Behaviour

- **VIEWDIFF-6.1** The host runs the differential at protocol 15 (`--protocol 15`), id's engine's:
  under 666 `MSG_WriteAngle` is `Q_rint(f * 256.0 / 360.0) & 255` where id's is `((int)f * 256
  / 360) & 255` (NET-6.2), so a player placed at an angle that is not a whole number of steps faces
  another way. `lq_e0m1`'s start, angle 15, is byte 11 (15.47 degrees) under 666 and 10 (14.06
  degrees) in id's engine. Its sky-filled shots measured differences of 14.04 and 16.09 at 666
  against 7.94 and 9.17 at 15. The other maps' starts are whole steps and measured alike in both.
  The other ports run at their defaults and stay within VIEWDIFF-5's tolerances, with no row of
  their own: The other settings change these:
  - Ironwail's lightstyle blend (REND-5.8) moves a fading style's brightness by less than a letter's
    step a frame.
  - The z-fix (REND-1.16) acts only where a brush entity's face is flush with the world's.
  - Lit water (REND-2.7) acts only on a map whose world has it, which none of LibreQuake's starts
    shows.
  - The alpha and scale passes (REND-14) act only for an entity with its own, which none of them
    has.

  Turning each off with its setting (`r_lerplightstyles 0`, `gl_zfix 0`, `r_litwater 0`; L-21
  measured them as launch options) left every measurement on `lq_e0m1` unchanged.


## VIEWDIFF-7 Hexen II

**Source:** `sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`,
`engine/hexen2/Makefile` (`h2`'s `SOFTOBJS` and `COMMONOBJS`), `engine/hexen2/sbar.c`
(`Sbar_Draw`), `engine/h2shared/screen.c` (`SCR_CalcRefdef`), `engine/hexen2/net_main.c`
(`NET_Connect`); ours: `oracles/hexen2/view_host.c`, `xtask/src/view_diff.rs` (`ViewGame`).

### Behaviour

- **VIEWDIFF-7.1** `cargo xtask view-diff --game hexen2` holds the host's Hexen II (`--definition
  hexen2`) to uHexen2's whole software engine, `hexen2-view-oracle`, on the same scripts
  (VIEWDIFF-1). The oracle compiles uHexen2's files unchanged with its own headers and runs on our
  system, video and sound drivers, as the view oracle does on id's engine (VIEWDIFF-2.1,
  VIEWDIFF-1.3). uHexen2 writes its configuration and level states into the game folder. So the
  oracle reads a copy of the install's `data1`, and of its `portals` when there is one, subfolders
  and all. The copy is the Hexen II server oracle's under `target/oracles/work`, given as its
  `-basedir`. The install is only read. Its clock moves a frame of 1/72 of a second at each frame
  and a millisecond each time it is read within one, never behind the frame's time nor before its
  last read: `NET_Connect` searches for local servers by reading the clock until 1.5 seconds pass,
  and a clock that only frames moved would never get there. The host takes no `--protocol`: Hexen II
  speaks its own (H2-18). Hexen II's game data has no licence to share, so the comparison runs where
  an install is, not in CI.
- **VIEWDIFF-7.2** The oracle sets `viewsize 130`, not 120, with `crosshair 0`,
  `r_drawviewmodel 0` and `con_notifytime 0` at each `place`: Hexen II's view is the whole frame
  from 110 up (`SCR_CalcRefdef`: "`if (scr_viewsize.integer >= 110 || cl.intermission) sb_lines
  = 0;`"), but at 120 `Sbar_Draw` still draws the small full-screen bar ("`if (BarHeight < 0 &&
  scr_viewsize.integer <= 120)`" calls `DrawFullScreenInfo`), and at 130, its largest, nothing on
  the screen. The client's files that call `rand` are `cl_effect.c`, `cl_main.c`, `cl_parse.c`,
  `cl_tent.c`, `menu.c`, `r_part.c`, `h2shared/draw.c` and `h2shared/snd_dma.c` (VIEWDIFF-2.3).
- **VIEWDIFF-7.3** With no `--map` the routes are the 42 maps of `data1`'s paks; the mission
  pack's are named with `--map` and `-portals`. The host takes `-basedir`, `-game`, `-rogue` and
  `-hipnotic` as its own options and every other engine word, `-portals` among them, after `--`. A route's start is read through Hexen II's search
  path (H2-8) from its BSP's 80-byte models (H2-10.1). Hexen II's tolerances are a table of their
  own, between the `view-diff hexen2` markers below, read as VIEWDIFF-5.2 reads Quake's.
- **VIEWDIFF-7.4** **Withdrawn** 2026-12-11: it had the host draw the console in QuakeSpasm's
  look; it draws uHexen2's GL console now (H2-28.5). Replaced by VIEWDIFF-7.8.
- **VIEWDIFF-7.8** A run moves an open menu a frame at each of its frames, as uHexen2's `M_Draw`
  scrolls its titles in each frame it draws (H2-27.2), and a shot draws the menu where it is without
  moving it. Hexen II's menu's and console's shots are held to tolerances of their own, not Quake's
  (VIEWDIFF-5.5):
  - The host fades the view behind the menu with the GL build's gold and specks (H2-27.13), where
    the software oracle blends it through `gfx/tinttab2.lmp`.
  - The host draws the console as the GL build does (H2-28.5) over `gfx/menu/conback.lmp`
    (H2-23.10), with the GL build's alpha. It writes its own name and version where the oracle
    writes uHexen2's.

  The menu's shot fits within a difference of 12 and a brightness within 0.15 of 1, the console's
  within 20 and 0.35. On the 42 maps of `data1` and keep1, on macOS (2026-12-11), the menu measured
  differences of 4.0 to 10.9 at brightnesses of 0.90 to 1.09, and the console 5.9 to 17.2 at 0.73 to
  1.17. They catch a menu or console not drawn or drawn in the wrong place (H2-27.12 moved the menu
  20 lines up), which the menu's own tests pin.
- **VIEWDIFF-7.5** A Hexen II map may have a rider anywhere in it, an entity of class
  `rider_famine`, `rider_death`, `rider_pestilence` or `rider_war`. Its sound is then not compared
  and its frames still are, as VIEWDIFF-5.3 does for a monster in earshot. A rider rides the level
  along its `rider_path` points, so it comes into earshot of a start it is placed far from (meso9's
  `rider_death` stands 1569 units from the start, its path points 173). Its sounds fall at another
  time in each engine, which start at different frames (VIEWDIFF-5.3). On rider1a, Famine's level,
  the sound measured 0.37.
- **VIEWDIFF-7.6** With no `--map`, Hexen II's routes go on past the maps' starts to a new game in
  each of `data1`'s four classes, named by its map and its class (`demo1-paladin`), and `--map`
  takes those names too. The route is:
  - A new game loads `demo1` and places the view at its start.
  - It opens the main menu and presses Enter on SINGLE PLAYER and on NEW GAME, and `y` to the prompt
    the running level asks (`SCR_ModalMessage`).
  - It presses the down arrow to the class, the class menu's cursor starting on the paladin
    (H2-27.5), and shoots the class menu (`class`).
  - It presses Enter and shoots the difficulty menu (`difficulty`).
  - Enter on the first difficulty starts the game's own `map demo1` (H2-27.6).
  - At its start, with `hud` (VIEWDIFF-1.5), it shoots the view, the status bar and the weapon
    (`hud`).
  - Then come the frames for the sound.

  The status bar's shot differs for causes of the game and of the GL build, so its route's row holds
  it:
  - A new player's health is rolled at random, `stats_NewPlayer`'s "`e.health =
    stats_compute(hitpoint_table[index], hitpoint_table[index+1]);`" with "`value =
    (max-min+1)*random() + min;`" (`stats.hc`). The two servers have drawn from the one generator
    (VIEWDIFF-2.3) a different number of times by the time the player spawns. So the health rolled
    differs (74 against 66 for the crusader), and with it the digits.
  - The GL build leaves "`sb_lines = 36;`" under the view where the software build leaves 46. So its
    view is taller and `AdaptFovx` (H2-28.8) widens it less.
  - The GL build's lightmap and weapon are darker (H2-28.2, H2-28.6).
- **VIEWDIFF-7.7** The host draws Hexen II as uHexen2's GL build does (H2-28), and the GL build
  lights a face with a lightmap that only darkens it: `R_BuildLightMap` shifts each sum
  "`q >>= 7;`" and holds it to 255, and `R_BlendLightmaps` and `R_RenderBrushPoly` modulate the texture by it
  ("`glTexEnvf_fp(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_MODULATE);`"), where the software
  build's colour map takes a brightly lit texel above its own colour. A brightly lit view is
  darker in the host than in the oracle; a
  route's row records each shot it darkens past the `*` row, with what was measured. On the 42
  maps of `data1`, on macOS (2026-12-11), the view's shots measured differences of 0 to 23.0
  at brightnesses of 0.54 to 1.09, the darkest lit by the lightmap or held by another cause in
  their row.

<!-- view-diff hexen2 -->
| Map | Frame | Brightness | Sound | Why |
| --- | --- | --- | --- | --- |
| `*` | 6 | 0.15 | 0.35 | |
| `demo3` | 8 | 0.15 | 0.35 | the ahead shot looks down a long corridor, id's software engine point-sampled and ours filtered `GL_LINEAR` (REND-3.3) (6.62 measured) |
| `village1` | 6 | 0.3 | 0.35 | the behind shot looks at doors with `abslight` 0.3, which the GL build and ours light at "`(float)e->abslight / 255.0f`" (H2-22.14), as Raven's own GL build does (videogamepreservation/hexen2@eac5fd50832ce2509226761b3b1a387c468e7a50, `H2MP/code/gl_rsurf.c`, "`intensity = ( float )currententity->abslight / 255.0f;`"), and the software oracle from "`light = (255-currententity->abslight)<<VID_CBITS;`" (`R_SURF.C`; 0.717 measured) |
| `rider1a` | 12 | 0.35 | 0.35 | Famine, in sight of the start, picks her attack at random (`gamecode/hc/h2/famhorse.hc`: "`if (random() < 0.5)`" and the like). The oracle's run fires three missiles, each hurting `random(8,16)`. Ours pulls with the beam, hurting 2 once a second. So the damage tint differs in time, strength and length. `sim-diff` finds the two servers the same on all 540 frames of `demo1.route` here (9.37 and 0.813 measured). The ahead shot is also lit darker by the GL build's lightmap (VIEWDIFF-7.7; 11.02 and 0.711 measured) |
| `meso5` | 10 | 0.15 | 0.35 | a monster stands in the ahead shot's doorway, moving at another time in each (VIEWDIFF-5.3; 8.17 measured) |
| `meso9` | 14 | 0.15 | 0.35 | the behind shot looks at lava, warped by the software build's `D_DrawTurbulent8Span` and by ours as the GL build's (12.19 measured with the GL build's lightmap, VIEWDIFF-7.7) |
| `egypt3` | 16 | 0.15 | 0.35 | the behind shot looks at a `light_torch_eqypt`'s glow, which the GL build and ours draw (H2-22.11) and the software build does not (14.34 measured with the GL build's lightmap, VIEWDIFF-7.7) |
| `romeric6` | 12 | 0.2 | 0.35 | the ahead shot looks along a floor, point-sampled in the oracle and filtered in ours (REND-3.3), and the behind shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7; 7.43 ahead, 11.21 and 0.830 behind measured) |
| `romeric7` | 18 | 0.5 | 0.35 | four `monster_spider_red_large` within 400 units of the start bite the player at random times. So the damage tint falls at other times in each (VIEWDIFF-5.3). `sim-diff` finds the two servers the same on 400 frames standing at the start and on `demo1.route`'s 540 (15.92 and 0.547 ahead, 11.82 behind measured) |
| `ravdm4` | 25 | 0.25 | 0.35 | the ahead shot looks at a floor decal, point-sampled in the oracle and filtered in ours (REND-3.3), lit darker by the GL build's lightmap (VIEWDIFF-7.7; 22.95 and 0.778 measured) |
| `village3` | 10 | 0.2 | 0.35 | the ahead shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (9.02 and 0.851 measured) |
| `village4` | 17 | 0.25 | 0.35 | the ahead shot looks at a banner and a floor lit darker by the GL build's lightmap (VIEWDIFF-7.7), and filtered `GL_LINEAR` where the oracle point-samples (REND-3.3; 15.62 and 0.787 measured) |
| `meso1` | 16 | 0.3 | 0.35 | the behind shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (14.23 and 0.741 measured) |
| `meso3` | 14 | 0.2 | 0.35 | the ahead shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (12.74 and 0.834 measured) |
| `romeric2` | 12 | 0.2 | 0.35 | the behind shot looks at a door lit darker by the GL build's lightmap (VIEWDIFF-7.7) (10.36 and 0.827 measured) |
| `romeric3` | 12 | 0.2 | 0.35 | the behind shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (10.21 and 0.816 measured) |
| `romeric4` | 9 | 0.15 | 0.35 | the behind shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (8.15 and 0.868 measured) |
| `romeric5` | 11 | 0.2 | 0.35 | the behind shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (9.74 and 0.839 measured) |
| `ravdm2` | 8 | 0.15 | 0.35 | the ahead shot is lit darker by the GL build's lightmap (VIEWDIFF-7.7) (6.62 and 0.870 measured) |
| `demo1-paladin` | 12 | 0.2 | 0.35 | the new game's status bar shot (VIEWDIFF-7.6; 9.82 and 0.874 measured) |
| `demo1-crusader` | 12 | 0.2 | 0.35 | the new game's status bar shot (VIEWDIFF-7.6; 10.15 and 0.860 measured) |
| `demo1-necromancer` | 12 | 0.2 | 0.35 | the new game's status bar shot (VIEWDIFF-7.6; 10.32 and 0.879 measured) |
| `demo1-assassin` | 12 | 0.2 | 0.35 | the new game's status bar shot (VIEWDIFF-7.6; 10.03 and 0.880 measured) |
<!-- /view-diff hexen2 -->
