# Hexen II

Prefix: `H2` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what Hexen II's engine does that id's WinQuake does not, as implemented by uHexen2,
Hammer of Thyrion ([sezero/uhexen2](https://github.com/sezero/uhexen2) at commit
`cdf6788628638b30fc5be9f739df5e547b381a03`), whose `engine/hexen2/` and `engine/h2shared/` files
carry id's and Raven Software's copyright lines. Hexen II is a third game beside Quake and
QuakeWorld, never a change to Quake's: where this spec is silent, Hexen II does what WinQuake
does. Implemented by `crates/qc-progs` (`Game`) and `crates/qc-edict` (`SystemDefs`) for L-91
([#1171](https://github.com/quakecstudio/editor/issues/1171)); the sections that follow the
program file and its system definitions are added as the port reaches them.

## H2-1 The program file and its system definitions

**Source:** `engine/h2shared/pr_edict.c`, `PR_LoadProgs`; `engine/hexen2/progdefs.h`,
`globalvars_v103_t`, `globalvars_v111_t`, `globalvars_v112_t`, `entvars_t`, `PROGS_V103_CRC`,
`PROGS_V111_CRC`, `PROGS_V112_CRC`; `common/pr_comp.h`, `PROG_VERSION_V6`, `PROG_VERSION_V7`
(sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

Hexen II's game code is HexenC compiled to Quake's version 6 format (PROGS-3), against one of
three sets of system definitions, which the header CRC names.

### Behaviour

- **H2-1.1** The header CRC names the system definitions, and any other fails: `switch
  (progs->crc) { case PROGS_V103_CRC: def = globals_v103; progvstr = "H2/v1.03"; ... case
  PROGS_V111_CRC: def = globals_v111; progvstr = "H2/v1.11"; ... case PROGS_V112_CRC: def =
  globals_v112; progvstr = "H2MP/v1.12"; ... default: Host_Error ("Unexpected crc ( %d ) for %s",
  progs->crc, progname); }`, with `#define PROGS_V103_CRC 14046`, `#define PROGS_V111_CRC 38488`
  and `#define PROGS_V112_CRC 26905`. So Quake's 5927 (PROGS-3.2) is refused by Hexen II's
  engine, and each of Hexen II's three by Quake's.
- **H2-1.2** The header version is 6 or 7, `case PROG_VERSION_V6: ... case PROG_VERSION_V7:
  ... default: Host_Error ("%s is of unsupported version (%d, should be %d or %d)", ...)`. A
  version 7 file's header is version 6's fifteen fields, and its statements and definitions are
  32-bit with a 16-bit pad first: `typedef struct statement_v7_s { unsigned short pad; unsigned
  short op; int a, b, c; } dstatement_v7_t;` (16 bytes) and `typedef struct { unsigned short
  pad; unsigned short type; int ofs; int s_name; } ddef_v7_t;` (12 bytes), little-endian, so
  each op and each type is the high half of its record's first 32-bit word. FTEQCC writes the
  layout as version 7 with its 92-byte header and `secondaryversion` `UH27` (FTE-24.5), whose
  first fifteen fields are these; qc-progs reads it by that `secondaryversion`. Source for the
  records: `common/pr_comp.h`.
- **H2-1.3** The system globals are those of the version's `globalvars_t`, from slot 28:
  `self` to `deathmatch` as Quake's start (EDICT-2.1) less `newmis`, then `randomclass` (since
  v1.09, so not in v1.03's), `coop`, `teamplay`, `cl_playerclass` (only v1.12's), `serverflags`
  to `done_precache`, the sixteen parms with `parm3` a string after `parm16` and the other
  fifteen floats in order, `v_forward` to `msg_entity` as Quake's, then `cycle_wrapped`,
  `crouch_cnt`, `modelindex_assassin` to `modelindex_necromancer` (not in v1.12's),
  `modelindex_sheep`, `num_players`, `exp_mult`, and the functions `main`, `StartFrame`,
  `PlayerPreThink`, `PlayerPostThink`, `ClientKill`, `ClientConnect`, `PutClientInServer`,
  `ClientReEnter`, `ClientDisconnect` and `ClassChangeWeapon`. The table below gives each
  version's slots.
- **H2-1.4** The system fields are the 166 of `entvars_t`, slots 0 to 165, the same in every
  version; a mod's own fields follow from slot 166. The table below gives them.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `PROGS_UHEXEN2_SECONDARY` | `0x37324855`, `UH27` | fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, `engine/qclib/pr_comp.h`, `PROG_SECONDARYUHEXEN2` |
| `H2_PROGS_V103_CRC` | 14046 | `engine/hexen2/progdefs.h`, `PROGS_V103_CRC` |
| `H2_PROGS_V111_CRC` | 38488 | `engine/hexen2/progdefs.h`, `PROGS_V111_CRC` |
| `H2_PROGS_V112_CRC` | 26905 | `engine/hexen2/progdefs.h`, `PROGS_V112_CRC` |

| Global | v1.03 | v1.11 | v1.12 |
| --- | --- | --- | --- |
| `self` to `deathmatch` | 28 to 36 | 28 to 36 | 28 to 36 |
| `randomclass` | none | 37 | 37 |
| `coop`, `teamplay` | 37 to 38 | 38 to 39 | 38 to 39 |
| `cl_playerclass` | none | none | 40 |
| `serverflags` to `crouch_cnt` | 39 to 86 | 40 to 87 | 41 to 88 |
| `modelindex_assassin` to `modelindex_necromancer` | 87 to 90 | 88 to 91 | none |
| `modelindex_sheep` to `ClassChangeWeapon` | 91 to 103 | 92 to 104 | 89 to 101 |

`self` to `deathmatch` are `self`, `other`, `world`, `time`, `frametime`, `force_retouch`,
`mapname`, `startspot` and `deathmatch`; `serverflags` to `crouch_cnt` are `serverflags`,
`total_secrets`, `total_monsters`, `found_secrets`, `killed_monsters`, `chunk_cnt`,
`done_precache`, `parm1`, `parm2`, `parm4` to `parm16`, `parm3`, `v_forward`, `v_up`,
`v_right`, `trace_allsolid`, `trace_startsolid`, `trace_fraction`, `trace_endpos`,
`trace_plane_normal`, `trace_plane_dist`, `trace_ent`, `trace_inopen`, `trace_inwater`,
`msg_entity`, `cycle_wrapped` and `crouch_cnt`, each vector three slots.

| Fields | Slots |
| --- | --- |
| `modelindex`, `absmin`, `absmax`, `ltime`, `movetype`, `solid`, `origin`, `oldorigin`, `velocity`, `angles`, `avelocity`, `punchangle` | 0 to 27 |
| `classname`, `model`, `frame`, `skin`, `effects`, `scale`, `drawflags`, `abslight`, `mins`, `maxs`, `size`, `hull`, `touch`, `use`, `think`, `blocked`, `nextthink`, `groundentity`, `stats_restored`, `frags`, `weapon`, `weaponmodel`, `weaponframe`, `health`, `max_health`, `playerclass` | 28 to 59 |
| `bluemana`, `greenmana`, `max_mana`, `armor_amulet`, `armor_bracer`, `armor_breastplate`, `armor_helmet`, `level`, `intelligence`, `wisdom`, `dexterity`, `strength`, `experience`, `ring_flight`, `ring_water`, `ring_turning`, `ring_regeneration`, `haste_time`, `tome_time`, `puzzle_inv1` to `puzzle_inv8`, `experience_value`, `items`, `takedamage`, `chain`, `deadflag` | 60 to 91 |
| `view_ofs`, `button0`, `button1`, `button2`, `impulse`, `fixangle`, `v_angle`, `idealpitch`, `idealroll`, `hoverz`, `netname`, `enemy`, `flags`, `flags2`, `artifact_flags`, `colormap`, `team`, `light_level`, `teleport_time`, `armortype`, `armorvalue`, `waterlevel`, `watertype`, `friction`, `ideal_yaw`, `yaw_speed`, `goalentity`, `spawnflags`, `target`, `targetname`, `dmg_take`, `dmg_save`, `dmg_inflictor`, `owner`, `movedir` | 92 to 132 |
| `message`, `soundtype`, `noise`, `noise1` to `noise3`, `rings`, `rings_active`, `rings_low`, `artifacts`, `artifact_active`, `artifact_low`, `hasted`, `inventory`, `cnt_torch`, `cnt_h_boost`, `cnt_sh_boost`, `cnt_mana_boost`, `cnt_teleport`, `cnt_tome`, `cnt_summon`, `cnt_invisibility`, `cnt_glyph`, `cnt_haste`, `cnt_blast`, `cnt_polymorph`, `cnt_flight`, `cnt_cubeofforce`, `cnt_invincibility`, `cameramode`, `movechain`, `chainmoved`, `string_index` | 133 to 165 |

Each field takes one slot in that order, a vector three (`absmin`, `absmax`, `origin`,
`oldorigin`, `velocity`, `angles`, `avelocity`, `punchangle`, `mins`, `maxs`, `size`,
`view_ofs`, `v_angle`, `movedir`).

### Test vectors

Hexen II 1.11's `data1/PROGS.DAT` and `data1/PROGS2.DAT` (GOG), read on 2026-12-09: header
version 6, CRC 38488, 392 entity fields; their global definitions put `self` at 28,
`randomclass` at 37, `modelindex_assassin` at 88 and `ClassChangeWeapon` at 104, and their field
definitions `playerclass` at 59, `movedir` at 130 and `string_index` at 165, every system name
at the slot the tables above give. The files are game data and are not in the repository;
`cargo xtask hexen2 <data1>` checks them on a local install.

Our compiler, given each version's definitions in order on FTEQCC's Hexen II target
(FTE-24.6), writes 14046, 38488 and 26905: HCC's `PR_WriteProgdefs` text (`utils/hcc/hcc.c`)
of each table's names, types and order has those CRCs.

## H2-2 The server's limits and settings

**Source:** `engine/hexen2/quakedef.h`, `MAX_EDICTS`, `MAX_CLIENTS`; `engine/h2shared/pr_edict.c`,
`ED_Alloc`, `PR_GetProgFilename`, `max_temp_edicts`; `engine/h2shared/progs.h`,
`USE_MULTIPLE_PROGS`; `engine/h2shared/pr_cmds.c`, `pr_builtin`, `pr_numbuiltins`;
`engine/hexen2/host.c`, `Host_InitLocal`'s settings; `engine/hexen2/sv_main.c`,
`SV_SpawnServer` (sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`).

### Behaviour

- **H2-2.1** The edict array holds `#define MAX_EDICTS 600` edicts, as Quake's (LIMIT-6), and
  `ED_Alloc` with none free fails as Quake's does (EDICT-6.2): `if (i == MAX_EDICTS) {
  SV_Edicts("edicts.txt"); Host_Error ("%s: no free edicts", __thisfunc__); }`, the
  `edicts.txt` dump a debugging aid we do not write. Its search for a free edict starts after
  the client slots and `max_temp_edicts`' (`"30"`) temporary edicts: `for (i = SV_MAXCLIENTS +
  1 + max_temp_edicts.integer; i < sv.num_edicts; i++)`, which `SV_SpawnServer` makes the first
  `sv.num_edicts = svs.maxclients + 1 + max_temp_edicts.integer;`.
- **H2-2.2** A server has at most `#define MAX_CLIENTS 16` client slots, as Quake's
  (EDICT-5.1), `maxclients` of them after the world.
- **H2-2.3** The builtin table has 114 entries: `PF_Fixme` at 0, the builtins 1 to 106 ending
  with `PF_StopSound`, and seven more `PF_Fixme` (`#ifdef QUAKE2 ... #else PF_Fixme, ...
  #endif`), `const int pr_numbuiltins = Q_COUNTOF(pr_builtin);`, so a builtin number must be
  below 114.
- **H2-2.4** The server loads `progs.dat` (`static const char def_progname[] = "progs.dat";`)
  unless `maplist.txt`, from a search path no lower than `progs.dat`'s, names another for the
  map: its first line is a count, and each line after is a map name, spaces, and a program
  file, the first whose map name is the server's, compared without case, giving its file
  (`USE_MULTIPLE_PROGS`, "The boss levels used this trick in original Hexen II").
- **H2-2.5** The settings a progs reads by `cvar` include Quake's `skill` (`"1"`),
  `deathmatch`, `coop` and `teamplay` (`"0"`), and `randomclass` (`"0"`): `cvar_t randomclass
  = {"randomclass", "0", CVAR_NONE};`.
