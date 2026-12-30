# FTE's builtins

What the engine functions of FTEQW do when a program calls them. A project whose engine is FTEQW has these builtins,
with the opcodes of [`fte-vm.md`](fte-vm.md). [`builtins.md`](builtins.md) has id's and vkQuake's.

**Upstream:** `fte-team/fteqw` at the commit in [`porting.md`](../porting.md#upstreams). Paths are under `engine/`.

## FTEBI-1 Which function a number is

**Source:** `server/pr_cmds.c`, `BuiltinList`, `PR_ResetBuiltins`, `PR_EnableEBFSBuiltin`, `PR_SSQC_MapNamedBuiltin`;
`client/pr_csqc.c`, `BuiltinList`, `PR_CSQC_MapNamedBuiltin`; `client/pr_menu.c`, `BuiltinList`,
`PR_Menu_MapNamedBuiltin`.

FTE lists its builtins in three tables, one for each kind of program: the server's, the client's and the menu's.
`cargo xtask engines` writes them to `crates/qc-builtins/src/fte/table.rs` from the source, as FTE's standard build
compiles them. A row whose function is `PF_Fixme` is a builtin that kind of program does not have.

- **FTEBI-1.1** The server and the menu have builtin numbers 1 to 1023, and the client 1 to 799.
- **FTEBI-1.2** The server numbers its builtins in this order:
  1. Each row has the number of the program's own game, `nqnum`, `qwnum` or `h2num`, when it is not 0.
  2. For a QuakeWorld program `precache_vwep_model` has its extension number, 532.
  3. Each row has its extension number, `ebfsnum`, when no builtin has that number yet and one of these holds:
     - the row is current, and no other current row with a function has the number;
     - the row is obsolete, and no current row with a function has the number.
- **FTEBI-1.3** The client and the menu give each row its one number. Where two rows have the same number the later
  row has it.
- **FTEBI-1.4** A function the program declares as builtin 0 is found by its name when the program loads. The first
  row with that name and a function is given the highest number that has no builtin. A name the table does not have
  stays builtin 0.
- **FTEBI-1.5** A call of a builtin the program's kind does not have ends the program with
  "Builtin N:name not implemented.", the number and the name the program gave it, and
  "Mod is not compatible.". When FTE lists builtins with that extension number, their names are printed first, after
  "Mod forgot to ensure support for builtin N:name".
- **FTEBI-1.6** Three things change the numbers that a server's program starts with:
  - `pr_imitatemvdsv` above 0 gives a QuakeWorld program MVDSV's builtins at MVDSV's numbers, 83 to 103. The engine
    prints a line that says so.
  - `pr_compatabilitytest` above 0 leaves out step 3 of FTEBI-1.2. A builtin gets its extension number when the
    program asks for an extension that has it.
  - A Quake program for the re-release has the re-release's builtins at 79 to 92, `checkextension` at 99, and no other
    extension number. It is one for the re-release when it has a function `ex_centerprint` and none called
    `centerprint`, or when the first function that it declares as builtin 90 has `centerprint` in its name.

The vectors of FTEBI-2 and the sections after it are the QuakeC programs of
[`vectors/fte-server/`](vectors/fte-server/README.md). FTE's own server ran each one, and what it printed is beside it.

## FTEBI-2 The engine around them

**Source:** `common/pr_bgcmd.c`, the settings at its top, `PR_BIError`, `PF_Common_RegisterCvars`; `common/fs.c`,
`QCFG`, `HEX2CFG`; `common/common.c`, `Con_Printf`; `common/bothdefs.h`, `common/protocol.h`, `server/server.h`, the
limits.

- **FTEBI-2.1** The settings that builtins read exist from the start, each with FTE's first value. `com_parseutf8` is
  0 for Quake and -1 for Hexen II, since FTE runs a few settings of its own for the game it finds.
- **FTEBI-2.2** A server has room for 16384 models and 4096 sounds, number 0 of each included.
- **FTEBI-2.3** A message for the clients that are near has 1024 bytes, and every other message 65536. An angle takes
  2 bytes and a coordinate 4.
- **FTEBI-2.4** An error that a builtin raises itself ends the server with the message. When the setting `developer`
  is not 0 the message is a warning instead, the call gives 0, and the program goes on.
- **FTEBI-2.5** `dprint` prints only when the setting `developer` is not 0.
- **FTEBI-2.6** One print writes at most 4094 bytes. The rest of the text is lost, its line end included.
- **FTEBI-2.7** A setting that the game's own server also has starts at FTE's value. One that something has set by then
  keeps what it was set to.
- **FTEBI-2.8** Seven settings have a second name, such as `sv_stepheight` for `pm_stepheight`. Both names are the same
  setting.
- **FTEBI-2.9** FTE sets some settings for the game it finds. For Quake `sv_bigcoords` is empty and not 1. For Hexen II
  `sv_mintic` is 0.05, `sv_maxspeed` is 640, and the sounds of a splash and of a landing are Hexen II's.

## FTEBI-3 Text

**Source:** `common/pr_bgcmd.c`, `PF_VarString`, `PF_strconv` and its `chrconv_` functions, `PF_strncmp`,
`PF_strncasecmp`, `PF_strpad`, `PF_strtrim`, `PF_chr2str`, `PF_str2chr`, `PF_strreplace`, `PF_strireplace`,
`PF_infoget`, `PF_infoadd`, `PF_strlennocol`, `PF_strdecolorize`; `common/common.c`, `COM_ParseFunString`,
`Info_SetValueForStarKey`, `unicode_encode`, `unicode_decode`, `unicode_strtoupper`.

- **FTEBI-3.1** A builtin that takes any number of strings joins them, 65543 bytes at most.
- **FTEBI-3.2** Unless the setting `utf8_enable` is on, a character is a byte.
- **FTEBI-3.3** `strconv` changes letters, then their colour, then the colour of digits and signs, each by its own
  number. `strtolower` and `strtoupper` change the letters a to z, and those of Quake's own character set at 0xe000
  when the text is Quake's.
- **FTEBI-3.4** `strlennocol` counts the characters that show, and `strdecolorize` gives them. What marks a colour, a
  link or a style, such as `^1`, `^x123`, `^&12`, `^m` and `^[`, does not show. `^^` shows one `^`.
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
- **FTEBI-4.8** `min` and `max` take two numbers or more, and raise an error for fewer.

## FTEBI-5 Vectors and angles

**Source:** `common/pr_bgcmd.c`, `PF_anglemod`, `PF_anglesub`, `PF_vectorvectors`, `PF_vectoangles`,
`PF_rotatevectorsbyangles`, `PF_rotatevectorsbymatrix`, `PF_changepitch`, `PF_vectoyaw`; `common/mathlib.c`,
`VectorVectors`, `VectorAngles`; `server/sv_move.c`, `World_GetEntGravityAxis`, `World_changeyaw`.

- **FTEBI-5.1** `anglemod` adds or takes 360 until the angle is at least 0 and below 360. It does not round the angle.
- **FTEBI-5.2** `anglesub` gives the first angle less the second, from -180 to 180.
- **FTEBI-5.3** `vectoangles` gives whole precision, where id's gives whole degrees. With a second vector it also gives
  the roll that points the top along that vector.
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

## FTEBI-7 Hash tables

**Source:** `common/pr_bgcmd.c`, `PF_hash_createtab`, `PF_hash_findtab`, `PF_hash_add`, `PF_hash_get`,
`PF_hash_getkey`, `PF_hash_delete`, `PF_hash_destroytab`; `qclib/hash.c`, `Hash_Key`, `Hash_Add`.

- **FTEBI-7.1** `hash_createtab` gives the lowest free handle from 1 on. A name that is not in a table gives the third
  parameter of `hash_get`, or 0.
- **FTEBI-7.2** A new value takes the place of the name's newest one. Names match in case, and a table has no empty name.
- **FTEBI-7.3** With `HASH_ADD`, and without `HASH_REPLACE`, the new value is one more for the name. `hash_get` gives
  the newest of the type asked for, or the one a number of places after it.
- **FTEBI-7.4** `hash_delete` takes the newest value of a name out and gives it.
- **FTEBI-7.5** `hash_getkey` counts along the table's lists. `Hash_Key` says which list a name is in, and the newest
  name of a list is first.
- **FTEBI-7.6** Table 0 exists without being made and outlives the map. Its values are texts unless a value says otherwise.

## FTEBI-8 Settings

**Source:** `common/pr_bgcmd.c`, `PF_Cvar_FindOrGet`, `PF_cvar_string`, `PF_cvar_defstring`, `PF_cvar_description`,
`PF_cvar_type`, `PF_cvar_set`, `PF_cvar_setf`, `PF_registercvar`; `server/pr_cmds.c`, `PF_cvar`; `common/cvar.c`,
`Cvar_FindVar`, `Cvar_Get2`, `Cvar_SetValue`.

- **FTEBI-8.1** Reading or setting a name that no setting has makes one, unless the setting `pr_autocreatecvars` is 0.
  Its text is empty, but `sv_maxairspeed` starts at 30 and `sv_jumpvelocity` at 270. `cvar_type` makes none. A name that
  is empty or has a space, a line end or one of `"`, `^`, `$` and `;` cannot be a setting's.
- **FTEBI-8.2** The letters of a name match in either case. `cvar_setf` writes a number with six decimal places and
  leaves out the zeros at the end.
- **FTEBI-8.3** `registercvar` reads its value only when the program gives flags too. It gives 1 when it made the
  setting, and 0 when there was one or the name cannot be a setting's.
- **FTEBI-8.4** `cvar_type` gives 1 for a setting that exists, and adds 2 for a saved one, 4 for a private one and 8 for
  one of the engine's. A private setting reads as nothing.
- **FTEBI-8.5** Three names are no settings. Reading `pr_checkextension`, `pr_builtin_find` or `pr_map_builtin` gives
  that builtin its extension number and returns the number.

## FTEBI-9 Memory

**Source:** `common/pr_bgcmd.c`, `PF_memalloc`, `PF_memrealloc`, `PF_memfree`, `PF_memcmp`, `PF_memcpy`, `PF_memfill8`,
`PF_memptradd`, `PF_memstrsize`; `qclib/initlib.c`, `PR_PointerToNative_Resize`, `PR_PointerToNative_MoInvalidate`,
`PF_memgetval`, `PF_memsetval`.

[`fte-vm.md`](fte-vm.md) has the memory itself (FTEVM-19).

- **FTEBI-9.1** `memalloc` gives bytes that are 0, one at least and 16777216 at most. `memrealloc` keeps the bytes the
  block had. Either raises an error when it gets no memory.
- **FTEBI-9.2** A pointer to a temporary string reads only the bytes the string has, less its last. Writing past them
  makes the string longer, up to 1048576 bytes.
- **FTEBI-9.3** For any other pointer the offset of `memcpy`, `memcmp` and `memfill8` moves the bytes that are checked,
  but not the bytes that are used.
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
  one, one that starts with `/`, and one that has `:`, `\` or `..`.
- **FTEBI-11.2** A `.cfg` file that is in no folder or in `configs/` may have a player's passwords. It is read in
  `data/` only.
- **FTEBI-11.3** `fopen` gives the lowest free handle from 1000 on, and -1 for a file it does not open. Up to 256 files
  are open at once. Mode 0 reads, 1 appends, 2 writes, 3 is an empty file, 4 reads the whole file, and 5 and 6 put it in
  the program's memory. Any other mode, or none, opens nothing. A file to append to that is not there is a new one.
- **FTEBI-11.4** `fgets` gives a line without its line end and without any `\r`, and a byte 0 as the two bytes C0 80. A
  line is at most 4095 bytes. The byte after them is read and lost. At the end of the file it gives the null string. In
  mode 4 it gives the text up to the first byte 0 each time.
- **FTEBI-11.5** A file is written when it is closed, whole. Until then the program and others read what was there. A
  file open to read takes no writing.
- **FTEBI-11.6** `frename` and `fremove` give 0 when they are done, -1 for a refused name and -5 when the file is not in
  `data/`. FTE's server for Unix has 0 and -5 of `fremove` the other way round; its client for Linux
  and its programs for Windows do not. `fcopy` gives 0, -1 when there is nothing to copy and -2 when it cannot write. FTE's `fcopy` opens the file it
  reads to write the copy to, so the copy is never made and the file can be lost. Ours writes the copy.
- **FTEBI-11.7** A file that is still open when the program ends is closed. The console says so for one that was open to
  write, and for any other only to a developer.
- **FTEBI-11.8** `fexists` gives 0 always. FTE asks whether the file is in the first folder it searches, and counts the
  folders from 2. `rmtree` prints that it is not there. `whichpack` gives the name of the pack a file is in, empty for a
  file in no pack, and with flag 2 the path of the pack or the folder.
- **FTEBI-11.9** `fseek` and `fsize` give the place or the size that was, and change it when the new one is not below 0.
  A file that is written may be longer after `fsize`, and the bytes between are 0 or what the file had there. Our files
  have at most 268435456 bytes.
- **FTEBI-11.10** `fread` and `fwrite` give the number of bytes they moved. Only a file open in mode 0 is read. An
  address outside memory raises an error.
- **FTEBI-11.11** `fgets` of a file in the program's memory gives its address. In mode 6 the file is written back when it
  is closed. The third parameter of `fopen` is the least size of the memory, and the size never grows after that.
- **FTEBI-11.12** `buf_loadfile` adds a file's lines to a buffer, each up to 8191 bytes. `buf_writefile` writes texts of a
  buffer as lines, from a first place on. Without a count, it leaves out as many at the end as it skips at the start.
- **FTEBI-11.13** FTE opens a connection for an address such as `tcp://` when there is no mode. Ours opens none, and
  gives -1 as FTE does when `pr_enable_uriget` is 0.

## FTEBI-12 Searches for files

**Source:** `common/pr_bgcmd.c`, `PF_search_begin`, `search_enumerate`, `search_close`, `PF_search_getfilename`,
`PF_search_getfilesize`, `PF_search_getfilemtime`, `PF_search_getpackagename`, `PF_search_fopen`; `common/fs.c`,
`COM_EnumerateFilesPackage`, `FS_WhichPackForLocation`; `server/sv_sys_unix.c`, `Sys_EnumerateFiles2`.

- **FTEBI-12.1** `search_begin` gives the lowest free handle from 0 on, and -1 for a refused pattern. A pattern is refused
  when it is empty, starts with `..`, `/` or `\`, or has a `:` without flag 16.
- **FTEBI-12.2** Each folder of a pattern matches one folder of a path, as `buf_cvarlist`'s patterns do. A folder is
  found too, with a `/` at its end. A name that starts with `.` is not found. Our order in a folder is by name, where
  FTE's is the disk's.
- **FTEBI-12.3** The search goes through the folders and packs in the order that the engine reads them. A path that was
  found is not found again, but with flag 4 it is. Flag 16 allows several patterns with `:` between them, and flag 32
  sorts the paths.
- **FTEBI-12.4** A number that the search has no file for gives the null string or 0. `search_getfilemtime` gives a local
  time as `2024-01-31 23:59:59`, and nothing for a file in a pack.
- **FTEBI-12.5** The fourth parameter chooses one pack by its name, and with flag 2 a pack or a folder by its path. With
  flag 8 too, the pack or folder need not be one that the engine reads.

## FTEBI-13 Digests and encodings

**Source:** `common/pr_bgcmd.c`, `PF_crc16`, `PF_digest_internal`, `PF_digest_ptr`, `PF_base64encode`,
`PF_base64decode`, `PF_uri_escape`, `PF_uri_unescape`, `PR_GetReadQCPtr`; `common/common.c`, `Base64_EncodeBlock`,
`Base64_DecodeBlock`; `common/crc.c`, `CRC16_Update`, `CRC16_Finish`.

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
  function has the same name, the function that the global holds is meant. `calltimeofday` runs the function `timeofday`,
  if there is one, with the second, minute, hour, day, month from 0, year, and a text such as
  `Wed Jan 31, 23:59:59 2024`.
- **FTEBI-14.4** `uri_get` makes a request and `netaddress_resolve` asks for the address of a name. Ours does neither.
  `uri_get` prints that the address is blocked and gives 0, as FTE does when `pr_enable_uriget` is 0.
  `netaddress_resolve` knows only the game's own server, as FTE does when `net_enabled` is 0. That server is
  `internalserver`, which has port 0, or `QLoopBack` with the port after a `:` or the second parameter.
- **FTEBI-14.5** `localcmd` adds the joined text to the commands that the console runs next, as long as they stay below
  65536 bytes together. `host_framerate 0` with a line end is `sv_mintic 0` instead.
- **FTEBI-14.6** `error` prints its text, then ends the server with `Program error:` and the text. For a developer it
  prints `break statement` instead and the program goes on. `break` prints the same. `traceon` and `traceoff` change
  nothing that is seen without a debugger.
- **FTEBI-14.7** `ignore` and the builtins that FTE's server only knows by name, such as `getsoundtime`, `set_extra_flags`
  and `js_run_script`, do nothing and give 0.

## FTEBI-15 Entities

**Source:** `common/pr_bgcmd.c`, `PF_FindString`, `PF_FindFlags`, `PF_FindFloat`, `PF_FindList`, `PF_findchain`,
`PF_findchainflags`, `PF_findchainfloat`, `PF_findradius`, `PF_findradius_list`, `PF_nextent`, `PF_Spawn`,
`PF_respawnedict`, `PF_WasFreed`, `PF_num_for_edict`, `PF_edict_for_num`, `PF_copyentity`, `PF_entityprotection`,
`PF_touchtriggers`; `server/pr_cmds.c`, `ED_Spawned`, `ED_CanFree`, `PF_Remove`, `PF_RemoveInstant`; `qclib/pr_edict.c`,
`ED_Alloc`, `ED_AllocIndex`, `ED_Free`.

- **FTEBI-15.1** A new entity takes the first number that is free, when either of these holds:

  - It was freed in the first 2 seconds.
  - It was freed more than half a second ago.

  Without one it takes the next number. When only the last number of all is left, it takes any that is free. When there
  is none, the server ends with `ED_Alloc: no free edicts (max is %i)`.
- **FTEBI-15.2** A new entity's fields are 0 but for these, where the program declares them. The four `dimension_` fields
  are the global `dimension_default`, or 255 without it. `drawflags` is 96, but not in Hexen II. `Version` and
  `uniquespawnid` count the entities that had its number.
- **FTEBI-15.3** `find`, `findfloat` and `findflags` give the first entity after another whose field matches, or the
  world. Texts match when they are the same byte for byte, numbers when their bits are, and flags when any bit is in
  both. `find` with an empty text finds a field that is not set. A field that no entity has is an error.
- **FTEBI-15.4** `findchain`, `findchainfloat` and `findchainflags` give the last entity that matches. Each one's `chain`
  is the one that matched before it, or the field that the third parameter names is. The first one's is the world. A
  field that is not set matches no text.
- **FTEBI-15.5** `find_list` gives an array of the entities whose field has a value of a type, in the order of their
  numbers, with the world after them. It writes how many there are into its fourth parameter. For a type that it does
  not know it gives 0. By text it passes over an entity that is protected (FTEBI-15.8).
- **FTEBI-15.6** `findradius` chains the entities that are no farther than a radius, measured to the middle of their
  box. With `sv_gameplayfix_findradiusdistancetobox` it measures to the nearest point of the box. It passes over an entity
  that is not solid and has not flag 16384, but not with `sv_gameplayfix_blowupfallenzombies`. `findradius_list` gives an
  array of those that also touch the box of the radius. It measures from the box as if it stood at the map's origin. FTE's
  array is in the order of its area grid, and ours is by number.
- **FTEBI-15.7** `respawnedict` clears the entity of a number and makes it new, whether it was free or not. It writes
  whether it was in use into its second parameter. The numbers below it that were never used become free. A number past
  the most is an error that ends the server.
- **FTEBI-15.8** `entityprotection` with 1 makes an entity one that no statement and no builtin may write, and with 0 one
  that they may. Any other number changes nothing. It gives the number back. Without it, only the world is protected, once
  the map has started.
- **FTEBI-15.9** `remove` frees an entity. It clears what id's `ED_Free` clears (EDICT-7.1), and `pvsflags` and
  `SendEntity`. The entity keeps its other fields. `removeinstant` does the same, but the number may be taken again at
  once. The world and the entities of players are never freed. That holds for the entities of a map too, so the world
  stays when the program has no `worldspawn`.
- **FTEBI-15.10** `copyentity` copies every field of an entity to another, or to a new one without a second parameter, and
  links it. It gives that entity. An entity that is free or protected is an error.
- **FTEBI-15.11** `touchtriggers` links an entity, `self` without a parameter, and runs the `touch` of the triggers that
  it is in. With a second parameter it moves the entity there first.

## FTEBI-16 Fields and values as text

**Source:** `common/pr_bgcmd.c`, `PF_numentityfields`, `PF_findentityfield`, `PF_entityfieldref`, `PF_entityfieldname`,
`PF_entityfieldtype`, `PF_getentityfieldstring`, `PF_putentityfieldstring`, `PF_loadfromfile`, `PF_loadfromdata`,
`PF_writetofile`, `PF_generateentitydata`, `PF_parseentitydata`, `PF_eprint`, `PF_coredump`; `qclib/pr_edict.c`,
`PR_UglyValueString`, `PR_ValueString`, `ED_ParseEval`, `ED_ParseEpair`, `ED_ParseEdict`, `PR_SaveEnt`, `PR_RestoreEnt`,
`PR_SaveEnts`, `PR_SaveCallStack`, `ED_WriteGlobals`; `qclib/qcc_cmdlib.c`, `QCC_COM_Parse`.

- **FTEBI-16.1** Each field has a place in a list, which `numentityfields` counts. `entityfieldname`, `entityfieldtype` and
  `entityfieldref` give the name, the type and the field itself of a place. For a place past the end they give the null
  string and 0. `findentityfield` gives the place of a name, or 0. FTE's list has the fields of its engine first, then
  the program's vectors, then the rest. It has the engine's even when the program does not declare them. Ours has the
  program's in the order of the program.
- **FTEBI-16.2** The text of a value is what a saved game has:

  - A float or a double without a fraction is a whole number, and any other has six digits after the point.
  - A vector is its three parts with a space between them, each written like a float.
  - A string has `\n`, `\"`, `\\` and the like for the characters that would end it.
  - A function is `0:` and its name. A field is its name. An entity is its number.
  - A pointer is in hexadecimal.
- **FTEBI-16.3** `putentityfieldstring` sets a field from a text, and gives 1 when the text was right. A function may have
  the number of its program and a `:` before it. A name that nothing has prints `Can't find function %s`, and the field
  stays. An entity may have `entity ` before its number. A vector takes the parts that there are, and the others are 0.
- **FTEBI-16.4** A number is read as C reads it, up to the first character that is none of it. A whole number may be in
  octal or hexadecimal.
- **FTEBI-16.5** `generateentitydata` gives an entity as `{`, a line `"name" "value"` for each field that is not 0, and `}`.
  The fields for one part of a vector, whose names end in `_x`, `_y` or `_z`, are not in it. The text has at most 65535
  bytes. `writetofile` writes it to an open file, and `eprint` prints it after `Entity %i:`.
- **FTEBI-16.6** `parseentitydata` sets an entity's fields from such a text, from an offset on, and leaves the others as they
  are. It gives the offset after the `}`. A name that no field has, or that starts with `_`, is passed over.
  `loadfromdata` and `loadfromfile` make a new entity for each one in a text, and run nothing. They give -1 when there is
  no text, else 0. A text that ends before the `}` is where FTE's server stops. Ours prints the reason and gives 0.
- **FTEBI-16.7** `getentityfieldstring` gives the text of a field, and the null string for one that is not set. It tests only
  the first part of a vector, so `'0 2 3'` counts as not set. For a double, it tests the first half. A `drawflags` of 96, a
  `dimension_` field of 255 and `uniquespawnid` count as not set too.
- **FTEBI-16.8** `coredump` writes the file `core.txt` with the functions that run, the globals that a saved game keeps and
  every entity. The values of locals are the ones they have now. FTE takes a caller's from the wrong place of its stack.

## FTEBI-17 JSON

**Source:** `common/pr_bgcmd.c`, `PR_JSON_Count`, `PR_JSON_Linearise`, `PF_json_parse`, `PF_json_get_value_type`,
`PF_json_get_name`, `PF_json_get_integer`, `PF_json_get_float`, `PF_json_get_string`, `PF_json_get_length`,
`PF_json_get_child_at_index`, `PF_json_find_object_child`; `common/json.c`, `JSON_Parse`, `JSON_ParseNode`,
`JSON_ParseString`, `JSON_SkipWhite`, `JSON_ReadBody`.

- **FTEBI-17.1** `json_parse` gives a pointer to the one value of a text, or a null pointer when the text is wrong. It
  differs from the JSON standard in these ways:

  - Comments of C and C++ are blanks, and a UTF-8 byte order mark may be first.
  - A list or an object may have a `,` after its last value.
  - A key without a `:` is passed over, and so is one whose value is missing at the end.
  - A word without quotes is a number, whatever it is. `true`, `false` and `null` may be in capitals.
  - A blank between a value of a list and the `,` after it is wrong.

  Ours also refuses a value that is inside more than 1000 others, where FTE runs out of stack.
- **FTEBI-17.2** In a string, `\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r` and `\t` are the standard's characters, and any
  other one after a `\` stays with its `\`. A `\u` and four digits is a character, or a half of one, in UTF-8. FTE looks for
  the digits in the text that it is writing and so finds none that are there. Ours finds them. A key is kept as it is
  written.
- **FTEBI-17.3** A value is a block of the program's memory, which `json_free` gives back from its root. Its type is 0
  for a string, 1 for a number, 2 for an object, 3 for a list, 4 for true, 5 for false and 6 for null. A null pointer is a
  null value, and a pointer past the memory is an error. `json_get_integer` and `json_get_float` give a number, 1 for true,
  or the number that a string starts with. `json_get_child_at_index` gives a value of a list or an object by its place, and
  `json_find_object_child` the first of a name. In a list the names are the places.

## FTEBI-18 Threads

**Source:** `common/pr_bgcmd.c`, `PF_Abort`, `PF_Sleep`, `PF_Fork`, `PR_CreateThread`, `PR_RunThreads`,
`PR_ClearThreads`; `server/sv_phys.c`, `SV_Physics`.

A program can stop its functions and have the server go on with them in a later frame (FTEVM-21).

- **FTEBI-18.1** `abort` stops the functions that run, back to the one that the engine called. `sleep` does so too, and
  they go on after its number of seconds.
- **FTEBI-18.2** `fork` gives 0 and the functions go on. They also go on a second time from the same place, after its
  number of seconds or in the next frame when it has none, and that time it gives 1.
- **FTEBI-18.3** Each frame, after `StartFrame`, the server goes on with the threads whose time it is. The thread that was
  made last is first. `self` and `other` are both what `self` was, or the world when that entity's number has since been
  given to another.
- **FTEBI-18.4** The threads end with the level.

## FTEBI-19 The program's functions and globals by name

**Source:** `common/pr_bgcmd.c`, `PF_externcall`, `PF_externrefcall`, `PF_externset`, `PF_externvalue`,
`PF_setwatchpoint`; `qclib/initlib.c`, `PR_FindFunc`, `PR_FindGlobal`; `qclib/pr_edict.c`, `ED_FindFunction`.

FTE can run several programs in one virtual machine. The first parameter of these builtins is a program's number. The
game's own is 0. Number -1 is the program that runs, -2 the first program that has the name, and -3 the last.

- **FTEBI-19.1** The name of a function may start with a program's number and a `:`, which counts instead of the
  parameter. A number over 64 is also said on the console: `Progsnum 65 out of bounds`.
- **FTEBI-19.2** `externvalue` gives the global that the joined parameters after the first name, or its address when they
  start with `&`. When there is no such global it gives the function of that name, or 0. For globals, -3 is no
  program.
- **FTEBI-19.3** `externset` sets the global that its parameters from the third on name to its second, and does nothing
  when there is none.
- **FTEBI-19.4** `externcall` runs the function that its second parameter names, and `externrefcall` the function that its
  second parameter is. The function has their other parameters as its first ones. When there is no function of the name,
  the function `MissingFunc` has the name and then the parameters. When there is none of that name either, the server
  ends with `Couldn't find function` and the name.
- **FTEBI-19.5** `setwatchpoint` watches the word at an address (FTEVM-22). It is a float for type 2, a string for type
  1, and a whole number for any other. An address outside the program's memory is `Watchpoint failure`.

## FTEBI-20 The map

**Source:** `common/pr_bgcmd.c`, `PF_getsurfacenumpoints`, `PF_getsurfacepoint`, `PF_getsurfacenormal`,
`PF_getsurfacetexture`, `PF_getsurfacenearpoint`, `PF_getsurfaceclippedpoint`, `PF_getsurfacenumtriangles`,
`PF_getsurfacetriangle`, `PF_getsurfacepointattribute`, `getsurface_clippointpoly`, `getsurface_clippointtri`,
`Mod_GetSurfaceNearPoint`, `PF_checkpvs`, `PF_checkcommand`, `PF_physics_supported`; `gl/gl_model.c`,
`ModQ1_Batches_BuildQ1Q2Poly`, `Mod_LoadTextures`, `Mod_LoadTexinfo`; `common/q1bsp.c`, `Q1BSP_EdictInFatPVS`,
`Q1BSP_ClusterForPoint`.

- **FTEBI-20.1** The faces of an entity's brush model have numbers from 0. The corners of a face are in the order that the
  map's file has them. `getsurfacenumpoints` counts them, and `getsurfacepoint` gives the place of one. In FTE,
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
  the wrong way round. So a point off the face's plane goes away from the plane by its distance and not onto it. Ours does
  the same. For a map of Half-Life's the point does come onto the face.
- **FTEBI-20.5** For a face that the model does not have, the answer is 0, the null string, `'0 0 0'`, or the point itself.
- **FTEBI-20.6** `checkpvs` tells whether an entity that is linked may be seen from a point: whether the point's leaf sees
  one that the entity is in. The answer is yes for an entity that is in more than 32 leaves, and for every entity in a
  leaf when the point is in the solid.
- **FTEBI-20.7** `checkcommand` gives 1 for a command of the console, 2 for an alias, 3 for a setting and 0 for anything
  else. For commands and aliases, the case of the letters counts.
- **FTEBI-20.8** There is no rigid body engine, as in FTE without its plugin. So `physics_supported` gives 0, and the
  other `physics_` builtins do nothing.
- **FTEBI-20.9** `getsurfacetexture` gives the name of a face's texture. A number below 0 is a texture of the file, where
  -1 is the first. A texture that the file does not have is `unnamed` and its number, and 16 by 16. A liquid with light on
  its faces has `#LIT` after its name. FTE's dedicated server loads no textures. So this is what its client does.

## FTEBI-21 How things move

**Source:** `server/world.c`, `World_LinkEdict`, `World_TouchAllLinks`, `World_ClipMoveToEntity`, `World_Move`,
`World_PortalCSG`, `World_TestEntityPosition`; `common/q1bsp.c`, `Q1BSP_ChooseHull`, `Q1BSP_RecursiveHullCheck`,
`Q1BSP_Trace`; `server/sv_phys.c`; `server/sv_user.c`, `SV_RunCmd`, `SV_ClientThink`, `SV_Begin_Core`;
`common/pmove.c`; `server/sv_init.c`, `SV_SetupNetworkBuffers`; `server/pr_cmds.c`, `PF_runclientphys`.

### The world

- **FTEBI-21.1** What fills a place is a set of bits, and more than one can be set. Solid is 1, lava 8, slime 16, water
  32, a ladder 0x4000, what stops only players 0x10000, what stops only monsters 0x20000, a body 0x2000000, a corpse
  0x4000000 and the sky 0x80000000. The sky of a map also stops players and monsters.
- **FTEBI-21.2** A box moves through a brush model as a point does through one of the model's hulls. The hull is chosen by
  the box's size. The move ends 1/32 of a unit before what stops it.
- **FTEBI-21.3** The move tells whether it passed through the open, and whether it passed through a liquid. It also
  tells what stopped it, or what it ended in.
- **FTEBI-21.4** A model or a box that is turned is met as it stands. The move is turned into the model's own place, and
  what it met is turned back.
- **FTEBI-21.5** The linked entities are in a grid over the map, by where their boxes are. An entity too large for its
  squares, or past the edge of the map, is in a list of its own, and so is a portal. The large ones come first in a
  search, and the portals last.
- **FTEBI-21.6** Linking an entity sets `absmin` and `absmax`. They are 1 unit past its box, and 15 units past it to the
  sides for an entity with the flag for items. A turned brush model has a cube that it fits in however it turns.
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
- **FTEBI-21.10** A move is not stopped by the entity itself, by its owner, by what it owns, or by an entity whose
  `dimension_solid` shares no bit with its `dimension_hit`. A move that asks for no monsters meets only brush models
  and portals. One that asks for a missile's meets monsters with a box 15 units wider each way.
- **FTEBI-21.11** Of the entities that a move meets, the nearest stops it. A later one that is just as near does not take
  its place, unless the move began in both.
- **FTEBI-21.12** A portal is an entity of `solid` 21. It makes a hole in what is behind it, as wide as its `impulse`. A
  move into the hole ends at the portal, or at the edge of the hole.
- **FTEBI-21.13** A move with the bit 32 looks at every entity there is, linked or not. One with the bit 16 is stopped
  by triggers that have the flag for it.
- **FTEBI-21.14** The contents at a point are the map's. For a player's depth and for a program that asks, they are the
  brush models' too.
- **FTEBI-21.15** FTE has fields and globals that a program need not have, such as `gravitydir` or `hull`. FTE finds each
  by its name. One the program lacks reads as 0.

### A frame

- **FTEBI-21.16** When `sv_nqplayerphysics` is `auto`, the first of these that is true says what moves the players:

  - With `SV_PlayerPhysics` in the program, the server's frames do.
  - With `SV_RunClientCommand`, the clients' commands do.
  - In a program for QuakeWorld, or in a game for more than one player, the commands do.
  - In any other game the frames do.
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
- **FTEBI-21.18** An entity is moved once a frame. When it has `customphysics`, that function runs and the engine does not
  move it.
- **FTEBI-21.19** A part of a velocity or an origin that is no number becomes 0. A speed over `sv_maxvelocity` is brought
  down to it along the same line. Where the frames move the players, each part is held to it by itself.
- **FTEBI-21.20** An entity whose think sets a `nextthink` that is later but still in the frame thinks again in it. With
  `sv_gameplayfix_multiplethinks` 0 it does not. A `nextthink` in the past thinks at the time the frame begins.
- **FTEBI-21.21** An entity that moves into a portal comes out where the portal's `camera_transform` says. The function
  runs twice. First it has the place as its parameter, the velocity in `v_forward`, the rest of the move in `v_right`
  and the way down in `v_up`. Then it has the entity's axes in the three.
- **FTEBI-21.22** An entity that slides goes on along what it meets, four times at most. It keeps the speed it has along
  the planes, and stops when they leave no way on or when it would turn back.
- **FTEBI-21.23** An entity that meets another touches it, and is touched by it. In Hexen II an entity of `solid` 5 goes
  through a monster or a player, touches it, and goes on to meet what is behind.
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
- **FTEBI-21.29** `tracetoss` throws the entity on in steps of 0.05 seconds until it meets something other than its second
  parameter. The entity itself does not move.
- **FTEBI-21.30** A door or a platform moves by its own clock, `ltime`, and stops at its `nextthink`. When its think moves
  or turns it by more than 1/64, it goes there as a push.
- **FTEBI-21.31** A push takes along what stands on the pusher and what the pusher would be stuck in. When one of them
  cannot go, everything goes back and the pusher's `blocked` runs.
- **FTEBI-21.32** A pusher that turns takes what is on it round its origin, and turns it as far. Each one that moved then
  touches the triggers it is in.
- **FTEBI-21.33** What a pusher leaves stuck does not stop it when any of these is so:

  - It has no width.
  - It is not solid, or is a trigger. It becomes a point at its feet.
  - The pusher's `skin` is below 0.

### A player that the frames move

- **FTEBI-21.34** A player that is stuck goes back to its `oldorigin`. When it is stuck there too it goes to the first
  free place near it, from low to high, up to the height of a step.
- **FTEBI-21.35** A player on a ladder has the bit 2 of `pmove_flags`. It is on one when it stands in a ladder's contents
  and has a wall within 24 units in front.
- **FTEBI-21.36** A player that walks falls first, unless it is in water to its waist, on a ladder, or leaping out of
  water.
- **FTEBI-21.37** A player that walks into a wall goes up a step of `pm_stepheight`, and down to what is there. It does so
  in the air only with `pm_airstep`. A player that looks at the wall it runs into is slowed, unless `sv_wallfriction`
  is 0.
- **FTEBI-21.38** Before it moves, a player has its velocity set by its last command: in water, on a ladder, or on the
  ground. With `SV_PlayerPhysics`, the program does this itself.
- **FTEBI-21.39** Friction on the ground is twice as strong for a player whose feet are over a drop.

### A player that commands move

- **FTEBI-21.40** A command lasts as long as it is since the client's last one, in whole milliseconds. A command of no time
  does nothing.
- **FTEBI-21.41** The command is in the program's `input_` globals: its length, angles, moves, buttons, impulse and number.
- **FTEBI-21.42** Bits 0 and 1 of the buttons are `button0` and `button2`. Bit 2 is `button1`, only for a program for
  QuakeWorld and when `pr_allowbutton1` is on. Bits 2 to 18 are `button3` and the others after it, `buttonuse` bit 8 and
  `buttonchat` bit 9 among them.
- **FTEBI-21.43** A program with `SV_RunClientCommand` moves the player itself. That function runs after `PlayerPreThink`
  and the player's think.
- **FTEBI-21.44** Otherwise the engine moves the player between `PlayerPreThink` and `PlayerPostThink`. A command longer
  than 50 milliseconds is done in halves, and its impulse in the first alone. The engine jumps itself, so what a
  program for NetQuake adds for a jump is taken off again.
- **FTEBI-21.45** A client that sends no command has its last one go on in the frame, when it is more than 12
  milliseconds old. Its impulse is not done again.
- **FTEBI-21.46** `runstandardplayerphysics` moves any entity as a player, by the command in the `input_` globals. It does
  so in parts of 50 milliseconds at most.
- **FTEBI-21.47** A player's move has these parts, in order: it is brought out of what it is stuck in, it finds the ground,
  it jumps, it is slowed, it goes, and it finds the ground again.
- **FTEBI-21.48** A player that is stuck is moved an eighth of a unit about, then a quarter along each axis, then up to the
  height of a step. When none is free it goes to the last place that was, for a program that is not for QuakeWorld.
- **FTEBI-21.49** A `movetype` of 5 or 33 flies, and 8 goes through everything. One of 0 stands still. A player that goes
  into a portal comes out at an eighth of a unit, and stays in front when it does not fit there.
- **FTEBI-21.50** A player that runs into planes goes along them, and along the crease of two. With `pm_walljump` it jumps
  off a wall that it meets at more than 200 while it holds jump, and with 2 it bounces off everything.
- **FTEBI-21.51** A player on the ground goes over a step when that takes it further. In the air it needs `pm_airstep`, and
  is slowed by how far it rose. With `pm_stepdown` it stays on the ground down a step.
- **FTEBI-21.52** Friction slows a player on the ground, in water, on a ladder and in flight, each by its own setting. It is
  stronger at an edge, by `pm_edgefriction` or twice.
- **FTEBI-21.53** A jump is 270 upwards, once for each press of the button unless `pm_autobunny` is on. In water it swims
  up. On a ladder it climbs. At an edge, a player in water to its waist leaps out.
- **FTEBI-21.54** In the air a player speeds up by 30 at most along the way it wishes. `pm_bunnyspeedcap` holds the speed it
  gains to that many times its top speed.
- **FTEBI-21.55** The ground is what faces up by 0.7 within a unit below the player. A `movetype` of 31 stands on what is
  nearest below it, in front of it, or round the edge, whichever way that faces.
- **FTEBI-21.56** The model of a player that stands on a wall stands on the wall too, and leans towards where the player
  looks.

### Entering, and the level

- **FTEBI-21.57** A client's entity starts empty, except for a program for NetQuake, which finds what it left there. The
  engine sets its name, colours, `gravity` 1, `maxspeed` and a `movetype` of 8.
- **FTEBI-21.58** `ClientConnect` and then `PutClientInServer` run when a client enters. A program without
  `PutClientInServer` gets a player of its own size with 100 health. A spectator starts at the first
  `info_player_start` and runs `SpectatorConnect`. A command of no time follows. A game that is loaded runs
  `RestoreGame` in place of these.
- **FTEBI-21.59** A server of a program for QuakeWorld runs as many frames as bring it up to its clock. Each is `sv_maxtic`
  long at most, and there are `sv_limittics` of them at most. No frame is shorter than `sv_mintic`.
- **FTEBI-21.60** A level reads these settings once, when it has settled, and keeps them: `sv_stopspeed`,
  `sv_spectatormaxspeed`, `sv_accelerate`, `sv_wateraccelerate`, `sv_friction`, `sv_waterfriction` and
  `pm_stepheight`. A change shows on the next level.
- **FTEBI-21.61** With `sv_bigcoords` 0 a player moved by commands is put on a grid of eighths before each move. With 1 it
  is not. When the setting is empty there is a grid, unless an entity starts further than 4096 from the middle of the
  map.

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

## FTEBI-22 Moves that a program asks for

**Source:** `server/pr_cmds.c`, `PF_svtraceline`, `PF_traceboxdp`, `PF_traceboxh2`, `PF_TraceToss`, `set_trace_globals`,
`PF_pointcontents`, `PF_droptofloor`, `PF_checkbottom`, `PF_walkmove`, `PF_h2movestep`, `PF_sv_movetogoal`;
`server/sv_move.c`, `World_CheckBottom`, `World_movestep`, `World_StepDirection`, `World_NewChaseDir`, `World_MoveToGoal`.

- **FTEBI-22.1** `traceline`, `tracebox` and `tracetoss` move a point, a box or an entity (FTEBI-21.2 to 21.13). Nothing in
  the map changes.
- **FTEBI-22.2** What a move did is in the `trace_` globals that the program has. The ones that say what face it met are 0
  for a Quake map. `trace_endcontentsf` and `trace_endcontentsi` are the contents as a float and as an int.
- **FTEBI-22.3** `pointcontents` gives the number that Quake has for what fills a point.
- **FTEBI-22.4** `droptofloor` puts `self` on what is below it, `pr_droptofloorunits` away at most, or 256 when that is 0.
  When there is nothing, or `self` is stuck, `self` stays and the answer is 0. Below is the way of its `gravitydir`.
- **FTEBI-22.5** `checkbottom` tells whether an entity stands on something. Either the map is solid under each corner of
  its box, or there is ground under its middle and each corner is at most a step lower.
- **FTEBI-22.6** A monster's step may go up or down by the height of a step. The step fails where there is no ground,
  unless the monster has the flag 1024. A monster that flies or swims goes up or down by 8 towards its enemy, and one
  that swims stays in the water.
- **FTEBI-22.7** `walkmove` steps `self` one way, and fails when it is not on the ground, flying or swimming. With a third
  parameter that is not 0, the step sets the `trace_` globals.
- **FTEBI-22.8** A monster that chases turns to the way it goes by its `yaw_speed`. It steps only when it faces within an
  eighth of a turn of that way.
- **FTEBI-22.9** `movetogoal` steps `self` on the way it was going. When it cannot go on, or one time in four, it looks for
  a new way to its `goalentity`: straight, along one axis, on as before, any other, and back last. It does nothing
  when it has an enemy and is next to its goal.

## FTEBI-23 Names added late

**Source:** `server/sv_send.c`, `SV_StartSound`; `server/pr_cmds.c`, `PF_precache_sound_Internal`.

- **FTEBI-23.1** A sound that starts and is not in the list is added to it, and the console says
  `WARNING: SV_StartSound: sound` and the name, and `not precached`. The clients are told of it, so that they hear it.

## FTEBI-36 What the engine has

**Source:** `common/pr_bgcmd.c`, `QSG_Extensions`, `check_pext_rpd`, `check_notrerelease`; `server/pr_cmds.c`,
`PF_checkextension`, `PF_checkbuiltin`, `PF_builtinsupported`, `PF_Ignore`, `PR_EnableEBFSBuiltin`; `common/net_chan.c`,
`Net_PextMask`.

`cargo xtask engines` writes FTE's extensions to `crates/qc-builtins/src/fte/table.rs` too. It leaves out the ones that a
build of FTE without some of its parts leaves out: Quake II's and Quake III's games, a database, and pages from the web.
Our engine has none of those.

- **FTEBI-36.1** `checkextension` says whether FTE has the extension of that name, in letters of any case.
- **FTEBI-36.2** An extension that needs a client to understand its messages is there when the program names no client.
  When it names one, that client must read messages, which a bot does not. Two of these extensions also need a setting
  that is 0 at the start: `FTE_INFOBLOBS` needs `_pext_infoblobs`, and `FTE_VRINPUTS` needs `_pext_vrinputs`. A program
  for the re-release does not have the extensions whose builtins the re-release changed.
- **FTEBI-36.3** The first question about an extension makes a setting, `pr_ext_` and the name in small letters, with the
  value 1. Its value cannot be read by the program. The answer is 0 while the setting is 0. The setting of
  `DP_QC_GETSURFACE` is empty from the start, so FTE hides that extension.
- **FTEBI-36.4** An extension's builtins get their extension numbers when the program asks for it. `builtin_find` and
  `map_builtin` do this for one builtin, and a second parameter that is not 0 is the number to give it. The builtin
  replaces the one that has the number, unless `pr_overridebuiltins` is 0. Then the answer is 0. The answer is also 0 for a
  builtin that the program's kind does not have. For an extension with such a builtin the engine also prints
  "Failed to initialise builtin".
- **FTEBI-36.5** `checkbuiltin` says whether a function is a builtin that the engine has. It is 0 for a function of the
  program's own, for a number with no builtin, and for the builtins of FTEBI-36.6.
- **FTEBI-36.6** Some builtins do nothing and give 0, such as `ignore`, `getsoundtime`, `getchannellevel` and
  `soundlength`.

## FTEBI-37 MVDSV's builtins

**Source:** `server/pr_cmds.c`, `PF_substr`, `PF_str2byte`, `PF_str2short`, `PF_mvdsv_newstring`, `PF_mvdsv_freestring`,
`PF_MVDSV_strcpy`, `PF_MVDSV_strncpy`, `PF_strstr`, `PF_logtext`, `readable2`, `PF_forcedemoframe`.

- **FTEBI-37.1** `substr` gives at most 4095 bytes of a text, and an empty text for a start past its end or a length of 0
  or less. FTE reads the memory before the text for a start below 0. Ours starts at the first byte.
- **FTEBI-37.2** `str2byte` gives the first byte of a text as a signed number. `str2short` gives the first two, the low
  byte first.
- **FTEBI-37.3** `mvdnewstr` copies a text to new memory. The second parameter is the number of bytes to have, when that
  is more than the text needs. `mvdfreestr` gives the memory back.
- **FTEBI-37.4** `mvdstrcpy` writes a text and its end at an address, and `mvdstrncpy` a number of bytes, with zeros after
  a text that is shorter. An address that is not in the program's memory is an error, "PF_strcpy: invalid dest" or
  "PF_strncpy: invalid dest".
- **FTEBI-37.5** `strstr` gives the rest of a text from the first place where the other text is in it, and no string when
  it is nowhere.
- **FTEBI-37.6** `logtext` adds a text and a zero byte to the file with the given name and `.log`. Characters of Quake's
  own set are written as plain ones, and the text is UTF-8. With a second parameter that is not 0 the text is printed
  as well.
- **FTEBI-37.7** `forcedemoframe` does nothing, because our server records no demo.

## FTEBI-38 What the program is told

**Source:** `server/sv_user.c`, `SV_ExecuteUserCommand`, `ucmds`, `nqucmds`, `SV_SetInfo_f`, `SV_Rate_f`, `Cmd_God_f`,
`Cmd_Noclip_f`, `Cmd_SetPos_f`; `server/sv_ccmds.c`, `SV_MayCheat`; `server/pr_cmds.c`, `PR_KrimzonParseCommand`,
`PR_UserCmd`, `PR_QCChat`, `PR_ConsoleCmd`, `PR_ClientUserInfoChanged`, `PR_LocalInfoChanged`, `PR_GameCodePacket`,
`SV_CheckRejectConnection`, `PR_PreShutdown`.

FTE's server calls these functions by name when the program has them.

- **FTEBI-38.1** The program is asked about a client's command before the engine does it. The exceptions are:
  - A command that connects the client, such as `spawn` and `begin`, is the engine's alone.
  - `enablecsqc` and `disablecsqc` are done by the engine first. The program is told when the client is in the game.
  - A command that the engine does not know goes to the functions of FTEBI-38.3. When none of them does it, the console
    says "Bad user command: " and its name.
- **FTEBI-38.2** `SV_ParseClientCommand` is given the whole command, with `self` the client. The engine then does nothing
  more with it. With `pr_no_parsecommand` set, the engine asks only about commands that it does not know.
- **FTEBI-38.3** Of the functions for commands that the engine does not know, the first that the program has is asked:
  - `GE_ClientCommand` is given the command's name and the rest of it. It returns whether it did the command. `argv` gives
    the words.
  - `SV_ParseClientCommand` is as in FTEBI-38.2.
  - `UserCmd` is asked in a QuakeWorld game, and returns whether it did the command. The words `admin` and `judge` do not
    reach it.
- **FTEBI-38.4** `ChatMessage` is given what a client says, without quotes around it, and 1 for `say_team` or 0. When it
  returns something other than 0, the engine does not print the words. It is asked only while `pr_imitatemvdsv` is below
  0.
- **FTEBI-38.5** `ConsoleCmd` is given a line of the server's console that is no command, alias or setting. It returns
  whether it did it, and "Unknown command" is printed when it did not and `cl_warncmd` or
  `developer` is not 0. `self` is the client that `redirectcmd` named, or
  the world. The function is not asked while `cmd_gamecodelevel` is above the level of the console, which is 29.
- **FTEBI-38.6** `UserInfo_Changed` is told of a client's key, what it was and what it is now, with `self` the client.
  `localinfoChanged` is told the same of the server's own keys. Neither is told while `pr_imitatemvdsv` is below 0.
- **FTEBI-38.7** `SV_ParseConnectionlessPacket` is given the address and the text of a packet that the server does not
  know. `self` is the client with that address, or the world. It returns whether it read the packet.
- **FTEBI-38.8** `SV_CheckRejectConnection` is given the address of a client that connects, its info string, and what
  FTE's protocol lets the server tell it. A text that it returns keeps the client out, and the client reads the text. In a
  game without packets the address is `QLoopBack`, and the console prints the text.
- **FTEBI-38.9** `SV_Shutdown` is called once, before the level ends for any reason.
- **FTEBI-38.10** FTE's clients have these cheats: `god`, `notarget`, `noclip`, `fly`, `give` and `setpos`, and in
  QuakeWorld also `6dof` and `spiderpig`. They work in a game for one player, and in any game while `sv_cheats` is set. Any
  other time the client reads "Cheats are not allowed on this server". `setpos` takes a place, or a place and angles, and
  starts `noclip`. With any other number of words it prints where the player is.
- **FTEBI-38.11** A client's `setinfo` sets a key of its info string, up to 128 keys and 8192 bytes. A key that starts
  with a star is refused. In NetQuake games `bottomcolor` also sets the `team` field, `model` sets `playermodel` and `skin`
  sets `playerskin`. `rate` is kept but limits nothing here, because no client of ours is behind a slow line.

These commands of FTE's clients are not in our server: `vote`, `join`, `observe`, `efpslist`, and the ones for voices,
for more players on one connection, and for the files of recorded games. A program is still asked about each of them.

## FTEBI-39 Commands that a program gives

**Source:** `server/pr_cmds.c`, `PF_clientcommand`, `PF_redirectcmd`, `PF_ExecuteCommand`, `PF_readcmd`,
`PF_sv_registercommand`, `PF_teamfield`, `PF_OpenPortal`; `common/cmd.c`, `Cmd_set_f`, `Cmd_toggle_f`, `Cmd_Vstr_f`,
`Cvar_Inc_f`; `server/sv_ccmds.c`, `SV_Localinfo_f`, `SV_Serverinfo_f`.

- **FTEBI-39.1** `clientcommand` does a command as if the client had sent it, and the program is not asked about it. FTE
  does the command before the builtin returns. Ours does it when no function of the program runs, because the command may
  end the client that the function works with.
- **FTEBI-39.2** `redirectcmd` gives the server's console a line at the end of the frame. The client reads what the line
  prints.
- **FTEBI-39.3** `executecommand` does what `localcmd` gave the console, and keeps `self` and `other`. A
  command that no one knows is passed over in silence, unless `developer` is set. FTE stops the game
  when one of the lines ends the level. Ours leaves the first line that only the whole server can do, and all after it,
  for the end of the frame.
- **FTEBI-39.4** `readcmd` does a line at once and gives the text that it printed. The text ends with a line that has
  `PF_readcmd: ` and the command.
- **FTEBI-39.5** `registercommand` makes a command of the console that `ConsoleCmd` does, before an alias or a setting of
  that name. A name that the engine has already stays the engine's.
- **FTEBI-39.6** `teamfield` names the field that has the name of each player's team.
- **FTEBI-39.7** `openportal` tells every client whether the portal with the number in `style` is open. The number is a
  byte when it is below 256.
- **FTEBI-39.8** The console has FTE's `set`, `seta`, `set_tp`, `setfl`, `toggle`, `inc`, `vstr`, `localinfo` and
  `serverinfo`. It does not have the rest of FTE's scripting, which is `if` and names after `$`.

## FTEBI-40 Hexen II's builtins

**Source:** `server/pr_cmds.c`, `PF_h2AdvanceFrame`, `PF_h2RewindFrame`, `PF_h2advanceweaponframe`, `PF_h2setclass`,
`PF_h2v_factor`, `PF_h2v_factorrange`, `PF_h2plaque_draw`, `PF_h2concatv`, `PF_h2matchAngleToSlope`,
`PF_h2updateinfoplaque`, `PF_h2starteffect`, `PF_h2endeffect`, `PF_h2getstring`; `common/translate.c`, `T_LoadString`,
`T_GetString`.

- **FTEBI-40.1** A program of Hexen II's keeps the builtins of its own engine
  ([`hexen2.md`](hexen2.md)). FTE has its own versions of them, and says of many effects that it does
  not have them. The rest of this section is for a program of another game.
- **FTEBI-40.2** `AdvanceFrame`, `RewindFrame`, `advanceweaponframe`, `v_factor`, `v_factorrange`, `concatv` and
  `matchangletoslope` do what Hexen II's do, with one exception. The range of `AdvanceFrame` may go down, and the frame
  then goes down through it.
- **FTEBI-40.3** `setclass` sets the `playerclass` field of a client and `cl_playerclass` in its info string. For any
  other entity the console says "tried to change class of a non-client".
- **FTEBI-40.4** `plaque_draw` sends a centre print to its destination. The text is a line of `strings.txt` after `/P`, by
  which FTE's client knows to draw a plaque. Line 0 is an empty text, without the `/P`. The destination `MSG_ONE` is the
  client in `msg_entity`.
- **FTEBI-40.5** `getstring` gives a line of `strings.txt`, counted from 1. In a line, `^` and `@` are new lines, and the
  line stops at a carriage return. Text after the last new line is no line. A line that the file does not have is
  "BAD STRING".
- **FTEBI-40.6** `starteffect` returns 0, and `endeffect` prints "Stop effect" and the number for a developer. The effects
  are Hexen II's own assets, so the console says of each that FTE does not have it. Rain, snow and the fountain of
  colour 407 say nothing. A number outside 1 to 62 ends the game with "PF_h2starteffect: bad effect".
- **FTEBI-40.7** `updateinfoplaque` does nothing outside Hexen II, because only its clients show objectives.

## FTEBI-41 A database

**Source:** `server/pr_cmds.c`, `PF_sqlconnect`, `PF_sqldisconnect`, `PF_sqlopenquery`, `PF_sqlclosequery`,
`PF_sqlreadfield`, `PF_sqlreadfloat`, `PF_sqlreadblob`, `PF_sqlescapeblob`, `PF_sqlerror`, `PF_sqlescape`,
`PF_sqlversion`.

- **FTEBI-41.1** The preview host has no database, so it answers as an FTE server that could not load one. `sqlconnect`
  and `sqlopenquery` return -1. The builtins that read a value return 0, and the ones that give a text give an empty one.
  `sqlreadblob` ends the game when the place for the bytes is not the program's.
- **FTEBI-41.2** `sqlescapeblob` needs no database. It gives bytes as the text `x'`, two small hexadecimal digits for each
  byte, and `'`. It ends the game when the bytes are not the program's.
