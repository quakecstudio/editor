# qs-client

The preview host's client (P3-26, #240): the server's messages read into entity slots, the
client data, sounds and light styles; the entities relinked and interpolated each frame; the
dynamic lights, temporary entities and beams; the particle system; the view; and the scene
handed to the renderer. The server's messages come from `qs-sim`, byte for byte as id writes
them (NET), so the client knows exactly what id's client knows.

- **Layer:** L4 bridges. It depends on `qc-builtins` and `qc-vm` (L1) and `qs-mdl`,
  `qs-bsp`, `qc-progs` and `qs-units` (L0), reading `qc_progs::Game` for the game it plays
  (ADR-0033); its tests build packets with `qs-sim`'s writers.
- **Vectors:** positions, velocities, normals and sizes are `qs_units::Vec3`, and their maths
  is its methods. A vector is a `[f32; 3]` only where it meets a format, a wire message, the
  VM or the renderer. Angles stay `[f32; 3]`.
- **Public surface:** the whole engine model is public, as `qs-sim`'s is
  (`docs/audits/boundaries-and-conv-17.md`): the host does not call every part of the port yet.
- **Spec sections:** CLIENT-1 to CLIENT-10 of [`client.md`](../../docs/spec/engine/client.md),
  PART-1 to PART-3 of [`particles.md`](../../docs/spec/engine/particles.md) and VIEW-1 to
  VIEW-4 of [`view.md`](../../docs/spec/engine/view.md), HUD-1 to HUD-6 of
  [`hud.md`](../../docs/spec/engine/hud.md) (the status bar, Hipnotic's and Rogue's among it;
  what it shows read for the state digest, AGPLAY-2.4, and the entities the client was sent,
  AGPLAY-2.6, and the count of `svc_damage` read an `advance` waits on, AGPLAY-3.3,
  and the sounds the player heard, AGPLAY-2.16, of
  [`agent-play.md`](../../docs/spec/agent-play.md)), and the rerelease's
  `svc_localsound` and `svc_achievement` (RRE-2.2, RRE-2.3, RRE-2.5) and its wrapped centre
  prints (RRE-5.2 to RRE-5.4, `word_wrap`); CON-1 to CON-5 of
  [`console.md`](../../docs/spec/engine/console.md) and MENU-1 to MENU-5 of
  [`menu.md`](../../docs/spec/engine/menu.md); H2-27, Hexen II's menus and intermission 12, of
  [`hexen2.md`](../../docs/spec/hexen2.md), ported from sezero/uhexen2's `menu.c`.
- **Ported from:** id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`:
  `WinQuake/cl_main.c`, `cl_parse.c`, `cl_tent.c`, `r_part.c`, `view.c`, `sbar.c`, `screen.c` and `common.c`
  (the readers), `console.c`, `keys.c` and `menu.c`, and `gl_rlight.c` (`R_LightPoint`,
  REND-4.10: the light at a point of a lit map, here so the layers below the renderer can
  say how dark a place is); and sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`:
  `Quake/cl_parse.c` (the lerp flags), `cl_demo.c` (demos, CLIENT-10), `console.c` (`Con_DrawConsole`, CON-5), `r_alias.c` (`R_SetupAliasFrame`,
  `R_SetupEntityTransform`) and `common.c` (`COM_WordWrap`, RRE-5.4), under ADR-0018. Each file's header lists its functions.
- **Shipped:** yes.

## Public shape

- `Client::new(game)`: a client with nothing connected; `MissionPacks::Hipnotic`,
  `MissionPacks::Rogue` or `MissionPacks::HipnoticRogue` for the mission packs' flags (CLIENT-3.2,
  CLIENT-3.4), built with `MissionPacks::for_game_dirs` from the filesystem's game directories or
  `MissionPacks::with(MissionPack)`. `Client::set_teamplay` gives it the server's `teamplay` for
  Rogue's team colours (HUD-5.4).
- `Client::frame(frametime, packets, models, rand)`: `CL_ReadFromServer` and what follows it
  in a frame: the clock advances, each packet is read (CLIENT-1.4), the entities are relinked
  (CLIENT-5, CLIENT-7), the temporary entities built (CLIENT-6.4), the lights decayed, the
  particles moved (PART-3.1) and the colour shifts updated (VIEW-4). It returns the `Event`s
  the host acts on: prints, sounds to start and stop, static sounds, the new map, the signon
  stages, the CD track. `models` describes each model the server names (`Models`); `rand` is
  the client's `rand ()` (`Random`).
- `Demo`, `DemoRecorder` and `Client::demo_frame`, `Client::frame_recorded` and
  `Client::pause_demo` (CLIENT-10): a `.dem` file read a message at a time; the recorder a
  recording client's frame gives each message it reads; and a frame of a client playing a
  demo, its messages in the server's place at the pace of `playdemo` or `timedemo`.
- `Client::scene()`: the `Scene` the renderer draws: the visible entities with their pose and
  move blends, the statics, the eye and the weapon (VIEW-3), the blend over the view
  (VIEW-4.6), the lights and the particles.
- `Client::set_viewangles`, `set_contents`, `set_forwardmove`, `start_pitch_drift`,
  `stop_pitch_drift`, `set_lerp`, `set_view_settings`, `set_gravity`: what the host's input,
  world and settings feed in.
- `Console`: the console's text, notify lines, slide and input line (CON-1 to CON-5);
  `Console::key` edits the line and returns what to run, `draw` and `draw_quakespasm` place it.
- `Menu`: the main, single player, load, save, options, help and quit menus (MENU), and
  Hexen II's with its class and difficulty menus (`Menu::hexen2`, H2-27);
  `Menu::key` reads the game through a `MenuGame` and returns the key destination and the
  `MenuEvent`s the host acts on: sounds, settings to set and console lines to run (`map
  start`, `load s0`, `quit`). `Menu::draw` places it for a `MenuFrame`.
- `Reader`: `MSG_Read*` over a message's bytes.
- `Particles`, `ViewState`, `calc_roll`, `calc_bob`, `gamma_table`: the pieces on their own.

## What it is not, yet

The colormap translations (CLIENT-1.6) are the next step of #240; the renderer draws the
scene.
