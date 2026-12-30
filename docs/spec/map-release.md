# A map's release checklist

Prefix: `RELEASE` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the checks of a map before it is released that Ironwail prints as its "Map
checklist" when it is started from a map editor, as `map.issues` makes them (L-99, MAP-36,
MAP-39). The checklist is `SV_PrintMapChecklist` in `Quake/sv_main.c` of
andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd, counting the entities in
`ED_LoadFromFile` and `ED_IsSkillSelector` (`Quake/pr_edict.c`), and reading the title through
`Mod_SanitizeMapDescription` and a texture's kind through `Mod_TextureTypeFromName`
(`Quake/gl_model.c`). What a missing piece does in the game is id's:
id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d `WinQuake/gl_rsurf.c`
(`R_BuildLightMap`), `WinQuake/gl_model.c` (`Mod_DecompressVis`), `WinQuake/pr_edict.c`
(`ED_NewString`), `WinQuake/sv_main.c` (`SV_SendServerinfo`) and the QuakeC of
id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73 `qcc/v101qc/client.qc`
(`FindIntermission`) and `world.qc`. Implemented by `qs-workbench` (`map_release.rs`).

The checks are written fresh from this description; no Ironwail code is ported (ADR-0018 lets
Ironwail be ported for the preview host only). Ironwail's checklist is its author's judgement of
what a released map should have, not a rule of id's: a map without a title or a music track
plays. So each issue says that it is Ironwail's checklist that asks for it, and quotes the line
it comes from. The checks of
`SV_PrintMapChecklist` that `map.issues` already makes are not repeated here: the
`trigger_changelevel` and the way to it (`map.playability`, MAP-36), and the coop and
deathmatch starts (START-3).

## RELEASE-1 The compiled map

**Source:** Ironwail `sv_main.c`, `SV_PrintMapChecklist`; Ironwail `gl_model.c`,
`Mod_FindUsedTextures`, `Mod_TextureTypeFromName`; id `gl_rsurf.c`, `R_BuildLightMap`; id
`gl_model.c`, `Mod_DecompressVis`.

### Behaviour

- **RELEASE-1.1** The checks of this section read the BSP that is released with the map:
  - For a `.map`, this is the BSP of its name beside it, which `map.compile` and the compile
    profiles write and `project.export` packs.
  - For a BSP opened alone, it is that file's own bytes.

  With no such BSP, or one that does not read, none of this section's checks is made: there is
  nothing released yet to check. The BSP is read again only when its file's time or length has
  changed.
- **RELEASE-1.2** A BSP whose lighting lump is empty is an issue. Ironwail marks it
  ("`SV_PrintMapCheck (sv.worldmodel->lightdata != NULL ? MAPCHECK_OK : MAPCHECK_FAILED,
  "lightmap data");`"), and id's engine then draws every surface at full brightness
  ("`if (r_fullbright.value || !cl.worldmodel->lightdata)`", "`blocklights[i] = 255*256;`").
- **RELEASE-1.3** A BSP whose visibility lump is empty is an issue. id's engine then draws the
  whole level from every leaf ("`// no vis info, so make all visible`"). When the pointfile of
  the map's name is beside the BSP the issue says the map leaks, as Ironwail does
  ("`SV_PrintMapCheck (MAPCHECK_FAILED, "vis data (unsealed map?)");`" when
  "`COM_FileExists (pointfile, NULL)`"), since vis needs a sealed map.
- **RELEASE-1.4** The sky textures are the texture slots the world model's surfaces use, each
  once (`Mod_FindUsedTextures`: "`for (i = 0, s = mod->surfaces + mod->firstmodelsurface; i <
  mod->nummodelsurfaces; i++, s++)`"), whose names begin with `sky` in any case (`if
  (!q_strncasecmp (texname,"sky",3)) return TEXTYPE_SKY;`), each with the width and height its
  miptex gives. More than one, or one other than 256 by 128, is an issue ("`compat: single
  %ssky texture (%d found)`"), since, in Ironwail's comment, of several skies "only the last
  would get rendered in other engines", and a sky of another size "could even crash older
  engines".

## RELEASE-2 The map's entities

**Source:** Ironwail `sv_main.c`, `SV_PrintMapChecklist`; Ironwail `pr_edict.c`,
`ED_LoadFromFile`, `ED_IsSkillSelector`; Ironwail `gl_model.c`, `Mod_SanitizeMapDescription`;
id `pr_edict.c`, `ED_NewString`; id `client.qc`, `FindIntermission`; id `world.qc`; id
`sv_main.c`, `SV_SendServerinfo`.

### Behaviour

- **RELEASE-2.1** A map with no `info_intermission` is an issue. Ironwail counts them
  ("`else if (strcmp (classname, "info_intermission") == 0) sv.mapchecks.intermission++;`") and
  marks none ("`SV_PrintMapCheck (MAPCHECK_FAILED, "info_intermission");`"). At the level's end
  id's `FindIntermission` looks for one first (`spot = find (world, classname,
  "info_intermission");`) and with none views the level from the `info_player_start`.
- **RELEASE-2.2** A map is an issue when every skill spawns the same entities and nothing sets the
  skill. Ironwail counts two things:
  - For each of easy, medium and hard: the entities with a classname whose `spawnflags` do not leave
    them out of it. The flags are `SPAWNFLAG_NOT_EASY`, `SPAWNFLAG_NOT_MEDIUM` and
    `SPAWNFLAG_NOT_HARD` (256, 512 and 1024). The `spawnflags` are read as a number and made an
    integer.
  - The entities that set the skill: a `trigger_setskill`, a `target_setskill`, or an `info_command`
    whose `message` reads as `sscanf (..., "skill %d", &skill) == 1`. That message is `skill`, then
    any white space, then a whole number with an optional sign.

  It marks the map when there are none of the latter and the three counts are equal ("`skill_levels
  = sv.mapchecks.skill_triggers > 0 || (sv.mapchecks.skill_ents[0] != sv.mapchecks.skill_ents[1]
  || sv.mapchecks.skill_ents[1] != sv.mapchecks.skill_ents[2]);`"). A `trigger_changelevel` is
  counted only among the skills, as Ironwail's `else if` chain counts it.
- **RELEASE-2.3** The world's `sounds`, read as a number and made an integer, is the music
  track: id's `world.qc` says "Set sounds to the cd track to play.", and `SV_SendServerinfo`
  sends it as one byte (`MSG_WriteByte (&client->message, sv.edicts->v.sounds);`). A track of 0
  (no `sounds`, or one that does not read as a number) is an issue, "`music track (worldspawn
  "sounds" field)`", and so is a track below 2 or above 255, "`should be between 2 and 255`"
  (`else if (track < 2 || track > 255)`). Each has the quick fix that sets `sounds` to 2, the
  first music track.
- **RELEASE-2.4** The world's `message` is the level's title. The spawn reads it through
  `ED_NewString` (`if (string[i] == '\\' && i < l-1) { i++; if (string[i] == 'n') *new_p++ = '\n';
  else *new_p++ = '\\'; }`). That makes a backslash and `n` a newline, and a backslash and any other
  byte a backslash. Ironwail then takes it through `Mod_SanitizeMapDescription`, which:
  - keeps the low 7 bits of each byte ("`char c = src[srcpos] & 0x7f; // remove color`");
  - reads a newline, a carriage return and a backslash followed by `n` as a space;
  - drops leading, repeated and trailing spaces.

  A byte of 128 is 0 once its colour bit is cleared, and ends the title it writes. A title that is
  then empty is an issue ("`map title (worldspawn "message" field)`"). Its quick fix sets `message`
  to the map's file name without its extension, a title to write over.
- **RELEASE-2.5** Under Hexen II, RELEASE-2.4 reads the title as `SV_GetLevelname` does
  (H2-13.5). A world with no title is an issue, and its quick fix sets `netname` to the map's
  file name without its extension. The line count of `strings.txt` is not checked, because the
  checklist does not read the game's files. A world has a title when either of these holds:
  - its `message`, read as a number and made an integer, is above 0, which names a line of
    `strings.txt`;
  - its `netname` is not blank, as RELEASE-2.4 reads a blank title.
- **RELEASE-2.6** Under Hexen II, RELEASE-2.3 reads the keys the engine takes a level's music from
  (H2-13.4). They are `MIDI`, a song by name, and `CD`, a track, in any case. A world with neither,
  or with an empty name and no track, is an issue. Its quick fix sets `MIDI` to `casa1`, the song of
  Hexen II's `demo1`, which every edition has. The world's `sounds` gives a Hexen II level no music.
- **RELEASE-2.7** Under Hexen II, RELEASE-2.2 counts with Hexen II's flags (H2-13.8):
  `SPAWNFLAG_NOT_EASY` 0x1000, `SPAWNFLAG_NOT_MEDIUM` 0x2000 and `SPAWNFLAG_NOT_HARD` 0x4000.
  Quake's 256, 512 and 1024 leave an entity out for a player's class there, not for a skill.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `SPAWNFLAG_NOT_EASY` | 256 | id `server.h` |
| `SPAWNFLAG_NOT_MEDIUM` | 512 | id `server.h` |
| `SPAWNFLAG_NOT_HARD` | 1024 | id `server.h` |
| `RELEASE_FIRST_TRACK` | 2 | Ironwail `sv_main.c`, `SV_PrintMapChecklist` (`track < 2`) |
| `RELEASE_LAST_TRACK` | 255 | Ironwail `sv_main.c`, `SV_PrintMapChecklist` (`track > 255`) |
| `RELEASE_SKY_SIZE` | 256 by 128 | Ironwail `sv_main.c`, `SV_PrintMapChecklist` (`tex->width != 256 \|\| tex->height != 128`) |
