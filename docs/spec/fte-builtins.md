# FTE's builtins

What FTEQW does around a program that it plays, and what its engine functions do when a program calls them. A project whose
engine is FTEQW has these rules, with the opcodes of [`fte-vm.md`](fte-vm.md). [`builtins.md`](builtins.md) has id's and
vkQuake's functions. The sections of this file land one by one in Phase 9, so their numbers have gaps until then.

**Upstream:** `fte-team/fteqw` at the commit in [`porting.md`](../porting.md#upstreams). Paths are under `engine/`.

## FTEBI-1 Which function a number is

**Source:** `server/pr_cmds.c`, `BuiltinList`, `PR_ResetBuiltins`, `PR_EnableEBFSBuiltin`, `PR_SSQC_MapNamedBuiltin`,
`PR_CheckForQEx`, `PF_Fixme`.

FTE lists its builtins in a table for each kind of program. This section has the server's, `BuiltinList` in
`server/pr_cmds.c`. `cargo xtask engines` writes it to `crates/qc-builtins/src/fte/table.rs` from the source, as FTE's
standard build compiles it. A row whose function is `PF_Fixme` is a builtin that the server does not have.

- **FTEBI-1.1** A server's program has builtin numbers 1 to 1023.
- **FTEBI-1.2** The builtins get their numbers in this order. A number that a later step gives again goes to the later
  one, except in step 4:
  1. Those that the program declares by name, as FTEBI-1.4 says.
  2. Each row has the number of the program's own game, `nqnum`, `qwnum` or `h2num`, when it is not 0.
  3. For a QuakeWorld program `precache_vwep_model` has its extension number, 532.
  4. Each row has its extension number, `ebfsnum`, when no builtin has that number yet and one of these holds:
     - the row is current, and no other current row with a function has the number;
     - the row is obsolete, and no current row with a function has the number.
- **FTEBI-1.4** A function the program declares as builtin 0 is found by its name when the program loads (FTEVM-15.8).
  The first row with that name and a function is given the highest number that has no builtin. No other builtin has a
  number yet, so the first name has 1023, the next 1022, and so on. A name the table does not have stays builtin 0, and
  a developer reads `Unknown ssqc builtin: ` and the name.
- **FTEBI-1.5** A call of a number with no builtin ends the program with `Builtin N:name not implemented.` and
  `Mod is not compatible.`. The name is that of the program's function. For a QuakeWorld program the second line for
  the numbers 83 to 104 is `Mods designed for mvdsv may need pr_imitatemvdsv to be enabled.` instead. When FTE lists
  builtins with that extension number, their names are printed first, after
  `Mod forgot to ensure support for builtin N:name`.
- **FTEBI-1.6** Three things change the numbers that a program starts with:
  - `pr_imitatemvdsv` above 0 gives a QuakeWorld program MVDSV's builtins at MVDSV's numbers, 83 to 103. The engine
    prints a line that says so.
  - `pr_compatabilitytest` other than 0 leaves out step 4 of FTEBI-1.2.
  - A Quake program for the re-release has the re-release's builtins at 79 to 92, `checkextension` at 99, and no other
    extension number. It is one for the re-release when it has a function `ex_centerprint` and none called
    `centerprint`, or when it declares a function as builtin 90 and every one it declares so has `centerprint` in
    its name.

  MVDSV's builtins, and the re-release's, take a number that another builtin has. When `pr_overridebuiltins` is 0 the
  other builtin keeps it. MVDSV's then stop at the first number that another has, and
  `Failed to register all MVDSV builtins` is printed.
- **FTEBI-1.7** The game's file `fte_bimap.txt` changes the numbers last. It has pairs of words, a number and the name of
  a builtin, which has that number from then on. The name `fixme` leaves the number with no builtin. For a name the
  table does not have, `Failed to map builtin %s to %i specified in fte_bimap.txt` is printed.

  FTE writes outside its table for a number that is not 0 to 1023. Ours passes over the pair.

A builtin of FTE's that this project does not have yet ends the program with an error that names it. Phase 9 brings
them, a kind at a time. Until then the re-release's prints, `ex_localsound`, `ex_finaleFinished`,
`ex_CheckPlayerEXFlags` and `ex_walkpathtogoal` do what QuakeSpasm's do (RRE-4).

## FTEBI-2 The engine around them

**Source:** `common/pr_bgcmd.c`, `PR_BIError`, `PF_dprint`; `common/common.c`, `Con_DPrintf`.

- **FTEBI-2.4** An error that a builtin raises itself ends the server with the message. When the setting `developer`
  is not 0 the message is printed instead, the call gives 0, and the program goes on.
- **FTEBI-2.5** `dprint` prints only when the setting `developer` is not 0.
- **FTEBI-2.6** One print writes at most 4094 bytes. The rest of the text is lost, its line end included.
  FTE's `coredump` writes the entities to a file. Here it prints them, each line by itself, so none is lost.

## FTEBI-3 Text

**Source:** `common/pr_bgcmd.c`, `PF_VarString`, `PF_strconv` and its `chrconv_` functions, `PF_strncmp`,
`PF_strncasecmp`, `PF_strpad`, `PF_strtrim`, `PF_chr2str`, `PF_str2chr`, `PF_strreplace`, `PF_strireplace`,
`PF_infoget`, `PF_infoadd`, `PF_strlennocol`, `PF_strdecolorize`; `common/common.c`, `COM_ParseFunString`,
`Info_SetValueForStarKey`, `unicode_encode`, `unicode_decode`, `unicode_strtoupper`.

- **FTEBI-3.1** A builtin that takes any number of strings joins them, 65543 bytes at most. A developer is told of each
  string that makes the text as long as that.
- **FTEBI-3.2** Unless the setting `utf8_enable` is on, a character is a byte.
- **FTEBI-3.3** `strconv` changes letters, then their colour, then the colour of digits and signs, each by its own
  number. `strtolower` and `strtoupper` change the letters a to z, and those of Quake's own character set at 0xe000
  when the text is Quake's. Their result is cut at 8191 bytes, where FTE writes past the end of its buffer.
- **FTEBI-3.4** `strlennocol` counts the characters that show, and `strdecolorize` gives them. What marks a colour, a
  link or a style, such as `^1`, `^x123`, `^&12`, `^m` and `^[`, does not show. `^^` shows one `^`. Marks
  that start with `&` count while the setting `ezcompat_markup` is not 0. A first byte of 1 or 2 does not show, nor does
  one of 3 while `dpcompat_console` is not 0.
- **FTEBI-3.5** `strncmp` with offsets starts in its first string at the first offset. It does not read the second
  offset of its second string, but `strncasecmp` does.
- **FTEBI-3.6** `strpad` puts spaces after the text until it is as wide as the number, or before it for a number below
  0. A text already wider than a number below 0 is given 4095 spaces instead, which leave no room for the text.
- **FTEBI-3.7** `chr2str` gives one byte for a number up to 255. A larger one is written in the text's encoding. Quake's
  has no place for most of them, so they are written as `^U` and four hexadecimal digits.
- **FTEBI-3.8** `strreplace` and `strireplace` look from left to right and do not look again at what they put in. The
  result has at most 4095 bytes. Looking for an empty text changes nothing.
- **FTEBI-3.9** `infoget` and `infoadd` read and change a text of `\key\value` pairs. A new value goes to the end, an
  empty value takes the pair away, and a key or value with a `\` or a `"` changes nothing and prints a message.

## FTEBI-4 Numbers

**Source:** `common/pr_bgcmd.c`, `PF_ftos`, `PF_vtos`, `PF_stof`, `PF_stov`, `PF_stoh`, `PF_utof`, `PF_itof`,
`PF_random`, `PF_min`, `PF_max`; `common/common.c`, `Q_ftoa`.

- **FTEBI-4.1** `ftos` writes a whole number as one. It writes any other with as many decimal places as its size needs
  and without the zeros at the end, unless the setting `pr_brokenfloatconvert` asks for id's way.
- **FTEBI-4.2** `vtos` writes three numbers with six decimal places each, between single quotes.
- **FTEBI-4.3** `stof` reads a number as id's `Q_atof` does: hexadecimal after `0x`, and a character after `'`.
- **FTEBI-4.4** `stov` reads up to three numbers, with or without the first quote, and stops at the second quote or at
  something that is no number. The rest are 0.
- **FTEBI-4.5** `stoh` reads hexadecimal digits, with or without `0x`, up to the first character that is none.
- **FTEBI-4.6** `itof` and `utof` with a shift and a count give that many bits of the number from that bit on.
- **FTEBI-4.7** `random` never gives 0 or 1. With one number it goes up to that number, and with two it goes from the
  first to the second.
  This is the builtin. FTEQCC compiles a call written `random(...)` to an opcode, which can give the first value.
- **FTEBI-4.8** `min` and `max` take two numbers or more, and raise an error for fewer.

## FTEBI-5 Vectors and angles

**Source:** `common/pr_bgcmd.c`, `PF_anglemod`, `PF_anglesub`, `PF_vectorvectors`, `PF_vectoangles`,
`PF_rotatevectorsbyangles`, `PF_rotatevectorsbymatrix`, `PF_changepitch`, `PF_vectoyaw`; `common/mathlib.c`,
`VectorVectors`, `VectorAngles`; `server/sv_move.c`, `World_GetEntGravityAxis`, `World_changeyaw`.

- **FTEBI-5.1** `anglemod` adds or takes 360 until the angle is at least 0 and below 360. It does not round the angle.
- **FTEBI-5.2** `anglesub` gives the first angle less the second, from -180 to 180.
- **FTEBI-5.3** `vectoangles` gives whole precision, where id's gives whole degrees. With a second vector it also gives
  the roll that points the top along that vector. The settings `r_meshpitch` and `r_meshroll` say which way pitch and
  roll go. They are -1 and 1, and Hexen II's roll is -1. The turns of FTEBI-5.5 and FTEBI-5.6 follow them too.
- **FTEBI-5.4** `vectorvectors` gives the direction itself as `v_forward`, a level `v_right` and the `v_up` at right
  angles to both. For a direction straight up or down `v_right` is `'0 -1 0'`.
- **FTEBI-5.5** `rotatevectorsbyangle` and `rotatevectorsbyvectors` turn `v_forward`, `v_right` and `v_up` as they are.
- **FTEBI-5.6** `changeyaw` turns `self` towards `ideal_yaw` by at most `yaw_speed`. An entity with a `gravitydir`
  turns around that direction, and `vectoyaw` with an entity measures around it too. `changepitch` does the same for
  the pitch with `idealpitch` and `pitch_speed`.

## FTEBI-9 Memory

**Source:** `common/pr_bgcmd.c`, `PF_memalloc`, `PF_memrealloc`, `PF_memfree`; `qclib/initlib.c`, `PR_memfree`,
`PR_memrealloc`.

[`fte-vm.md`](fte-vm.md) has the memory itself (FTEVM-25).

- **FTEBI-9.1** `memalloc` gives bytes that are 0, one at least and 16777216 at most. `memrealloc` keeps the bytes the
  block had, and for address 0 it is `memalloc`. Either raises an error when it gets no memory (FTEBI-2.4).

  `memfree` gives a block back, and for address 0 it does nothing. For an address that is no block's it prints one of
  these, and the program goes on. `memrealloc` prints the same, and gets no memory:
  - `pointer lacks marker - double-freed?`, when no block in use starts there;
  - `pointer invalid - out of range`, when the 8 bytes before the address are not in memory;
  - `unable to free the non-null empty string constant`, when the same is so and an empty string is at the address.

## FTEBI-10 Words and formats

**Source:** `common/pr_bgcmd.c`, `PF_ArgC`, `tokenizeqc`, `PF_Tokenize`, `PF_tokenize_console`,
`PF_tokenizebyseparator`, `PF_argv_start_index`, `PF_argv_end_index`, `PF_ArgV`, `PF_argescape`,
`PF_sprintf_internal`; `common/common.c`, `COM_StringParse`, `COM_ParseCString`, `COM_QuotedString`, `unicode_strpad`.

- **FTEBI-10.1** `tokenize` cuts a text at its spaces, and any byte up to 32 is a space. Each of `{}()[]:,;` is a word
  of its own. A text in `"` or in `'` is one word, and `""` between two `"` is one `"`. `//` starts a comment, and the
  end of the comment's line is a word. A text may have any number of words.
- **FTEBI-10.2** `tokenize_console` cuts as the console does. Only spaces part its words, `'` is a letter, and `/*`
  starts a comment too. After `\"` the word has C's escapes. When the setting `dpcompat_console` is not 0, `\"` and `\\`
  between quotes are one `"` and one `\`, and this holds for `tokenize` too.
- **FTEBI-10.3** `tokenizebyseparator` cuts at any of up to 7 texts, and the first given that matches is the one used.
  Two separators in a row have an empty word between them. An empty text has no words. An empty separator is never
  found, where FTE would add words until its memory ends.
- **FTEBI-10.4** A word below 0 counts from the last. A word that is not there is the null string for `argv`, and -1 for
  `argv_start_index` and `argv_end_index`.
- **FTEBI-10.5** `argescape` puts a text in quotes, so that `tokenize` makes one word of it. A text with a `"` or a line
  end is written with C's escapes after `\"`. The result is at most 8191 bytes.
- **FTEBI-10.6** `sprintf` reads a format as BUILTIN-18 says. Its result has up to 65535 bytes.
- **FTEBI-10.7** A directive that is wrong ends the result, and the console gets the rest of the format from its `%`.
- **FTEBI-10.8** When texts are in UTF-8, the width and the precision of `%s`, `%S` and `%c` count characters. With `#`
  they count bytes, and `%c` writes one byte.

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
