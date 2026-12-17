# Client state

Prefix: `CLIENT` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what the client keeps of the server's world and how it turns the server's messages into
entities to draw each frame:

- the entity slots and their two latest states;
- the baseline and delta updates;
- the client data;
- the interpolation of positions between server frames;
- dynamic lights, temporary entities and beams;
- the smoothing the FitzQuake lineage adds.

It is as implemented by `WinQuake/cl_main.c`, `cl_parse.c`, `cl_tent.c` and `protocol.h` in
[id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. CLIENT-7 is as implemented by `Quake/cl_parse.c`,
`cl_main.c` and `r_alias.c` in [sezero/quakespasm](https://github.com/sezero/quakespasm) at commit
`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` (ADR-0018). To be implemented by the preview host's
client (P3-26, #240).

The preview host's client and server run in one process and the server's messages never cross a
socket (ADR-0004). The message semantics below still decide what the client knows when. The server
writes an entity only when it is in the client's visible set, and sends only the fields that differ
from the entity's baseline. `cl.time` is the client's clock, advanced by `frametime` each frame;
`cl.mtime[0]` is the time of the latest server message and `cl.mtime[1]` the one before. A
coordinate on the wire is a short over 8 and an angle a byte over 256 of a turn (`MSG_ReadCoord`,
`MSG_ReadAngle`), so positions arrive rounded to an eighth of a unit and angles to 1.40625 degrees.

## CLIENT-1 Entities and messages

**Source:** `WinQuake/common.c`, `MSG_ReadString`; `WinQuake/cl_main.c`, `CL_ClearState`;
`WinQuake/cl_parse.c`, `CL_EntityNum`,
`CL_ParseServerInfo`, `CL_ParseBaseline`, `CL_ParseStatic`, `CL_ParseServerMessage`;
`WinQuake/protocol.h`.

### Behaviour

- **CLIENT-1.1** A new server (`svc_serverinfo`) clears the client's state: every entity slot,
  dynamic light, light style, temporary entity and beam is zeroed. The message then carries, in
  order:
  - the protocol version (`CLIENT_PROTOCOL_VERSION`, any other is refused with `Server returned
    version <n>, not 15`);
  - `maxclients` (1 to `CLIENT_MAX_SCOREBOARD`);
  - the game type;
  - the level name;
  - the model names in precache order from index 1 to an empty name (more than `CLIENT_MAX_MODELS`
    is `Server sent too many model precaches`);
  - the sound names the same way (`CLIENT_MAX_SOUNDS`).

  Every model is loaded (a missing one is `Model <name> not found` and the connection stops) and
  every sound precached (SND-1.3). The world model is model 1.
- **CLIENT-1.2** `CL_EntityNum (n)` is slot `n`; a slot at or past `cl.num_entities` raises
  `num_entities` to `n + 1`, and `n` at or past `MAX_EDICTS` is the error `CL_EntityNum: <n>
  is an invalid number`.
- **CLIENT-1.3** `svc_spawnbaseline` (a short entity number) and `svc_spawnstatic` read a
  baseline: a model index byte, a frame byte, a colormap byte, a skin byte, then an origin
  coordinate and an angle for each axis in turn. A static entity is the next of at most
  `CLIENT_MAX_STATIC_ENTITIES` (`Too many static entities` past that), drawn from its baseline
  at the baseline's origin and angles and never updated.
- **CLIENT-1.4** A server message is a sequence of commands read until the end of the data; a byte
  with the high bit set is an entity update whose low seven bits are the first update bits
  (CLIENT-2). The other commands: `svc_nop`; `svc_time` (a float: `mtime[1] = mtime[0]`, then
  `mtime[0]` is read). The others are:
  - `svc_clientdata` (a short of bits, CLIENT-3);
  - `svc_version` (a long that must be the protocol version);
  - `svc_disconnect`;
  - `svc_print` (a string to the console);
  - `svc_centerprint` (HUD-3);
  - `svc_stufftext` (a string for the command buffer);
  - `svc_damage` (VIEW-4.1);
  - `svc_serverinfo`;
  - `svc_setangle` (three angles into `viewangles`);
  - `svc_setview` (a short, the view entity);
  - `svc_lightstyle` (a byte index below `MAX_LIGHTSTYLES`, else `svc_lightstyle > MAX_LIGHTSTYLES`,
    and the style's string, REND-5);
  - `svc_sound` (CLIENT-4.1);
  - `svc_stopsound` (a short: entity `n >> 3`, channel `n & 7`, SND-2.6);
  - `svc_updatename`, `svc_updatefrags` and `svc_updatecolors` (a client byte below `maxclients`,
    else an error, then a string, a short or a byte; new colours rebuild the client's translation,
    CLIENT-1.6);
  - `svc_particle` (PART-2.4);
  - `svc_spawnbaseline`;
  - `svc_spawnstatic`;
  - `svc_temp_entity` (CLIENT-6);
  - `svc_setpause` (a byte);
  - `svc_signonnum` (a byte that must exceed the current signon, else `Received signon <n> when at
    <m>`);
  - `svc_killedmonster` and `svc_foundsecret` (`STAT_MONSTERS` and `STAT_SECRETS` grow by one);
  - `svc_updatestat` (a byte below `MAX_CL_STATS`, then a long);
  - `svc_spawnstaticsound` (CLIENT-4.2);
  - `svc_cdtrack` (two bytes: the track and the loop track, RRE-3);
  - `svc_intermission` (intermission 1), `svc_finale` (2, with a centerprint string) and
    `svc_cutscene` (3, the same), each recording `completed_time = cl.time`;
  - `svc_sellscreen`.

  Any other command is the error `CL_ParseServerMessage: Illegible server message`, and reading past
  the end is `Bad server message`.
- **CLIENT-1.5** The signon sequence: the client answers signon 1 with `prespawn`, 2 with its
  `name`, `color` and `spawn <parms>` commands, 3 with `begin`, and the first entity update
  after signon 3 completes it (`SIGNONS`, 4).
- **CLIENT-1.6** A client's colours byte holds the shirt in its high nibble and the trousers in its
  low one. `CL_NewTranslation` copies the colormap and replaces its `TOP_RANGE` and `BOTTOM_RANGE`
  rows (16 entries each, for each of the `VID_GRADES` shades). The new rows are those at `top =
  colors & 0xf0` and `bottom = (colors & 15) << 4`, reversed when the row index is 128 or more ("the
  artists made some backwards ranges"). An entity whose colormap byte is `c` (1 to `maxclients`) is
  drawn through client `c`'s translation; 0 is the plain colormap, and more than `maxclients` is a
  fatal error.
- **CLIENT-1.7** After the level name is read, the client prints a divider: two line feeds, `\35`,
  35 of `\36`, `\37` and two line feeds. It then prints the level name after the colour byte 2 and a
  line feed ("`Con_Printf ("%c%s\n", 2, str);`"). So the console shows the level's name in the other
  colour below a rule.
- **CLIENT-1.8** `svc_stufftext` adds its string to the command buffer, `case svc_stufftext:
  Cbuf_AddText (MSG_ReadString ());` (`CL_ParseServerMessage`). `Host_Frame` runs the buffer with
  `Cbuf_Execute ();` at the start of the next frame, before the server's. The strings of one message
  run as one text. So a command stuffed in pieces, `stuffcmd (self, "color "); stuffcmd (self, st);
  stuffcmd (self, "\n");`, runs whole, and a `;` separates commands as in any console line. The
  client runs its own commands: `bf`, `Cmd_AddCommand ("bf", V_BonusFlash_f);` (`view.c`), flashes
  the view (VIEW-4.2). Every other command goes to the local player's own console, the host's for
  the first player (NET-7.12). It runs there at the start of the next frame, as QuakeWorld's do
  (QW-15.10). A command the console does not know prints `Unknown command`, as id's
  `Cmd_ExecuteString` does. Team Fortress 2.82 sets a player's colours with `color` this way and
  kicks a player whose `team` does not follow.
- **CLIENT-1.9** `MSG_ReadString` (`WinQuake/common.c`, and `QW/client/common.c` alike) reads bytes
  with `MSG_ReadChar` up to a NUL or its -1, `if (c == -1 || c == 0) break;`. So a byte 255 ends a
  string as the end of the message does, and the NUL or the 255 is read. It reads at most 2047
  bytes, `while (l < sizeof(string)-1);`, after which the next byte is left for the next read.
- **CLIENT-1.10** `svc_disconnect` ends the game, `Host_EndGame ("Server disconnected\n");`,
  whose `CL_Disconnect` (`WinQuake/cl_main.c`) first stops every sound, "`// stop sounds
  (especially looping!)`" `S_StopAllSounds (true);`.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `CLIENT_PROTOCOL_VERSION` | 15 | `protocol.h`, `PROTOCOL_VERSION` |
| `CLIENT_MAX_SCOREBOARD` | 16 | `quakedef.h`, `MAX_SCOREBOARD` |
| `CLIENT_MAX_MODELS` | 256 | `quakedef.h`, `MAX_MODELS` |
| `CLIENT_MAX_SOUNDS` | 256 | `quakedef.h`, `MAX_SOUNDS` |
| `CLIENT_MAX_STATIC_ENTITIES` | 128 | `client.h`, `MAX_STATIC_ENTITIES` |
| `CLIENT_MAX_VISEDICTS` | 256 | `client.h`, `MAX_VISEDICTS` |
| `CLIENT_SIGNONS` | 4 | `client.h`, `SIGNONS` |
| `CLIENT_MAX_LIGHTSTYLES` | 64 | `quakedef.h`, `MAX_LIGHTSTYLES` |
| `CLIENT_MAX_STYLESTRING` | 64 | `quakedef.h`, `MAX_STYLESTRING` |

## CLIENT-2 Entity updates

**Source:** `WinQuake/cl_parse.c`, `CL_ParseUpdate`; `WinQuake/protocol.h`, the `U_` bits.

### Behaviour

- **CLIENT-2.1** The update's bits are the command's low seven; `U_MOREBITS` (1) reads a
  second byte into bits 8 to 15. The entity number is a short when `U_LONGENTITY` (bit 14)
  is set, else a byte. The slot is CLIENT-1.2.
- **CLIENT-2.2** The slot keeps the time of its last update, `msgtime`: when it is not
  `mtime[1]` (the entity was not in the previous message) the update is forced
  (`forcelink`), and `msgtime` becomes `mtime[0]`.
- **CLIENT-2.3** Each field is read when its bit is set and taken from the baseline otherwise: The
  fields are:
  - `U_MODEL` (bit 10), a model index byte (at or past `CLIENT_MAX_MODELS` is the error
    `CL_ParseModel: bad modnum`);
  - `U_FRAME` (6), a frame byte;
  - `U_COLORMAP` (11), a colormap byte (CLIENT-1.6);
  - `U_SKIN` (12), a skin byte;
  - `U_EFFECTS` (13), an effects byte;
  - `U_ORIGIN1`, `U_ORIGIN2` and `U_ORIGIN3` (1, 2, 3), each a coordinate;
  - `U_ANGLE1`, `U_ANGLE2` and `U_ANGLE3` (8, 4, 9), each an angle.

  The coordinates and angles are in the wire order x origin, x angle, y origin, y angle, z origin, z
  angle. Before the new origin and angles are read, the previous ones move to `msg_origins[1]` and
  `msg_angles[1]`.
- **CLIENT-2.4** A model that differs from the slot's is set; a model with `synctype`
  `ST_RAND` gives the slot `syncbase = (rand () & 0x7fff) / 0x7fff` (a float from 0 to 1),
  any other model 0; no model forces the update ("hack to make null model players work").
- **CLIENT-2.5** `U_NOLERP` (5) marks the slot `forcelink`, so CLIENT-5.4 draws it at
  `msg_origins[0]` with no interpolation; nothing else is copied. An update forced by
  CLIENT-2.2 or CLIENT-2.4 also copies the new origin and angles into `msg_origins[1]`,
  `msg_angles[1]`, `origin` and `angles`, and marks the slot the same way.

## CLIENT-3 Client data

**Source:** `WinQuake/cl_parse.c`, `CL_ParseClientdata`; `WinQuake/protocol.h`, the `SU_`
bits.

### Behaviour

- **CLIENT-3.1** `svc_clientdata`'s short holds the bits. The fields are:
  - `SU_VIEWHEIGHT` (bit 0) reads a signed byte into `viewheight`, else `CLIENT_DEFAULT_VIEWHEIGHT`.
  - `SU_IDEALPITCH` (1) reads a signed byte into `idealpitch`, else 0.
  - For each axis `i`, `SU_PUNCH1 << i` (2, 3, 4) reads a signed byte into `punchangle[i]`, else 0.
  - For each axis `i`, `SU_VELOCITY1 << i` (5, 6, 7) reads a signed byte times 16 into
    `mvelocity[0][i]`, else 0, with the previous velocity moved to `mvelocity[1]` first.
- **CLIENT-3.2** Then a long of items: a bit newly set records `item_gettime[bit] =
  cl.time` (the HUD's flash, HUD-1.4). `SU_ONGROUND` (10) and `SU_INWATER` (11) carry no
  data. `SU_WEAPONFRAME` (12) reads a byte into `STAT_WEAPONFRAME`, else 0; `SU_ARMOR` (13) a
  byte into `STAT_ARMOR`, else 0; `SU_WEAPON` (14) a byte into `STAT_WEAPON`, else 0. Then
  always: a short `STAT_HEALTH`, a byte `STAT_AMMO`, four bytes `STAT_SHELLS` to
  `STAT_CELLS`, and a byte that is `STAT_ACTIVEWEAPON` in standard Quake and `1 << byte` when
  the game runs as Rogue or Hipnotic (`-rogue` and `-hipnotic` both clear `standard_quake`,
  `common.c`).
- **CLIENT-3.3** `onground` is cleared at the start of every server message ("unless the
  server says otherwise") and set by `SU_ONGROUND`.
- **CLIENT-3.4** What chooses the game: id's `COM_InitArgv` (`WinQuake/common.c`) sets
  `rogue` with `-rogue` and `hipnotic` with `-hipnotic`, each clearing `standard_quake`;
  both may be set. Ironwail's `COM_AddGameDirectory` (`Quake/common.c`,
  andrei-drexler/ironwail@`08d578136ff43d7d1ef38e636dfbfd3e844be7cd`) also sets them from each
  game directory it adds, compared with `q_strcasecmp`, so in any letter case: "quakespasm
  enables mission pack flags automatically, so e.g. -game rogue works without breaking the
  hud", `rogue` for `rogue` and `hipnotic` for `hipnotic` or `quoth`. The preview host
  reads the names of the game directories its filesystem added (FS-1.13), from the same words
  that mount them, those after `--` among them: `-rogue` and `-hipnotic` add their
  directories, so their flags come with them, a mod over a pack keeps the pack's flag, and
  any other name sets neither. The game is the server's (NET-4.4: either flag sends the
  weapon as its bit number) and every client's the host makes, its first player's, each
  other local player's (NET-7.13) and a demo's.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `CLIENT_DEFAULT_VIEWHEIGHT` | 22 | `protocol.h`, `DEFAULT_VIEWHEIGHT` |

## CLIENT-4 Sounds from the server

**Source:** `WinQuake/cl_parse.c`, `CL_ParseStartSoundPacket`, `CL_ParseStaticSound`.

### Behaviour

- **CLIENT-4.1** `svc_sound` holds:
  - a field byte;
  - a volume byte when `SND_VOLUME` (1) is set (else `SND_PACKET_VOLUME`);
  - an attenuation byte over 64 when `SND_ATTENUATION` (2) is set (else `SND_PACKET_ATTENUATION`);
  - a short holding the entity in its high bits and the channel in its low three;
  - a sound index byte;
  - the origin's three coordinates.

  An entity above `MAX_EDICTS` is the error `CL_ParseStartSoundPacket: ent = <n>`. The sound starts
  as SND-2 with `fvol = volume / 255`.
- **CLIENT-4.2** `svc_spawnstaticsound`: three coordinates, a sound index byte, a volume byte
  and an attenuation byte, passed to SND-4.1 as they are (the attenuation is divided by 64
  there).

## CLIENT-5 Relinking and interpolation

**Source:** `WinQuake/cl_main.c`, `CL_ReadFromServer`, `CL_LerpPoint`, `CL_RelinkEntities`,
`CL_AllocDlight`, `CL_DecayLights`.

### Behaviour

- **CLIENT-5.1** Each client frame, `cl.oldtime = cl.time` and `cl.time += frametime`; the
  server's messages are read, then the entities are relinked and the temporary entities built
  (CLIENT-6.4).
- **CLIENT-5.2** `CL_LerpPoint`: with `f = mtime[0] - mtime[1]`, when `f` is 0, or `cl_nolerp` is
  set, or a time demo plays, or the server is local (`sv.active`), `cl.time = mtime[0]` and the
  fraction is 1. The preview host's client and server share one process, so by id's rule it would
  never interpolate. It interpolates anyway, a deliberate divergence. Its server ticks at a fixed
  rate below the display's (P3-02), while id's and QuakeSpasm's local server runs once per drawn
  frame, which is what makes their rule harmless. Otherwise `f` above 0.1 is treated as a dropped
  packet: `mtime[1] = mtime[0] - 0.1`, `f = 0.1`; `frac = (cl.time - mtime[1]) / f`; below 0 it is 0
  (and `cl.time = mtime[1]` when below -0.01), above 1 it is 1 (and `cl.time = mtime[0]` when above
  1.01).
- **CLIENT-5.3** `cl.velocity` is `mvelocity[1] + frac * (mvelocity[0] - mvelocity[1])`.
  `bobjrotate = anglemod (100 * cl.time)`.
- **CLIENT-5.4** For each slot from 1 below `num_entities`: a slot with no model is skipped;
  one whose `msgtime` is not `mtime[0]` loses its model (it was not in the last message) and
  is skipped. A forced slot takes `msg_origins[0]` and `msg_angles[0]`. Otherwise `f = frac`,
  or 1 when any axis of `msg_origins[0] - msg_origins[1]` is more than 100 away ("assume a
  teleportation"); `origin = msg_origins[1] + f * delta` and each angle `msg_angles[1] + f *
  d` with `d` the difference wrapped into -180 to 180. Then `forcelink` is cleared.
- **CLIENT-5.5** A model flagged `EF_ROTATE` takes yaw `bobjrotate`. Effects: `EF_BRIGHTFIELD` runs
  PART-2.8; `EF_MUZZLEFLASH` allocates the slot's dynamic light at `origin + (0, 0, 16) + 18 *
  forward` of the angles, radius `200 + (rand () & 31)`, `minlight` 32, dying at `cl.time + 0.1`;
  `EF_BRIGHTLIGHT` one at `origin + (0, 0, 16)`, radius `400 + (rand () & 31)`, dying at `cl.time +
  0.001`; `EF_DIMLIGHT` one at `origin`, radius `200 + (rand () & 31)`, the same death. Model flags
  draw PART-2.7 from the slot's previous origin to its new one. The trail is by the first set of
  `EF_GIB` (trail 2), `EF_ZOMGIB` (4), `EF_TRACER` (3), `EF_TRACER2` (5), `EF_ROCKET` (0, plus a
  light at `origin` of radius 200 dying at `cl.time + 0.01`), `EF_GRENADE` (1) and `EF_TRACER3` (6).
- **CLIENT-5.6** The view entity is not drawn (unless the chase camera is on); every other
  relinked slot joins the visible list, up to `CLIENT_MAX_VISEDICTS`.
- **CLIENT-5.7** `CL_AllocDlight (key)`: a `key` other than 0 reuses the light with that
  key; else the first light whose `die` is before `cl.time`; else light 0. The light is
  cleared and keyed. `CL_DecayLights`, each frame: a live light with a radius loses
  `(cl.time - cl.oldtime) * decay` of radius, not below 0. There are `CLIENT_MAX_DLIGHTS`
  lights; how they light the world is REND-7.
- **CLIENT-5.8** QuakeSpasm's lights have a colour (`Quake/cl_main.c` at
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`): `CL_AllocDlight` makes each
  white, "`dl->color[0] = dl->color[1] = dl->color[2] = 1; //johnfitz -- lit support via
  lordhavoc`", and `CL_RelinkEntities`, after `EF_DIMLIGHT`, gives the 2021 rerelease's
  `EF_QEX_QUADLIGHT` (16) and `EF_QEX_PENTALIGHT` (32) (`Quake/gl_model.h`) each a dim light,
  `dl->radius = 200 + (rand()&31)` at `origin`, dying at `cl.time + 0.001`, coloured "`0.25f`,
  `0.25f`, `1.0f`" and "`1.0f`, `0.25f`, `0.25f`". They are keyed by the slot as the others
  are (CLIENT-5.7), so the last of a slot's lights remains. id's client has neither bit nor
  colour; the client here makes them in both looks, and GLQuake's look draws a light's
  colour as REND-7.8 says, our choice.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `CLIENT_MAX_DLIGHTS` | 32 | `client.h`, `MAX_DLIGHTS` |
| `CLIENT_LERP_MAX_GAP` | 0.1 | `cl_main.c`, `CL_LerpPoint` |
| `CLIENT_TELEPORT_DISTANCE` | 100 | `cl_main.c`, `CL_RelinkEntities` |
| `CLIENT_ROTATE_SPEED` | 100 | `cl_main.c`, `CL_RelinkEntities` (degrees per second) |

## CLIENT-6 Temporary entities and beams

**Source:** `WinQuake/cl_tent.c`, `CL_InitTEnts`, `CL_ParseTEnt`, `CL_ParseBeam`,
`CL_NewTempEntity`, `CL_UpdateTEnts`; `WinQuake/protocol.h`, the `TE_` numbers.

### Behaviour

- **CLIENT-6.1** `svc_temp_entity` reads a type byte. The types with a position (three coordinates):
  The types are:
  - `TE_WIZSPIKE` (7) runs PART-2.4 with colour 20 and count 30 and plays `wizard/hit.wav`.
  - `TE_KNIGHTSPIKE` (8) is the same with colour 226, count 20 and `hknight/hit.wav`.
  - `TE_SPIKE` (0) has colour 0 and count 10, and `TE_SUPERSPIKE` (1) colour 0 and count 20. Each
    then plays `weapons/tink1.wav` four times in five (`rand () % 5` not 0) and otherwise
    `weapons/ric1.wav`, `ric2.wav` or `ric3.wav` by `rand () & 3` (1, 2, else).
  - `TE_GUNSHOT` (2) has colour 0, count 20 and no sound.
  - `TE_EXPLOSION` (3) runs PART-2.1 and plays `weapons/r_exp3.wav`. It makes a dynamic light (key
    0) at the position of radius 350, dying at `cl.time + 0.5` with decay 300.
  - `TE_TAREXPLOSION` (4) runs PART-2.3 and plays `weapons/r_exp3.wav`.
  - `TE_LAVASPLASH` (10) runs PART-2.5.
  - `TE_TELEPORT` (11) runs PART-2.6.
  - `TE_EXPLOSION2` (12) reads two more bytes, a colour start and length, and runs PART-2.2 and the
    explosion's light and sound.

  Every sound here starts on entity -1, channel 0, volume 1, attenuation 1.
- **CLIENT-6.2** The beam types `TE_LIGHTNING1` (5), `TE_LIGHTNING2` (6), `TE_LIGHTNING3` (9) and
  `TE_BEAM` (13) read a short entity and two positions. They keep a beam of the model
  `progs/bolt.mdl`, `progs/bolt2.mdl`, `progs/bolt3.mdl` or `progs/beam.mdl`. The slot is the beam
  of that entity if one exists, else the first with no model or already ended. None free prints
  `beam list overflow!`. The beam ends at `cl.time + 0.2`. There are `CLIENT_MAX_BEAMS`.
- **CLIENT-6.3** Any other type is the fatal error `CL_ParseTEnt: bad type`.
- **CLIENT-6.4** After relinking, the temporary entities are rebuilt from the live beams: a beam of
  the view entity starts at the view entity's origin. Its direction `dist = end - start` gives yaw 0
  and pitch 90 (or 270 when `dist.z` is not above 0) when `dist.x` and `dist.y` are both 0, else
  `yaw = (int) (atan2 (dist.y, dist.x) * 180 / pi)` and `pitch = (int) (atan2 (dist.z, |dist.xy|) *
  180 / pi)`, each raised by 360 when negative. One temporary entity of the beam's model is placed
  every 30 units from `start` while the remaining length is above 0, with angles `(pitch, yaw, rand
  () % 360)`, up to `CLIENT_MAX_TEMP_ENTITIES` and the visible list's limit. id's loop reuses its
  beam index to advance `org` (`for (i=0 ; i<3 ; i++)` inside `for (i=0, b=cl_beams ; i< MAX_BEAMS ;
  i++, b++)`). So after a beam that placed a segment `i` is 4, while `b` keeps advancing past
  `cl_beams` into whatever memory follows. That is undefined behaviour, which on x86 stops once 24
  consecutive slots neither have a model nor are live. The preview host walks every beam with its
  own index, as QuakeSpasm does (`cl_tent.c`, `j`), a deliberate divergence from the undefined read.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `CLIENT_MAX_BEAMS` | 24 | `client.h`, `MAX_BEAMS` |
| `CLIENT_MAX_TEMP_ENTITIES` | 64 | `client.h`, `MAX_TEMP_ENTITIES` |
| `CLIENT_BEAM_TIME` | 0.2 | `cl_tent.c`, `CL_ParseBeam` |
| `CLIENT_BEAM_STEP` | 30 | `cl_tent.c`, `CL_UpdateTEnts` |

## CLIENT-7 Interpolation of animation and stepping movement

**Source:** `Quake/cl_parse.c`, `CL_ParseUpdate`; `Quake/cl_main.c`, `CL_RelinkEntities`;
`Quake/r_alias.c`, `R_SetupAliasFrame`, `R_SetupEntityTransform`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

id's client draws each entity at the frame the server last sent and moves a `MOVETYPE_STEP`
monster in ten-per-second steps. FitzQuake interpolates both, which the preview host does by
default under ADR-0012's rule (a reference engine's fix for a visible defect is on, id's
behaviour the option, `r_lerpmodels 0` and `r_lerpmove 0`). The flags: `LERP_MOVESTEP`,
`LERP_RESETANIM`, `LERP_RESETANIM2`, `LERP_RESETMOVE`, `LERP_FINISH`.

### Behaviour

- **CLIENT-7.1** An update whose previous `msgtime` is more than 0.2 seconds before
  `mtime[0]` sets `LERP_RESETANIM` ("if we missed a think"); a model change sets it too; a
  slot dropped from the message sets `LERP_RESETMOVE | LERP_RESETANIM` for its next use, and
  so does a new slot. A muzzle flash sets `LERP_RESETANIM | LERP_RESETANIM2` on the entity
  (the weapon for the view entity), so no animation is interpolated for two frames. The
  server marks a `MOVETYPE_STEP` entity's update with `U_STEP`, bit 5, id's `U_NOLERP` renamed
  "since it's only used for MOVETYPE_STEP", which sets `LERP_MOVESTEP` and forces the update
  (CLIENT-2.5); without it the flag is cleared.
- **CLIENT-7.2** A teleport (CLIENT-5.4) sets `LERP_RESETMOVE`, and an entity with
  `LERP_MOVESTEP` under `r_lerpmove` is relinked with `f = 1` ("don't cl_lerp entities that
  will be r_lerped").
- **CLIENT-7.3** `R_SetupAliasFrame`: a frame out of the model's range is drawn as frame 0
  (`R_AliasSetupFrame: no such frame`). The pose is the frame's first pose, plus `(int)
  (cl.time / interval) % numposes` for a frame group (REND-4), whose `lerptime` is the
  group's interval; a single pose has `lerptime` 0.1. `LERP_RESETANIM` restarts: `lerpstart =
  0` and both poses are the new one. Else a pose other than the current starts a lerp:
  `lerpstart = cl.time`, previous = current, current = new, unless `LERP_RESETANIM2` defers it
  one more time (restarting as above and clearing the flag). The blend is `(cl.time -
  lerpstart) / lerptime` clamped to 0 to 1 (or over `lerpfinish - lerpstart` for a single
  pose with `LERP_FINISH`); a blend of 1 makes the previous pose the current. The vertices
  drawn are `previous + blend * (current - previous)` per pose vertex. With `r_lerpmodels` 0,
  or 1 on a model flagged `MOD_NOLERP`, the blend is 1 and both poses the new one.
- **CLIENT-7.4** `R_SetupEntityTransform`: `LERP_RESETMOVE` resets the move lerp to the entity's
  origin and angles; else an origin or angles that differ from the current start a move lerp at
  `cl.time`. With `r_lerpmove`, an entity with `LERP_MOVESTEP` that is not the weapon is blended.
  The blend is `(cl.time - movelerpstart) / 0.1` clamped to 0 to 1 (or over the `LERP_FINISH` span).
  The origin is `previous + blend * d`, and each angle `previous + blend * d` with `d` wrapped into
  -180 to 180. Any other entity is drawn at its origin and angles.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `CLIENT_LERP_RESET_GAP` | 0.2 | `cl_parse.c`, `CL_ParseUpdate` |
| `CLIENT_LERP_SINGLE_POSE` | 0.1 | `r_alias.c`, `R_SetupAliasFrame` |
| `CLIENT_LERP_MOVE_TIME` | 0.1 | `r_alias.c`, `R_SetupEntityTransform` |
| `CLIENT_U_STEP` | `1 << 5` | `protocol.h`, `U_STEP` (QuakeSpasm; id's `U_NOLERP`) |

## CLIENT-8 Limits

**Source:** `WinQuake/client.h` at id-Software/Quake@`bf4ac424`; `Quake/client.h` at
sezero/quakespasm@`c9c8ee98`: "#define MAX_DLIGHTS 64 //johnfitz -- was 32", "#define MAX_BEAMS
32 //johnfitz -- was 24", "#define MAX_TEMP_ENTITIES 256 //johnfitz -- was 64", "#define
MAX_STATIC_ENTITIES 4096 //ericw -- was 512 //johnfitz -- was 128" and "#define MAX_VISEDICTS
4096 // larger, now we support BSP2"; `Quake/quakedef.h` and `Quake/cl_parse.c`,
`CL_ParseServerInfo`, at the same commit.

A deliberate divergence from id's client, for two reasons. The 2021 rerelease's maps exceed id's
limits (the start map of Dimension of the Machine, `mg1/maps/hub.bsp`, holds more static entities
than 128, and id's client stops it with `Too many static entities`). The engines players run them on
are of the FitzQuake lineage. id's limits are kept as a mode, as the BSP loader keeps id's
(ADR-0012).

### Behaviour

- **CLIENT-8.1** By default the client keeps QuakeSpasm's limits in place of id's:
  - 4096 static entities (CLIENT-1.3);
  - 4096 visible entities (CLIENT-5.6);
  - 64 dynamic lights (CLIENT-5.7);
  - 32 beams (CLIENT-6.2);
  - 256 temporary entities (CLIENT-6.4).

  Past each, it does what those statements say it does past id's. A new map keeps the limits.
- **CLIENT-8.2** A caller that asks for id's limits (`ClientLimits::WINQUAKE`) gets them, the
  constants of CLIENT-1 to CLIENT-6, as those statements say: a compatibility mode a caller
  chooses, as ADR-0012 keeps `BspLoader::WinQuake`.
- **CLIENT-8.3** The default limits are QuakeSpasm's for what a message names too
  (`Quake/quakedef.h`): the model list has "`MAX_MODELS 4096`" entries and the sound list
  "`MAX_SOUNDS 2048`" in place of CLIENT-1.1's 256, and an entity's number is below
  "`MAX_EDICTS 32000`" in place of CLIENT-1.2's 600. QuakeSpasm's client stops at its own
  `max_edicts` (NET-6.12), which is at most that; ours does not read the setting, so a demo or
  another server with more plays. `CL_ParseServerInfo` (`Quake/cl_parse.c`) warns of a long
  list, entry 0 counted: from 2048 models "`Con_Warning ("%i models exceeds QS limit of 2048
  (max = %d).\n", nummodels, MAX_MODELS);`", which always prints; else from 256 models or
  sounds "`Con_DWarning ("%i models exceeds standard limit of 256 (max = %d).\n", nummodels,
  MAX_MODELS);`" and the same of "`sounds`" with `MAX_SOUNDS`, which print with `developer` set
  (VIEW-7.13).

## CLIENT-9 Reading FitzQuake's 666 and RMQ's 999

**Source:** QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`):
`Quake/common.c`, `MSG_ReadCoord`, `MSG_ReadAngle`, `MSG_ReadAngle16`; `Quake/cl_parse.c`,
`CL_ParseStartSoundPacket`, `CL_ParseServerInfo`, `CL_ParseUpdate`, `CL_ParseBaseline`,
`CL_ParseClientdata`, `CL_ParseStatic`, `CL_ParseStaticSound`, `CL_ParseServerMessage`. The
client reads the three protocols the server writes (NET-6), under
[ADR-0026](../../adr/0026-preview-host-later-engine-improvements.md); under 15 it reads as
CLIENT-1 to CLIENT-7 say, with QuakeSpasm's one addition for 15, Nehahra's alpha
(CLIENT-9.3).

### Behaviour

- **CLIENT-9.1** Coordinates and angles are read in the protocol the serverinfo named, from the
  next read on: "`MSG_ReadCoord (flags)`" is a float with `PRFL_FLOATCOORD`, "`MSG_ReadLong
  () * (1.0 / 16.0)`" with `PRFL_INT32COORD`, "`MSG_ReadShort() + MSG_ReadByte() * (1.0/255)`"
  with `PRFL_24BITCOORD`, else "`MSG_ReadShort() * (1.0/8)`"; "`MSG_ReadAngle (flags)`" is a
  float with `PRFL_FLOATANGLE`, "`MSG_ReadShort () * (360.0 / 65536)`" with `PRFL_SHORTANGLE`,
  else "`MSG_ReadChar () * (360.0 / 256)`"; `MSG_ReadAngle16` is the float or the short. 15
  and 666 have no flags.
- **CLIENT-9.2** `CL_ParseServerInfo` accepts 15, 666 and 999, and refuses any other with
  "`Server returned version %i, not %i or %i or %i`"; under 999 the protocol flags follow as a
  long. `svc_version` accepts the same three and sets only the protocol, "`cl.protocol = i;`":
  the flags stay, and coordinates and angles are read by the flags whatever the protocol.
- **CLIENT-9.3** Under 666 and 999 `CL_ParseUpdate` reads the third byte of bits after the second
  under `U_EXTEND1` and the fourth under `U_EXTEND2`. After the origins and angles it reads:
  - the alpha byte under `U_ALPHA` (else the baseline's);
  - the scale byte under `U_SCALE` (else the baseline's);
  - "`ent->frame = (ent->frame & 0x00FF) | (MSG_ReadByte() << 8)`" under `U_FRAME2`;
  - the same for the model under `U_MODEL2`;
  - `U_LERPFINISH`'s byte (CLIENT-9.5).

  Only then is a change of model taken, "`johnfitz -- moved here from above`". Under 15, an update
  with bit 15, `U_TRANS`, is taken as Nehahra's ("if this bit is set, assume this is
  PROTOCOL_NEHAHRA"). It holds two floats, the second the alpha, `ENTALPHA_ENCODE`d. When the first
  is exactly 2 it holds a third, the unused fullbright. Without the bit the alpha is the baseline's.
  The scale is always the baseline's.
- **CLIENT-9.4** `svc_spawnbaseline2` (42) and `svc_spawnstatic2` (43) are `CL_ParseBaseline` with
  version 2. It reads, in order:
  - a bits byte;
  - the model as a short under `B_LARGEMODEL` and the frame as a short under `B_LARGEFRAME`, else
    bytes;
  - NET-6.4's fields;
  - the alpha byte under `B_ALPHA` and the scale byte under `B_SCALE`, else the defaults.

  A static entity takes its baseline's alpha and scale. A large model at or past the client's
  `MAX_MODELS` is the error of CLIENT-2.1's bad model.
- **CLIENT-9.5** `U_LERPFINISH` sets "`ent->lerpfinish = ent->msgtime + ((float)(MSG_ReadByte())
  / 255)`" and `LERP_FINISH`; an update without it clears `LERP_FINISH` (CLIENT-7.3). A span to
  `lerpfinish` of 0 or less, a byte of 0 on the frame a pose changes, makes QuakeSpasm's blend
  `0/0`, NaN; the preview host takes such a blend as finished, 1, our choice.
- **CLIENT-9.6** `svc_clientdata`'s bits are the short read unsigned, then a third byte under
  `SU_EXTEND1` and a fourth under `SU_EXTEND2`. After the weapon, each of `SU_WEAPON2`,
  `SU_ARMOR2`, `SU_AMMO2`, `SU_SHELLS2`, `SU_NAILS2`, `SU_ROCKETS2`, `SU_CELLS2` and
  `SU_WEAPONFRAME2` that is set reads a byte that is the stat's high byte, `|= (MSG_ReadByte()
  << 8)`; then "`if (bits & SU_WEAPONALPHA) cl.viewent.alpha = MSG_ReadByte(); else
  cl.viewent.alpha = ENTALPHA_DEFAULT;`".
- **CLIENT-9.7** `svc_sound` under `SND_LARGEENTITY` reads the entity as an unsigned short and
  the channel as a byte, and under `SND_LARGESOUND` the sound as an unsigned short; "`if
  (sound_num >= MAX_SOUNDS) Host_Error ("CL_ParseStartSoundPacket: %i > MAX_SOUNDS",
  sound_num)`", before CLIENT-4.1's entity check. `svc_spawnstaticsound2` (44) is
  CLIENT-4.2's with the sound an unsigned short.
- **CLIENT-9.8** The weapon takes the view entity's `LERP_FINISH` and `lerpfinish` each frame, as
  QuakeSpasm's `V_CalcRefdef` gives them to `cl.viewent` (commit
  `e132da234ba8e9a77e1dcb7f518ace39bec6521d`, "Fix viewmodel interpolation with >10Hz animations").
  So a weapon animating faster than ten frames a second blends each pose over the player's think
  interval (CLIENT-7.3), not 0.1. The blend over a `LERP_FINISH` span is "`(float)(cl.time -
  e->lerpstart) / (e->lerpfinish - e->lerpstart)`" clamped to 0 to 1, and the move lerp's the same
  over `movelerpstart` (CLIENT-7.4).

## CLIENT-10 Demos

**Source:** QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`):
`Quake/cl_demo.c`, `CL_ClearSignons`, `CL_StopPlayback`, `CL_WriteDemoMessage`,
`CL_GetDemoMessage`, `CL_GetMessage`, `CL_Stop_f`, `CL_Record_f`, `CL_PlayDemo_f`,
`CL_FinishTimeDemo`, `CL_TimeDemo_f`; `Quake/cl_main.c`, `CL_Disconnect`, `CL_LerpPoint`,
`CL_RelinkEntities`; `Quake/cl_parse.c`, `CL_ParseServerMessage`; `Quake/view.c`,
`V_DriftPitch`; `Quake/host_cmd.c`, `Host_Pause_f`, `Host_Map_f`, `Host_Restart_f`, `Host_Changelevel_f`,
`Host_Startdemos_f`, `Host_Demos_f`, `Host_Stopdemo_f`; `Quake/cl_main.c`, `CL_NextDemo`;
`Quake/host.c`, `Host_EndGame`; `Quake/client.h`; `Quake/cmd.c`,
`Cmd_ForwardToServer`; `Quake/quakedef.h`. A demo is the messages a client read, so it is in
whichever of the three protocols the server wrote (NET-6, CLIENT-9), under
[ADR-0026](../../adr/0026-preview-host-later-engine-improvements.md). Implemented by
`qs-client` (the file, the recorder and the playing client) and `qs-game` (the console's
commands).

QuakeSpasm plays a demo with no server and no map of its own loaded by a server: its client is
`ca_connected` to the file. The preview host has no state without a map (ADR-0004), so where a
statement below says "the preview host" the behaviour is ours, with its reason.

### Behaviour

- **CLIENT-10.1** A demo file starts with the CD track it forces as decimal text and a line feed,
  "`fprintf (cls.demofile, "%i\n", cls.forcetrack);`", -1 for none. `CL_PlayDemo_f` reads it with
  "`if (fscanf (cls.demofile, "%i", &cls.forcetrack) != 1 || fgetc (cls.demofile) != '\n')`". A file
  that fails either is refused:
  - White space before the number is skipped.
  - The number is read as C's `%i` reads one (a sign, then decimal, octal after `0` or hexadecimal
    after `0x`).
  - The byte after it must be the line feed.

  While a demo is recorded or played with a track forced, that track is played in the place of the
  one `svc_cdtrack` names (`CL_ParseServerMessage`): "`if ( (cls.demoplayback || cls.demorecording)
  && (cls.forcetrack != -1) ) BGM_PlayCDtrack ((byte)cls.forcetrack, true); else BGM_PlayCDtrack
  ((byte)cl.cdtrack, true);`".
- **CLIENT-10.2** `CL_GetMessage`, with no demo playing, takes each message from the server
  and discards one that is a single `svc_nop`, "`if (net_message.cursize == 1 &&
  net_message.data[0] == svc_nop)`". While recording, each message kept is written by
  `CL_WriteDemoMessage`: its length as a little-endian long, the client's three view angles
  as little-endian floats, "`f = LittleFloat (cl.viewangles[i]);`", then its bytes. While
  "`if (cls.signon < 2)`" each message is also kept in memory, "so that a demo record can
  happen after connection is done"; `CL_ClearSignons` forgets them and sets the signon to 0.
- **CLIENT-10.3** `CL_Record_f`, `record <demoname> [<map> [cd track]]`. In order:
  - While a demo plays, it prints "`Can't record during demo playback`".
  - A recording under way is stopped (CLIENT-10.5).
  - A count of words other than 2, 3 or 4 prints the usage.
  - A name holding `..` prints "`Relative pathnames are not allowed.`".
  - With no map, connected and "`if (cls.signon < 2)`", it prints "`Can't record - try again when
    connected`".
  - With a track, the track is `atoi` of the word, else -1. "`Forcing CD track to %i`" prints the
    track forced before, "`cls.forcetrack`".

  With a map the map is started as the `map` command starts it, and the recording is of its
  connection from the first message; a map that does not load records nothing, "`if (cls.state !=
  ca_connected) return;`". The file is the game directory's `<demoname>`, given `.dem` by
  `COM_AddExtension` unless that is its extension: "`recording to %s.`", and "`ERROR: couldn't
  create %s`" when it cannot be made. The header is written (CLIENT-10.1). With no map and
  connected, the messages kept (CLIENT-10.2) are written, then one message of the client's state:
  - for each client slot its name, frags and colours (`svc_updatename`, `svc_updatefrags`,
    `svc_updatecolors`);
  - every light style to `MAX_LIGHTSTYLES`;
  - the stats `STAT_TOTALSECRETS`, `STAT_TOTALMONSTERS`, `STAT_SECRETS` and `STAT_MONSTERS` as
    `svc_updatestat`;
  - `svc_setview` with the view entity;
  - "`MSG_WriteByte (&net_message, svc_signonnum); MSG_WriteByte (&net_message, 3);`".

  `map` disconnects the client first (`Host_Map_f`), which stops a recording; `changelevel` and
  `restart` do not, so a recording goes on into the next level. The preview host's map loads after
  the command, where QuakeSpasm's loads within it. So it writes the recording of `record <demoname>
  <map>` from the map's first message to a file beside the name, `<demoname>.dem.loading`. That file
  takes the name once the map has loaded and is removed when the map does not load. The file
  recorded is the same, and a map that does not load costs no demo of that name already there. The
  messages kept for a later recording are those of the connection the host is on: they are forgotten
  when a level loads, not when one is asked for.
- **CLIENT-10.4** `CL_GetDemoMessage` reads a message as CLIENT-10.2 wrote it. The angles
  read become the latest of two kept, "`VectorCopy (cl.mviewangles[0], cl.mviewangles[1]);`".
  "`if (net_message.cursize > MAX_MSGLEN) Sys_Error ("Demo message > MAX_MSGLEN");`". A file
  that ends inside the angles or the bytes stops the demo with no error, "`if (r != 1) {
  CL_StopPlayback (); return 0; }`", as does a length of 0 or below, of which `fread` reads
  no item. A file that ends where a length should be is "`Sys_Error ("Demo read error");`".
  The preview host does not end on either `Sys_Error`: the demo stops, the error is logged and
  the map played before starts again (CLIENT-10.8), since a damaged file is no reason to
  close the modder's game.
- **CLIENT-10.5** `CL_Stop_f`, `stop`: with nothing recording, "`Not recording a demo.`";
  else a message of the one byte `svc_disconnect` is written (CLIENT-10.2), the file is
  closed, and "`Completed demo`". `CL_Disconnect` stops a recording the same way.
- **CLIENT-10.6** While a demo plays, `CL_GetMessage` is `CL_GetDemoMessage`: the messages come from
  the file and nothing is sent, "`if (cls.demoplayback) { SZ_Clear (&cls.message); return; }`".
  Until the client is fully connected every message is read, "always grab until fully connected";
  then a message is read only when the client's time has passed the last one's, "`else if (/*
  cl.time > 0 && */ cl.time <= cl.mtime[0]) { return 0; // don't need another message yet }`". That
  a demo plays is `cls.demoplayback`, which the serverinfo's clearing of the client's state leaves;
  `cl.mviewangles` is cleared with the rest. The demo ends at its `svc_disconnect` (`Host_EndGame`,
  then `CL_Disconnect`) or where the file runs out (CLIENT-10.4), by `CL_StopPlayback`. While a demo
  plays `restart` does nothing, "`if (cls.demoplayback || !sv.active) return;`", and `changelevel`
  prints "`Only the server may changelevel`", "`if (!sv.active || cls.demoplayback)`". In the
  preview host the server stands still while a demo plays. The console's commands still run, and the
  client's frame is the host's. While the game is paused from the IDE, or stopped at a breakpoint, a
  playing demo stands still too, no time passing and no message read.
- **CLIENT-10.7** `CL_RelinkEntities`, while a demo plays, turns the view between the angles
  of the last two messages by the frame's fraction, the short way round: "`d =
  cl.mviewangles[0][j] - cl.mviewangles[1][j]; if (d > 180) d -= 360; else if (d < -180) d
  += 360; cl.viewangles[j] = cl.mviewangles[1][j] + frac*d;`". `CL_LerpPoint` gives 1 and
  sets the time to the last message's in a timedemo, "`if (!f || cls.timedemo || sv.active)
  { cl.time = cl.mtime[0]; return 1; }`"; the preview host's client interpolates beside its
  local server (CLIENT-5), so of that test it takes the first two terms. The pitch does not
  drift while a demo plays, and the drift is forgotten (`V_DriftPitch`, `Quake/view.c`):
  "`if (noclip_anglehack || !cl.onground || cls.demoplayback ) { cl.driftmove = 0;
  cl.pitchvel = 0; return; }`".
- **CLIENT-10.8** `CL_PlayDemo_f`, `playdemo <demoname>`: any other count of words prints "`playdemo
  <demoname> : plays a demo`". The client disconnects, which stops a demo playing and ends a
  recording. The name is given `.dem` as CLIENT-10.3 and the file is found on the game's search
  path: "`Playing demo from %s.`", then "`ERROR: couldn't open %s`" when it is not there, or
  "`ERROR: demo \"%s\" is invalid`" when its first line is not CLIENT-10.1's. The preview host draws
  a demo over the map it is of. It reads the world's model, `maps/<map>.bsp`, from the serverinfo of
  the demo's first message, and starts that map as `map` does. It plays the demo with a client of
  its own in the place of the map's. A demo whose first message holds no serverinfo after its
  prints, or whose map does not load, is not played, and the host says so. The keys go to the game,
  "get rid of the menu and/or console", only when the demo has opened, as `CL_PlayDemo_f` sets
  `key_dest` after its checks. When the demo ends the map played before it starts again, where
  QuakeSpasm is left disconnected at its console. It does so whenever a demo stops with its own map
  loaded. A demo may be stopped by `stopdemo`, or by a demo asked for in its place that does not
  open or whose map does not load. A demo that does not start over a game leaves the game as it was.
  A map that loads while a demo plays stops the demo, as the disconnect of `Host_Map_f` does; one
  that does not load leaves it playing, since the host stays where it was. A demo that goes on to a
  level of another map, recorded through a `changelevel` (CLIENT-10.3), has that map loaded when its
  serverinfo is read, and the level is then read again from that message.
- **CLIENT-10.9** `CL_TimeDemo_f`, `timedemo <demoname>`: any other count of words prints
  "`timedemo <demoname> : gets demo speeds`"; else the demo is played as CLIENT-10.8 with
  one message read each host frame once fully connected, "`if (host_framecount ==
  cls.td_lastframe) return 0; // already read this frame's message`". When it ends,
  `CL_FinishTimeDemo` prints "`%i frames %5.1f seconds %5.1f fps`": the frames after the
  first, "the first frame didn't count", the seconds of the host's clock since the second
  frame, "so the bogus time on the first frame doesn't count", taken as 1 when 0, "`if
  (!time) time = 1;`", and their quotient. QuakeSpasm's host runs a timedemo's frames with no
  frame limit, "`if (!cls.timedemo && realtime - oldrealtime < 1.0/maxfps)`"; the preview
  host's window draws at its display's rate, so its rate is the display's at most.
- **CLIENT-10.10** `Host_Pause_f`, `pause`, while a demo plays: "`cls.demopaused =
  !cls.demopaused; cl.paused = cls.demopaused;`", and `CL_GetDemoMessage` reads nothing
  while it holds, "`if (cls.demopaused) return 0;`". Any other command the console forwards
  to the server while a demo plays is dropped, "`if (cls.demoplayback) return; // not really
  connected`" (`Cmd_ForwardToServer`).
- **CLIENT-10.11** `Host_Startdemos_f`, `startdemos <demoname>...`: the words after the command are
  the loop's demos, at most `MAX_DEMOS`, with "`Max %i demos in demoloop`" when there are more, then
  "`%i demo(s) in loop`". Each name is kept to `MAX_DEMONAME` less one bytes (`q_strlcpy
  (cls.demos[i-1], Cmd_Argv(i), sizeof(cls.demos[0]));`). A name past the words given keeps what it
  was. The loop starts only with no server running, "`if (!sv.active && cls.demonum != -1 &&
  !cls.demoplayback)`", and else is stopped, "`cls.demonum = -1;`". The preview host's server always
  runs, so `startdemos`, which `quake.rc` runs at start, lists the demos and starts none: the host
  starts on its map.
- **CLIENT-10.12** `Host_Demos_f`, `demos`: "`if (cls.demonum == -1) cls.demonum = 1;`", so a loop
  that was not running starts at its second demo; the client disconnects; then `CL_NextDemo` plays
  the loop's next demo. `CL_NextDemo` does nothing with no loop running. Where the next name is
  empty, or the number is `MAX_DEMOS`, it goes round to the first, "`if (!cls.demos[cls.demonum][0]
  || cls.demonum == MAX_DEMOS)`". With no first name it prints "`No demos listed with startdemos`"
  and stops the loop. Else it runs `playdemo` of the name and moves on, "`cls.demonum++;`". When a
  demo of a running loop ends it is followed by the next, but not a timedemo: "`if (cls.demonum !=
  -1 && !cls.timedemo) CL_NextDemo ();`" (`Host_EndGame`). A demo that does not open or is invalid
  stops the loop (CLIENT-10.8: "`cls.demonum = -1; // stop demo loop`"), and so does `map`, "stop
  demo loop in case this fails". The preview host keeps the map played before the loop's first demo
  and starts it again when the loop ends.
- **CLIENT-10.13** `Host_Stopdemo_f`, `stopdemo`: "`if (!cls.demoplayback) return;
  CL_StopPlayback (); CL_Disconnect ();`". In the preview host the map played before the
  demo starts again.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `MAX_DEMOS` | 8 | `Quake/client.h`: "`#define MAX_DEMOS 8`" |
| `MAX_DEMONAME` | 16 | `Quake/client.h`: "`#define MAX_DEMONAME 16`" |
| `MAX_MSGLEN` | 64000 | `Quake/quakedef.h`: "`#define MAX_MSGLEN 64000 // max length of a reliable message //ericw -- was 32000`" |
| Signon stage a recording needs | 2 | `Quake/cl_demo.c`, `CL_Record_f`: "`if (cls.signon < 2)`" |
| Signon stage a recording started late writes | 3 | `Quake/cl_demo.c`, `CL_Record_f`: "`MSG_WriteByte (&net_message, 3);`" |
| No forced CD track | -1 | `Quake/cl_demo.c`, `CL_Record_f`: "`track = -1;`" |

### Not covered

The console's completion of demo names (`DemoList_Rebuild`, `Quake/host_cmd.c`) is the
console's (CON), and is not part of this section.

## CLIENT-11 The host's frame

**Source:** `WinQuake/host.c` at `id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d`,
`Host_FilterTime`, `host_framerate`; QuakeSpasm's `Quake/host.c` at
`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, `Host_FilterTime`, `Max_Fps_f`,
`host_maxfps`, `host_timescale`. QuakeWorld's client paces itself (QW-14.9).

### Behaviour

- **CLIENT-11.1** id's `Host_FilterTime`, in GLQuake's look: "`realtime += time;`", then no
  frame "`if (!cls.timedemo && realtime - oldrealtime < 1.0/72.0)`"; else "`host_frametime =
  realtime - oldrealtime; oldrealtime = realtime;`", and "`if (host_framerate.value > 0)
  host_frametime = host_framerate.value;`" or, "`// don't allow really long or short
  frames`", the time held to 0.001 to 0.1. `realtime` and `host_frametime` are doubles, the
  settings floats.
- **CLIENT-11.2** QuakeSpasm's, in its look: "`maxfps = CLAMP (10.f, host_maxfps.value,
  1000.f);`" and no frame "`if (!cls.timedemo && realtime - oldrealtime < 1.0/maxfps)`"; then
  "`//johnfitz -- host_timescale is more intuitive than host_framerate`": "`if
  (host_timescale.value > 0) host_frametime *= host_timescale.value;`", unbounded, "`else if
  (host_framerate.value > 0) host_frametime = host_framerate.value;`", else "`host_frametime =
  CLAMP (0.001, host_frametime, 0.1);`". It registers "`{"host_maxfps", "72",
  CVAR_ARCHIVE}`" and "`{"host_timescale", "0", CVAR_NONE}`"; setting `host_maxfps` above 72
  warns, "`Con_Warning ("host_maxfps above 72 breaks physics.\n");`", once each time it changes
  to such a value.
- **CLIENT-11.3** The frame's time is the server's frame and the client's, a demo's playback
  included; while a demo plays as a `timedemo` every frame runs. Between two such frames the
  preview host's client reads with no time passed, where id's host runs nothing: its client is
  drawn every frame of the window.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `ID_MAXFPS` | 72 | `WinQuake/host.c`, `Host_FilterTime`: "`1.0/72.0`" |
| `FRAMETIME_BOUNDS` | 0.001 to 0.1 | `WinQuake/host.c`, `Host_FilterTime` |
| `MAXFPS_BOUNDS` | 10 to 1000 | `Quake/host.c`, `Host_FilterTime`: "`CLAMP (10.f, host_maxfps.value, 1000.f)`" |
| `MAXFPS_PHYSICS` | 72 | `Quake/host.c`, `Max_Fps_f`: "`if (var->value > 72)`" |

## CLIENT-12 A level that does not load

**Source:** `WinQuake/sv_main.c` at `id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d`,
`SV_SpawnServer`; `WinQuake/host_cmd.c`, `Host_Map_f`; `WinQuake/cl_parse.c`,
`CL_ParseServerInfo`. Implemented by `qs-game` (`load.rs`, `bridge.rs`) and `qs-engine`
(`launch.rs`).

### Behaviour

- **CLIENT-12.1** A level that does not load prints id's line, "`sprintf
  (sv.modelname,"maps/%s.bsp", server);`" then "`Con_Printf ("Couldn't spawn server %s\n",
  sv.modelname);`", on the console, which the bridge carries as a `console/line` event; the
  preview host prints the reason on the next line, since id's line says only which map. So it
  is for `map`, `changelevel` and a level the progs change to alike.
- **CLIENT-12.2** id's `Host_Map_f` has already run "`CL_Disconnect ();`" and
  "`Host_ShutdownServer(false);`" when `SV_SpawnServer` fails, and returns "`if (!sv.active)
  return;`", so the player is left at the console with no level. The preview host has no
  state without a level (ADR-0004), so it stays on the level it was on, and the console keeps
  the keys when the command was typed there.
- **CLIENT-12.3** A file a level needs may be one the search path does not have. It is named with
  the folders and paks the game searched, head first. That is in the place of a hint at the host's
  `-basedir`, which a modder playing from the IDE never sets. A search path that does not open is
  refused in the game filesystem's own words (FS-1, H2-8), never as the name of its error.
- **CLIENT-12.4** A Quake client that reads a level with a model not found stops the host as it
  starts, with `client: Model <name> not found` (`CL_ParseServerInfo`'s "`Con_Printf("Model %s not
  found\n", model_precache[i]);`" and "`return;`"), and Play fails with it. A QuakeWorld client
  reads its level's models frames later, and one it cannot load prints "`The required model file
  '%s' could not be found or downloaded.`" and disconnects (QW-24.3), leaving the host running with
  no player. While the IDE's `initialize` waits for the player's client to sign on (L-171), such a
  model stops the host with the error a Quake client's would. Play fails with it and the place the
  program precaches the model, as for Quake. A client already past its first sign-on, or a host with
  no bridge, stays disconnected, as id's QuakeWorld client does. The host's own: id's QuakeWorld
  client has no IDE waiting on it.
