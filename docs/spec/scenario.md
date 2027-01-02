# Scenarios

Prefix: `SCN` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the deterministic scenario: a file naming a map, a seed, a player start, timed
inputs, console commands, assertions on edicts and globals, and screenshots, which
`scenario.run` plays in `qs-sim` and answers with a structured result (P3-19, AGT-10, AGT-2).
It is this project's design, not engine behaviour: what each frame does is `qs-sim`'s, as
`docs/spec/engine/` says. Implemented by `qs-sim` (`scenario`, the file and the run) and
`qs-workbench` (`scenario.run`, the command, and its screenshots).

## SCN-1 The file

**Source:** this design; the engine oracle's route script (`oracles/README.md`, DIFF-16.1),
which a scenario extends, so that every route is a scenario.

### Behaviour

- **SCN-1.1** A scenario is UTF-8 text read line by line, a `\r` before the line's end left out. An
  empty line or one starting with `#` is skipped. Every other line is a word, then a space and the
  rest of the line when it takes one. A word not listed here is refused with its line number. So is
  a line whose rest does not read as its word says.
- **SCN-1.2** The lines a route has mean what DIFF-16.1 gives them: The words are:
  - `map <name>`: the map. It is given once at least, and the last one counts.
  - `frametime <seconds>`: the server frame's length, above 0 and at most 1. It is 1/72 when absent.
  - `engine <word>`: one word of the engine's command line.
  - `cmd <text>` a client string command and `console <text>` a line typed at the server's console,
    each read in the next frame.
  - `move <pitch> <yaw> <roll> <forward> <side> <up> <buttons> <impulse>`: the move sent each frame
    from then on. Its angles are numbers. Its speeds are whole numbers that fit a signed 16-bit
    value. Its buttons and impulse are whole numbers that fit a byte, and the impulse is sent once.
  - `frames <count>`: that many server frames, from 1.
- **SCN-1.3** `seed <n>`, `n` a whole number from 0 to 4294967295, is the state the server's random
  source starts at in place of MOVE-6.1's 1. At most one `seed` line is read. A scenario without one
  starts at 1, as a route does.
- **SCN-1.4** `start <x> <y> <z> <yaw>` moves the player, once it has entered the game, to that
  origin, facing that yaw with pitch and roll 0, with no velocity, as a teleporter does; at
  most one `start` line is read.
- **SCN-1.5** `expect <target> <op> <value>` is an assertion, checked when the steps before it
  have run. `target` is `global <name>`, a named global, or `field <edict> <name>`, a named
  field of an edict, the edict a number, `player` (edict 1) or `classname=<name>`, the
  lowest-numbered edict in use with that classname. `op` is `==` or `!=` for any value and `<`,
  `<=`, `>` or `>=` for floats. `value` is a number, a vector `'x y z'`, a string in double
  quotes, or an edict `#n`. Floats and the components of vectors are compared as `f32`
  values, exactly.
- **SCN-1.7** A field `<name>_x`, `<name>_y` or `<name>_z` that no field of the edict is, where
  `<name>` is a vector field of it, is that vector's first, second or third component, a float:
  `expect field 2 origin_x > 100`.
- **SCN-1.6** `screenshot <name>`, `name` letters, digits, `-` and `_`, asks for the frame the
  player sees when the steps before it have run: the eye, the player's origin plus its
  `view_ofs`, and its `v_angle`, are kept with the name.

## SCN-2 The run

**Source:** this design; DIFF-16.1's play of a route, which a scenario's run follows step for
step.

### Behaviour

- **SCN-2.1** **Withdrawn** (L-181, #1369): its client signed on with Quake's commands, which a
  QuakeWorld server does not take, so a QuakeWorld scenario's player never entered the game.
  Replaced by SCN-2.11.
- **SCN-2.2** An assertion passes when its target has a value and the comparison holds. It fails
  when the comparison does not hold, with the value read. It also fails, saying so, when the target
  has no value or the value is of another type than `value`. A target has no value when there is no
  such global or field, the edict is not in use, or no edict has the classname. A failed assertion
  does not stop the run.
- **SCN-2.3** A run error in a frame stops the run there: the result says which frame and why,
  and the assertions after it are not checked.
- **SCN-2.4** The result says:
  - whether the scenario passed, which needs every assertion passed and no frame failed;
  - how many frames ran;
  - each assertion with its line, its text, whether it passed, and the value read or why there is
    none;
  - each screenshot with its name, the frame it was asked for and the eye.
- **SCN-2.5** The same scenario on the same game gives the same result on every run: the
  server's frames have a fixed length, the random source starts at the scenario's seed, the
  client's inputs are the scenario's, and nothing reads the clock.
- **SCN-2.6** `scenario.run` builds the open project and plays the scenario on its program, over the
  game the preview plays. When a screenshot was asked for and the preview host is there, it starts
  the host headless (P3-05) on the same map and pauses it. For each screenshot it then moves the
  player to the kept eye (`player/spawn_at`), steps one frame and takes a `screenshot`. It writes
  the PNG beside the scenario as `<scenario>-<name>.png`. The image is the map seen from where the
  player was, in the host's own world; with no host, the result keeps each screenshot's eye and
  writes no image.
- **SCN-2.7** Before a scenario plays, `scenario.run` and a scenario test (QCT-3.1) put what a game
  on its map reads of the project where the game reads it. That is the mod's folder under the
  project's `build`, as Play does. They put there:
  - the map's BSP when the project compiled it, with its `.lit` and `.ent`, when none is there or an
    older one. The map is the one beside the map open in the editor when that map has the scenario's
    map's name, else the one in the project's `maps`;
  - the project's other files a game reads.

  A map the project did not compile is the game's own. So a scenario on a level made in the project
  plays that level, and plays the open map's newest compile.
- **SCN-2.8** **Withdrawn** (L-172, #1357): it played a scenario as the project's game, which
  in a project whose modules are for different games is not the game of the module played.
  Replaced by SCN-2.9.
- **SCN-2.9** A scenario plays as the game of the module played (PRJ-3.15): `scenario.run`'s, the
  module Play builds and plays; `project.test`'s, the module whose tests run. The scenario follows
  its game:
  - Its program is the file that game's server loads. For QuakeWorld this is `qwprogs.dat` and else
    `progs.dat` (QW-1.1). For Hexen II it is the one `maplist.txt` names for the map (H2-2.4). For
    Quake it is `progs.dat`.
  - The program must have that game's header CRC (PROGS-3.2, QW-1.2, H2-1.1).
  - A Hexen II map is read as Hexen II's BSP29 (H2-10.1). Hexen II's `strings.txt` is loaded, and
    the scenario fails without one (H2-6.1).

  `cargo xtask scenario` takes the game as `--game`, Quake by default, and the engine as `--on`, the
  game's own by default.
- **SCN-2.10** A scenario reads its game's search path as the preview reads it: QuakeWorld's
  (QW-15.1), with the last `-game` folder as the game directory; Hexen II's (H2-8); FS-1's for
  Quake. A QuakeWorld scenario's host runs a new host's startup text as the preview's does. It runs
  `gamedir` with that folder before the map, so the serverinfo's `*gamedir` names it (QW-15.3,
  QW-15.8). It then runs `cl_warncmd 1` (QW-15.11). The first `-basedir` is its `com_basedir`, as
  the search path reads it. A search path that does not open fails with its own message, such as
  H2-8.7's `Unable to find a proper Hexen II installation`.
- **SCN-2.11** A scenario runs in `qs-sim` in the process, with no window and no sound: the map is
  loaded from the game's search path with id's builtin table, the world settles, and each step runs
  in order. Under Quake and Hexen II the client connects in frame 1 and answers each signon stage in
  the next frame as DIFF-16.1 says, so the player enters the game in frame 4. Under QuakeWorld, with
  no schedule (QW-8.5), the client connects out of band in frame 1 with QW-8.5's userinfo, and in
  frame 2 sends `new` and what id's client sends as the server answers it: `soundlist` and
  `modellist` from their first entry, `prespawn` with the map's `checksum2` and `spawn`, each with
  the level's `spawncount`, and `begin` (QW-14.2), as the world's own bots do (BOT-1.2). Its link
  carries them, and the player enters the game in frame
  5. `start` takes effect before the first frame after the player entered. Replaces SCN-2.1.
- **SCN-2.12** A scenario played as FTEQW starts as a preview with no script does. This holds for
  every game:
  - Its search path is FTE's (FS-7, FS-8), in place of the one that SCN-2.10 gives the game.
  - Its program is the one of FTEBI-53.6.
  - Its host runs the commands of the manifest and of the command line (FTEBI-53.1), and has the
    settings of FTEBI-53.3.
- **SCN-2.13** The program of a scenario reads the files of its game as the preview's program does,
  through the builtins that read, list and write files (BUILTIN-18.52, FTEBI-11). A file that the
  program writes goes into the game's folder. When the scenario is over, each changed file is as it
  was before, so the next run starts from the same files. A program that asks such a builtin for the
  date or the time gets the real one, which SCN-2.5 does not cover.
