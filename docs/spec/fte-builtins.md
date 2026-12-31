# FTE's builtins

What FTEQW does around a program that it plays, and what its engine functions do when a program calls them. A project whose
engine is FTEQW has these rules, with the opcodes of [`fte-vm.md`](fte-vm.md). [`builtins.md`](builtins.md) has id's and
vkQuake's functions. The sections of this file land one by one in Phase 9, so their numbers have gaps until then.

**Upstream:** `fte-team/fteqw` at the commit in [`porting.md`](../porting.md#upstreams). Paths are under `engine/`.

## FTEBI-53 How a game starts

**Source:** `client/cl_main.c`, `CL_ExecInitialConfigs`; `common/common.c`, `COM_ParsePlusSets`; `common/cmd.c`,
`Cmd_Exec_f`, `Cmd_set_f`; `common/cvar.c`, `Cvar_LockDefaults_f`, `Cvar_PurgeDefaults_f`, `Cvar_Reset_f`; `common/fs.c`,
`FS_ChangeGame`; `server/pr_cmds.c`, `Q_InitProgs`; `server/sv_main.c`, `SV_StartInitialMap`.

FS-7 says how the game's files are found, and what its manifest gives.

- **FTEBI-53.1** A new host runs these commands before its first level, in order:
  1. `unbindall`, and the aliases `restart_ents`, `startmap_sp`, `+attack2` and `-attack2`.
  2. `cl_warncmd 0`.
  3. The commands of the game's manifest.
  4. Each `+set`, `+seta`, `-set` or `-seta` of the command line that has two words, and each `-exec` that has one.
     FTE never reads an `-exec` whose word is the last of the command line.
  5. The game's own files, as the list below says.
  6. `exec frontend.cfg`, when the game has the file.
  7. `cl_warncmd 1`, then the settings of the command line again.

  The game's own files are the first of these that fits. "As near" compares how deep in the search path a file is
  (FS-9).
  - `quake.rc`, when it is as near as `default.cfg` and `hexen.rc`, or nearer.
  - `hexen.rc`, when it is as near as `default.cfg`, or nearer.
  - `default.cfg`, `config.cfg` and then `autoexec.cfg`. Without a `default.cfg` the last is not run.

  FTE also runs `cvar_purgedefaults`, `cvarreset *`, `showpic_removeall` and `register_bestweapon reset`. Ours does not,
  because a new host has nothing that they would change. FTE makes `restart` an alias of `map_restart`, and in ours it is
  a command that does the same. FTE gives `sv_gamedir` the game's folder, which FTEBI-53.3 says in other settings. A host
  that starts on a map with no script runs only the manifest's commands and the command line's.
- **FTEBI-53.2** `exec` puts the text of a file before the commands that wait. These rules hold:
  - A name with no such file is looked for again with `.cfg` after it. When neither is there, `couldn't exec %s` is
    printed.
  - A name that starts with `./` or `../`, or with `\` in place of the `/`, is refused with `%s: %s is an invalid path`.
  - `execing %s` is printed only while `cl_warncmd`, `developer` or `dpcompat_console` is on. FTE makes the name a link.
    Ours prints the name alone.
  - A mark of UTF-8 at the start of the file is passed over.
  - Quake's own `default.cfg`, known by its size and its MD4 sum, is replaced by FTE's keys. So is a missing one. Hexen
    II's own is kept, and FTE's keys follow it.
  - After any `default.cfg` come the manifest's commands for it, then `cvar_lockdefaults 1`.

  The console tells of an unknown command only while `cl_warncmd` or `developer` is on.
- **FTEBI-53.3** These settings say what the game is:
  - `com_fullgamename` and `fs_gamename` have its title.
  - `com_protocolname` and `com_gamename` have the name of its protocol. This and the title are `FTE` for a game that no
    manifest describes.
  - `fs_game` and `game` have its folder's name.
  - `fs_gamepath` and `fs_gamedir` have where that folder is.
  - `fs_basepath`, `fs_basedir`, `fs_homepath` and `fs_homedir` have the base folder, with a `/` at the end.

  In FTE the names of a line are two names of one setting. Ours are settings of their own with the same text.
- **FTEBI-53.4** A setting has the text that it goes back to. These commands use it:
  - `cvar_lockdefaults` makes that text what the setting is now.
  - `cvar_purgedefaults` makes it what the engine made the setting with. A setting of the game's own keeps its text.
  - `cvarreset` sets each setting whose name fits a pattern, with `*` and `?`, to that text. Its option `-u` prints the
    help, as `-h` does, because of a missing `break` in FTE. It leaves `cl_warncmd` and `fs_game` alone.

  FTE's `cvar_lockdefaults` passes over the settings that are cheats. Ours marks none as a cheat, so it locks them all.
  FTE's option `-g` chooses settings by their group. Ours keeps no groups, and refuses the option.
- **FTEBI-53.5** The files of nQuake are changed as they are run, because they are for another engine:
  - A file that starts with `// This is nQuake's Frogbot config` is refused.
  - A file is nQuake's when one of the comments at its head has `nQuake` or `N Q U A K E`. A `^` and the letter after it
    become that letter in the other colour, and `exec configs/config.cfg` at the start of a line becomes
    `exec config.cfg`. An `echo` at the end tells how many changes there were.
  - A changed `default.cfg` is replaced by FTE's keys while `cl_warncmd` is off. A changed `quake.rc` or `autoexec.cfg` is
    not run then.
- **FTEBI-53.6** A level's program is in the first of these files that is there:
  1. The one that the setting `sv_progs` names, or `progs`, which is its other name. The name has fewer than 64
     characters and does not start with `*`. A name with no extension gets `.dat`.
  2. The one that `maplist.txt` gives the map, when that file is as near as the program of step 3, or nearer. The file is
     read as H2-2.4 says.
  3. The nearer of `progs.dat` and `qwprogs.dat`. When they are as near as each other it is the game's own (QW-1.1).
  4. `qwprogs.dat`, then `progs.dat`.

  Step 3 differs from FTE's. Of two files as near as each other FTE takes `qwprogs.dat` for a `deathmatch` game with no
  `-game` on the command line, and `progs.dat` for any other. Our host is always told which game it plays.

  FTE reads the program after the commands of FTEBI-53.1. Ours reads it before them, and loads the level again when they
  leave settings that choose another.
- **FTEBI-53.7** A game with no map named opens on the map of the alias `startmap_sp`, or on the first of `start`, `demo1`
  and `c0a0` that is there. The alias starts as `map start`, and the manifest may give another. FTE
  tries two more aliases before it, `dedicated_start` on a server with no player of its own and `startmap_dm` for a
  deathmatch. Ours reads neither. Hexen II in a window opens its menu over that map (H2-27.15),
  because the player picks a class there.
- **FTEBI-53.9** Not FTE's: the preview host has a `config.cfg` of its own for each mod, as it has for each of its other games
  (INPUT-4.5). It is `quakec-engine-fteqw-` and the last `-game` folder, in small letters, with `.cfg`. With no `-game` it
  has the name of the base folder. A character that is no letter, digit, `-` or `_` becomes `_`. `default.cfg` is the game's, so that the keys its programs need are bound.
  FTE saves its settings in the game's folder. What it does with a game's own `config.cfg` when a nearer folder has another
  `default.cfg` therefore has no part here.

  A game with no `gfx.wad` starts without the pictures of that file.
- **FTEBI-53.10** The header of the program tells which game's definitions it has: Quake's, QuakeWorld's or Hexen II's
  (`PR_SSQC_CheckHeaderCrc`). A host that starts takes the game of the first level's program. What the user named counts only
  when the header tells none of the three.

  FTE looks again at each level. Ours keeps the first level's game, so all the programs of a mod must be of one game.
- **FTEBI-53.11** `set`, `seta` and `set_tp` give a setting its text, and make the setting when there is none:
  - The text is the third word when that word is in quotes.
  - Any other text is the rest of the line, up to a `//`, without the white space at its end.
  - With no name or no text, `%s %s <value>` is printed with the command and the name, or `<var>` for no name.
  - A setting that `seta` has set is saved in the host's `config.cfg`, as a line of `seta`. Its text
    is in quotes, unless the text has a quote in it.
  - A `$` in the text stays as it is. FTE puts the text of the setting that it names there.
