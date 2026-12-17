# The rerelease's engine behaviour

Prefix: `RRE` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what the 2021 rerelease's QuakeC and data expect of an engine beyond id's:

- the localization of the strings the game prints;
- the `localsound` builtin and its message;
- the achievement message;
- music as files rather than CD tracks.

It is as QuakeSpasm implements them in `Quake/common.c`, `pr_cmds.c`, `cl_parse.c` and `bgmusic.c`
of [sezero/quakespasm](https://github.com/sezero/quakespasm) at commit
`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` (ADR-0018). The rerelease's own engine has no public
source; QuakeSpasm's reading of its data is the one described. The builtins the rerelease's QuakeC
calls are BUILTIN-18's rerelease rows and ENGT-3; the FTEQCC constructs it compiles with are FTE-1
onward. To be implemented by the preview host (P3-26, P3-27).

**The 2026 update.** The rerelease's 30th anniversary update (read from GOG's Quake Enhanced on
2026-11-30) adds the add-on Dawn of the Machine, `mg3`, and moves the localization files from
`QuakeEX.kpf` into `id1/pak0.pak`, where RRE-1.10's first lookup finds them. What the preview host
does with it:

- The base game and `mg3` are played from the stock install, with their strings localized (RRE-1)
  and their centre prints wrapped (RRE-5).
- A mod built on `mg3` or another add-on is played over it (PRJ-2.14, FS-1.11).

What it does not: the rerelease's font is not drawn, its text being id's characters (RRE-5). The
host reads and writes id's saved games (PHYS-10.5); reading the rerelease's own, in the update's
newer format or the earlier one, has not been tried and is not claimed.

## RRE-1 Localization

**Source:** `Quake/common.c`, `COM_HashString`, `LOC_LoadFile`, `LOC_GetRawString`,
`LOC_GetString`, `LOC_ParseArg`, `LOC_HasPlaceholders`, `LOC_Format`; `Quake/pr_cmds.c`,
`PF_VarString`, `PF_GetStringArg`, `PF_WriteString`.

The rerelease's game text is keyed: the QuakeC passes `$key` strings and the engine looks
them up in `localization/loc_english.txt`, read from the game directory or from
`QuakeEX.kpf`, the zip in the rerelease's base directory (FS-5).

### Behaviour

- **RRE-1.1** **Withdrawn** 2026-11-03: it said an unquoted value has its trailing blanks
  trimmed, which `LOC_LoadFile`'s in-place parse does not quite do. Replaced by RRE-1.7.
- **RRE-1.2** Entries are kept by the FNV-1a hash of the key (`0x811c9dc5`, multiplied by
  `0x01000193` after each byte) in an open-addressed table of twice the entry count. A key listed
  twice keeps the first entry found by probing, which is the first in the file.
- **RRE-1.3** `LOC_GetRawString (key)` is the value for a `key` that starts with `$` (the
  `$` dropped) when the table has it, else none; `LOC_GetString` is that value or the key
  itself, so a plain string passes through. With no file loaded nothing is localized.
- **RRE-1.4** A localized format may hold placeholders `{}` or `{N}` (a decimal `N`, 0 by default);
  `LOC_HasPlaceholders` is true when one is found, with no file loaded false. `LOC_Format` copies
  the format into a buffer of `len` bytes. It replaces each placeholder by argument `N` (through the
  caller's getter, itself localized by RRE-1.3). It truncates an argument that does not fit
  (`LOC_Format: overflow at argument #n`) and the rest (`LOC_Format: overflow`). The output is
  always terminated.
- **RRE-1.5** **Withdrawn** 2026-11-03: it listed `print` among the builtins that read their
  text with `PF_VarString`; QuakeSpasm has no `print` builtin. Replaced by RRE-1.9.
- **RRE-1.6** The preview host localizes as RRE-1.9 says only with a file loaded (one that holds an
  entry). With none, the print builtins' text is id's joined text (BUILTIN-7.3, BUILTIN-11) and
  `WriteString` writes its string as it is. So a progs that is not the rerelease's runs exactly as
  on id's engine. QuakeSpasm with no file still cuts the joined text to 1023 bytes; id's engine has
  no such cut, and this is ours to choose, as the server simulation follows id's engine (ADR-0018).
- **RRE-1.7** `LOC_LoadFile` reads the file's text up to its first zero and skips a UTF-8 byte order
  mark. It parses each line in place:
  - The blanks (space, tab) that start it are skipped.
  - A line starting with `/` holds nothing (`//` a comment, a lone `/` "malformed comment").
  - A line with an `=` is an entry. Its key is the text from the line's start to the first `=`. The
    white space before the `=` (`q_isspace`: space, `\t`, `\n`, `\v`, `\f`, `\r`) is trimmed by
    writing a zero.
  - The entry's value starts after the `=` and the white space after it, an opening `"` dropped. The
    value is copied onto itself:

  `\n`, `\t`, `\v`, `\b`, `\f` are those control characters, `\"` and `\'` the quote, any other `\c`
  is `c` ("unrecognized escape sequence"), a `\` that is the line's last byte is itself, and an
  unescaped `"` writes a zero and ends it. A line with neither is passed over. Each line's end, its
  `\n`, is then overwritten with a zero and the parse goes on after it. The copy is not terminated
  where it ends, so an unquoted value an escape shortened keeps the source's last bytes up to the
  line's end: `b = x\ny` is `x`, a line feed, `yy`. An unquoted value has its trailing blanks
  trimmed by `while (value_dst != value && q_isblank(value_dst[-1])) { *value_dst = 0; value_dst--;
  }`. That zeroes the byte after each blank and so keeps the last blank (`ab` with two trailing
  spaces reads as `ab` with one). When no escape shortened the value, its first write is the line's
  own `\n`. After that `if (*cursor)` does not advance, and the file is read no further. A `\r`
  before the line feed stays in an unquoted value.
- **RRE-1.9** `error`, `objerror`, `bprint`, `sprint`, `centerprint` and `dprint` read their text
  with `PF_VarString (first)` (its six callers in `pr_cmds.c`):
  - The first argument is localized.
  - When it has placeholders, the result is `LOC_Format` of it with argument `N` taken from
    parameter `first + 1 + N` (empty past `argc`).
  - Otherwise every parameter from `first` is localized and appended, into 1024 bytes
    (`PF_VarString: overflow (string truncated)`), with a warning past 255.

  `WriteString` writes the one string it is given localized (`MSG_WriteString (WriteDest(),
  LOC_GetString (G_STRING (OFS_PARM1)))`), so its bytes, and the message's count of them, are the
  localized string's and its zero.
- **RRE-1.10** `LOC_LoadFile` looks for the file in three places:
  - on the search path (`COM_LoadMallocFile`, FS-3);
  - else at `<com_basedir>/<file>`;
  - else as the member `<file>` of `<com_basedir>/QuakeEX.kpf` (FS-5.3, FS-5.5).

  A base directory file that opens but is empty (`sz <= 0`) is `goto fail`, with no look in the
  archive. So is an archive that is not a zip or has no such member: "Couldn't load '<file>' from
  '<basedir>'", and nothing is localized. QuakeSpasm also tries the user directory
  (`host_parms->userdir`) after each; QuakeC Studio models no user directories (FS-5.4).
- **RRE-1.11** This is QuakeC Studio's own addition, which QuakeSpasm does not make. As a level
  loads, it counts the progs' strings that are a localization key with no text in the localization
  loaded (RRE-1.10). A key is a `$` and then an identifier: a letter or an underscore and then only
  letters, digits and underscores, as the rerelease's `$qc_` keys are. A price such as `$5` is not
  one. When there are any, the console always prints one line giving how many, the first of them,
  and whether `localization/loc_english.txt` was found. The log warns the same. The rerelease's
  QuakeC run on an install without its file prints `$qc_need_gold_keycard` where a player expects
  "You need the gold keycard", and the line tells the modder why.
- **RRE-1.8** `COM_HashString` XORs each byte of the key as a `char`, `hash ^= *str++`, which
  x86 signs, so a byte from 0x80 up is XORed sign-extended (`0xFFFFFFE9` for 0xE9) before the
  multiply.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `RRE_LOC_FILE` | `localization/loc_english.txt` | `common.c`, `LOC_Init` |
| `RRE_KPF` | `QuakeEX.kpf` | `common.c`, `LOC_LoadFile` |
| `RRE_VARSTRING_LEN` | 1024 | `pr_cmds.c`, `PF_VarString` |
| `RRE_FNV_OFFSET` | `0x811c9dc5` | `common.c`, `COM_HashString` |
| `RRE_FNV_PRIME` | `0x01000193` | `common.c`, `COM_HashString` |

## RRE-2 Local sounds and achievements

**Source:** `Quake/pr_cmds.c`, `PF_localsound`; `Quake/cl_parse.c`, `CL_ParseLocalSound`,
`CL_ParseServerMessage`; `Quake/protocol.h`.

### Behaviour

- **RRE-2.1** `localsound (client, sample)` (builtin 80 under the rerelease's table, BUILTIN-18)
  writes `svc_localsound` (56) to that client alone: a field byte, then the sound's precache index
  as a byte, or a short when `SND_LARGESOUND` (bit 4) is set. It sends nothing, or less, in these
  cases:
  - A non-client entity prints `tried to localsound to a non-client` and sends nothing.
  - A sample not in the server's precache list prints `SV_LocalSound: <sample> not precached` and
    sends nothing.
  - An index of 256 or more sends nothing under protocol 15 (`PROTOCOL_NETQUAKE`, CLIENT-1.1). It
    sets `SND_LARGESOUND` under the FitzQuake protocols.
  - A client message with fewer than 4 bytes free (`cursize > maxsize-4`) drops it.
- **RRE-2.2** The client reads the index (at or past `MAX_SOUNDS` is the error
  `CL_ParseLocalSound: <n> > MAX_SOUNDS`) and plays the sound as SND-2.7, on the view entity
  at full volume.
- **RRE-2.3** `svc_achievement` (52) carries a string; the client reads and ignores it
  (`Ignoring svc_achievement (<id>)`), since achievements are the rerelease platform's.
- **RRE-2.4** `PF_localsound` reads its client with `G_EDICTNUM(OFS_PARM0)`, QuakeSpasm's
  `NUM_FOR_EDICT(G_EDICT(o))`. The value is a byte offset from the first edict. It is divided by
  `pr_edict_size` with C's truncating `/` and not checked to fall on an edict. So an offset inside
  an edict is that edict, and -1 is the world. A number below 0 or at or past `num_edicts` is
  `Host_Error ("NUM_FOR_EDICT: bad pointer")`.
- **RRE-2.5** The preview host's client holds id's 256 sound precaches (`CLIENT_MAX_SOUNDS`,
  CLIENT-1.1), not QuakeSpasm's 2048, so its RRE-2.2 bound is 256. A negative index, from a short
  under `SND_LARGESOUND`, passes QuakeSpasm's `sound_num >= MAX_SOUNDS` check and reads
  `cl.sound_precache[sound_num]` before the array, which is undefined; the client makes it
  the same error, `CL_ParseLocalSound: <n> > MAX_SOUNDS`. The client does not check that
  the index has a precache: it passes the index on in its event, as it does `svc_sound`'s.

## RRE-3 Music

**Source:** `Quake/bgmusic.c`, `BGM_PlayCDtrack`, `BGM_Play`, `BGM_Stop`; `WinQuake/cl_parse.c`,
`svc_cdtrack`.

### Behaviour

- **RRE-3.1** **Withdrawn** 2026-11-06: the preview host plays a CD image's track first, as
  QuakeSpasm plays a CD first; replaced by RRE-3.4.
- **RRE-3.2** The rerelease ships its music as `music/track02.ogg` and up in its base
  directory and the mission packs' directories (FS-5); a map's `worldspawn` `sounds` key is
  the track number the server sends.
- **RRE-3.3** A new track stops the one playing; `BGM_Stop` stops it; the volume is
  `bgmvolume`.
- **RRE-3.4** **Withdrawn** 2026-11-09: it said the preview host has no codec for the music
  files; it decodes Ogg Vorbis now. Replaced by RRE-3.5.
- **RRE-3.5** `svc_cdtrack` (CLIENT-1.4) names a track number and a loop track. QuakeSpasm plays
  `(byte)cl.cdtrack`, always looping (`BGM_PlayCDtrack ((byte)cl.cdtrack, true)`):
  - First from the CD (`CDAudio_Play`), which in the preview host is the CD image of SND-6.4.
  - Else the file `music/track<NN>.<ext>` (`NN` the track as two decimal digits) from the game's
    search path. It tries the extensions of the codecs it has and takes the file from the search
    path entry of highest priority.
  - Else it prints `Couldn't find a cdrip for track <n>` and plays nothing.

  A file it finds that does not open is `Couldn't handle music file <name>` and plays nothing
  (`bgmstream = S_CodecOpenStreamType (tmp, type, bgmloop); if (! bgmstream) Con_Printf ("Couldn't
  handle music file %s\n", tmp);`, sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5,
  `Quake/bgmusic.c`). The preview host's one codec is Ogg Vorbis (`ogg`, QuakeSpasm's
  `snd_vorbis.c`). The file streams its own rate and its one or two channels as 16-bit samples, and
  rewinds to its start to loop. One that does not decode, has more than two channels or has a rate
  of 0 does not open. A capture for the view differential plays no music, as it plays no CD
  (SND-6.4).

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `RRE_MUSIC_DIR` | `music` | `bgmusic.c`, `MUSIC_DIRNAME` |
| `RRE_TRACK_FORMAT` | `track%02d` | `bgmusic.c`, `BGM_PlayCDtrack` |

## RRE-4 The rerelease's builtins

**Source:** `Quake/pr_edict.c`, `exbuiltins`, `PR_PatchRereleaseBuiltins`, `PR_LoadProgs`;
`Quake/pr_cmds.c`, `pr_builtin`, `PF_finalefinished`, `PF_CheckPlayerEXFlags`,
`PF_walkpathtogoal`, `PF_localsound`, `PF_Fixme`.

The rerelease's QuakeC declares `bprint`, `sprint`, `centerprint`, `localsound` and its other
own builtins by name, `#0:ex_NAME` (BUILTIN-17.3, ENGT-2.16); an engine gives each a number when
it loads the progs. The preview host runs the rerelease's progs as QuakeSpasm does.

### Behaviour

- **RRE-4.1** When the progs loads, `PR_PatchRereleaseBuiltins` goes through `exbuiltins` in order
  and, for each row, gives the function `ED_FindFunction` finds by the row's name (the first of that
  name) the row's `first_statement` when it has the row's old one: The numbers given are:
  - Update-1's: `centerprint` from -90 to -73, `bprint` from -91 to -23 and `sprint` from -92 to
    -24.
  - From 0: `ex_centerprint` to -73, `ex_bprint` to -23, `ex_sprint` to -24, `ex_finaleFinished` to
    -79 and `ex_localsound` to -80.
  - From 0: `ex_draw_point` to `ex_draw_cylinder` to -81 to -89, `ex_CheckPlayerEXFlags` to -90 and
    `ex_walkpathtogoal` to -91.
  - From 0: `ex_bot_movetopoint` and `ex_bot_followentity` both to -92.

  A function of another name or another `first_statement` is left alone.
- **RRE-4.2** QuakeSpasm's table runs past id's 78 to 92: 79 `PF_finalefinished`, 90
  `PF_CheckPlayerEXFlags` and 91 `PF_walkpathtogoal` return 0 (`G_FLOAT(OFS_RETURN) = 0`,
  `PATH_ERROR` for the last); 80 `PF_localsound` (RRE-2.1); and 81 to 89 and 92 `PF_Fixme`,
  the run error `unimplemented builtin`. The preview host puts 79 to 92 in its table only for
  a progs RRE-4.1 changed, so another progs keeps id's 79 builtins (LIMIT-5.1) and its
  `BadBuiltin` past them.

## RRE-5 The font setting and wrapped centre prints

**Source:** `Quake/gl_screen.c`, `scr_usekfont`, `SCR_CenterPrint`, `SCR_Init`;
`Quake/common.c`, `COM_WordLength`, `COM_AdvanceLineWrapped`, `COM_WordWrap`;
`Quake/q_ctype.h`, `q_isspace`.

The rerelease draws its text in a font of its own, and its strings are written for it: a
centre print is one long line the rerelease's engine breaks, where id's QuakeC broke its own
with `\n`. The rerelease's `quake.rc` says so to an engine that reads it: in the 2026
update's `id1/pak0.pak` and `hipnotic/pak0.pak` (GOG's Quake Enhanced, read on 2026-11-30)
it has the lines "`// opt into unicode font rendering`" and "`scr_usekfont 1`". QuakeSpasm has
no such font; it reads the setting in one place, to wrap a centre print. Test vectors:
[`../vectors/rerelease/README.md`](../vectors/rerelease/README.md).

### Behaviour

- **RRE-5.1** `scr_usekfont` is a setting declared "`cvar_t scr_usekfont = {"scr_usekfont",
  "0", CVAR_NONE}; // 2021 re-release`" and registered by `SCR_Init`: 0 by default and not
  archived, so it is in no configuration `Cvar_WriteVariables` writes (INPUT-4.1). In the
  preview host it is in the one table with the client's others (CON-7.1), so the console, the
  `quake.rc` a windowed host runs (INPUT-3.7) and the progs' `cvar` read and set it.
- **RRE-5.2** `SCR_CenterPrint (str)` keeps the text with "`COM_WordWrap(scr_centerstring,
  str, sizeof(scr_centerstring), scr_usekfont.value ? 40 : 0);`", where `scr_centerstring` is
  1024 bytes: with the setting at 0 the copy of HUD-3.1, and at any other value wrapped at
  `RRE_CENTER_WRAP_COLUMNS` (40) columns, as the setting is when the text is printed. The
  lines of HUD-3.1 are then counted in the text as kept, so a wrapped text has its added
  lines among them. The preview host reads the setting before each read of a client's
  messages, the first of a new client among them, so a text is kept as the setting is when
  it arrives.
- **RRE-5.3** `COM_AdvanceLineWrapped (&text, maxchars)` takes one line from the head of a text,
  going through at most `maxchars` bytes: a newline ends the line and is used up with it. At the
  first byte of a word (a byte that is not a space, at the head or after a space) the word's length
  is taken: the bytes to the next space or the end (`COM_WordLength`).
  - A word longer than `maxchars` ends the line at `maxchars` bytes from its head, in the word
    ("`*text += maxchars; return maxchars;`", whatever came before the word on the line).
  - A word that would end past `maxchars` ends the line before it, and the space before it is kept
    on the line.
  - A word that fits is taken whole.

  A line that runs to `maxchars` or the text's end also uses up one space after it, when there is
  one ("`*text += i + (q_isspace (str[i]) ? 1 : 0);`"). A space is `q_isspace`'s: a space, a tab, a
  newline, a carriage return, a form feed or a vertical tab.
- **RRE-5.4** `COM_WordWrap (dst, src, dstsize, maxcols)` with `maxcols` at or below 0 is `q_strlcpy
  (dst, src, dstsize)`: at most `dstsize - 1` bytes and a zero. Otherwise a `dstsize` of 0 leaves
  `dst` alone, and the rest keeps `dstsize - 1` bytes of room. While text is left, the line RRE-5.3
  takes is copied, cut to the room left ("`len = q_min (len, remaining);`"). A newline follows it
  when text is still left and "`ofs + 1 < dstsize`", `dstsize` being the room. So the lines stop
  being told apart one byte before the room runs out, and the text read past the room is dropped. A
  zero ends it.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `RRE_CENTER_WRAP_COLUMNS` | 40 | `gl_screen.c`, `SCR_CenterPrint` |
| `RRE_CENTER_SIZE` | 1024 | `gl_screen.c`, `char scr_centerstring[1024];` |
