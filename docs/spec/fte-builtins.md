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
them, a kind at a time.

## FTEBI-2 The engine around them

**Source:** `common/pr_bgcmd.c`, the settings at its top, `PR_BIError`, `PF_dprint`, `PF_Common_RegisterCvars`;
`common/common.c`, `Con_DPrintf`; `common/cvar.c`, `Cvar_FindVar`; `server/sv_main.c`, `server/sv_phys.c` and
`server/pr_cmds.c`, their settings; `server/sv_user.c`, `SV_UserFriction`, `SV_Pause_f`.

- **FTEBI-2.1** The settings that FTE's server and its builtins read exist from the start, each with FTE's first value.
  The manifest's commands then set some of them for the game that was found (FTEBI-53.1). For Quake they set
  `com_parseutf8` to 0, and for Hexen II to -1. `lang` starts empty, where FTE gives it the computer's language.
- **FTEBI-2.2** A server has room for 16384 models and 4096 sounds, number 0 of each included.
- **FTEBI-2.3** What a program writes for everyone, for `multicast` or for those who come in later has room for 65536
  bytes, and a program that writes more ends. What may be lost has the size of its protocol (NET-6.11). FTE gives it
  1024 bytes, which is the size of id's protocol alone. In a game of QuakeWorld's every message has QuakeWorld's size.
- **FTEBI-2.4** An error that a builtin raises itself ends the server with the message. When the setting `developer`
  is not 0 the message is printed instead, the call gives 0, and the program goes on.
- **FTEBI-2.5** `dprint` prints only when the setting `developer` is not 0.
- **FTEBI-2.6** One print writes at most 4094 bytes. The rest of the text is lost, its line end included.
- **FTEBI-2.7** A setting that the game's own server also has starts at FTE's value. The exceptions are
  `skill`, `coop`, `teamplay` and `deathmatch`, which start as the host starts a game. A setting whose text is
  empty counts as 0, but for two of them:
  - `pm_edgefriction` counts as 2.
  - `pausable` lets a player pause, except in deathmatch.
- **FTEBI-2.8** Some settings have a second name, and both names are the same setting:

  | The name | Its second name |
  | --- | --- |
  | `bgmvolume` | `musicvolume` |
  | `com_fullgamename` | `fs_gamename` |
  | `com_protocolname` | `com_gamename` |
  | `fs_basepath` | `fs_basedir` |
  | `fs_game` | `game` |
  | `fs_gamepath` | `fs_gamedir` |
  | `fs_homepath` | `fs_homedir` |
  | `lang` | `prvm_language` |
  | `maxpitch` | `sv_maxpitch` |
  | `minpitch` | `sv_minpitch` |
  | `pm_airstep` | `sv_jumpstep` |
  | `pm_edgefriction` | `edgefriction` |
  | `pm_stepheight` | `sv_stepheight` |
  | `pr_maxedicts` | `max_edicts` |
  | `s_doppler` | `snd_doppler` |
  | `s_doppler_max` | `snd_doppler_max` |
  | `s_doppler_min` | `snd_doppler_min` |
  | `s_localvolume` | `snd_localvolume` |
  | `s_nominaldistance` | `snd_soundradius` |
  | `sv_gameplayfix_multiplethinks` | `sv_gameplayfix_multiplethinksperframe` |
  | `sv_nqplayerphysics` | `sv_nomsec` |
  | `sv_progs` | `progs` |
  | `volume` | `s_volume` |
- **FTEBI-2.10** `pr_maxedicts` is how many entities the next level has room for. Ours has room for 32000 at most
  (NET-6.12), where FTE has as many as the setting says.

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

## FTEBI-6 String buffers

**Source:** `common/pr_bgcmd.c`, `PF_buf_create`, `PF_buf_del`, `PF_buf_getsize`, `PF_buf_copy`, `PF_buf_sort`,
`PF_buf_implode`, `PF_bufstr_get`, `PF_bufstr_set`, `PF_bufstr_add_internal`, `PF_bufstr_free`, `PF_buf_cvarlist`,
`PF_bufstr_find`, `domatch`; `common/common.c`, `wildcmp`.

A string buffer is a list of texts, some of whose places are empty. A number below 0 for a buffer or a place names none,
as C's conversion to a `size_t` gives on id's machine.

- **FTEBI-6.1** `buf_create` gives the lowest free handle from 1 on. It gives -1 for a type other than "string".
- **FTEBI-6.2** `bufstr_add` puts a text in the first empty place, or after the last when its third number is not 0.
  `bufstr_set` puts one at any place up to 1048576.
- **FTEBI-6.3** `buf_implode` joins the texts. It puts nothing between them until one that is not empty has come.
- **FTEBI-6.4** `buf_sort` takes the empty places out, then sorts by the first bytes of each text, or by all of it for a
  length of 0 or less.
- **FTEBI-6.5** `bufstr_find` compares in the way its number asks for: 1 the whole text, 2 its start, 3 its end, 4 any
  part, and any other number a pattern. In a pattern `?` is any character, `*` is any number of them up to a slash, and
  letters match in either case.
- **FTEBI-6.6** `buf_cvarlist` fills a buffer with the sorted names of the settings that match one pattern and not the
  other. A pattern without `*` or `?` matches the start of a name.
- **FTEBI-6.7** FTE's saved game has each buffer whose second parameter of `buf_create` was odd, or was not given
  (`PR_buf_savegame`). Ours has none of them yet. After a load the program has the buffers that its spawn functions made
  as the level loaded, and no others.

## FTEBI-7 Hash tables

**Source:** `common/pr_bgcmd.c`, `PF_hash_createtab`, `PF_hash_findtab`, `PF_hash_add`, `PF_hash_get`,
`PF_hash_getkey`, `PF_hash_delete`, `PF_hash_destroytab`; `qclib/hash.c`, `Hash_Key`, `Hash_Add`.

- **FTEBI-7.1** `hash_createtab` gives the lowest free handle from 1 on. A name that is not in a table gives the third
  parameter of `hash_get`, or 0.
- **FTEBI-7.2** A new value takes the place of the name's newest one. Names match in case, and a table has no empty
  name.
- **FTEBI-7.3** With `HASH_ADD`, and without `HASH_REPLACE`, the new value is one more for the name. `hash_get` gives
  the newest of the type asked for, or the one a number of places after it.
- **FTEBI-7.4** `hash_delete` takes the newest value of a name out and gives it.
- **FTEBI-7.5** `hash_getkey` counts along the table's lists. `Hash_Key` says which list a name is in, and the newest
  name of a list is first. A table asked for with fewer than 4 lists has 64. `hash_getcb` does nothing in FTE.
- **FTEBI-7.6** Table 0 exists without being made and outlives the map. Its values are texts unless a value says
  otherwise.
- **FTEBI-7.7** FTE's saved game has every table of the program (`PR_hash_savegame`). Ours has none of them yet. After a
  load the program has table 0, and those that its spawn functions made as the level loaded.

## FTEBI-8 Settings

**Source:** `common/pr_bgcmd.c`, `PF_Cvar_FindOrGet`, `PF_cvar_string`, `PF_cvar_defstring`, `PF_cvar_description`,
`PF_cvar_type`, `PF_cvar_set`, `PF_cvar_setf`, `PF_registercvar`; `server/pr_cmds.c`, `PF_cvar`; `common/cvar.c`,
`Cvar_FindVar`, `Cvar_Get2`, `Cvar_SetCore`, `Cvar_SetValue`.

- **FTEBI-8.1** Reading or setting a name that no setting has makes one, unless the setting `pr_autocreatecvars` is 0.
  Its text is empty, but `sv_maxairspeed` starts at 30 and `sv_jumpvelocity` at 270. `cvar_type` makes none. A name that
  is empty or has a space, a line end or one of `"`, `^`, `$` and `;` cannot be a setting's.
- **FTEBI-8.2** The letters of a name match in either case. `cvar_setf` writes a number with six decimal places and
  leaves out the zeros at the end.
- **FTEBI-8.3** `registercvar` reads its value only when the program gives flags too. It gives 1 when it made the
  setting, and 0 when there was one or the name cannot be a setting's.
  With flag 32 the setting is saved, with 256 the clients of a QuakeWorld server are told of it, and with 2048 it is
  private. FTE marks a cheat with 16 and a player's own with 512, and ours does nothing for either. The console names
  any other.
- **FTEBI-8.4** `cvar_type` gives the sum of these numbers, and 0 when there is no such setting:
  - 1 for a setting that exists;
  - 2 for a saved one;
  - 4 for a private one, which reads as nothing;
  - 8 for one of the engine's;
  - 32 for one that nothing can set.

  FTE adds 16 for a setting with a description, and `cvar_description` gives the description. Ours keeps none, as an FTE
  that is built with `MINIMAL` does not.
- **FTEBI-8.5** Three names are no settings. Reading `pr_checkextension`, `pr_builtin_find` or `pr_map_builtin` gives
  that builtin its extension number and returns the number. But `pr_checkextension` is 0 when a setting of that name is
  0.
- **FTEBI-8.6** Some of the engine's settings are not for programs. `cvar_type` calls them private. They are of two
  kinds, and `tls_ignorecertificateerrors` is of both:
  - Only the player sets one with the flag `CVAR_NOTFROMSERVER`, such as `log_dir`, `sv_progs` or `addon0`. `cvar_set`
    and `cvar_setf` leave it as it is.
  - No program reads one with the flag `CVAR_NOUNSAFEEXPAND`, such as `rcon_password`. It reads as nothing.
- **FTEBI-8.7** A program cannot set a setting with the flag `CVAR_NOSET`, such as `pr_tempstringsize` or `fs_gamepath`.
  The console says `variable pr_tempstringsize is readonly`.

## FTEBI-9 Memory

**Source:** `common/pr_bgcmd.c`, `PF_memalloc`, `PF_memrealloc`, `PF_memfree`, `PF_memcmp`, `PF_memcpy`, `PF_memfill8`,
`PF_memptradd`, `PF_memstrsize`; `qclib/initlib.c`, `PR_PointerToNative_Resize`, `PR_PointerToNative_MoInvalidate`,
`PF_memgetval`, `PF_memsetval`, `PR_memfree`,
`PR_memrealloc`.

[`fte-vm.md`](fte-vm.md) has the memory itself (FTEVM-25).

- **FTEBI-9.1** `memalloc` gives bytes that are 0, one at least and 16777216 at most. `memrealloc` keeps the bytes the
  block had, and for address 0 it is `memalloc`. Either raises an error when it gets no memory (FTEBI-2.4).

  `memfree` gives a block back, and for address 0 it does nothing. For an address that is no block's it prints one of
  these, and the program goes on. `memrealloc` prints the same, and gets no memory:
  - `pointer lacks marker - double-freed?`, when no block in use starts there;
  - `pointer invalid - out of range`, when the 8 bytes before the address are not in memory;
  - `unable to free the non-null empty string constant`, when the same is so and an empty string is at the address.
- **FTEBI-9.2** A pointer to a temporary string reads only the bytes the string has, less its last. Writing past them
  makes the string longer, up to 1048576 bytes, and it keeps the bytes that it had.
- **FTEBI-9.3** For any other pointer the offset of `memcpy`, `memcmp` and `memfill8` moves the bytes that are checked,
  but not the bytes that are used. All those bytes must be in memory, and one more after them. Address 0 names no bytes.
- **FTEBI-9.4** `memcpy` may copy between bytes that overlap. `memcmp` gives the difference of the first two bytes that
  differ, as unsigned numbers.
- **FTEBI-9.5** `memptradd` raises an error for an offset that is not whole, not a multiple of 4, or below 0.
- **FTEBI-9.6** `memgetval` and `memsetval` count their offset in words. An address outside memory ends the program. Our
  heap has higher addresses than FTE's, so we add the offset as a whole number where FTE adds two floats.
- **FTEBI-9.7** `memstrsize` counts bytes, whatever the text's encoding.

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
  A command of the console itself keeps its first 80 words, and a program's text keeps them all.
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

## FTEBI-11 Files

**Source:** `common/pr_bgcmd.c`, `QC_PathRequiresSandbox`, `QC_FixFileName`, `PF_fopen`, `PF_fclose_i`, `PF_fgets`,
`PF_fwrite_internal`, `PF_fread_internal`, `PF_fresizebuffer_internal`, `PF_fseek64`, `PF_fsize64`, `PF_fcloseall`,
`PF_fcopy`, `PF_frename`, `PF_fremove`, `PF_fexists`, `PF_rmtree`, `PF_whichpack`, `PF_buf_loadfile`,
`PF_buf_writefile`; `common/fs.c`, `FS_FLocateFile`, `VFS_GETS`.

- **FTEBI-11.1** A program's files are in the folder `data/` of the game. A name that does not start with `data/` is
  read there first and then where the name says. A file is always written in `data/`. These names are refused: an empty
  one, one that starts with `/`, and one that has `:`, `\` or `..`. Our files add a few more (FTEBI-53.8).
- **FTEBI-11.2** A `.cfg` file that is in no folder or in `configs/` may have a player's passwords. It is read in
  `data/` only.
- **FTEBI-11.3** `fopen` gives the lowest free handle from 1000 on, and -1 for a file it does not open. Up to 256 files
  are open at once. Mode 0 reads, 1 appends, 2 writes, 3 is an empty file, 4 reads the whole file, and 5 and 6 put it in
  the program's memory. Any other mode, or none, opens nothing. A file to append to that is not there is a new one.
  FTE cuts a name at 255 bytes, and ours does not.
- **FTEBI-11.4** `fgets` gives a line without its line end and without any `\r`, and a byte 0 as the two bytes C0 80. A
  line is at most 4095 bytes. The byte after them is read and lost. At the end of the file it gives the null string. In
  mode 4 it gives the text up to the first byte 0 each time.
- **FTEBI-11.5** A file is written when it is closed, whole. Until then the program and others read what was there. A
  file open to read takes no writing.
- **FTEBI-11.6** `frename` and `fremove` give 0 when they are done, -1 for a refused name and -5 when the file is not in
  `data/`. `frename` makes the folders of the new name. FTE's server for Unix has 0 and -5 of `fremove` the other way
  round. Its client for Linux and its programs for Windows do not.

  `fcopy` gives 0, or -1 when there is nothing to copy, or -2 when it cannot write. FTE's `fcopy` writes the copy to the
  file that it reads, so the copy is never made and the file can be lost. Ours writes the copy.
- **FTEBI-11.7** A file that is still open when the program ends is closed, before the next level's program starts. The
  console says so for one that was open to write, and for any other only to a developer. When the next level does not
  load, this one goes on (CLIENT-12.2), and its program has open again what it had.
- **FTEBI-11.8** `fexists` gives 0 always. FTE asks whether the file is in the first folder it searches, and counts the
  folders from 2. `rmtree` prints that it is not there. `whichpack` gives the name of the pack a file is in, empty for a
  file in no pack, and with flag 2 the path of the pack or the folder.
- **FTEBI-11.9** `fseek` and `fsize` give the place or the size that was, and change it when the new one is not below 0.
  A file that is written may be longer after `fsize`, and the bytes between are 0 or what the file had there. Our files
  have at most 268435456 bytes.
- **FTEBI-11.10** `fread` and `fwrite` give the number of bytes they moved. Only a file open in mode 0 is read. An
  address outside memory raises an error.
- **FTEBI-11.11** `fgets` of a file in the program's memory gives its address. In mode 6 the file is written back when
  it is closed. The third parameter of `fopen` is the least size of the memory, and the size never grows after that.
- **FTEBI-11.12** `buf_loadfile` adds a file's lines to a buffer, each up to 8191 bytes. `buf_writefile` writes texts of
  a buffer as lines, from a first place on. Without a count, it leaves out as many at the end as it skips at the start.
- **FTEBI-11.13** FTE opens a connection for an address such as `tcp://` when there is no mode. Ours opens none, and
  gives -1 as FTE does when `pr_enable_uriget` is 0.

## FTEBI-12 Searches for files

**Source:** `common/pr_bgcmd.c`, `PF_search_begin`, `search_enumerate`, `search_close`, `PF_search_getfilename`,
`PF_search_getfilesize`, `PF_search_getfilemtime`, `PF_search_getpackagename`, `PF_search_fopen`; `common/fs.c`,
`COM_EnumerateFilesPackage`, `FS_WhichPackForLocation`; `server/sv_sys_unix.c`, `Sys_EnumerateFiles2`.

- **FTEBI-12.1** `search_begin` gives the lowest free handle from 0 on, and -1 for a refused pattern. A pattern is
  refused when it is empty, starts with `..`, `/` or `\`, or has a `:` without flag 16.
- **FTEBI-12.2** Each folder of a pattern matches one folder of a path, as `buf_cvarlist`'s patterns do. A folder is
  found too, with a `/` at its end. A name that starts with `.` is not found. Our order in a folder is by name, where
  FTE's is the disk's.
- **FTEBI-12.3** The search goes through the folders and packs in the order that the engine reads them. A path that was
  found is not found again, but with flag 4 it is. Flag 16 allows several patterns with `:` between them, and flag 32
  sorts the paths.
- **FTEBI-12.4** A number that the search has no file for gives the null string or 0. `search_getfilemtime` gives a
  local time as `2024-01-31 23:59:59`, and nothing for a file in a pack.
- **FTEBI-12.5** The fourth parameter chooses one pack by its name, and with flag 2 a pack or a folder by its path. With
  flag 8 too, the pack or folder need not be one that the engine reads.
- **FTEBI-12.6** A search that is still open when the program ends is closed, and the console says so to a developer.

## FTEBI-13 Digests and encodings

**Source:** `common/pr_bgcmd.c`, `PF_crc16`, `PF_digest_internal`, `PF_digest_ptr`, `PF_base64encode`,
`PF_base64decode`, `PF_uri_escape`, `PF_uri_unescape`, `PR_GetReadQCPtr`; `common/common.c`, `Base64_EncodeBlock`,
`Base64_DecodeBlock`; `common/crc.c`, `CRC16_Update`, `CRC16_Finish`;
`server/pr_cmds.c`, `PF_sj_strhash`; `common/sha1.c`, `hashfunc_terminate_uint`.

- **FTEBI-13.1** `crc16` gives the CRC of id's `progs.dat` headers (PROGS-4) of the joined text. When its first
  parameter is not 0 the text is in lowercase first.
- **FTEBI-13.2** `digest_hex` gives a digest in lowercase hexadecimal, and the null string for a name it does not know.
  It knows `MD4`, `MD5`, `SHA1`, `CRC16` with the low byte first, and `SHA2-224`, `SHA2-256`, `SHA2-384` and `SHA2-512`,
  which may also be written without the `2-`.
- **FTEBI-13.3** `digest_ptr` does the same for bytes in memory. Bytes that are not all in memory (FTEBI-9.2) are an
  error.
- **FTEBI-13.4** `base64encode` gives bytes in memory in base 64, with `=` where a group of three is not full.
  `base64decode` gives the address of a new block with the bytes and a 0 after them, and writes how many there are into
  its second parameter. It takes `-` for `+` and `_` for `/`, and any other byte that is no digit counts as 0. It passes
  over bytes below the space before the first two digits of a group. A `=` in place of the third or the fourth digit
  ends the text. FTE's server reads from address 0 when the bytes to encode are not in memory, and stops. Ours gives an
  empty text.
- **FTEBI-13.5** `uri_escape` writes every byte but letters, digits, `.`, `-`, `_` and `~` as `%` and two uppercase
  digits, until the text has 8188 bytes. `uri_unescape` does the reverse up to 8190 bytes. It keeps a `%` that has no two
  digits after it.
- **FTEBI-13.6** `strhash` gives a number for a text. The number is the exclusive or of the four numbers of its MD4 digest.

## FTEBI-14 The engine

**Source:** `common/pr_bgcmd.c`, `PF_strftime`, `PF_gettimed`, `PF_gettimef`, `PF_calltimeofday`, `PF_isfunction`,
`PF_callfunction`, `PF_uri_get`, `PF_netaddress_resolve`, `PF_localcmd`, `PF_error`, `PF_break`, `PF_traceon`,
`PF_traceoff`; `common/common.c`, `COM_TimeOfDay`; `common/cmd.c`, `Cbuf_AddText`; `common/net_wins.c`,
`NET_StringToAdr2`, `NET_AdrToString`; `qclib/initlib.c`, `PR_FindFunc`; `server/sv_init.c`, `SV_SpawnServer`.

- **FTEBI-14.1** `strftime` writes the time as C's `strftime` does in the C locale. It is local time when the first
  parameter is not 0, and UTC when it is 0. A text of 8192 bytes or more is empty. Ours keeps a conversion that C does
  not have as it is written.
- **FTEBI-14.2** `gettime` and `gettimed` give the time by a clock that their parameter chooses. Clock 1 is the
  computer's, in whole milliseconds. Any other is how long the server had run when the frame began, which counts the two
  frames that a level settles in. Without a parameter it is clock 0.
- **FTEBI-14.3** `isfunction` tells whether the program has a function of a name. `callfunction` runs the function that
  its last parameter names with the parameters before it, and does nothing when there is none. When a global of type
  function has the same name, the function that the global holds is meant. `calltimeofday` runs the function
  `timeofday`, if there is one, with the second, minute, hour, day, month from 0, year, and a text such as `Wed Jan 31,
  23:59:59 2024`.
- **FTEBI-14.4** `uri_get` makes a request and `netaddress_resolve` asks for the address of a name. Ours does neither.
  `uri_get` prints that the address is blocked and gives 0, as FTE does when `pr_enable_uriget` is 0.
  `netaddress_resolve` knows only the game's own server, as FTE does when `net_enabled` is 0. That server is
  `internalserver`, which has port 0, or `QLoopBack` with the port after a `:` or the second parameter.
- **FTEBI-14.5** `localcmd` adds the joined text to the commands that the console runs next, as long as they stay below
  65536 bytes together. `host_framerate 0` with a line end is `sv_mintic 0` instead.
- **FTEBI-14.6** `error` prints its text, then ends the server with `Program error:` and the text. For a developer it
  prints `break statement` instead and the program goes on. `break` prints the same. Each time FTE also lists the
  functions that run, which ours does not. `traceon` and `traceoff` change nothing that is seen without a debugger.
- **FTEBI-14.7** `ignore` and the builtins that FTE's server only knows by name, such as `getsoundtime`,
  `set_extra_flags` and `js_run_script`, do nothing and give 0.
- **FTEBI-14.8** `printfloat` and `printvec`, which are Hexen II's, print a text for a developer with a value in the
  place of each `%s`. A vector is written as `'1 2 3'`. The text has at most 2047 bytes. A `%s` stays as it is when the
  text with the value in it and two bytes more would not fit in 2048.

## FTEBI-15 Entities

**Source:** `common/pr_bgcmd.c`, `PF_FindString`, `PF_FindFlags`, `PF_FindFloat`, `PF_FindList`, `PF_findchain`,
`PF_findchainflags`, `PF_findchainfloat`, `PF_findradius`, `PF_findradius_list`, `PF_nextent`, `PF_Spawn`,
`PF_respawnedict`, `PF_WasFreed`, `PF_num_for_edict`, `PF_edict_for_num`, `PF_copyentity`, `PF_entityprotection`,
`PF_touchtriggers`; `server/pr_cmds.c`, `ED_Spawned`, `ED_CanFree`, `PF_Remove`, `PF_RemoveInstant`, `PF_makestatic`,
`PF_setorigin`, `PF_setsize`, `PF_setmodel_Internal`; `server/sv_user.c`, `SV_SetUpClientEdict`; `qclib/pr_edict.c`,
`ED_Alloc`, `ED_AllocIndex`, `ED_Free`.

- **FTEBI-15.1** A new entity takes the first number that is free, when either of these holds:

  - It was freed in the first 2 seconds.
  - It was freed more than half a second ago.

  Without one it takes the next number. When only the last number of all is left, it takes any that is free. When there
  is none, the server ends with `ED_Alloc: no free edicts (max is %i)`.
- **FTEBI-15.2** A new entity's fields are 0 but for these, which every program has (FTEBI-16.9). The four `dimension_`
  fields are the global `dimension_default`, or 255 without it. `drawflags` is 96, but not in Hexen II. `Version` and
  `uniquespawnid` count the entities that had its number. A player's entity starts with the same when the player
  enters the game.
- **FTEBI-15.3** `find`, `findfloat` and `findflags` give the first entity after another whose field matches, or the
  world. Texts match when they are the same byte for byte, numbers when their bits are, and flags when any bit is in
  both. `find` with an empty text finds a field that is not set. A field that no entity has is an error.
- **FTEBI-15.4** `findchain`, `findchainfloat` and `findchainflags` give the last entity that matches. Each one's
  `chain` is the one that matched before it, or the field that the third parameter names is. The first one's is the
  world. A field that is not set matches no text.
- **FTEBI-15.5** `find_list` gives an array of the entities whose field has a value of a type, in the order of their
  numbers, with the world after them. It writes how many there are into its fourth parameter. For a type that it does
  not know it gives 0. By text it passes over an entity that is protected (FTEBI-15.8).
- **FTEBI-15.6** `findradius` chains the entities that are no farther than a radius, measured to the middle of their
  box. With `sv_gameplayfix_findradiusdistancetobox` it measures to the nearest point of the box. It passes over an
  entity that is not solid and has not flag 16384, but not with `sv_gameplayfix_blowupfallenzombies`. `findradius_list`
  gives an array of those that also touch the box of the radius. It measures from the box as if it stood at the map's
  origin. It passes over an entity that was never linked into the map. FTE's array is in the order of its area grid, and
  ours is by number.
- **FTEBI-15.7** `respawnedict` clears the entity of a number and makes it new, whether it was free or not. It writes
  whether it was in use into its second parameter. The numbers below it that were never used become free. A number past
  the most is an error that ends the server.
- **FTEBI-15.8** `entityprotection` with 1 makes an entity one that no statement and no builtin may write, and with 0
  one that they may. Any other number changes nothing. It gives the number back. Without it, only the world is
  protected, once the map has started. `setorigin`, `setsize` and `setmodel` leave a protected entity as it is, and the
  console says so. `setsize` and `setmodel` do the same with a free one. In Hexen II only a developer hears that
  `setsize` had a free one.
- **FTEBI-15.9** `remove` frees an entity. It clears what id's `ED_Free` clears (EDICT-7.1), and `pvsflags` and
  `SendEntity`. The entity keeps its other fields, but QuakeWorld's server clears its `classname` too, and with
  `pr_imitatemvdsv` its `health` and `impulse`. `removeinstant` does the same, but the number may be taken again at
  once. `makestatic` frees its entity as `remove` does. The world and the entities of players are never freed. That
  holds for the entities of a map too, so the world stays when the program has no `worldspawn`.
- **FTEBI-15.10** `copyentity` copies every field of an entity to another, or to a new one without a second parameter,
  and links it. It gives that entity. An entity that is free or protected is an error.
- **FTEBI-15.11** `touchtriggers` links an entity, `self` without a parameter, and runs the `touch` of the triggers that
  it is in. With a second parameter it moves the entity there first.

## FTEBI-16 Fields and values as text

**Source:** `common/pr_bgcmd.c`, `PF_numentityfields`, `PF_findentityfield`, `PF_entityfieldref`, `PF_entityfieldname`,
`PF_entityfieldtype`, `PF_getentityfieldstring`, `PF_putentityfieldstring`, `PF_loadfromfile`, `PF_loadfromdata`,
`PF_writetofile`, `PF_generateentitydata`, `PF_parseentitydata`, `PF_eprint`, `PF_coredump`; `qclib/pr_edict.c`,
`PR_UglyValueString`, `PR_ValueString`, `ED_ParseEval`, `ED_ParseEpair`, `ED_ParseEdict`, `PR_SaveEnt`, `PR_RestoreEnt`,
`PR_SaveEnts`, `PR_SaveCallStack`, `ED_WriteGlobals`; `qclib/qcc_cmdlib.c`, `QCC_COM_Parse`.

- **FTEBI-16.1** Each field has a place in a list, which `numentityfields` counts. `entityfieldname`, `entityfieldtype`
  and `entityfieldref` give the name, the type and the field itself of a place. For a place past the end they give the
  null string and 0. `findentityfield` gives the place of a name, or 0. The list has the fields of the engine first
  (FTEBI-16.9), then the program's vectors, then the rest. After a vector come its three parts. FTE also lists the
  field without a name that qcc writes first. Ours leaves it out, because nothing can use it.
- **FTEBI-16.2** The text of a value is what a saved game has:

  - A float or a double without a fraction is a whole number, and any other has six digits after the point.
  - A vector is its three parts with a space between them. When each is a whole number they are written so, and else as
    C's `%g` has them.
  - A string has `\n`, `\"`, `\\` and the like for the characters that would end it.
  - A function is `0:` and its name. A field is its name. An entity is its number.
  - A pointer is in hexadecimal.
- **FTEBI-16.3** `putentityfieldstring` sets a field from a text, and gives 1 when the text was right. A function may
  have the number of its program and a `:` before it. A name that nothing has prints `Can't find function %s`, and the
  field stays. An entity may have `entity ` before its number. A vector takes the parts that there are, and the others
  are 0.
- **FTEBI-16.4** A number is read as C reads it, up to the first character that is none of it. A whole number may be in
  octal or hexadecimal.
- **FTEBI-16.5** `generateentitydata` gives an entity as `{`, a line `"name" "value"` for each field that is not 0, and
  `}`. The fields for one part of a vector, whose names end in `_x`, `_y` or `_z`, are not in it. The text has at most
  65535 bytes. `writetofile` writes it to an open file, and `eprint` prints it after `Entity %i:`.
  The console shows the start of it (FTEBI-2.6).
- **FTEBI-16.6** `parseentitydata` sets an entity's fields from such a text, from an offset on, and leaves the others as
  they are. It gives the offset after the `}`. A name that no field has, or that starts with `_`, is passed over.
  `loadfromdata` and `loadfromfile` make a new entity for each one in a text, and run nothing. They give -1 when there
  is no text, else 0. A text that ends before the `}` is where FTE's server stops. Ours prints the reason and gives 0.
- **FTEBI-16.7** `getentityfieldstring` gives the text of a field, and the null string for one that is not set. It tests
  only the first part of a vector, so `'0 2 3'` counts as not set. For a double, it tests the first half. A `drawflags`
  of 96, a `dimension_` field of 255 and `uniquespawnid` count as not set too, and so does 0 in any of them.
- **FTEBI-16.8** `coredump` writes the file `core.txt` with the functions that run, the globals of each program that a
  saved game keeps, and every entity. The values of locals are the ones that they have now. FTE takes a caller's from
  the wrong place of its stack. A global that holds the function of its own name, or none, is left out. FTE writes one
  that holds none when the program has 32-bit statements. It reads back as the same value.
- **FTEBI-16.9** FTE gives the entities of every program the fields that its engine reads, such as `gravity`, `scale`
  and `alpha`, whether the program declares them or not. They are `comqcfields`, `comextqcfields` and `svextqcfields` of
  `server/progdefs.h`, in that order.
  - A map, a saved game and a builtin find such a field by its name.
  - A field that the program declares itself is the same field.
  - The server tells a player of the items in `items2` only when the program declares that field.
  - The text of a level's world is in `message`, and the engine's own field of that kind is named `_message`.

## FTEBI-17 JSON

**Source:** `common/json.c`, `JSON_Parse`, `JSON_ParseNode`, `JSON_ParseString`, `JSON_SkipWhite`, `JSON_ReadBody`.

- **FTEBI-17.1** A text has one value, and none when the text is wrong. FTE reads a `.framegroups` file so
  (FTEMDL-5.2). It differs from the JSON standard in these ways:

  - Comments of C and C++ are blanks, and a UTF-8 byte order mark may be first.
  - A list or an object may have a `,` after its last value.
  - A key without a `:` is passed over, and so is one whose value is missing at the end.
  - A word without quotes is a number, whatever it is. `true`, `false` and `null` may be in capitals.
  - A blank between a value of a list and the `,` after it is wrong.

  Ours also refuses a value that is inside more than 1000 others, where FTE runs out of stack.
- **FTEBI-17.2** In a string, `\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r` and `\t` are the standard's characters, and any
  other one after a `\` stays with its `\`. A `\u` and four digits is a character, or a half of one, in UTF-8. FTE looks
  for the digits in the text that it is writing and so finds none that are there. Ours finds them. A key is kept as it
  is written.
The builtins that read JSON for a program are issue P10-01 of the plan.

## FTEBI-19 The program's functions and globals by name

**Source:** `common/pr_bgcmd.c`, `PF_externcall`, `PF_externrefcall`, `PF_externset`, `PF_externvalue`,
`PF_setwatchpoint`; `qclib/initlib.c`, `PR_FindFunc`, `PR_FindGlobal`; `qclib/pr_edict.c`, `ED_FindFunction`.

The first parameter of these builtins is a program's number. The game's own is 0. Number -1 is the program that runs, -2
the first program that has the name, and -3 the last. FTEVM-24 says how there come to be several.

- **FTEBI-19.1** The name of a function may start with a program's number and a `:`, which counts instead of the
  parameter. A number over 64 is also said on the console: `Progsnum 65 out of bounds`. When the global of the
  function's name holds no function, there is no function of that name. A builtin runs as part of the first program
  (FTEVM-24.6), so for a name number -1 is the first program too.
- **FTEBI-19.2** `externvalue` gives the global that the joined parameters after the first name, or its address when
  they start with `&`. When there is no such global it gives the function of that name, or 0. For globals, -3 is no
  program.
- **FTEBI-19.3** `externset` sets the global that its parameters from the third on name to its second, and does nothing
  when there is none.
- **FTEBI-19.4** `externcall` runs the function that its second parameter names, and `externrefcall` the function that
  its second parameter is. The function has their other parameters as its first ones. When there is no function of the
  name, the function `MissingFunc` has the name and then the parameters. When there is none of that name either, the
  server ends with `Couldn't find function` and the name.
- **FTEBI-19.5** `setwatchpoint` watches the word at an address (FTEVM-22). It is a float for type 2, a string for type
  1, and a whole number for any other. An address outside the program's memory is `Watchpoint failure`.
- **FTEBI-19.6** A function of another program returns to the program that called `externcall`. FTE does not manage that
  when the function itself calls anything: `callprogs`, which says where to go back to, is then the added program, and
  the caller goes on with the wrong globals. Ours returns to the caller.

## FTEBI-20 The map

**Source:** `common/pr_bgcmd.c`, `PF_getsurfacenumpoints`, `PF_getsurfacepoint`, `PF_getsurfacenormal`,
`PF_getsurfacetexture`, `PF_getsurfacenearpoint`, `PF_getsurfaceclippedpoint`, `PF_getsurfacenumtriangles`,
`PF_getsurfacetriangle`, `PF_getsurfacepointattribute`, `getsurface_clippointpoly`, `getsurface_clippointtri`,
`Mod_GetSurfaceNearPoint`, `PF_checkpvs`, `PF_checkcommand`, `PF_physics_supported`; `gl/gl_model.c`,
`ModQ1_Batches_BuildQ1Q2Poly`, `Mod_LoadTextures`, `Mod_LoadTexinfo`; `common/q1bsp.c`, `Q1BSP_EdictInFatPVS`,
`Q1BSP_ClusterForPoint`.

- **FTEBI-20.1** The faces of an entity's brush model have numbers from 0. The corners of a face are in the order that
  the map's file has them. `getsurfacenumpoints` counts them, and `getsurfacepoint` gives the place of one. In FTE,
  `getsurfacepoint` reads wrong memory for a corner that the face does not have. Ours gives `'0 0 0'`.
- **FTEBI-20.2** A face with `n` corners has `n - 2` triangles. Triangle `i` has the corners 0, `i + 1` and `i + 2`.
- **FTEBI-20.3** `getsurfacepointattribute` gives one of these about a corner:

  - 0 is its place.
  - 1 and 2 are the ways that the texture goes to the right and up. They are along the face and 1 long.
  - 3 is the way that the face looks.
  - 4 is its place in the texture, where 1 is the texture's whole width or height.
  - 5 is its place in the lightmap. It is counted as if each face were alone in a picture of 128 by 128, which is what
    FTE's dedicated server does.
  - 6 is its colour, always `'1 1 1'`.
- **FTEBI-20.4** `getsurfacenearpoint` gives the number of the face that is nearest to a point, or -1 when the entity
  has no brush model. `getsurfaceclippedpoint` gives a point's place on one face. For a map of Quake's, FTE has a sign
  the wrong way round. So a point off the face's plane goes away from the plane by its distance and not onto it. Ours
  does the same. For a map of Half-Life's the point does come onto the face.
- **FTEBI-20.5** For a face that the model does not have, the answer is 0, the null string, `'0 0 0'`, or the point
  itself.
- **FTEBI-20.6** `checkpvs` tells whether an entity that is linked may be seen from a point: whether the point's leaf
  sees one that the entity is in. The answer is yes for an entity that is in more than 32 leaves, and for every entity
  in a leaf when the point is in the solid.
- **FTEBI-20.7** `checkcommand` gives 1 for a command of the console, 2 for an alias, 3 for a setting and 0 for anything
  else. For commands and aliases, the case of the letters counts.
- **FTEBI-20.8** There is no rigid body engine, as in FTE without its plugin. So `physics_supported` gives 0, and the
  other `physics_` builtins do nothing.
- **FTEBI-20.9** `getsurfacetexture` gives the name of a face's texture. A number below 0 is a texture of the file,
  where -1 is the first. A texture that the file does not have is `unnamed` and its number, and 16 by 16. A liquid with
  light on its faces has `#LIT` after its name. FTE's dedicated server loads no textures. So this is what its client
  does.

## FTEBI-21 How things move

**Source:** `server/world.c`, `World_LinkEdict`, `World_TouchAllLinks`, `World_ClipMoveToEntity`, `World_ClipToLinks`,
`World_ClipToEverything`, `World_Move`, `World_PortalCSG`, `World_PointContentsAllBSPs`; `common/q1bsp.c`,
`Q1BSP_TranslateContents`, `Q1BSP_ChooseHull`, `Q1BSP_RecursiveHullCheck`, `Q1BSP_RFindTouchedLeafs`, `Q1BSP_Trace`;
`server/sv_phys.c`, `SV_Physics`, `World_Physics_Frame`, `WPhys_RunEntity`, `WPhys_RunNewmis`, `WPhys_CheckVelocity`,
`WPhys_RunThink`, `WPhys_PortalTransform`, `WPhys_FlyMove`, `WPhys_PushEntity`, `WPhys_Impact`,
`WPhys_Physics_Follow`, `WPhys_CheckWaterTransition`, `WPhys_Physics_Toss`, `WPhys_Physics_Step`, `WPhys_MoveChain`,
`WPhys_Trace_Toss`, `WPhys_Physics_Pusher`, `WPhys_Push`, `WPhys_PushAngles`, `WPhys_CheckStuck`, `WPhys_CheckWater`,
`WPhys_WallFriction`, `WPhys_WalkMove`, `SV_SetMoveVars`; `server/sv_user.c`, `SV_NQPhysicsUpdate`, `SV_Begin_Core`,
`SV_PMTypeForClient`, `SV_RunCmd`, `SV_PostRunCmd`, `SV_UserFriction`, `SV_AirMove`, `SV_WaterMove`, `SV_LadderMove`,
`SV_ClientThink`; `server/pr_cmds.c`, `SV_SetEntityButtons`, `SV_SetSSQCInputs`, `SV_RunFullQCMovement`,
`PF_runclientphys`; `common/pmove.c`, `PM_PlayerMove`, `PM_SlideMove`, `PM_StepSlideMove`, `PM_Friction`,
`PM_AirAccelerate`, `PM_CategorizePosition`, `PM_CheckJump`, `PM_NudgePosition`; `common/pr_bgcmd.c`, `PF_pushmove`.

- **FTEBI-21.1** What fills a place is a set of bits, and more than one can be set. Solid is 1, lava 8, slime 16, water
  32, a ladder 0x4000, what stops only players 0x10000, what stops only monsters 0x20000, a body 0x2000000, a corpse
  0x4000000 and the sky 0x80000000. The sky of a map also stops players and monsters.
- **FTEBI-21.2** A box moves through a brush model as a point does through one of the model's hulls. The hull is chosen
  by the box's size. The move ends 1/32 of a unit before what stops it.
- **FTEBI-21.3** The move tells whether it passed through the open, and whether it passed through a liquid. It also
  tells what stopped it, or what it ended in.
- **FTEBI-21.4** A model or a box that is turned is met as it stands. The move is turned into the model's own place, and
  what it met is turned back.
- **FTEBI-21.5** The linked entities are in a grid over the map, by where their boxes are. An entity too large for its
  squares, or past the edge of the map, is in a list of its own, and so is a portal. The large ones come first in a
  search, and the portals last.
- **FTEBI-21.6** Linking an entity sets `absmin` and `absmax`. They are 1 unit past its box, and 15 units past it to the
  sides for an entity with the flag for items. A turned brush model has a cube that it fits in however it turns.
  Linking also records up to 32 leaves that the entity is in. One that is in more is seen from everywhere. An entity of
  `solid` 0 is not listed for moves when `sv_gameplayfix_nolinknonsolid` is 0.
- **FTEBI-21.7** When an entity that is solid in any way is linked after a move, it touches the triggers it is in. The
  last one linked is touched first. Each one is looked at again just before its turn, since an earlier one may have
  changed it. A trigger of `solid` 22 is touched only when the entity is in its model.
- **FTEBI-21.8** An entity whose `skin` is below 0 is filled with the contents of that number. It stops only a move that
  those contents stop. A corpse, `solid` 5, is filled with a corpse's contents in the same way.
- **FTEBI-21.9** What stops an entity is its `hitcontentsmaski`, or else its `dphitcontentsmask`. When neither is set it
  is the solid, windows and bodies, and with them one of these:

  - what stops monsters, for a monster that slides;
  - what stops players, for anything else that slides and has a width;
  - corpses, for an entity that is not solid or is solid as a box or a model.
- **FTEBI-21.10** A move is not stopped by any of these:

  - the entity that moves, its owner, and what it owns;
  - an entity whose `dimension_solid` shares no bit with the mover's `dimension_hit`;
  - an entity that has no width, for a mover that has one.

  The kind of a move is a number of bits. A move of kind 1 meets only brush models and portals, and one of kind 3 only
  the map. One of kind 2, a missile's, meets monsters with a box of 15 units each way in place of its own.
- **FTEBI-21.11** Of the entities that a move meets, the nearest stops it. A later one that is just as near does not
  take its place, unless the move began in both.
- **FTEBI-21.12** A portal is an entity of `solid` 21. It makes a hole in what is behind it. A move into the hole ends
  at the portal, or at the edge of the hole.

  - The hole reaches half of the portal's `impulse`, less 24 units, to each side of its middle.
  - The portal has to lie within 1/8 of a unit of what it makes the hole in.
  - A portal without a brush model stops a mover by the mover's box. One with a brush model stops only the middle of the
    mover.
- **FTEBI-21.13** These bits in the kind of a move change which entities it meets:

  - 16: triggers and ladders that have the flag 16384 stop it too.
  - 32: it looks at every entity there is, linked or not. One that is not solid, or is a trigger, needs the flag 16384.
  - 128: an entity that it meets does not stop it. Each one's `chain` names the one that it met before.
  - 256: the entity in `other` alone stops it.
- **FTEBI-21.14** The contents at a point are the map's. For a player's depth and for a program that asks, they are the
  brush models' too.
- **FTEBI-21.15** FTE has fields and globals that a program need not have, such as `gravitydir` or `hull`. FTE finds
  each by its name. One the program lacks reads as 0, and a `dimension_` field as 255.
- **FTEBI-21.66** A move given the world as the entity that moves leaves nothing out. Quake's leaves out what the world
  owns, which is every entity with no owner.

### A frame

- **FTEBI-21.16** When `sv_nqplayerphysics` is `auto` or empty, the first of these that is true says what moves the
  players:

  - With `SV_RunClientCommand` in the program, the clients' commands do.
  - With `SV_PlayerPhysics`, the server's frames do.
  - In a program for QuakeWorld, or in a game for more than one player, the commands do.
  - In any other game the frames do.

  Any other text is a number, and the frames move them when it is not 0. In a game for Quake or Hexen II the commands
  move the players of a program with `SV_RunClientCommand` whatever the setting is, and whatever else it has.
- **FTEBI-21.17** A frame moves each entity in order, by its `movetype` cut to a whole number:

  - 0 only thinks.
  - 1 and 8 go through everything.
  - 3 walks, whether it is a player or not.
  - 4 stands or falls.
  - 5, 6, 9, 10, 11, 14 and 33 are thrown or fly.
  - 7 pushes, and so does 13 outside Hexen II, where 13 stands or falls.
  - 12 follows.

  A `force_retouch` of 1 or more links every entity again first, and goes down by 1 each frame. A server does not read
  the program's `physics_mode`, which is a client program's.
- **FTEBI-21.18** An entity is moved once a frame. When it has `customphysics`, that function runs and the engine does
  not move it. `self` is the entity.
- **FTEBI-21.19** A part of a velocity or an origin that is no number becomes 0. A speed over `sv_maxvelocity` is
  brought down by `VectorScale`, a macro. It multiplies x, y and z in turn by `sv_maxvelocity` over the speed, and the
  speed is taken again for each with the parts before it changed. So 600 800 0 with a limit of 500 becomes 300 468.2 0.
  Where the frames move the players, each part is held to the limit by itself.
- **FTEBI-21.20** An entity whose think sets a `nextthink` that is later but still in the frame thinks again in it. With
  `sv_gameplayfix_multiplethinks` 0 it does not. A `nextthink` in the past thinks at the time the frame begins.
- **FTEBI-21.21** An entity that moves into a portal comes out where the portal's `camera_transform` says. The function
  runs twice. First it has the place as its parameter, the velocity in `v_forward`, the rest of the move in `v_right`
  and the way down in `v_up`. Then it has the entity's axes in the three.
- **FTEBI-21.22** An entity that slides goes on along what it meets, four times at most. It keeps the speed it has along
  the planes, and stops when they leave no way on or when it would turn back.
- **FTEBI-21.23** An entity that meets another touches it, and is touched by it. The `trace_` globals tell each of the
  two how they met. An entity of `movetype` 14 that would leave the liquids of the map stays where it is. In Hexen II an
  entity of `solid` 5 goes through a monster or a player, touches it, and goes on. Only the map and
  brush models then stop it.
- **FTEBI-21.24** An entity that follows is where its `view_ofs` is on its `aiment`. It turns with it from the angles
  in its `punchangle`, and its own angles are those of the `aiment` and its `v_angle` together.
- **FTEBI-21.25** An entity that goes into a liquid or out of one makes the sound of `sv_sound_watersplash`. When it has
  `contentstransition`, that function runs with the old and new contents in place of the sound.
- **FTEBI-21.26** What is thrown lands on ground that faces up by more than 0.7. What bounces loses half its speed, or
  keeps the share in `bouncefactor`, and lands when it goes slower than 60 or than `bouncestop` times its gravity.
- **FTEBI-21.27** What stands falls when nothing holds it. When it lands after falling faster than a tenth of
  `sv_gravity`, it makes the sound of `sv_sound_land`. It thinks after it has moved.
- **FTEBI-21.28** The entities of a `movechain` move as far as the entity that they are chained to, 16 at most. One with
  the flag 32768 turns with it. Each that moves runs its `chainmoved`.
- **FTEBI-21.29** `tracetoss` throws the entity on in steps of 0.05 seconds, 200 at most, until it meets something other
  than its second parameter. It falls down the map's z, whatever its `gravitydir` is. `trace_fraction` is 0. The entity
  itself does not move.
- **FTEBI-21.30** A door or a platform moves by its own clock, `ltime`, and stops at its `nextthink`. When its think
  moves or turns it by more than 1/64, it goes there as a push.
- **FTEBI-21.31** A push takes along what stands on the pusher and what the pusher would be stuck in, 8192 entities at
  most. One that is then stuck is tried 1/8 further on, and then where it was. When one of them cannot go, everything
  goes back and the pusher's `blocked` runs.
- **FTEBI-21.32** A pusher that turns takes what is on it round its origin, and turns it as far, 1023 entities at most.
  One that is then stuck is tried where it was, then by a move of its own, and last 1/8 off along each axis. Each one
  that moved then touches the triggers it is in, the last one moved first. A pusher of `movetype` 13 turns alone.
- **FTEBI-21.33** What a pusher leaves stuck does not stop it when any of these is so:

  - It has no width.
  - It is not solid, or is a trigger. It becomes a point at its feet.
  - The pusher's `skin` is below 0. One that turns then leaves what is not solid its size.
- **FTEBI-21.64** `pushmove` pushes an entity by a step and a turn at once, whatever its clock says. It gives 1 when the
  entity went there and 0 when something was in the way.
- **FTEBI-21.65** An entity that the program's `newmis` names runs at once, for a frame of 0.05 seconds. `newmis` is
  then the world. The entity does not run again in that frame. With `sv_gameplayfix_multiplethinks` 0 it does not run at
  once.
- **FTEBI-21.68** The program's `EndFrame` runs once everything has moved. `time` is then when the frame ends, and
  `self` and `other` are the world.

### A player that the frames move

- **FTEBI-21.34** A player that is stuck goes back to its `oldorigin`. When it is stuck there too it goes to the first
  free place near it, from low to high, up to the height of a step.
- **FTEBI-21.35** A player on a ladder has the bit 2 of `pmove_flags`. It is on one when it stands in a ladder's
  contents and has a wall within 24 units in front.
- **FTEBI-21.36** A player that walks falls first, unless it is in water to its waist, on a ladder, or leaping out of
  water.
- **FTEBI-21.37** A player that walks into a wall goes up a step of `pm_stepheight`, and down to what is there. It does
  so in the air only with `pm_airstep`. A player that looks at the wall it runs into is slowed, unless `sv_wallfriction`
  is 0.
- **FTEBI-21.38** Before it moves, a player has its velocity set by its last command: in water, on a ladder, or on the
  ground. With `SV_PlayerPhysics`, the program does this itself.
- **FTEBI-21.39** Friction on the ground is twice as strong for a player whose feet are over a drop.

### A player that commands move

- **FTEBI-21.40** In a game for Quake or Hexen II, a command lasts as long as it is since the client's last one, in
  whole milliseconds. It lasts 250 at most. A command of a QuakeWorld client says itself how long it lasts. A command of
  no time moves nobody, but its buttons and its impulse count.
- **FTEBI-21.41** The command is in the program's `input_` globals: its length, angles, moves, buttons, impulse and
  number.
- **FTEBI-21.42** Bits 0 and 1 of the buttons are `button0` and `button2`. Bit 2 is `button1`, only for a program for
  QuakeWorld and when `pr_allowbutton1` is on. Bits 2 to 18 are `button3` and the others after it, `buttonuse` bit 8 and
  `buttonchat` bit 9 among them.
- **FTEBI-21.43** A program with `SV_RunClientCommand` moves the player itself. That function runs after
  `PlayerPreThink` and the player's think.
- **FTEBI-21.44** Otherwise the engine moves the player between `PlayerPreThink` and `PlayerPostThink`. A command longer
  than 50 milliseconds is done in halves, and its impulse in the first alone. The engine jumps itself, so what a
  program for NetQuake adds for a jump is taken off again.
- **FTEBI-21.45** When a client sends no command, its last one goes on in each frame, for as long as it is since a
  command ran. Its impulse is not done again. FTE means this for a command more than 12 milliseconds old. But it also
  compares that time with -10 as a number without a sign, so that any time passes.
- **FTEBI-21.46** `runstandardplayerphysics` moves any entity as a player, by the command in the `input_` globals. It
  does so in parts of 50 milliseconds at most. It reads no `pm_` setting itself. It has those that the last command of
  any client read, or those of the level's start.
- **FTEBI-21.47** A player's move has these parts, in order: it is brought out of what it is stuck in, it finds the
  ground, it jumps, it is slowed, it goes, and it finds the ground again.
- **FTEBI-21.48** A player that is stuck is moved an eighth of a unit about, then a quarter along each axis, then up to
  the height of a step. When none is free it goes to the last place that was, for a program that is not for QuakeWorld.
- **FTEBI-21.49** A `movetype` of 5 or 33 flies, and 8 goes through everything. One of 0 stands still. A player that
  goes into a portal comes out at an eighth of a unit, and stays in front when it does not fit there.
  With `sv_brokenmovetypes` a client moves as in QuakeWorld, whatever its `movetype` is: as a spectator, dead or alive.
- **FTEBI-21.50** A player that runs into planes goes along them, and along the crease of two. With `pm_walljump` it
  jumps off a wall that it meets at more than 200 while it holds jump, and with 2 it bounces off everything.
  With `sv_pushplayers` it pushes another player that it runs into, by that much of how straight it goes at them.
- **FTEBI-21.51** A player on the ground goes over a step when that takes it further. In the air it needs `pm_airstep`,
  and is slowed by how far it rose. With `pm_stepdown` it stays on the ground down a step.
- **FTEBI-21.52** Friction slows a player on the ground, in water, on a ladder and in flight, each by its own setting.
  It is stronger at an edge, by `pm_edgefriction` or twice.
- **FTEBI-21.53** A jump is 270 upwards, once for each press of the button unless `pm_autobunny` is on. In water it
  swims up. On a ladder it climbs. At an edge, a player in water to its waist leaps out.
- **FTEBI-21.54** In the air a player speeds up by 30 at most along the way it wishes. `pm_bunnyspeedcap` holds the
  speed it gains to that many times its top speed.
- **FTEBI-21.55** The ground is what faces up by 0.7 within a unit below the player. A `movetype` of 31 stands on what
  is nearest below it, in front of it, or round the edge, whichever way that faces.
- **FTEBI-21.56** The model of a player that stands on a wall stands on the wall too, and leans towards where the player
  looks. Any other player that walks looks no further up and down than `minpitch` and `maxpitch`, which are -70 and 80
  when they are not set.

### Entering, and the level

- **FTEBI-21.57** A client's entity starts empty, except for a program for NetQuake, which finds what it left there. The
  engine sets its name, colours, `gravity` 1, `maxspeed` and a `movetype` of 8.
- **FTEBI-21.58** `ClientConnect` and then `PutClientInServer` run when a client enters. A program without
  `PutClientInServer` gets a player of its own size with 100 health. A spectator starts at the first `info_player_start`
  and runs `SpectatorConnect`. A command of no time follows for a new player. None follows for a spectator, nor for a
  player that `ClientReEnter` takes. A game that is loaded runs `RestoreGame` in place of all these.
  Each of them is then told where to look.
- **FTEBI-21.59** A server of a program for QuakeWorld runs as many frames as bring it up to its clock. Each is
  `sv_maxtic` long at most, and there are `sv_limittics` of them at most. No frame is shorter than `sv_mintic`.
- **FTEBI-21.60** A level reads these settings once, when it has settled, and keeps them: `sv_stopspeed`,
  `sv_spectatormaxspeed`, `sv_accelerate`, `sv_wateraccelerate`, `sv_friction`, `sv_waterfriction` and
  `pm_stepheight`. A change shows on the next level. Each command of a client reads the other `pm_` settings.
- **FTEBI-21.61** With `sv_bigcoords` 0 a player moved by commands is put on a grid of eighths before each move. With 1
  it is not, and 1 is what FTE has unless a game says otherwise. When the setting is empty, as FTE has it for Quake,
  there is a grid, unless an entity starts further than 4096 from the middle of the map.

### Where ours differs

- **FTEBI-21.62** Ours differs from FTE in these ways:

  - While a level's first two frames run, FTE has a step height of 0 on the first level and of the last level's on the
    others. Ours has the setting's.
  - A frame of a Quake or Hexen II program is as long as the host makes it. FTE's is never shorter than `sv_mintic` or
    0.013.
  - A Hexen II program reads `light_level`, the crouch button and the chosen item from our client's command. FTE's
    client sends none of them.
  - Ours keeps no count of how much time a client's commands ask for, which FTE does to stop cheats. It does not move
    other players back to where a client saw them either.
- **FTEBI-21.67** Ours differs from FTE in these ways when things move:

  - A push by 0 does not try what is stuck 1/8 further on. FTE divides by 0 there, and the entity's place is then no
    number.
  - When a pusher that turns has nudged one entity (FTEBI-21.32), FTE takes the place of that entity for the step of the
    ones after it. Ours goes on with the pusher's step.

## FTEBI-22 Moves that a program asks for

**Source:** `server/pr_cmds.c`, `PF_svtraceline`, `PF_traceboxdp`, `PF_traceboxh2`, `set_trace_globals`,
`PF_pointcontents`, `PF_pointcontentsmask`, `PF_TraceToss`, `PF_walkmove`, `PF_walkmovedist`, `PF_h2movestep`,
`PF_sv_movetogoal`; `common/pr_bgcmd.c`, `PF_droptofloor`, `PF_checkbottom`; `server/sv_move.c`, `World_CheckBottom`,
`World_movestep`, `World_StepDirection`, `World_NewChaseDir`, `World_MoveToGoal`.

- **FTEBI-22.1** `traceline`, `tracebox` and `tracetoss` move a point, a box or an entity (FTEBI-21.2 to 21.13,
  FTEBI-21.29). Nothing in the map changes. A `traceline` with three parameters is for `self`. One with six has a box in
  the last two. `tracearea` is `tracebox` with the end before the box.
- **FTEBI-22.2** What a move did is in the `trace_` globals that the program has.

  - `trace_fraction` is 1 for a move that began in a solid, when `sv_gameplayfix_honest_tracelines` is 0.
  - `trace_endcontentsf` and `trace_endcontentsi` are the contents as a float and as an int. A program without either
    may have `trace_endcontents`, as a float or an int.
  - `trace_dphitcontents` is the contents by the bits that DarkPlaces has.
  - The ones that say which face was met are 0 for a Quake map.
- **FTEBI-22.3** `pointcontents` gives the number that Quake has for what the map has at a point. `pointcontentsmask`
  gives the bits of FTEBI-21.1. With a second parameter of 0 it counts the brush models that stand in the map too.
  Without one, FTE reads what an earlier call left in its place, and so does ours.
- **FTEBI-22.4** `droptofloor` puts `self` on what is below it, `pr_droptofloorunits` away at most, or 256 when that is
  0. Below is the way of its `gravitydir`. When there is nothing, `self` stays and the answer is 0. One that is stuck is
  tried again as a point at its feet, unless `sv_gameplayfix_droptofloorstartsolid` is 0. When that finds nothing
  either, FTE gives no answer, so the program finds what the last call gave.
- **FTEBI-22.5** `checkbottom` tells whether an entity stands on something. Either the map is solid under each corner of
  its box, or there is ground under its middle and each corner is at most a step lower.
- **FTEBI-22.6** A monster's step may go up or down by `pm_stepheight`, cut to a whole number, or 18 when it is empty.
  The step fails where there is no ground, unless the monster has the flag 1024. Up is away from its `gravitydir`. A
  monster that flies or swims goes up or down by 8 towards its enemy, and one that swims stays in the water.
- **FTEBI-22.7** `walkmove` steps `self` one way, and fails when it is not on the ground, flying or swimming. With a
  third parameter that is not 0, the step sets the `trace_` globals. `walkmovedist` gives how far the step went.
  `movestep` steps by a vector wherever `self` is, goes to no enemy and links nothing.
- **FTEBI-22.8** A monster that chases turns to the way it goes by its `yaw_speed`. It steps only when it faces within
  an eighth of a turn of that way.
- **FTEBI-22.9** `movetogoal` steps `self` on the way it was going. When it cannot go on, or one time in four, it looks
  for a new way to its `goalentity`: straight, along one axis, on as before, any other, and back last. It does nothing
  when it has an enemy and is next to its goal.

## FTEBI-23 Names added late

**Source:** `server/sv_init.c`, `SV_ModelIndex`; `server/sv_send.c`, `SV_StartSound`; `server/pr_cmds.c`,
`PF_precache_sound_Internal`.

- **FTEBI-23.1** A sound that starts and is not in the list is added to it, and the console says
  `WARNING: SV_StartSound: sound` and the name, and `not precached`. Each client is told of it (FTEBI-30.3) before it is
  sent the sound. When the list is full nothing is heard.
- **FTEBI-23.2** A model that a field names and that is not in the list is added to it, the clients are told of it
  (FTEBI-30.3), and a developer reads `WARNING: SV_ModelIndex: model` and the name, and `not precached`. When the list
  is full the model's number is the length of the list.

## FTEBI-24 Messages that a program writes

**Source:** `server/sv_send.c`, `SV_MulticastProtExt`, `SV_MulticastCB`, `SV_FlushBroadcasts`; `server/pr_cmds.c`,
`PF_multicast`, `QWWriteDest`, `NQWriteDest`, `Write_GetClient`, `PF_Write_BoundForNetwork`, `PF_WriteCoord`,
`PF_WritePicture`, `PF_WriteString2`, `PF_WriteEntity`; `common/common.c`, `MSG_WriteUInt64`, `MSG_WriteInt64`,
`MSG_WriteDouble`, `MSG_WriteEntity`, `MSG_WriteULEB128`, `MSG_WriteDir`.

FTE's server writes each message twice, for clients of QuakeWorld and of NetQuake, and converts one into the other. Ours
has clients of the game's own kind only, so it writes a message once.

- **FTEBI-24.1** A message reaches real clients that are in the game. A bot is sent none.
- **FTEBI-24.2** A client is sent what happens at a place when that place may be seen or heard from its eyes. The map's
  visibility decides it. Everyone is sent it when the place is in the solid or the map has no visibility.
- **FTEBI-24.3** A client closer than 1024 units hears what happens at a place, whatever the visibility.
- **FTEBI-24.4** `dimension_send` is a set of bits, and a client is sent the message when its `dimension_see` has one of
  them. A program without the global, or with 0 in it, sends to the first eight dimensions. A message for one client
  goes there whatever the dimension.
- **FTEBI-24.5** `sv_nopvs` sends each message to everyone. In a game that is not QuakeWorld's, what may be heard
  reaches everyone too. FTE computes which places hear each other in deathmatch and coop, and does not in a game for one
  player.
- **FTEBI-24.6** `multicast` sends what the program wrote for `MSG_MULTICAST`, and does nothing when that is empty. Its
  second parameter says who gets the message:

  | Number | Who | May be lost |
  | --- | --- | --- |
  | 0, 3 | everyone | 0 |
  | 1, 4 | who may hear the place | 1 |
  | 2, 5 | who may see the place | 2 |
  | 6, 7 | `msg_entity`, and the spectators that follow it | 6 |
  | 8 | everyone, and each client that enters later | no |
  | 9, 10 | `msg_entity` alone | 9 |

  Any other number ends the program's run. With `sv_csqcdebug` a message for the client program has its length after its
  first byte.
- **FTEBI-24.7** A message that may be lost waits for the client's next datagram, and is dropped when it does not fit
  there.
- **FTEBI-24.8** The first parameter of a `Write` builtin is where it writes:
  - 0, `MSG_BROADCAST`, is everyone, and may be lost.
  - 1, `MSG_ONE`, is the client in `msg_entity`. Nothing is written when that is no client.
  - 2, `MSG_ALL`, is everyone.
  - 3, `MSG_INIT`, is each client as it enters. It is refused after the level has started.
  - 4, `MSG_MULTICAST`, waits for `multicast`.
  - 5, `MSG_CSQC`, is what `SendEntity` tells a client program. Anywhere else it ends the program's run.
  - Any other number is refused with "WriteDest: bad destination".
- **FTEBI-24.9** While `pr_nonetaccess` is set the `Write` builtins write nothing.
- **FTEBI-24.10** These parts of a message are FTE's own:
  - An entity takes two bytes. An entity from number 32768 up takes three.
  - `WriteInt64` and `WriteUInt64` take one to nine bytes. The first byte starts with as many set bits as bytes follow
    it. A number with a sign has the sign in its lowest bit.
  - `WriteDouble` takes eight bytes, and `WriteFloat` four, the lowest first.
  - `WriteUnterminatedString` writes a text without the 0 at its end.
  - `WritePicture` writes the picture's name and a length of 0, so the client reads its own copy.
- **FTEBI-24.11** A number that does not fit its part loses its high bits. A developer reads a warning with the number,
  the range and what is left of it.
- **FTEBI-24.12** The builtins of the QuakeTest table that write to one client take the client as their first parameter.
  The ones that write to everyone take only the value, and what they write may be lost.
- **FTEBI-24.13** What a program writes to everyone between two frames, such as in `ConsoleCmd`, is sent with the next
  frame. id's server empties that buffer at the start of a frame, and FTE's empties it after sending.
- **FTEBI-24.14** A coordinate in eighths goes to the nearest eighth, and an angle in one byte to the nearest of its 256
  steps. A half goes away from 0. id's server drops the rest (NET-1.1).

## FTEBI-25 Texts for the players

**Source:** `server/pr_cmds.c`, `PF_bprint`, `PF_sprint`, `PF_isbackbuffered`, `PF_centerprint_Internal`,
`PF_stuffcmd_Internal`, `PF_conprint`, `PF_sprint_qex`, `PF_bprint_qex`, `PF_centerprint_qex`, `SV_Prompt_Input`,
`SV_Prompt_Resend`, `PF_prompt_qex`, `PF_promptchoice_qex`; `server/sv_send.c`, `SV_PrintToClient`,
`SV_BroadcastPrintf`, `SV_WriteCenterPrint`; `server/sv_user.c`, `SVNQ_Spawn_f`; `common/translate.c`, `TL_Reformat`.

- **FTEBI-25.1** `bprint` prints to every client. `sprint` prints to one client. In a program of QuakeWorld's a level
  comes before the text, and a client is not sent a print below its own level. FTE prints a `bprint` on the system's
  console too, and not on the one of the client that runs the server. Ours does that for a program of QuakeWorld's
  alone. In the other games the preview host has one console, which prints what the player is sent (BRIDGE-3.7).
- **FTEBI-25.2** While `ClientConnect` runs, the client that connects is not told what `bprint` prints.
- **FTEBI-25.3** For an entity that is no client `sprint` and `centerprint` print "tried to sprint to a non-client" or
  "tried to centerprint to a non-client" on the console.
- **FTEBI-25.4** A spectator is told what the player it follows is told. `sv_specprint` is a set of bits that allows
  this, and the spectator's own `sp` key is another: 1 for centre prints, 2 for prints and 4 for commands. FTE allows
  the first two at the start.
- **FTEBI-25.5** A client is sent the last `centerprint` of a frame only, at the end of the frame. It waits while the
  client has messages that wait for room. For a program of Hexen II's FTE puts a byte 2 before the text and makes each
  `@` a line's end. Ours sends the text as it is, because our client of Hexen II does that itself (H2-18).
- **FTEBI-25.6** `stuffcmd` sends a client a command to run. `stuffcmdflags` has a set of bits before the text: 2 is for
  a recording alone, so nothing is sent, 4 is for every client, and 8 may be lost. With 4, FTE passes over each client
  that no other shares a connection with, which is every ordinary one. Ours sends the command to all that play. The
  command `disconnect` is not sent. FTE drops a client of the network for it, and leaves the one on the server's own
  computer alone, as all of ours are.
- **FTEBI-25.7** `isbackbuffered` says whether a client has messages that wait for room.
- **FTEBI-25.8** The re-release's prints take a format and up to seven texts. Each text is looked up in the
  localization. `{0}` is the first text after the format, and `{}` is the one after the last used. `{0,5}` takes at most
  five bytes. `{{` is `{`. A place without an end ends the text, which is at most 1023 bytes long.
- **FTEBI-25.9** `conprint` prints on the server's console alone.
- **FTEBI-25.10** A bot is not sent a text. What it is told to show or to run is kept for its own program.
- **FTEBI-25.11** `ex_prompt` asks a client something, and each `ex_promptchoice` adds an answer. The client is shown
  the question, the chosen answer in brackets, and the one before and after it. It is shown again each second and when
  the choice changes, in the place of any centre print. `ex_clearprompt` takes the question away.
- **FTEBI-25.12** While a client is asked, moving forward or back changes the choice and it goes round at the ends.
  Moving right takes the choice, which sets the client's `impulse`. The client does not move.
- **FTEBI-25.13** In a program of Quake's, what `ClientConnect` and `PutClientInServer` send to the client that comes in
  reaches it, after the names, the light styles and the counts of the level. id's server drops it there (NET-2.4).
  What may be lost (FTEBI-25.6) does not reach it.

## FTEBI-26 Sounds

**Source:** `server/sv_send.c`, `SV_StartSound`, `SV_SoundMulticast`, `SVQ1_StartSound`; `server/pr_cmds.c`, `PF_sound`,
`PF_pointsound`, `PF_StopSound`, `PF_localsound_qex`, `PF_ambientsound`.

- **FTEBI-26.1** A sound's volume is 0 to 255 and its channel 0 to 255. The console says of any other that it is wrong,
  and nothing is heard. A developer is told of an attenuation below 0 or from 4 up, and the sound plays. A sample
  without a name does nothing.
- **FTEBI-26.2** The sound of an entity comes from the middle of its box. In a QuakeWorld game it comes from the origin,
  unless the entity is a brush model. The sound of a brush model is not lost.
- **FTEBI-26.3** The clients that may hear the place are sent the sound. All are sent it in each of these cases:
  - The sound may not be lost.
  - It does not fade, because its attenuation is 0.
  - The sample was not in the list, so that the client must learn it.
  - `sv_phs` is 0.

  The sound may be lost, unless its flags or `sv_reliable_sound` say otherwise. A client's own `rsnd` key comes before
  that setting.
- **FTEBI-26.4** The message has a set of bits for the parts that follow it. Volume 255 and attenuation 1 are left out.
  These parts are FTE's own: the flags that a client is told, a pitch in hundredths, a time in thousandths of a second,
  and a speed in eighths. A QuakeWorld message has no room for them, nor for a channel from 8 up, an entity from 2048 up
  or a sound past number 255. FTE sends its own message, number 55, for those. Ours does the same where Hexen II's
  message has no room: for FTE's own parts, a channel from 8 up, an entity from 4096 up or a sound past number 511.
- **FTEBI-26.5** `sound` may be given a pitch, flags and an offset after the attenuation. In a QuakeWorld program
  without flags the bit 8 of the channel asks for a message that is not lost. The offset is a whole number of seconds,
  because FTE keeps it in an `int`.
- **FTEBI-26.6** `pointsound` is a sound of the world at a place. `stopsound` is a sound without a number, which ends
  what the entity plays on the channel.
- **FTEBI-26.7** `ex_localsound` plays a sound for one client, as loud wherever the client is. FTE gives it the volume 1
  of 255, though its own description says full volume. Ours plays it at full volume.
- **FTEBI-26.8** `ambientsound` is told to each client as it enters. A sound past number 255 has a message of its own,
  and is not sent by the protocol of id's NetQuake. A sound that is not in the list is an error on the console: "no
  precache".

## FTEBI-27 Effects

**Source:** `server/pr_cmds.c`, `SV_point_tempentity`, `SV_beam_tempentity`, `SV_Effect`, `PF_effect`, `PF_particle`,
`PF_particle2`, `PF_particle3`, `PF_particle4`, `PF_h2particleexplosion`, `PF_h2rain_go`, `PF_h2whiteflash`,
`PF_sv_trailparticles`, `PF_sv_pointparticles` and the functions of the `te_` builtins.

- **FTEBI-27.1** Each `te_` builtin sends a temporary entity with the number that the program's game gives it. A client
  of Hexen II's is sent the length of it too, because its numbers are others.
- **FTEBI-27.2** An effect may be lost. It is sent to the clients that may hear its place, or to the ones that may see
  it.
- **FTEBI-27.3** `te_gunshot` with a count and without one are two temporary entities. In a Quake game number 2 has no
  count and number 21 has one. In a QuakeWorld game it is the other way round.
- **FTEBI-27.4** Quake has no temporary entity for blood. `te_bloodqw`, `te_lightningblood` and `te_blood` send
  particles there, 20 for each drop and at most 254. In a QuakeWorld game a number of particles becomes drops, `(count +
  10) / 20`, and fewer than 10 particles are one drop.
- **FTEBI-27.5** `particle` sends the message of Quake's particles in every game. FTE's server changes it for a
  QuakeWorld client that does not know that message, and ours knows it.
- **FTEBI-27.6** `te_explosionrgb` has a colour from 0 to 1 in each part. FTE reads the colour from the parameter that
  holds the place, so its explosions have a colour of the place. Ours reads the parameter that holds the colour.
- **FTEBI-27.7** These effects send nothing: a count below 1 for sparks, cubes, rain and snow, and a flash without a
  radius or shorter than 1/256 of a second. `te_muzzleflash` sets the `EF_MUZZLEFLASH` bit of the entity's `effects`,
  and sends a message in a QuakeWorld game.
- **FTEBI-27.8** `effect` shows a sprite's frames at a place. A model or a first frame past number 255 has a message
  with two bytes for each.
- **FTEBI-27.9** These builtins show Hexen II's particles:
  - `particle2` has particles whose speeds are in a box. `particle3` has places in a box, and `particle4` places in a
    ball.
  - `particleexplosion` is a ball that explodes.
  - `rain_go` is rain that falls from the top of a box, at 256 to 956 units a second.
  - `dowhiteflash` is the command `wf` for every client.
  - `updatesoundpos` does nothing. FTE says so on a developer's console.

  A Hexen II game sends Hexen II's own messages for the particles, the explosion and the rain (H2-19), which its client
  draws. Any other game sends FTE's, and FTE's classic particles show nothing for those (FTENET-11.6).
- **FTEBI-27.10** `trailparticles` and `pointparticles` show an effect of `particleeffectnum` along a line or at a
  place. DarkPlaces has the first two parameters of `trailparticles` the other way round, and both ways work. An effect
  of 0 or less shows nothing.

## FTEBI-28 Effects that a program makes

**Source:** `server/pr_cmds.c`, `PF_RegisterTEnt`, `PF_CustomTEnt`.

- **FTEBI-28.1** `RegisterTempEnt` makes an effect out of a client's particle effect of that name, and gives its number.
  A name that is known keeps its number. It works only while the level starts, and for 255 effects. Any other time it
  returns -1. The set of bits before the name says what the effect has: 1 a count, 2 a direction, 4 a stain, 8 a glow,
  16 a glow that fades, 32 a velocity, 64 that it stays, and 128 an end, as a beam has.
- **FTEBI-28.2** Each client is told of the effects as it enters.
- **FTEBI-28.3** `CustomTempEnt` shows an effect. Its parameters are, in this order: the entity of one that stays, the
  place, the end, the count, and the velocity or the direction. The message has them in the same order, which is how
  FTE's client reads them. FTE's server does not go past the place, so it sends the place again as the end, the count or
  the velocity, and it says "bad number of arguments" of every call. Ours reads each parameter.
- **FTEBI-28.4** An effect that stays is sent to everyone and is not lost. With no parameter after the entity it goes
  away, which bit 15 of the entity's number says. Any other effect goes to the clients that may see its place, and may
  be lost.

## FTEBI-29 Pictures on the screen

**Source:** `server/pr_cmds.c`, `ParamNegateFix`, `PF_ShowPic`, `PF_HidePic`, `PF_MovePic`, `PF_ChangePic`; `client/cl_screen.c`, `SCR_ShowPics_Draw`.

- **FTEBI-29.1** `showpic` puts a picture in a slot with a name, at a place in one of the parts of the screen.
  `movepic`, `changepic` and `hidepic` name the slot. A place that counts from the middle of the screen may be below 0,
  so 8000 is added to it.
- **FTEBI-29.2** The picture is for the client that is the last parameter, or for all without it. Another entity there
  ends the program's run.
- **FTEBI-29.3** The client finds a picture by its name, in any of the formats that FTE reads, and with `.lmp` after all of
  these. A picture that is not there shows nothing.

## FTEBI-30 The lists of names

**Source:** `server/sv_init.c`, `SV_SpawnServer`; `server/pr_cmds.c`, `PF_precache_sound_Internal`, `PF_precache_sound`,
`PF_getsoundindex`, `PF_soundnameforindex`, `PF_precache_model_Internal`, `PF_precache_model`, `PF_getmodelindex`,
`PF_modelnameforindex`, `PF_precache_vwep_model`, `PF_sv_particleeffectnum`, `SV_ParticlePrecache_Add`;
`common/common.c`, `COM_Effectinfo_Enumerate`.

A level has a list of its models, one of its sounds, and one of its effects. A message names each by its number.

- **FTEBI-30.1** The first two frames are a part of the level's start. A program may do in them all that it may do while
  the level loads, and no client is told of what it does.
- **FTEBI-30.2** `precache_sound` adds a sound to the list, once, and gives its parameter back. With
  `dpcompat_precachesoundhack` it gives the sound's number. These names are not added:
  - An empty name is number 0.
  - A name that starts with a blank is refused with "PF_precache_sound: Bad string".
  - A name for which the list has no room is refused with "PF_precache_sound: overflow".
- **FTEBI-30.3** `precache_model` does the same for a model. A developer reads "precache_model: empty string" for a name
  that is empty or starts with a blank. A name of 127 bytes or more is refused with "Precache name too long", and one
  without room with "PF_precache_model: overflow". A sound or a model that is added after the level's start is told to
  the clients. A developer reads "Delayed model precache" or "Delayed sound precache", and the name.
- **FTEBI-30.4** `getmodelindex` and `getsoundindex` give a name's number, and add the name when it is not there. With a
  second parameter that is not 0 they add nothing, and give 0.
- **FTEBI-30.5** `modelnameforindex` and `soundnameforindex` give a number's name. Number 0, and a number that the list
  does not have, give the null string.
- **FTEBI-30.6** `precache_vwep_model` adds a model of a weapon in a player's hands to a list of 32, and gives its
  number from 0. The first time it gives no number, and leaves the return value as it was. It gives 0 and the console
  says why in three cases:
  - The name is empty, or has a `"`, a `;`, a tab or a line's end in it.
  - The name is a new one, and the level has started.
  - The list is full.
- **FTEBI-30.7** `particleeffectnum` gives an effect's number, from 1, and adds the effect when it is not there. An
  empty name is 0. Every client is told of a new one (FTEBI-30.11), whatever `dimension_send` is. FTE tells only the
  clients that see the dimension. A name for which there is no room is refused with "PF_precache_particles: overflow".
- **FTEBI-30.8** DarkPlaces numbers its own effects first, and then those of the game's `effectinfo.txt`. That file
  names one in each line that starts with `effect`. They are added in that order before the program's first effect when
  the game has the file and one of these holds:
  - The name of the first effect starts with `effectinfo.`.
  - `sv_listen_dp` is set.
- **FTEBI-30.9** `svcfte_precache` is a short and a name. The short is the name's number, with 0x8000 for a sound and
  0x4000 for an effect. The client takes the name into its list, so that it draws the model or plays the sound by that
  number:
  - A model that the client cannot read is not drawn, and the game goes on.
  - A name that the client has at that number already changes nothing.
  - For a number outside the list the console says "svc_precache: model index", or `sound`, the number, and the range.
  - A demo whose recording starts later has these messages at its start, where FTE writes the lists again.

  **Source:** `client/cl_parse.c`, `CL_ParsePrecache`.
- **FTEBI-30.10** A client of a QuakeWorld program asks for the lists a part at a time (QW-13.8). A part begins with how
  many names came before it. `svc_soundlist` and `svc_modellist` have a byte for that number. Past 255 names the part is
  `svcfte_soundlistshort` or `svcfte_modellistshort`, with a short. The byte that ends a part is the low byte of the
  number of names sent, or 255 when that byte is 0, which would end the list. FTE's server counts the names itself. Ours
  starts where the client asks, so our client asks by the names that it has.

  **Source:** `server/sv_user.c`, `SV_SendClientPrespawnInfo`; `client/cl_parse.c`, `CL_ParseSoundlist`,
  `CL_ParseModellist`.
- **FTEBI-30.11** A program may name hundreds of things in one frame, which no message has room for. So each client has
  a set of what it is still to be told of: models, sounds, effects and light styles. Each frame a client that plays is
  told of some of them, until its message is half full. It is told of a thing once, as the thing is then. A client that
  comes in is told in this way of every effect, and of each style past id's 64 that is set. FTE's server sends the
  clients that come in the effects and the styles a part at a time, and sends the others each change at once.

  **Source:** `server/sv_user.c`, `SV_SendClientPrespawnInfo`.
- **FTEBI-30.12** The format of a saved game has no place for a name that was added late, nor for a style's colour. So
  FTE writes lines of its own after the entities, between `/*` and `*/`. The first says `// FTE extended savegame`. Each
  other has a key, a number and a text. The keys are `sv.lightstyles`, `sv.model_precache`, `sv.sound_precache` and
  `sv.particle_precache`. Ours has the text in quotes, and a style's three colours after it, which is the form that FTE
  reads. Ours has the lines in a level of a Hexen II hub too. When a game is loaded, the 64 styles of its format are
  white and the others are not set, and then the lines are read:
  - A style is set with its colour.
  - A name whose number is the next of its list is added. Any other is passed over, because the level's start has added
    the names before it.
  - FTE's other lines, such as `sv.serverflags`, are passed over.

  **Source:** `server/savegame.c`, `SV_LegacySavegame`, `SV_Loadgame_Legacy`, `SV_ExtendedSaveData`.

## FTEBI-31 How an entity looks

**Source:** `server/pr_cmds.c`, `PF_objerror`, `PF_setsize`, `PF_setmodel_Internal`; `qclib/pr_edict.c`,
`ED_Print`.

- **FTEBI-31.1** `objerror` prints the entity in `self`, and then "Program error:" and its text. It frees the entity,
  and ends the functions that run. The server goes on.
- **FTEBI-31.2** An entity is printed as its number and a line for each field. A field whose value is 0 is left out, and
  so is one whose name ends in `_` and one more character. A free entity is printed as `FREE`.
- **FTEBI-31.3** `setsize` takes a size as it is, even when the least is above the greatest. A protected or free entity
  is left as it is (FTEBI-15.8).
- **FTEBI-31.4** `setmodel` adds a model that is not in the list. The console says "WARNING: SV_ModelIndex: model" and
  the name, and "not precached", and the clients are told of it. A model for which there is no room ends the program's
  run with "no precache". An empty name is number 0.  An entity that is free or protected is left as it is (FTEBI-15.8).
- **FTEBI-31.5** `setmodel` gives the entity a box:
  - The box of a model of the map, or of a `.bsp` file, is the model's own.
  - The box of any other model is 16 units to each side. For a program of QuakeWorld's this is done only with
    `sv_gameplayfix_setmodelsize_qw`, and otherwise the entity keeps its box.
  - For a program of Hexen II's the box is the model's own with 10 units more to each side. A sprite has no more.
  - With `sv_gameplayfix_setmodelrealbox` the box is the model's own in every game.
  - FTE gives a Half-Life model no box of its own. Where the model's own is used, all of its box is at the entity's
    place.
  - A model of the map that does not exist changes no box. Neither does a `.bsp` file that does not, nor a file that
    Hexen II does not find.

## FTEBI-32 Light

**Source:** `server/pr_cmds.c`, `PF_applylightstyle`, `PF_lightstyle`, `PF_getlightstyle`, `PF_getlightstylergb`,
`PF_lightstylevalue`, `PF_lightstylestatic`, `PF_sv_getlight`; `server/sv_send.c`, `SV_SendLightstyle`.

- **FTEBI-32.1** A level has up to 65536 light styles, each with a text and a colour. The colour is `'1 1 1'` unless
  `lightstyle` has a third parameter. The console warns of a text of 64 bytes or more, and the style is set. A number
  that is no style's changes nothing, and the console says "WARNING: Bad lightstyle".
- **FTEBI-32.2** The clients are told of a style by id's message when it is white and its number fits one byte. Any
  other style has `svcfte_lightstylecol`: a byte of the number, a byte of bits, and then the parts that the bits say.
  - Bits 1, 2 and 4 are the colours red, green and blue.
  - Bit 0x40 says that the high byte of the number follows.
  - Bit 0x80 says that the three colours follow, each as a number of 1024ths. It is set when a colour is neither 0 nor
    1.

  A client that comes in is sent id's 64 styles first, and the others wait (FTEBI-30.11).
- **FTEBI-32.3** `getlightstyle` gives a style's text, and its colour in the second parameter. A style that was not set
  gives the null string, and the colour `'0 0 0'`.
- **FTEBI-32.4** `getlightstylergb` gives a style's light now, which is its colour times a brightness. The text has ten
  letters a second, and a letter's brightness is its distance from `a` over 256. A text that starts with `=` has the
  brightness itself after it. A style without a text is as bright as 264 of 256. FTE divides by 0 for one whose text is
  empty, which ours takes as one without a text.
- **FTEBI-32.5** `lightstylevalue` gives the distance from `a` of the first letter, and 0 without a text.
- **FTEBI-32.6** `lightstylestatic` sets a style to one letter, from a number between 0 and 24. A number outside that
  range is brought into it.
- **FTEBI-32.7** `getlight` gives `'128 128 128'`. A dedicated server of FTE's loads no light of the map.
- **FTEBI-32.8** The client draws a style's light as its brightness now (FTEBI-32.4) times each part of its colour. The
  brightness does not blend from one letter to the next. A part below 0 gives no light. The client cuts a text to 63
  bytes, and a style whose text is empty is white. A
  model is lit by the colours of the face below it.

  **Source:** `client/cl_parse.c`, its case for `svcfte_lightstylecol`; `gl/gl_rlight.c`, `R_UpdateLightStyle`,
  `R_AnimateLight`, `GLRecursiveLightPoint3C`.

## FTEBI-33 The clients' slots

**Source:** `server/pr_cmds.c`, `PF_newcheckclient`, `PF_checkclient_Internal`, `PF_dropclient`, `PF_spawnclient`,
`PF_clienttype`, `PF_aim`, `PF_setspawnparms`, `PF_changelevel`; `server/sv_init.c`, `SV_SpawnParmsToQC`;
`server/sv_main.c`, `SV_ExtractFromUserinfo`.

- **FTEBI-33.1** `checkclient` gives a client that `self` may see, or the world. Every tenth of a second it chooses the
  next slot's client that lives and has no `FL_NOTARGET`. It keeps the last one when there is no other. The answer is
  the world when one of these holds:
  - The client is dead or free.
  - The eyes of `self` are more than 2048 units from where the client's eyes were when it was chosen.
  - The map says that nobody there sees the eyes of `self`. `sv_nopvs` leaves this test out.
- **FTEBI-33.2** `aim` gives the way that a shot goes: at an enemy when `v_forward` is close enough to it, and otherwise
  `v_forward`. An enemy is an entity whose `takedamage` is 2, and with `teamplay` one of another team. FTE keeps how
  close as a whole number for each client, so the number loses its fraction:
  - It is 2 when the client's `noaim` is above 0, and no shot is turned.
  - It is the client's `aim` when it has one. Above 1 that is an angle in degrees, and its cosine is used.
  - It is `sv_aim` otherwise.
  - From 1 up, `aim` gives `v_forward` at once. Below 1, `sv_aim` itself says which enemies are close enough.
- **FTEBI-33.3** When the shot already hits an enemy, `aim` gives `v_forward`. Otherwise it takes the enemy nearest to
  `v_forward` whose middle can be hit. The way goes along `v_forward`, and up or down to that enemy. `sv_maxaim` changes
  nothing. An entity that is not a client has `sv_aim` with its fraction, and the last slot's client has too.
- **FTEBI-33.4** `dropclient` drops a client at the end of the frame. A client that plays in the server's own process
  leaves by the command `disconnect`. An entity that is no client changes nothing.
- **FTEBI-33.5** `spawnclient` makes a bot in the first free slot and gives its entity, or the world when there is none.
  The bot is in the game at once. No function of the program is told of it. It is sent nothing and sends nothing.
- **FTEBI-33.6** `clienttype` gives 0 for a slot without a client, 1 for a person, 2 for a bot of the program's and 3
  for an entity that is no slot.
- **FTEBI-33.7** `setspawnparms` puts what a client brought from the last level in the `parm` globals. For an entity
  that is no client it is refused with "Entity is not a client".
- **FTEBI-33.8** `changelevel` gives the console the command `changelevel` with the map in quotes, and with a start spot
  when the program gives one. A second call before the level has changed does nothing. A program of Hexen II's always
  gives a start spot. When its `serverflags` has 16 or 32, a `*` before the map's name says that no level is kept.
- **FTEBI-33.9** The command `changelevel` takes the map's name apart, in order:
  - Without a second word, what follows a `$` in the name is the start spot.
  - The name `.` starts the map that is played now again, as the command `restart` does (FTEBI-50.5). The start spot
    stays as it is when the command gives none, or gives `.`.
  - A `*` at the start is not a part of the name.
- **FTEBI-33.10** Hexen II's games keep the level that the players leave when there is a start spot and no `*`. FTE also
  keeps such levels in games of Quake's and QuakeWorld's. Ours starts those levels again. FTE's own saved games, in
  which it keeps them, are a part of phase 10 (P10-08).
- **FTEBI-33.11** The program's own bots go on to the next level. They enter once it has started, before the players:
  `ClientConnect` runs for each and then `PutClientInServer`, with the parms that the bot has carried. `ClientReEnter`
  does not run for a bot.
- **FTEBI-33.12** In a game of QuakeWorld's the engine moves the program's bots by the rules that players move by. A bot
  moves once at least 1/77 of a second has passed since its last move, for the time since then and for at most 0.25
  seconds. It looks along its `v_angle`, goes as its field `movement` says, and presses the buttons of `button0` and
  `button2`.

## FTEBI-34 Info strings

**Source:** `server/pr_cmds.c`, `PF_infokey_Internal`, `PF_infokey_blob`, `PF_setserverkey`, `PF_setlocalinfo`,
`PF_ForceInfoKey_Internal`, `PF_setcolors`, `PF_matchclient`, `PF_CheckPlayerEXFlags_qex`; `server/sv_main.c`,
`SV_ExtractFromUserinfo`; `common/common.c`, `InfoBuf_SetStarBlobKey`, `InfoBuf_BlobForKey`, `InfoBuf_IsLarge`.

The server has an info string, a local one that no client reads, and one for each client.

- **FTEBI-34.1** `infokey` of the world gives the server's value of a key, or the local one when that is empty.
  `modelname` is the map's file. Of a client it gives the client's own value, except for these keys:
  - `ip` and `realip` are where the client is. A bot's is `bot`.
  - `ping` and `svping` are its ping in milliseconds.
  - `*userid` is its number. The server counts the clients and its bots as they connect. A client keeps its number on
    the next level.
  - `challenge` is the number that it connected with.
  - `download` is how much of a file it has, from 0 to 100, or -1.
  - `protocol` names what it speaks. A bot has none.
  - `csqcactive` is 0. Our client does not run the client program yet.
  - `guid`, `trustlevel`, the keys that start with `*cert_`, and the marks of a ban are empty on our server, which has
    no accounts and no bans.
- **FTEBI-34.2** A value may be any bytes, also ones that id's info string cannot hold, and has no greatest length. An
  empty value takes the key away.
- **FTEBI-34.3** `infokey_blob` writes a value's bytes to a pointer and gives how many it wrote. Without a pointer it
  gives how many there are. A place that the program may not write to is refused.
- **FTEBI-34.4** `setserverkey` and `setlocalinfo` set a key of the server's own strings, also one that starts with `*`.
  The value is a text, or a pointer with a size. The clients are told of the server's.
- **FTEBI-34.5** `forceinfokey` sets any key of a client, or of the server for the world. It gives 1 for a client, 2 for
  the server, and 0 for an entity that is neither and for a slot without a client.
- **FTEBI-34.6** The server itself reads some keys when a client's string changes:
  - `name` becomes a name that no other client has. A number in brackets goes before a name that is taken, and a name
    that shows nothing is `unnamed`. So is one that has `console` in it, whatever the letters' case.
  - `topcolor` and `bottomcolor` become the client's colours. A colour above 13 is 13.
  - `team` is `t` and the bottom colour in a game of Quake's. In the others it is the value of the local key `team` and
    the bottom colour, when there is one.
  - `msg` says which lines a client of QuakeWorld's reads.
  - `cl_playerclass` is the class of a Hexen II player that has none. One that has a class keeps it, or takes the one in
    its field `playerclass`.
- **FTEBI-34.7** `setcolors` sets both colours from one number, the top one times 16 and the bottom one. The entity's
  `team` is the bottom colour and 1. For an entity that is no client the console says "tried to setcolor a non-client".
- **FTEBI-34.8** `matchclient` gives the number of the entity of a client, and not the entity. A name matches when it is
  a part of the client's, in letters of any case. Digits are a client's `*userid`, and `*` is every client. The second
  parameter says which of the matches is wanted, from 0. Without it the answer is 0 unless one client alone matches.
- **FTEBI-34.9** `CheckPlayerEXFlags` reads the client's `w_switch`, or its `b_switch` when it has none. The answer is 1
  when that is 0, 2 when it is 1, and 0 for more. It is 0 for an entity that is no client.
- **FTEBI-34.10** Each client is told when a key of any client changes. A client of a NetQuake program is told by id's
  own message for a name and for the colours, and by the text `//ui`, the slot, the key and the value. A key that starts
  with `_` is told to no one, and neither is one that QuakeWorld's messages cannot carry.
- **FTEBI-34.11** A name keeps its colours. Blanks at either end are taken out of it, the bytes 1 and 2 at its start,
  and each `:`. A name is `unnamed` when one of these holds:
  - It is 64 bytes or longer, or has a `\`, `$`, `"` or `;`, the end of a line or the byte 255.
  - It has a link, a hidden character or one of Quake's pictures.
  - `sv_highchars` is 0 and it has a character of Quake's second set.
- **FTEBI-34.12** The other players read `changed their name to` when a player that is in the game takes another name.
  They do not when the program sets it with `forceinfokey`. A client that has taken six names in five seconds keeps
  the last one of them.
- **FTEBI-34.13** The commands `name` and `color` of a client of a NetQuake or Hexen II program set the keys `name`,
  `topcolor`, `bottomcolor` and `team`. A client that comes from the last level has the info string that it had there.
  The command `setinfo` sets any key, and a name that is taken away is `unnamed`. None of the three takes a key or a value with a `\`.
- **FTEBI-34.14** Some of the server's settings are keys of its info string too, and the clients are told when one is
  set. They are the rules of the game, such as `deathmatch`, `skill` and `teamplay`, and also `hostname`, `sv_progs`,
  `minpitch`, `maxpitch` and the settings of a player's moves that start with `pm_`.

## FTEBI-35 The server's work

**Source:** `server/pr_cmds.c`, `PF_logfrag`, `PF_setpause`, `PF_resourcestatus`, `PF_SendPacket`, `PF_clusterevent`,
`PF_clustertransfer`, `PF_finaleFinished_qex`, `PF_walkpathtogoal_qex`, `PR_GameCodePausedTic`,
`PR_ShouldTogglePause`; `server/sv_main.c`, `SV_PauseChanged`.

- **FTEBI-35.1** `logfrag` writes a line to the frag log for a kill of one client by another. `fraglog_details` is a set
  of bits that says what the line has:
  - 1 is both names, 2 both teams, 4 the time, 8 the killer's `weapon`, and 16 both accounts, which are empty.
  - The line starts with one `\` for the number 1, with `\frag\` for the number 7, and with two and the number after
    them for any other.
  - With 0 no line is written.
- **FTEBI-35.2** `setpause` stops the game or lets it go on, and gives whether it was stopped. The clients are told of a
  change.
- **FTEBI-35.3** `resourcestatus` gives 4 for a model in the list, 1 for a sound in the list, and 0 for a name that is
  in neither. For any other kind of file it gives -1. Our server loads a model as it is listed, and FTE's may do so
  later.
- **FTEBI-35.4** `SendPacket` sends nothing. A program of ours opens no connection.
- **FTEBI-35.5** Our server is not one of several that share players. So `clusterevent` does nothing and
  `clustertransfer` gives 0.
- **FTEBI-35.6** While the game is stopped the engine calls `SV_PausedTic` in each frame, with the seconds that it has
  been stopped. The engine asks `SV_ShouldPause` before it stops the game or lets it go on. The first parameter is 1 for
  a stop. `self` is the client that wants it, or the world for the server. An answer of 0 refuses.
- **FTEBI-35.7** The server keeps the lines of the frag log in two buffers of 1450 bytes. It empties the other one and
  goes on there when a line does not fit, or when ten minutes have passed. The console then says "beginning fraglog
  sequence" and the number.
- **FTEBI-35.8** `ex_finaleFinished` gives 1 while any client holds the attack button, and 0 otherwise.
- **FTEBI-35.9** `ex_walkpathtogoal` gives 0 and moves nothing, as on a map without a path. A program then walks by
  `movetogoal`.

## FTEBI-36 What the engine has

**Source:** `common/pr_bgcmd.c`, `QSG_Extensions`, `check_pext_rpd`, `check_notrerelease`; `server/pr_cmds.c`,
`PF_checkextension`, `PF_checkbuiltin`, `PF_builtinsupported`, `PF_Ignore`, `PR_EnableEBFSBuiltin`; `common/net_chan.c`,
`Net_PextMask`.

`cargo xtask engines` writes FTE's extensions to `crates/qc-builtins/src/fte/table.rs` too. It leaves out the ones that
a build of FTE without some of its parts leaves out: Quake II's and Quake III's games, a database, and pages from the
web. Our engine has none of those.

- **FTEBI-36.1** `checkextension` says whether FTE has the extension of that name, in letters of any case.
- **FTEBI-36.2** An extension that needs a client to understand its messages is there when the program names no client.
  When it names one, that client must read messages, which a bot does not. Two of these extensions also need a setting
  that is 0 at the start: `FTE_INFOBLOBS` needs `_pext_infoblobs`, and `FTE_VRINPUTS` needs `_pext_vrinputs`. A program
  for the re-release does not have the extensions whose builtins the re-release changed.
- **FTEBI-36.3** The first question about an extension makes a setting, `pr_ext_` and the name in small letters, with
  the value 1. Its value cannot be read by the program. The answer is 0 while the setting is 0. The setting of
  `DP_QC_GETSURFACE` is empty from the start, so FTE hides that extension.
- **FTEBI-36.4** An extension's builtins get their extension numbers when the program asks for it. `builtin_find` and
  `map_builtin` do this for one builtin, and a second parameter that is not 0 is the number to give it. The builtin
  replaces the one that has the number, unless `pr_overridebuiltins` is 0. Then the answer is 0. The answer is also 0
  for a builtin that the program's kind does not have. For an extension with such a builtin the engine also prints
  "Failed to initialise builtin".
- **FTEBI-36.5** `checkbuiltin` says whether a function is a builtin that the engine has. It is 0 for a function of the
  program's own, for a number with no builtin, and for the builtins of FTEBI-36.6.
- **FTEBI-36.6** Some builtins do nothing and give 0, such as `ignore`, `getsoundtime`, `getchannellevel` and
  `soundlength`.

## FTEBI-38 What the program is told

**Source:** `server/sv_user.c`, `SV_ExecuteUserCommand`, `ucmds`, `nqucmds`, `SV_SetInfo_f`, `SV_Rate_f`, `Cmd_God_f`,
`Cmd_Noclip_f`, `Cmd_SetPos_f`, `SV_SayOne_f`, `SV_Vote_f`, `SV_Pings_f`, `SVNQ_Ping_f`, `SVNQ_Status_f`,
`SV_PlayerExFlags_f`, `Cmd_Join_f`, `Cmd_Observe_f`; `server/sv_ccmds.c`, `SV_MayCheat`; `server/pr_cmds.c`,
`PR_KrimzonParseCommand`, `PR_UserCmd`, `PR_QCChat`, `PR_ConsoleCmd`, `PR_ClientUserInfoChanged`, `PR_LocalInfoChanged`,
`PR_GameCodePacket`, `SV_CheckRejectConnection`, `PR_PreShutdown`.

FTE's server calls these functions by name when the program has them.

- **FTEBI-38.1** The program is asked about a client's command before the engine does it. The exceptions are:
  - A command that connects the client, such as `spawn` and `begin`, is the engine's alone.
  - `enablecsqc` and `disablecsqc` are done by the engine first. The program is told when the client is in the game.
  - A command that the engine does not know goes to the functions of FTEBI-38.3. When none of them does it, the console
    says "Bad user command: " and its name.
- **FTEBI-38.2** `SV_ParseClientCommand` is given the whole command, with `self` the client. The engine then does
  nothing more with it. With `pr_no_parsecommand` set, the engine asks only about commands that it does not know.
- **FTEBI-38.3** Of the functions for commands that the engine does not know, the first that the program has is asked:
  - `GE_ClientCommand` is given the command's name and the rest of it. It returns whether it did the command. `argv`
    gives the words.
  - `SV_ParseClientCommand` is as in FTEBI-38.2.
  - `UserCmd` is asked in a QuakeWorld game, and returns whether it did the command. The words `admin` and `judge` do
    not reach it.
- **FTEBI-38.4** `ChatMessage` is given what a client says, without quotes around it, and 1 for `say_team` or 0. When it
  returns something other than 0, the engine does not print the words. It is asked only while `pr_imitatemvdsv` is below
  0.
- **FTEBI-38.5** `ConsoleCmd` is given a line of the server's console that is no command, alias or setting. It returns
  whether it did it, and "Unknown command" is printed when it did not and `cl_warncmd` or
  `developer` is not 0. `self` is the client that `redirectcmd` named, or
  the world. The function is not asked while `cmd_gamecodelevel` is above the level of the console, which is 29.
  A breakpoint does not stop it when the console asks it, because the console runs no frame to go on with.
- **FTEBI-38.6** `UserInfo_Changed` is told of a client's key, what it was and what it is now, with `self` the client.
  `localinfoChanged` is told the same of the server's own keys. Neither is told while `pr_imitatemvdsv` is below 0.
  FTE's `SV_SetInfo_f` never fills the text that it gives as the old value. Ours gives the old value.
- **FTEBI-38.7** `SV_ParseConnectionlessPacket` is given the address and the text of a packet that the server does not
  know. `self` is the client with that address, or the world. It returns whether it read the packet.
- **FTEBI-38.8** `SV_CheckRejectConnection` is given the address of a client that connects, its info string, and what
  FTE's protocol lets the server tell it. A text that it returns keeps the client out, and the client reads the text. In
  a game without packets the address is `QLoopBack`, and the console prints the text.
- **FTEBI-38.9** `SV_Shutdown` is called once, before the level ends for any reason. These rules follow:
  - A level that is still loading ends too, when a function of the program fails.
  - `changelevel` does nothing in `SV_Shutdown`.
  - The level does not end when the next map, or the map of a saved game, is not there.
  - A map that is there may still fail to load. FTE then has no level. Ours goes on with the last one, and its program
    is told again when that level does end.
  - A breakpoint does not stop `SV_Shutdown`, and a load that a breakpoint held ends no level.
- **FTEBI-38.10** FTE's clients have these cheats: `god`, `notarget`, `noclip`, `fly`, `give` and `setpos`. They work in
  a game for one player, and on a level that started with `sv_cheats` set. Any other time the client reads "Cheats are
  not allowed on this server". `setpos` takes a place, or a place and angles, and starts `noclip`. With any other number
  of words it prints where the player is. `give` with a word that is no item says "give: unknown item", where FTE's
  reads the words as an expression of the program's. A player in QuakeWorld also has `6dof`, to fly and turn every way,
  and `spiderpig`, to walk on walls.
- **FTEBI-38.11** A client's `setinfo` sets a key of its info string, up to 128 keys and 8192 bytes. A key that starts
  with a star is refused. In NetQuake games `bottomcolor` also sets the `team` field, `model` sets `playermodel` and
  `skin` sets `playerskin`. `rate` is kept but limits nothing here, because no client of ours is behind a slow line.

- **FTEBI-38.12** FTE's server answers these commands of a client in its own way:
  - `status` prints what the console's `status` does, to the client alone.
  - `serverinfo` with no words prints the server's info string.
  - `vote` prints "Voting is dissallowed on this server" while `votelevel` is 0.
  - `sayone` in QuakeWorld and `tell` in NetQuake games say something to the players of one name. With `sv_spectalk`
    set, a spectator's words reach only spectators.
  - In QuakeWorld, `join` and `observe` print "Your game client doesn't support this command". In NetQuake games `join`
    prints "You are not currently spectating.".
  - In NetQuake games, `ping` prints each player's ping, and `pings` sends the console of the client `pingplreport`
    with the ping and the lost packets of each slot.
  - In NetQuake games, `playermodel`, `playerskin` and `name` set the keys `model`, `skin` and `name`. `playerexflags`
    sets `w_switch` to 0 for 1, to 1 for 2, and removes it for any other number.
  - In NetQuake games, `kick` and `ban` do nothing.

These commands of FTE's clients are not in our server: `efpslist`, `observe` in a NetQuake game, votes while `votelevel`
is set, and the ones for voices, for more players on one connection, and for the files of
recorded games. A program is still asked about each of them.

## FTEBI-39 Commands that a program gives

**Source:** `server/pr_cmds.c`, `PF_clientcommand`, `PF_redirectcmd`, `PF_ExecuteCommand`, `PF_readcmd`,
`PF_sv_registercommand`, `PF_teamfield`, `PF_OpenPortal`; `common/cmd.c`, `Cmd_set_f`, `Cmd_toggle_f`, `Cmd_Vstr_f`,
`Cvar_Inc_f`; `server/sv_ccmds.c`, `SV_Localinfo_f`, `SV_Serverinfo_f`.

- **FTEBI-39.1** `clientcommand` does a command as if the client had sent it, and the program is not asked about it. FTE
  does the command before the builtin returns. Ours does it when no function of the program runs, because the command
  may end the client that the function works with.
- **FTEBI-39.2** `redirectcmd` gives the server's console a line at the end of the frame. The client reads what the line
  prints. A long text comes in pieces of 600 bytes.
- **FTEBI-39.3** `executecommand` does what `localcmd` gave the console, and keeps `self` and `other`. A
  command that no one knows is passed over in silence, unless `developer` is set. FTE stops the game
  when one of the lines ends the level. Ours leaves the first line that only the whole server can do, and all after it,
  for the end of the frame.
- **FTEBI-39.4** `readcmd` does a line at once and gives the text that it printed. The text ends with a line that has
  `PF_readcmd: ` and the command. A line that only the whole server can do, such as `users`, waits for the end of the
  frame, as it does for FTEBI-39.3, and so do the lines after it. The server's console then has what they print.
- **FTEBI-39.5** `registercommand` makes a command of the console that `ConsoleCmd` does, before an alias or a setting
  of that name. A name that the engine has already stays the engine's.
- **FTEBI-39.6** `teamfield` names the field that has the name of each player's team.
- **FTEBI-39.7** `openportal` tells every client whether the portal with the number in `style` is open. The number is a
  byte when it is below 256. Our clients read the message and do nothing with it, because no map of Quake's has portals
  to open.
- **FTEBI-39.8** The console has FTE's `set`, `seta`, `set_tp`, `setfl`, `toggle`, `inc`, `vstr`, `localinfo` and
  `serverinfo`. It does not have the rest of FTE's scripting, which is `if` and names after `$`.

## FTEBI-43 The animations of a model

**Source:** `client/pr_skelobj.c`, `PF_frametoname`, `PF_frameforname`, `PF_frameforaction`, `PF_frameduration`,
`PF_modelframecount`, `PF_processmodelevents`, `PF_getnextmodelevent`, `PF_getmodeleventidx`, `PF_skintoname`,
`PF_skinforname`; `server/pr_cmds.c`, `SVPR_GetCModel`. What the models have is in [`fte-models.md`](fte-models.md).

- **FTEBI-43.1** `frametoname`, `frameduration` and `modelframecount` give what an animation is named, how long it lasts
  and how many there are. `frameforname` gives the number of an animation, and -1 without one of that name. An animation
  that the model does not have has no name and lasts 0.
- **FTEBI-43.2** `frameforname` gives 0 for a map, a sprite and the empty model 0, whatever the name is.
- **FTEBI-43.3** `frameforaction` gives an animation with an action (FTEMDL-3.3), and -1 without one. Its second
  parameter is an `int`.
- **FTEBI-43.4** A server does not load skins, so `skintoname` gives no name and `skinforname` gives -1.
- **FTEBI-43.5** A model is read when a program first asks for something in it, and the console then says what is wrong
  with it. For a file that is missing or refused it says "Unable to load" and the name.
- **FTEBI-43.6** `processmodelevents` calls a function for each event from a time on, up to but without another time. It
  gives the function the event's time, code and text, then sets the program's first time to the second. When the two
  times are the same it does nothing.
- **FTEBI-43.7** `getnextmodelevent` gives 1 and the first event after a time, up to and with another time. Without one
  it gives 0, the second time, the code 0 and no text.
- **FTEBI-43.8** `getmodeleventidx` gives 1 and an event by its number (FTEMDL-3.7), or 0 with the time and code 0.

The events of an animation that loops go on in the next round (FTEMDL-3.6). Rounds that take no time would never end, so
ours stops there.

## FTEBI-44 Skeletons and tags

**Source:** `client/pr_skelobj.c`, `skel_get`, `skel_create`, `PF_skel_create`, `PF_skel_build`, `PF_skel_build_ptr`,
`PF_skel_get_numbones`, `PF_skel_get_bonename`, `PF_skel_get_boneparent`, `PF_skel_find_bone`, `PF_skel_get_bonerel`,
`PF_skel_get_boneabs`, `PF_skel_set_bone`, `PF_skel_set_bone_world`, `PF_skel_premul_bone`, `PF_skel_premul_bones`,
`PF_skel_postmul_bone`, `PF_skel_copybones`, `PF_skel_delete`, `PF_skel_mmap`, `PF_skel_ragedit`, `PF_gettaginfo`,
`PF_gettagindex`, `bonemat_fromentity`, `bonemat_fromqcvectors`; `server/pr_cmds.c`, `SVPR_Get_FrameState`;
`common/pr_bgcmd.c`, `PF_setattachment`.

A *skeleton* is a program's own pose of a model. Skeletons and bones are counted from 1.

- **FTEBI-44.1** `skel_create` makes a skeleton for a model. Its bones are told from the bones that carry them, or all
  from the model when the second parameter is not 0. It gives 0 for a model without bones. A skeleton of the second kind
  also has the tags. Every number of a new skeleton is 0.
- **FTEBI-44.2** `skel_delete` ends a skeleton. A later `skel_create` for as many bones takes its number and its memory,
  but not in the same frame. FTE's server never moves the time that it compares, so there no number is taken again.
- **FTEBI-44.3** `skel_build` blends what an entity shows into a skeleton. Each bone keeps the part of itself that the
  fourth parameter says, and gets the part that the last one says. Without the last parameter the two parts are 1
  together. The first and last bone may be given, and 0 is the end on that side.
  - For skeleton 0 it makes a new one, which knows no model.
  - Without the model or the skeleton it gives 0.
  - A skeleton told from the model can only be built as a whole, and is told from the carriers from then on. For a part
    of it the console says "skel_build on non-relative skeleton".
- **FTEBI-44.4** An entity shows the animation `frame` at the time `frame1time`. Its bones up to `basebone` show
  `baseframe` (FTEMDL-2.4). Its `skeletonindex` takes the place of both.
- **FTEBI-44.5** `skel_build_ptr` does the same from a list of `skelblend_t` in the program's memory. Each has a model
  or another skeleton's, a range of bones, the part that is kept, and four animations with a time and a weight.
  - A record that keeps all and adds nothing is passed over. One that keeps nothing and adds nothing clears its first
    bone alone.
  - It gives 0 when a record's size is less than that of a `skelblend_t`.
  - An address that is not the program's ends the game.
  - FTE writes past a skeleton that has fewer bones than the record's model. Ours stops at the skeleton's last.
- **FTEBI-44.6** `skel_get_bonerel` tells a bone from the one that carries it, and `skel_get_boneabs` from the model.
  Both set `v_forward`, `v_right` and `v_up`. For a bone that is not there they give the map's own directions and the
  place 0. When the skeleton is told from the model, FTE multiplies the two matrices of `skel_get_bonerel` in the wrong
  order, and so does ours. For a bone without a carrier FTE then reads what is before the skeleton. Ours gives the bone
  as it is.
- **FTEBI-44.7** `skel_set_bone` sets a bone. `skel_premul_bone` turns one before what it was, `skel_premul_bones` does
  so for a range, and `skel_postmul_bone` turns one after. Each takes three directions, or uses `v_forward`, `v_right`
  and `v_up` without them. A bone that is not there is left out.
- **FTEBI-44.8** `skel_copybones` copies a range of bones between two skeletons. To one that is told from the model it
  copies the bones as told from it. The other way round it copies nothing.
- **FTEBI-44.9** `gettaginfo` gives where a bone or tag of an entity is in the map, and sets the three directions. Tag
  0, or one that is not there, is the entity's own place. When the entity is held by another (`tag_entity`), the place
  is told through that one, and so on. The entity itself is held at the tag that was asked for, and each one after at
  its `tag_index`. The pitch of a model that is not the map's or Half-Life's is turned by `r_meshpitch`.
- **FTEBI-44.10** `skel_set_bone_world` puts a bone of an entity's skeleton at a place of the map. With four parameters
  the last has angles. With more there are three directions, and with fewer the program's globals are used.
- **FTEBI-44.11** `setattachment` has an entity held by another at a tag. Without a name, or when the tag is not there,
  the entity is held at the other's own place. For a tag that is not there a developer's console says so.
- **FTEBI-44.12** `skel_mmap` gives the address of a skeleton's matrices, each of 12 floats, and 0 without a skeleton.
  The program may write there. `skel_ragupdate` gives 0, because ours, as an FTE server without that plugin, has no
  engine for rigid bodies.
- **FTEBI-44.13** `skel_get_bonename`, `skel_get_boneparent`, `skel_find_bone` and `gettagindex` give no name, or 0, for
  what is not there. The first bone's carrier is 0.

## FTEBI-46 A move that meets a model itself

**Source:** `server/world.c`, `World_ClipMoveToEntity`, `World_TransformedTrace`, `World_Move`; `common/com_mesh.c`,
`PlaneNearest`, `Mod_Trace_Trisoup`, `Mod_Trace`, `Mod_SetMeshModelFuncs`, `Alias_TransformVerticies_V`;
`gl/gl_hlmdl.c`, `HLMDL_Trace`; `server/pr_cmds.c`, `set_trace_globals`; `common/pmovetst.c`, `PM_TestPlayerPosition`,
`PM_PlayerTrace`.

A move is stopped by the box of an entity. `MOVE_HITMODEL` (4) asks for more: a move that meets the box goes on to the
model that the entity shows.

- **FTEBI-46.1** With `MOVE_HITMODEL`, the model decides when all of these hold. Otherwise the box does.
  - The box stops the move, or the move starts in it.
  - The entity is no portal, and no part of a map is its shape.
  - Its model is one with animations. A sprite or no model leaves what the box gave.
- **FTEBI-46.2** A model of triangles stops a move at the first triangle that the mover's box meets from its front. The
  move ends one 32nd of a unit before the triangle. A move that starts behind the triangles, or among them, does not
  start in something solid. The normal is that of the triangle, turned with the entity.
- **FTEBI-46.3** The model is posed as the entity shows it.
  - Bones are blended as they are in FTEBI-44. A model without bones shows one whole pose, with nothing between two.
  - The entity's pitch is multiplied by `r_meshpitch` (-1) and its roll by `r_meshroll` (1). A Half-Life model takes
    both as they are.
  - What a negative `skin` makes of the entity counts for the box alone.
- **FTEBI-46.4** The globals tell what was met.
  - For a triangle these are `trace_surfaceflags`, `trace_surfacename` with 15 letters at most, `trace_surface_id`,
    `trace_bone_id` and `trace_triangle_id`. The three numbers count from 1. The bone is the one that pulls a corner the
    most.
  - For a box around a bone they are `trace_brush_id`, its number from 1, `trace_brush_faceid`, its side from 1, and
    `trace_bone_id`. `trace_surface_id` is the part of the body. The side is 0 for a move that starts in the box.
- **FTEBI-46.5** A model that nothing can move is an `.iqm` without bones. As the shape of an entity whose `solid`
  is `SOLID_BSP`, it stops every move with its triangles, as FTEBI-47 says, and needs no `MOVE_HITMODEL`.
- **FTEBI-46.6** A player's own movement meets the triangles of an entity whose `solid` is `SOLID_BSP`.
  - The model has its first pose, or the one that its bones start from. Its angles are taken as they are.
  - A Half-Life model never stops a player.
- **FTEBI-46.7** A Half-Life model stops a move with the boxes around its bones. FTE misplaces them for an entity that
  is turned, for want of a term in `R_ConcatTransformsAxis`. Ours turns them with the entity.

`MOVE_LAGGED` (64) moves other players back to where a distant player last saw them. Everyone who plays in ours is on
the same machine and sees the present. So the move is an ordinary one.

## FTEBI-47 Solids of any size of mover

**Source:** `common/com_bih.c`, `BIH_ClipToTriangle`, `BIH_TestToTriangle`, `BIH_ClipBoxToBrush`, `BIH_TestBoxInBrush`,
`BIH_RecursiveTrace`, `BIH_RecursiveTest`, `BIH_Trace`, `BIH_TestContents`, `BIH_BuildNode`, `BIH_Build`,
`BIH_BuildAlias`; `common/q1bsp.c`, `Q1BSP_LoadBrushes`.

A map's hulls suit a few sizes of mover. A map can also list its brushes, in the lump `BRUSHLIST` of its extended part.
FTE keeps those, and the triangles of the models of FTEBI-46.5, in a tree that stops a mover of any size.

- **FTEBI-47.1** The lump has one list after another. Each has a version, the number of a model of the map, how many
  brushes there are, and how many planes. A brush has its box, its contents as a leaf of the map has them, how many
  planes there are, and the planes. The six sides of its box are planes too, which the list leaves unsaid.
- **FTEBI-47.2** Reading ends at a list of another version, of a model that the map lacks, or that says it is longer
  than the lump. A list that breaks off in a brush gives its model no brushes, and reading ends there. A list that has
  been read replaces all hulls of its model, for points too.
- **FTEBI-47.3** A move is stopped where the mover's box first meets a solid, one 32nd of a unit before it. One that
  starts in a solid starts solid, and goes on to what else is in its way. What does not move is only tested for being in
  one. An entity whose `geomtype` is 3 moves as a pillar with round ends.
- **FTEBI-47.4** A triangle is solid for 4 units behind its face, for a move that comes within about a unit of its
  box. A box is stopped by the sides of the box around the triangle too, so that it does not catch on a sharp edge.
  `pointcontents` finds no triangle.
- **FTEBI-47.5** The tree does not change how far a move gets to a solid. Fewer than 8 solids are looked at in turn, and
  more are divided in halves along an axis. Of two solids that are just as far off, the one that the tree looks at last
  stops the move. Each ends the move a 32nd of a unit before its own face, so `trace_fraction` can depend on which one
  it is.

## FTEBI-48 Half-Life's maps

**Source:** `gl/gl_model.c`, `Mod_LoadClipnodes`, `Mod_LoadSubmodels`, `Mod_LoadBrushModel`; `common/q1bsp.c`,
`Q1BSP_ChooseHull`; `server/pr_cmds.c`, `PF_cvar`; `server/sv_init.c`, `SV_SpawnServer`.

- **FTEBI-48.1** A map of version 30 has Half-Life's hulls. A box less than 3 wide is a point. One up to 32.1 wide takes
  the hull of a player that ducks (32 by 32 by 36) when it is less than 54.1 high, or else that of a player (32 by 32 by
  72). A wider one takes the hull of 64 by 64 by 64. A map of Quake's has no hull for a player that ducks. A model whose
  hull starts past the last node does not have that hull, and a smaller box or a point stands for it.
- **FTEBI-48.2** `cvar("halflifebsp")` is 1 in such a map and 0 in any other. There is no setting of the name.
- **FTEBI-48.3** The server's info tells of the level as it starts.
  - `*bspversion` is `30` for such a map.
  - `*startspot` is the place that the last level named for the players to start at.
  - `*cheats` is `ON` when `sv_cheats` is set.
  - `map` is the level's name, from the end of its start on.

## FTEBI-49 How a level starts

**Source:** `server/sv_init.c`, `SV_SpawnServer`; `server/pr_cmds.c`, `PR_SpawnInitialEntities`,
`PR_DoSpawnInitialEntity`, `PR_FallbackSpawn_Misc_Model`, `PR_FallbackSpawn_Func_Detail`, `SV_BadField`;
`qclib/pr_edict.c`, `PR_LoadEnts`, `ED_ParseEdict`, `ED_ParseEpair`; `gl/gl_model.c`, `Mod_LoadEntitiesBlob`.

- **FTEBI-49.1** A level's entities come from the first of these files that the game has, or else from the map.
  1. `maps/<sv_loadentfiles_dir>/<map>.ent`, when that setting has a value.
  2. `maps/<map>.ent`.
  3. `maps/<map>.edo`.

  No file is looked for when `sv_loadentfiles` is 0. The server's info has the checksum of the file as `*entfile`.
- **FTEBI-49.2** The globals `coop` and `deathmatch` take the settings of those names. `deathmatch` stays 0 when `coop`
  is set and the program has that global. The settings themselves are left as they are. Then `initents` of each program
  runs, in the order of the programs, when it has one. A program for QuakeWorld runs `StartFrame` after it. All of this
  is part of loading the level, so `initents` may precache and may write to the world.
- **FTEBI-49.3** The first entity of the text is the world, and each later one is a new entity. A text that ends inside
  an entity still gives that entity, with the pairs before the end. These words may stand where the `{` of an entity
  should be:
  - `Version` and the word after it are passed over.
  - `entity` and a number may stand before the `{`. The number means nothing, and the entity is a new one even when it
    is the first. Without the `{` the level ends with `Progs loading found %s, not '{'`.
  - `progs` and `globals` start the blocks of a saved game. No map has them, and ours ends the level at them as at any
    other word.

  Any other word ends the level with `Bad entity lump: '%s' not recognised (last ent was %i)`.
- **FTEBI-49.4** Pairs are read as FTEBI-16.6 says, and a value that is not right does not end the level.
  - A number with something after it is still stored. A vector keeps the parts before the wrong one.
  - A function or a field that nothing has prints `Can't find function %s` or `Can't find field %s`.
  - What stands between a `{` and its `}` inside an entity is passed over.
  - Spaces at the end of a name are cut in every game.
  - `light` is `light_lev` only when there is no field `light`.
- **FTEBI-49.5** Some names mean something to the server where no field has them.
  - `traileffect` and `emiteffect` name an effect. Its number goes into `traileffectnum` or `emiteffectnum`.
  - `MIDI` and `CD` on the world are its music, in any case of letters. They may start with `_`.
  - `sky` and `fog` are the client's.
  - `skyroom` is where the camera of the sky stands. The server also tells each client what can be seen from there
    (FTENET-2).

  Any other name prints `'%s' is not a field` when `developer` is set, unless it starts with `_`.
- **FTEBI-49.6** `spawnflags` leave an entity out by the settings, with the bits that the server of the game reads
  (EDICT-8.4, H2-13.8). A program with a function `CheckSpawn` turns that off. A `skill` below 0.5 is easy, one above
  1.5 is hard, and any other is medium. The class of a Hexen II player is the setting `cl_playerclass`. Our host's name
  for it, `_cl_playerclass` (H2-13.6), is a second name of the same setting. A program for QuakeWorld has skills too. An
  empty `skill` becomes 1 unless `deathmatch` is set.
- **FTEBI-49.7** Then these things happen, in order. They end when the entity has been removed.
  1. `SV_OnEntityPreSpawnFunction` runs with `self` as the entity.
  2. An entity without a `classname` prints `No classname` and is removed.
  3. The global `__fullspawndata` gets the entity's text, with tabs for the ends of lines.
  4. The entity's function runs. It is the first of these that there is: `spawnfunc_` and its class, its class, and
     `SV_OnEntityNoSpawnFunction`. Of the first two, the last program that has one is asked. A developer is told of one
     that wants parameters. `CheckSpawn` runs in its place, with the function as its parameter, or 0 for none.
  5. `SV_OnEntityPostSpawnFunction` runs. FTE runs `SV_OnEntityPreSpawnFunction` a second time in its place, which is a
     mistake that ours does not have.

  An entity that the map editor adds in play enters the level the same way. Its text is what a map would have for it.
  One that the settings leave out, or that removes itself at once, is no failure.
- **FTEBI-49.8** Some classes need no function.
  - `misc_model` and `func_detail_illusionary` become static. They turn to any side when their second angle is below 0.
  - `func_detail`, `func_detail_wall`, `func_detail_fence` and `func_group` become solid parts of the map.

  The model is `model`, or `mdl` when there is no `model`, or `*null`. Any other class prints `Couldn't find spawn
  function for %s` once, for the first 32 classes, and the entity is removed.
- **FTEBI-49.9** The world's `angles` are 0 once the entities have been spawned, and the world can no longer be written.
  `sv_readonlyworld` set to 0 leaves it open. A world that is closed and whose `origin` is not 0 prints a warning. The
  global `startspot` gets its value after the level's first frames.
- **FTEBI-49.10** With `pr_imitatemvdsv` above 0, a program for QuakeWorld finds `mvdsv` in the world's `targetname`,
  the server's name in its `netname`, and 103 in its `items`.

## FTEBI-50 What a client carries to the next level

**Source:** `server/sv_init.c`, `SV_SpawnParmsToQC`, `SV_SpawnParmsToClient`, `SV_SaveSpawnparmsClient`,
`SV_GetNewSpawnParms`; `server/sv_user.c`, `SV_Begin_Core`.

- **FTEBI-50.1** A client carries the globals `parm1` to `parm64`, and the text of the global `parm_string`. A global
  that the program does not have is 0 for the client. A program for any game may leave them out.
- **FTEBI-50.2** `SetNewParms` gives a new client its parms. A program without that function gives it the parms as the
  globals have them.
- **FTEBI-50.3** When a level ends, the globals first take the values that the client came with. Then `SetChangeParms`
  runs with `self` as the player, and the client takes the values that it leaves. A program without that function
  changes nothing. A client that is not in the game yet goes on with what it came with, and the function does not run.
- **FTEBI-50.4** A program with the function `ClientReEnter` keeps the player itself. The player's fields are kept when
  the level ends. On the next level these things happen, in order, in place of `ClientConnect` and `PutClientInServer`:
  - The player's fields take the kept values.
  - The field `stats_restored` becomes 1.
  - The `parm` globals take the client's values.
  - `ClientReEnter` runs. Its parameter is the time of the new level less the time at which the last one ended.
- **FTEBI-50.5** `restart` keeps every client as it is, with its number, its info string and the parms that it came to
  the level with. `SetChangeParms` does not run. After `changelevel . .` a program with `ClientReEnter` has each player
  back with the fields that it had at that moment.

## FTEBI-51 Settings and translated texts in globals

**Source:** `common/pr_bgcmd.c`, `PR_ProgsAdded`, `PR_FoundAutoCvarGlobal`, `PR_FoundDoTranslateGlobal`, `PR_AutoCvar`,
`PR_AutoCvarApply`; `common/cvar.c`, `Cvar_Get2`.

The engine looks through the globals of every program when it is loaded, an added one (FTEBI-52) too.

- **FTEBI-51.1** A global named `autocvar_` and the name of a setting holds that setting. When there is no such setting,
  one is made with the value that the program gives the global. This is for floats, whole numbers, strings and vectors.
  A vector is written as three numbers. A float whose name ends with `_x`, `_y` or `_z` is taken for a part of a vector
  and holds nothing.
- **FTEBI-51.2** The global then gets the setting's value. A vector gets the first three words of the text, and 0 for
  each that is not there. A string is null when the text is empty.
- **FTEBI-51.3** When the setting changes later, the global changes with it in every program, before the next
  statement. A global of a setting's other name follows it too.
- **FTEBI-51.4** A string named `dotranslate_` and anything gets the text that the player's language has for it. The
  setting `lang` is the language. The texts come from two files: the program's own, and one for every program, whose
  name starts with `common`. For the program `progs.dat` and the language `de_AT`, the program's own file is the first
  of these that there is, and the other is found in the same way:
  - `progs.dat.de_AT.po`;
  - `progs.dat.de.po`;
  - `progs.dat.default.po`.

## FTEBI-52 Adding programs

**Source:** `server/pr_cmds.c`, `AddProgs`, `PF_addprogs`, `Q_InitProgs`, `PR_SSQC_CheckHeaderCrc`; `common/common.c`,
`version_number`.

FTEVM-24 says how a machine runs several programs.

- **FTEBI-52.1** `addprogs` adds the program in the file that its parameter names, and gives its number. It gives -1 for
  an empty name and when the program cannot be added.
- **FTEBI-52.2** These rules hold too:
  - A program that is there already is not added again. Its number is the result.
  - A name of 128 characters or more gives -1.
  - When the program cannot be added, `Failed to load %s` is printed.
- **FTEBI-52.4** The checksum in the program's header says what it is for. A program with the checksum 0, or with one of
  the server's own game, is added. For any other `Unable to load "%s" due to mismatched gametype/progdefs` is printed. A
  file that is no program is not added, and a line says so.
- **FTEBI-52.5** A server tells each program its version, 10700. `VersionChat` gets it and gives the program's own. A
  number below 0 ends the game. Any other that is not 10700 prints `Warning: Progs may not be fully compatible` for a
  developer. Then `FTE_init` gets the version. In FTE an added program gets another number, because FTE writes the
  parameter to that program's globals and then copies the first program's over it. Ours gets 10700.
- **FTEBI-52.6** A server's level starts with these programs beside the first, in order:
  - Those that the file `mod.gam` lists after `extraprogs=`, or `extraqwprogs=` for QuakeWorld, each with a `;` after
    its name. FTE passes over 13 characters for either, so the first two after `extraprogs=` are lost.
  - `fteadd.dat`, when the game has the file.
  - `hlbsp.dat`, for a map of Half-Life's format, when the game has the file.
  - Those that the settings `addon0` to `addon15` name.

  The function `init` of each runs once it is added, with the number of the program before it. The first program's runs
  after `fteadd.dat`, and with a Half-Life map that has `hlbsp.dat` it does not run. A first program with the function
  `AddAddonProgs` is given the names from `mod.gam` and the settings, and adds the programs itself.

## FTEBI-53 How a game starts

**Source:** `client/cl_main.c`, `CL_ExecInitialConfigs`; `common/common.c`, `COM_ParsePlusSets`; `common/cmd.c`,
`Cmd_Exec_f`, `Cmd_set_f`; `common/cvar.c`, `Cvar_LockDefaults_f`, `Cvar_PurgeDefaults_f`, `Cvar_Reset_f`; `common/fs.c`,
`FS_ChangeGame`; `server/pr_cmds.c`, `Q_InitProgs`; `server/sv_main.c`, `SV_StartInitialMap`.

FS-7 says how the game's files are found, and what its manifest gives.

- **FTEBI-53.1** A new host runs these commands before its first level, in order:
  1. `unbindall`, and the aliases `restart_ents`, `startmap_sp`, `+attack2` and `-attack2`.
  2. `cl_warncmd 0`.
  3. `sv_gamedir`, with the folder that other computers are told (FS-7.6), then the commands of the game's manifest.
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
  because a new host has nothing that they would change. FTE makes `restart` an alias of `map_restart`, and in ours it
  is a command that does the same. A host that starts on a map with no script runs only `sv_gamedir`, the manifest's
  commands and the command line's.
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

  The key `*gamedir` of the server's info has the folder that other computers are told. The command `sv_gamedir` of
  every game sets it as QW-15.4 says. Alone it prints `Current gamedir: %s`, and a path it refuses with `%s should be a
  single filename, not a path`.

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
- **FTEBI-53.8** Not FTE's: how the host of QuakeC Studio gives a program its files (FTEBI-11, FTEBI-12), since FTE's
  own functions for files are of its engine:
  - The files that a program reads and searches are those of the search path (FS-9). A search also finds a file that a
    nearer one hides.
  - A program's files are written in the folder that FS-7.6 has for new files, and nowhere else.
  - A name to write is refused when it is not in UTF-8, or when one of its parts between `/` is empty, is made only of
    dots and spaces, or has a `:`, a `\` or a byte 0. So no name leads out of that folder.
  - The time that a file was written is told in the computer's zone. A time in a zip that has no zone is taken for one
    of that zone.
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
  - The text is the third word when that word is in quotes, or is one that starts with `\"` (FTEBI-10.2).
  - Any other text is the rest of the line, up to a `//`, without the white space at its end.
  - With no name or no text, `%s %s <value>` is printed with the command and the name, or `<var>` for no name.
  - A setting that `seta` has set is saved in the host's `config.cfg`, as a line of `seta`.
  - A `$` in the text stays as it is. FTE puts the text of the setting that it names there.
- **FTEBI-53.12** The console runs a line at a time. A line ends at a line end, or at a `;` that is in no comment and in no
  quotes. Quotes that start with `\"` go on past `\"` and `\\`.
- **FTEBI-53.13** `config.cfg` has each text as FTEBI-10.5 writes it. So a text with a line end or a `"` is one word of one
  line, and the next host reads it as it was.
