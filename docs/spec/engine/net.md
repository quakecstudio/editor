# Server messages

Prefix: `NET` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what the server sends a client and when:

- the writers and buffers;
- the connection and signon sequence with the entity baselines;
- each frame's datagram with its time, client data and entity updates;
- the reliable messages.

It is as implemented by `WinQuake/sv_main.c`, `host_cmd.c`, `sv_user.c`, `host.c` and `common.c` in
[id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. Implemented by `qs-sim`, whose messages the preview
host's client reads as [`client.md`](client.md) says (P3-26, #240); the bytes the builtins write are
[`../builtins.md`](../builtins.md) BUILTIN-11 to BUILTIN-13.

The preview host's server and client share one process and the messages never cross a socket
(ADR-0004). They are still built byte for byte as id builds them. So the client knows exactly what
id's client knows, and a recorded message stream from id's engine compares with ours. `sv.time` is a
`double`; every edict field is a `float`.

## NET-1 Writers, buffers and the frame

**Source:** `WinQuake/common.c`, `MSG_WriteChar` to `MSG_WriteAngle`, `SZ_GetSpace`,
`SZ_Write`; `WinQuake/server.h`; `WinQuake/host.c`, `Host_ServerFrame`;
`WinQuake/sv_main.c`, `SV_SendClientMessages`, `SV_SendClientDatagram`,
`SV_UpdateToReliableMessages`, `SV_SendNop`, `SV_CleanupEnts`.

### Behaviour

- **NET-1.1** A message is written as BUILTIN-13.2 says:
  - a char or byte is the low 8 bits of the int;
  - a short the low 16 little-endian;
  - a long all 32;
  - a coord the short `(int) (f * 8)`;
  - an angle the byte `((int) f * 256 / 360) & 255`;
  - a string its bytes and a NUL.

  A float is its four bytes little-endian (`MSG_WriteFloat`) and a null string pointer is one NUL. A
  float field written as a byte, short or char is converted to an int first, truncating.
- **NET-1.2** The server keeps the unreliable datagram `sv.datagram` and the reliable
  datagram `sv.reliable_datagram`, `NET_MAX_DATAGRAM` bytes each, the signon buffer
  `sv.signon`, `NET_SIGNON_SIZE` bytes, and for each client slot its reliable message,
  `NET_MAX_MSGLEN` bytes, which may overflow (BUILTIN-13.3, BUILTIN-13.4). A server frame
  (`Host_ServerFrame`) sets the `frametime` global, clears `sv.datagram`, admits new
  clients, runs each client's move (PHYS-9), runs the physics (PHYS-1) unless the server is
  paused, and then sends the clients' messages (NET-1.6).
- **NET-1.3** **Withdrawn** 2026-11-27: it kept "the preview host['s] one client" when a
  message overflowed; the server has several client slots now (NET-7). Replaced by NET-1.6.
- **NET-1.4** `SV_UpdateToReliableMessages`: for each client slot `i` whose edict's `frags`
  differs from the slot's `old_frags`, every active client's message gets `svc_updatefrags`
  (14), the byte `i` and the frags as a short, and `old_frags` takes the value. Then
  `sv.reliable_datagram` is appended to every active client's message and cleared.
- **NET-1.5** `SV_SendClientDatagram` builds a datagram of `NET_MAX_DATAGRAM` bytes:
  `svc_time` (7) and `sv.time` as a float, the client data (NET-4), the entities (NET-3), and
  then `sv.datagram` only when `cursize + sv.datagram.cursize < maxsize` (otherwise none of
  it: the frame's sounds, particles and broadcast writes are lost). It is sent unreliably; a
  send that fails drops the client.
- **NET-1.6** `SV_SendClientMessages` first updates the reliable messages (NET-1.4), then goes
  through each active client in slot order:
  - A spawned one is sent a datagram (NET-1.5).
  - One not yet spawned is sent its message only when a signon stage asked for it (`sendsignon`).
    Otherwise it is sent a datagram of one `svc_nop` once `NET_NOP_SECONDS` have passed since its
    last message.
  - An overflowed message drops the client and clears `overflowed` (the preview host keeps a local
    client, as dropping the player it is showing would end its game: the message is cleared and the
    flag reset).
  - A message with any bytes is then sent and cleared, and `sendsignon` cleared.

  A bot is sent nothing (NET-7.3). Last, `SV_CleanupEnts` clears `EF_MUZZLEFLASH` (2) from every
  edict's `effects`, so a muzzle flash is sent in one datagram only.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `NET_MAX_DATAGRAM` | 1024 | `quakedef.h`, `MAX_DATAGRAM` |
| `NET_MAX_MSGLEN` | 8000 | `quakedef.h`, `MAX_MSGLEN` |
| `NET_SIGNON_SIZE` | 8192 | `server.h`, `signon_buf[8192]` |
| `NET_NOP_SECONDS` | 5 | `sv_main.c`, `SV_SendClientMessages` |

## NET-2 Connecting and the signon sequence

**Source:** `WinQuake/sv_main.c`, `SV_SpawnServer`, `SV_CreateBaseline`, `SV_ModelIndex`,
`SV_SendServerinfo`, `SV_ConnectClient`; `WinQuake/host_cmd.c`, `Host_PreSpawn_f`,
`Host_Spawn_f`, `Host_Begin_f`; `WinQuake/quakedef.h`, the `STAT_` numbers.

### Behaviour

- **NET-2.1** `SV_CreateBaseline` runs after the settle frames (EDICT-8.9). Every edict from 0 that
  is in use and is either a client slot (1 to `maxclients`) or has a `modelindex` other than 0 gets
  a baseline: its `origin`, `angles`, `frame` and `skin`, with a `colormap` and a `modelindex`:
  - A client's `colormap` is its number and its `modelindex` that of `progs/player.mdl`.
  - Any other's `colormap` is 0 and its `modelindex` that of its `model` text (`SV_ModelIndex`: 0
    for an empty text, and the fatal error `SV_ModelIndex: model <name> not precached` for a text
    not in the model precache list).

  Each is appended to the signon buffer: `svc_spawnbaseline` (22), the number as a short, the
  modelindex, frame, colormap and skin as bytes, then for x, y and z in turn the origin's coordinate
  and the angles' angle.
- **NET-2.2** `SV_SendServerinfo`, when a client connects, appends to its message: The message
  holds:
  - `svc_print` (8) with the text `\x02\nVERSION 1.09 SERVER (<crc> CRC)` (`%4.2f` of `VERSION` and
    the progs CRC as `%i`);
  - `svc_serverinfo` (11) and the long `NET_PROTOCOL_VERSION`;
  - `maxclients` as a byte;
  - the byte `NET_GAME_DEATHMATCH` when `deathmatch` is set and `coop` is not, else `NET_GAME_COOP`;
  - the world's `message` text (id passes it through `sprintf` as a format string, so a `%` in it is
    undefined; the preview host writes the text as it is);
  - each model precache name from entry 1 with its NUL then a 0 byte;
  - each sound precache name from entry 1 the same way;
  - `svc_cdtrack` (32) with the world's `sounds` as a byte twice (the track and the loop track);
  - `svc_setview` (5) with the client's edict number as a short;
  - `svc_signonnum` (25) with 1.

  The slot is marked `sendsignon` and not spawned.
- **NET-2.3** The `prespawn` command appends the signon buffer to the client's message, then
  `svc_signonnum` 2, and marks `sendsignon`.
- **NET-2.4** The `spawn` command brings the client in (PHYS-10.1, unless a game is being loaded),
  then clears its message (`SZ_Clear`, so what `ClientConnect` and `PutClientInServer` wrote to the
  client is dropped) and appends: The message holds, in order:
  - `svc_time` (7) and `sv.time` as a float;
  - for each client slot `i` from 0, `svc_updatename` (13), the byte `i` and the slot's name,
    `svc_updatefrags` (14), `i` and its `old_frags` as a short, and `svc_updatecolors` (17), `i` and
    its colours byte;
  - for each of the `MAX_LIGHTSTYLES` (64) styles, `svc_lightstyle` (12), the index as a byte and
    the style's string (one NUL for a style never set).

  Then comes `svc_updatestat` (3) four times, each a stat byte and a long: `STAT_TOTALSECRETS` with
  the `total_secrets` global, `STAT_TOTALMONSTERS` with `total_monsters`, `STAT_SECRETS` with
  `found_secrets` and `STAT_MONSTERS` with `killed_monsters`, each converted to an int. Then come:
  - `svc_setangle` (10) with the client edict's `angles[0]` and `angles[1]` as angles and a third
    angle of 0;
  - the client data (NET-4);
  - `svc_signonnum` 3, marking `sendsignon`.
- **NET-2.5** The `begin` command marks the client spawned, so from the next frame on it is
  sent datagrams (NET-1.3). The preview host's client is local and answers each signon at
  once, so when the player enters (`World::connect`) the serverinfo, the prespawn, spawn and
  begin messages are written in that order in one reliable message.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `NET_PROTOCOL_VERSION` | 15 | `protocol.h`, `PROTOCOL_VERSION` |
| `NET_VERSION` | `1.09` | `quakedef.h`, `VERSION` |
| `NET_GAME_COOP` | 0 | `protocol.h`, `GAME_COOP` |
| `NET_GAME_DEATHMATCH` | 1 | `protocol.h`, `GAME_DEATHMATCH` |
| `NET_STAT_TOTALSECRETS` | 11 | `quakedef.h`, `STAT_TOTALSECRETS` |
| `NET_STAT_TOTALMONSTERS` | 12 | `quakedef.h`, `STAT_TOTALMONSTERS` |
| `NET_STAT_SECRETS` | 13 | `quakedef.h`, `STAT_SECRETS` |
| `NET_STAT_MONSTERS` | 14 | `quakedef.h`, `STAT_MONSTERS` |

## NET-3 Entity updates

**Source:** `WinQuake/sv_main.c`, `SV_FatPVS`, `SV_AddToFatPVS`, `SV_WriteEntitiesToClient`;
`WinQuake/protocol.h`, the `U_` bits.

### Behaviour

- **NET-3.1** `SV_FatPVS (org)`, with `org` the client's `origin + view_ofs`, is the OR of the PVS
  (BSP-6) of every leaf other than a solid one that the walk reaches. The walk starts at the world's
  root node. With `d` the point's distance from the node's plane, only the front child is visited
  when `d > NET_FAT_PVS_DISTANCE`, only the back child when `d < -8`, and both otherwise. The result
  has `(numleafs + 31) >> 3` bytes, bit `i` for leaf `i + 1`.
- **NET-3.2** `SV_WriteEntitiesToClient` walks every edict from 1 below `num_edicts`. The client's
  own edict is always sent. Any other is skipped in these cases:
  - Its `modelindex` is 0 or its `model` text is empty.
  - None of the leafs it is linked in (WORLD-6, so none for an edict not linked) has its bit in the
    fat PVS.

  Before each update, fewer than `NET_PACKET_SLACK` bytes left in the datagram prints the console
  message `packet overflow` and ends the entities.
- **NET-3.3** The update's bits: The bits are:
  - `U_ORIGIN1 << i` (bits 1 to 3) when `origin[i] - baseline.origin[i]` is below -0.1 or above 0.1;
  - `U_ANGLE1` (8), `U_ANGLE2` (4) and `U_ANGLE3` (9) when the angle differs from the baseline's
    exactly;
  - `U_NOLERP` (5) when `movetype` is `MOVETYPE_STEP`;
  - `U_COLORMAP` (11), `U_SKIN` (12), `U_FRAME` (6), `U_EFFECTS` (13) and `U_MODEL` (10) when the
    field differs from the baseline's int value (compared as floats);
  - `U_LONGENTITY` (14) when the number is 256 or more;
  - `U_MOREBITS` (0) when the bits reach 256.

  Then the message:
  - the byte `bits | U_SIGNAL` (128);
  - the byte `bits >> 8` under `U_MOREBITS`;
  - the number as a short under `U_LONGENTITY` or a byte otherwise;
  - under their bits `modelindex`, `frame`, `colormap`, `skin` and `effects` as bytes;
  - then for x, y and z in turn the origin's coordinate and the angles' angle under their bits.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `NET_FAT_PVS_DISTANCE` | 8 | `sv_main.c`, `SV_AddToFatPVS` |
| `NET_PACKET_SLACK` | 16 | `sv_main.c`, `SV_WriteEntitiesToClient` |
| `NET_ORIGIN_EPSILON` | 0.1 | `sv_main.c`, `SV_WriteEntitiesToClient` |

## NET-4 Client data

**Source:** `WinQuake/sv_main.c`, `SV_WriteClientdataToMessage`; `WinQuake/sv_user.c`,
`SV_SetIdealPitch`; `WinQuake/protocol.h`, the `SU_` bits; `WinQuake/common.c`,
`standard_quake`.

### Behaviour

- **NET-4.1** When the client edict's `dmg_take` or `dmg_save` is not 0: `svc_damage` (19),
  `dmg_save` and `dmg_take` as bytes, and three coordinates of the inflictor's (`dmg_inflictor`
  through `PROG_TO_EDICT`) `origin + 0.5 * (mins + maxs)`; both fields are then 0.
- **NET-4.2** `SV_SetIdealPitch` then runs: nothing while the player is not on the ground
  (`FL_ONGROUND`). Otherwise, with `yaw` the player's `angles[YAW]` in radians, for `i` from 0 to
  `NET_MAX_FORWARD - 1`: `top = origin + (cos yaw, sin yaw) * ((i + 3) * 12)` on x and y and
  `origin.z + view_ofs.z`, and `bottom` is `top` less 160 on z. A point trace is made from `top` to
  `bottom` ignoring monsters (WORLD-7, `MOVE_NOMONSTERS`, passing the player). One that is all solid
  ("looking at a wall") or has fraction 1 ("near a dropoff") leaves `idealpitch` as it is. Else
  `z[i] = top.z + fraction * (bottom.z - top.z)`. Then, with `dir` and `steps` 0, for `j` from 1:
  `step = z[j] - z[j - 1]` as an int; 0 is skipped (`step` within `ON_EPSILON` of 0 as an int); a
  `step` other than `dir` when `dir` is set leaves `idealpitch` ("mixed changes"); else `steps`
  grows and `dir = step`. A `dir` of 0 sets `idealpitch` 0; fewer than 2 steps leave it; otherwise
  `idealpitch = -dir * NET_IDEALPITCH_SCALE`.
- **NET-4.3** While the edict's `fixangle` is set: `svc_setangle` (10) with its three
  `angles` as angles, and `fixangle` becomes 0 (PHYS-10.2).
- **NET-4.4** The bits: The bits are:
  - `SU_VIEWHEIGHT` (0) when `view_ofs[2]` is not `CLIENT_DEFAULT_VIEWHEIGHT`;
  - `SU_IDEALPITCH` (1) when `idealpitch` is not 0;
  - `SU_ITEMS` (9) always;
  - `SU_ONGROUND` (10) when `flags` has `FL_ONGROUND`;
  - `SU_INWATER` (11) when `waterlevel` is 2 or more;
  - `SU_PUNCH1 << i` (2 to 4) when `punchangle[i]` is not 0 and `SU_VELOCITY1 << i` (5 to 7) when
    `velocity[i]` is not 0;
  - `SU_WEAPONFRAME` (12) when `weaponframe` is not 0;
  - `SU_ARMOR` (13) when `armorvalue` is not 0;
  - `SU_WEAPON` (14) always.

  Then `svc_clientdata` (15), the bits as a short, and under their bits: The fields are, in order:
  - under their bits, `view_ofs[2]` as a char, `idealpitch` as a char, and for each axis
    `punchangle[i]` as a char and `velocity[i] / 16` as a char;
  - always the items as a long (NET-4.5);
  - under their bits `weaponframe` and `armorvalue` as bytes and the model precache index of
    `weaponmodel` (`SV_ModelIndex`, NET-2.1) as a byte;
  - always `health` as a short, and `currentammo`, `ammo_shells`, `ammo_nails`, `ammo_rockets` and
    `ammo_cells` as bytes;
  - `weapon`.

  `weapon` is a byte in standard Quake. Under `-rogue` or `-hipnotic` it is the index of the lowest
  set bit of `(int) weapon` as a byte, and nothing when none is set.
- **NET-4.5** The items long is `(int) items | ((int) items2 << 23)` when the progs defines
  the field `items2` (EDICT-3.4), else `(int) items | ((int) serverflags << 28)`.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `NET_MAX_FORWARD` | 6 | `sv_user.c`, `MAX_FORWARD` |
| `NET_IDEALPITCH_SCALE` | 0.8 | `sv_user.c`, `sv_idealpitchscale` default |
| `NET_ON_EPSILON` | 0.1 | `quakedef.h`, `ON_EPSILON` |

## NET-5 The builtins' bytes

**Source:** `WinQuake/pr_cmds.c`, `PF_bprint`, `PF_sprint`, `PF_centerprint`, `PF_stuffcmd`,
`PF_sound`, `PF_ambientsound`, `PF_particle`, `PF_lightstyle`, `PF_makestatic`, `PF_WriteByte`
to `PF_WriteEntity`; `WinQuake/sv_main.c`, `SV_StartSound`, `SV_StartParticle`;
`WinQuake/host.c`, `SV_BroadcastPrintf`.

### Behaviour

- **NET-5.1** The bytes each builtin writes, and to which buffer, are BUILTIN-11.1 to
  BUILTIN-11.4, BUILTIN-12.3 to BUILTIN-12.5, BUILTIN-12.7, BUILTIN-12.8 and BUILTIN-13.1 to
  BUILTIN-13.2. `qs-sim` writes them into the buffers of NET-1.2 beside the mock engine's
  byte counts (DIFF-6.5), and the bytes it holds equal the counts the mock keeps.
- **NET-5.2** The server starts some sounds itself: a splash (PHYS-4.4) and a hard landing (PHYS-5.1). Each goes to
  the clients as one that the program starts with `sound`, on channel 0, at volume 255 and with attenuation 1. A sound
  that is not in the list is not sent, and the console says so.

## NET-6 FitzQuake's 666 and RMQ's 999

**Source:** QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`):
`Quake/protocol.h`; `Quake/common.c`, `MSG_WriteCoord`, `MSG_WriteAngle`, `MSG_WriteAngle16`
and their readers; `Quake/sv_main.c`, `SV_Protocol_f`, `SV_StartSound`, `SV_LocalSound`,
`SV_SendServerinfo`, `SV_WriteEntitiesToClient`, `SV_WriteClientdataToMessage`,
`SV_CreateBaseline`, `SV_SpawnServer`; `Quake/pr_cmds.c`, `PF_ambientsound`, `PF_makestatic`;
`Quake/pr_edict.c`, `ED_Free`, `ED_ParseEdict`, `PR_LoadProgs`. Adopted under
[ADR-0026](../../adr/0026-preview-host-later-engine-improvements.md): the server writes its
messages in FitzQuake's protocol by default, as QuakeSpasm does, with id's 15 one option away.

The protocol is how the server's messages are written, not what the server simulates. Every edict
and global stays as NET-1 to NET-5 and the PHYS statements say, whichever protocol is written. So
`cargo xtask sim-diff` holds `qs-sim` to id's server frame by frame in any of the three (DIFF-16).

### Behaviour

- **NET-6.1** The server speaks one protocol, QuakeSpasm's `sv_protocol`: "`int sv_protocol =
  PROTOCOL_FITZQUAKE;`", 666, by default, or `PROTOCOL_NETQUAKE` 15 or `PROTOCOL_RMQ` 999.
  `SV_SpawnServer` gives 999 the flags "`sv.protocolflags = PRFL_INT32COORD | PRFL_SHORTANGLE;`" and
  the others none. `SV_SendServerinfo` writes the protocol's number in place of NET-2.2's 15, and
  for 999 its flags as a long after it; under 15 it sends the model and sound names "`if
  (sv.protocol != PROTOCOL_NETQUAKE || i < 256)`", so at most the first 255 of each. The preview
  host chooses the protocol with `--protocol` (15, 666 or 999) before the map loads, so its
  baselines (NET-2.1) are written in it. Under 666 and 999 the buffers are QuakeSpasm's sizes,
  "`#define MAX_DATAGRAM 64000`", "`#define MAX_MSGLEN 64000`" and "`#define SIGNON_SIZE 31500`"
  (`Quake/quakedef.h`, `Quake/sv_main.c`), where 15 keeps NET-1.2's. So no message the larger
  encodings make is cut short where id's engine kept it whole. The mock engine's counts (DIFF-6.5)
  still decide which builtin's bytes are written. QuakeSpasm prints "`FITZQUAKE %1.2f SERVER (%i
  CRC)`" where id prints NET-2.2's version line; the host keeps id's line, since it is not
  FitzQuake.
- **NET-6.2** Under 15 a coordinate and an angle are NET-1.1's. Under 666 and 999 they are
  QuakeSpasm's `MSG_WriteCoord (sb, f, flags)`: a float with `PRFL_FLOATCOORD`, "`MSG_WriteLong
  (sb, Q_rint (f * 16))`" with `PRFL_INT32COORD`, `MSG_WriteCoord24`'s "`MSG_WriteShort (sb,
  f); MSG_WriteByte (sb, (int)(f*255)%255);`" with `PRFL_24BITCOORD`, else `MSG_WriteCoord16`'s
  "`MSG_WriteShort (sb, Q_rint(f*8));`"; and `MSG_WriteAngle (sb, f, flags)`: a float with
  `PRFL_FLOATANGLE`, "`MSG_WriteShort (sb, Q_rint(f * 65536.0 / 360.0) & 65535)`" with
  `PRFL_SHORTANGLE`, else "`MSG_WriteByte (sb, Q_rint(f * 256.0 / 360.0) & 255)`". `Q_rint (x)`
  is "`((x) > 0 ? (int)((x) + 0.5) : (int)((x) - 0.5))`"; C's `0.5` is a double, so the sum is
  taken in double whatever `x` is, and the products with `65536.0` and `256.0` are in double. `MSG_WriteAngle16` is a float with `PRFL_FLOATANGLE`, else the short. Every
  buffer of NET-1.2, and each message built from them, writes in the server's protocol, the
  builtins' `WriteCoord` and `WriteAngle` (BUILTIN-13.2) included. A deliberate divergence:
  QuakeSpasm's client sends its move's angles with `MSG_WriteAngle16` under 666 and its
  `SV_ReadClientMove` reads them so; the host's moves arrive as PHYS-9.6 says in every
  protocol, since they are what the simulation reads and ENG-15 holds the simulation to id's.
- **NET-6.3** Under 666 and 999 `SV_WriteEntitiesToClient` changes NET-3.2 and NET-3.3. The updates
  stop when fewer than 40 bytes are left ("For float coords and angles the limit is 40") where 15
  stops at NET-3.2's 16. Once the bits of NET-3.3 are made, the entity's alpha and scale are read
  (NET-6.8). An entity whose alpha is `ENTALPHA_ZERO` with `effects` 0 is not sent ("don't send
  invisible entities unless they have effects"). The bits gain:
  - `U_ALPHA` (1<<16) when the alpha differs from the baseline's;
  - `U_SCALE` (1<<20) when the scale does;
  - `U_FRAME2` (1<<17) with `U_FRAME` and a frame past a byte (`& 0xFF00`);
  - `U_MODEL2` (1<<18) with `U_MODEL` and a model past a byte;
  - then `U_EXTEND1` (1<<15) for "`bits >= 65536`" and `U_EXTEND2` (1<<23) for "`bits >= 16777216`".

  The third and fourth bytes of bits follow the second, under their extend bits, and after the
  angles come the alpha byte, the scale byte, the frame's and the model's high bytes (`>> 8`), each
  under its bit. Under 15 an entity whose model is past a byte is not sent ("don't send model>255
  entities if protocol is 15"), and none of these bits is set. QuakeSpasm masks `effects` with
  `pr_effects_mask` for the rerelease's lights; the host sends `effects` as NET-3.3 does.
- **NET-6.4** Under 666 and 999 `SV_CreateBaseline` keeps a baseline alpha, the edict's (NET-6.8) or
  `ENTALPHA_DEFAULT` for a client slot, and a baseline scale, `ENTSCALE_DEFAULT` or under 999 the
  edict's `scale` field's, and decides "which extra data needs to be sent": `B_LARGEMODEL` (1<<0)
  and `B_LARGEFRAME` (1<<1) for a model or frame past a byte, `B_ALPHA` (1<<2) and `B_SCALE` (1<<3)
  for a value that is not the default. With no bits the baseline is NET-2.1's `svc_spawnbaseline`.
  With any it is `svc_spawnbaseline2` (42):
  - the edict's number as a short;
  - the bits as a byte;
  - the model and the frame, each a short under its large bit and else a byte;
  - the colormap and the skin;
  - the origins and angles as NET-2.1;
  - the alpha and the scale bytes under their bits.

  Under 15 a model or frame past a byte is kept as 0, the alpha and scale as the defaults ("still
  want to send baseline in PROTOCOL_NETQUAKE, so reset these values"), and the baseline is
  NET-2.1's.
- **NET-6.5** `PF_makestatic` under 666 and 999 writes nothing for an edict whose alpha is
  `ENTALPHA_ZERO` ("don't send invisible static entities"). Otherwise it takes NET-6.4's bits,
  `B_SCALE` only under 999. With none it is BUILTIN-12.8's `svc_spawnstatic`. With any it is
  `svc_spawnstatic2` (43) and the bits, the model and frame sized by them, then the alpha and scale
  bytes under their bits. Under 15 a static whose model or frame is past a byte writes nothing
  ("can't display the correct model & frame, so don't show it at all"). The edict is freed either
  way. `PF_ambientsound` with a sound past 255 writes `svc_spawnstaticsound2` (44) with the sound as
  a short under 666 and 999, and nothing under 15.
- **NET-6.6** Under 666 and 999 `SV_WriteClientdataToMessage` adds to NET-4.4's bits: The bits are:
  - `SU_WEAPON2` (1<<16) for a weapon model past a byte;
  - `SU_ARMOR2`, `SU_AMMO2`, `SU_SHELLS2`, `SU_NAILS2`, `SU_ROCKETS2` and `SU_CELLS2` (1<<17 to
    1<<22) for `armorvalue`, `currentammo` and the four ammo counts past a byte;
  - `SU_WEAPONFRAME2` (1<<24) with `SU_WEAPONFRAME` and a frame past a byte;
  - `SU_WEAPONALPHA` (1<<25) when the client's alpha is not the default ("for now, weaponalpha =
    client entity alpha");
  - then `SU_EXTEND1` (1<<15) and `SU_EXTEND2` (1<<23) as NET-6.3's.

  The third and fourth bytes of bits follow the short; after the weapon come the high bytes in that
  order and the alpha byte, each under its bit.
- **NET-6.7** `SV_StartSound` under 666 and 999 sets `SND_LARGEENTITY` (1<<3) for an entity of 8192
  or more and `SND_LARGESOUND` (1<<4) for a sound past 255 or a channel of 8 or more. Under 15 it
  writes nothing for either ("don't send any info protocol can't support"). With `SND_LARGEENTITY`
  the entity is a short and the channel a byte, where BUILTIN-12.3 packs them in one short. With
  `SND_LARGESOUND` the sound is a short. `SV_LocalSound` (RRE-2.1) sends a sound past 255 as
  `SND_LARGESOUND` and a short under 666 and 999.
- **NET-6.8** An edict's alpha is QuakeSpasm's `ent->alpha`, a byte beside its fields:
  `ENTALPHA_ENCODE(a)`, "`(((a)==0)?ENTALPHA_DEFAULT:Q_rint(CLAMP(1.0f,(a)*254.0f+1,255.0f)))`",
  `ENTALPHA_DEFAULT` 0 and `ENTALPHA_ZERO` 1. It is set and kept so:
  - `ED_ParseEdict` sets it from an `alpha` key, "hack to support .alpha even when progs.dat doesn't
    know about it", with `Q_atof`.
  - When the progs has an `alpha` field (`pr_alpha_supported`), `SV_WriteEntitiesToClient` sets it
    from the field each time it reaches the edict.
  - `ED_Free` resets it ("reset alpha for next entity").
  - `ED_Write` saves it when the progs has no `alpha` field, "`fprintf (f, "\"alpha\" \"%f\"\n",
    ENTALPHA_TOSAVE(ed->alpha))`". `ENTALPHA_TOSAVE` is 0 for the default, -1 for `ENTALPHA_ZERO`
    and `(a - 1) / 254` else. The load reads it back by the same key.

  The scale is `ENTSCALE_ENCODE` of the progs' `scale` field, "`((a) ? ((a) * ENTSCALE_DEFAULT) :
  ENTSCALE_DEFAULT)`" with `ENTSCALE_DEFAULT` 16, kept in an `unsigned char`. The host keeps the low
  byte of the product converted to an int, as x86 does, which C leaves undefined past 255. It is
  `ENTSCALE_DEFAULT` when the progs has no `scale` field. The host's `Q_atof` is id's
  (BUILTIN-11.7), which skips no leading space where QuakeSpasm's does.
- **NET-6.9** QuakeSpasm's "Fix viewmodel interpolation with >10Hz animations" (`Quakespasm.txt`;
  commit `e132da234ba8e9a77e1dcb7f518ace39bec6521d`): `SV_RunThink` keeps "`ent->oldthinktime =
  thinktime; ent->oldframe = ent->v.frame;`", the think's time after "don't let things stay
  in the past", and `SV_Physics`, after each entity's physics, sets `sendinterval` when "`!ent->free
  && ent->v.nextthink > sv.time && (ent->v.movetype == MOVETYPE_STEP || ent->v.movetype ==
  MOVETYPE_WALK || ent->v.frame != ent->oldframe)`" and `j = Q_rint((ent->v.nextthink -
  ent->oldthinktime)*255)` is from 0 to 255 and neither 25 nor 26 ("25 and 26 are close enough
  to 0.1 to not send"), `sv.time` the frame's start. Under 666 and 999 an entity with
  `sendinterval` has `U_LERPFINISH` (1<<19) in its update, and its byte, after the model's high
  byte, is "`(byte)(Q_rint((ent->v.nextthink-sv.time)*255))`", `sv.time` then the frame's end.
  Under 15 the bit is never sent. None of it changes an edict (the marks are kept beside the
  fields), so the simulation is NET-1 to NET-5's.
- **NET-6.10** **Withdrawn** 2026-11-20: it made `sv_protocol` a setting and ran `quake.rc`
  after the first map; `sv_protocol` is now QuakeSpasm's command, and `quake.rc` runs before
  the first map (INPUT-3.7). Replaced by NET-6.11.
- **NET-6.11** The protocol a map is written in is QuakeSpasm's `sv_protocol` as the map loads, as
  `SV_SpawnServer` takes "`sv.protocol = sv_protocol;`". It is a value of the host's, kept from one
  level to the next. The launch option `--protocol` sets it when the host starts, as `SV_Init` reads
  "`sv_protocol = atoi (com_argv[i + 1]);`" for `-protocol`. The console's `sv_protocol` command
  sets it after, as `SV_Protocol_f` (`Quake/sv_main.c`):
  - With no argument it prints "`\"sv_protocol\" is \"%i\"`".
  - With one, it is the argument's `atoi` when that is 15, 666 or 999, printing "`changes will not
    take effect until the next level load.`" while a map is running (`if (sv.active)`). Else it
    prints "`sv_protocol must be %i or %i or %i`" with 15, 666 and 999, the value kept.
  - With more, it prints "`usage: sv_protocol <protocol>`".

  So a configuration's `sv_protocol`, run before the first map (INPUT-3.7), takes the first map, and
  a change at the console the next. It is not a setting: `cvarlist` and the progs' `cvar` do not see
  it, as they do not in QuakeSpasm.
- **NET-6.12** A Quake server has room for what its protocol's engine has. Under 666 and 999 it
  takes QuakeSpasm's counts in place of EDICT-1.4's and LIMIT-6.2's (`Quake/quakedef.h`):
  "`#define MAX_MODELS 4096 // johnfitz -- was 256`" and "`#define MAX_SOUNDS 2048 // johnfitz
  -- was 256`" entries of the precache lists, and "`sv.max_edicts = CLAMP
  (MIN_EDICTS,(int)max_edicts.value,MAX_EDICTS);`" edicts (`Quake/sv_main.c`,
  `SV_SpawnServer`), with "`#define MIN_EDICTS 256`", "`#define MAX_EDICTS 32000`" and the
  setting "`max_edicts = {"max_edicts", "8192", CVAR_NONE}`" (`Quake/host.c`) as the map loads,
  after the startup text and the launch settings. Setting it to another value at the console
  while a map runs prints `Max_Edicts_f`'s "`Changes to max_edicts will not take effect until
  the next time a map is loaded.\n`". The array is never smaller than id's 600 (EDICT-1.10),
  where QuakeSpasm's goes down to 256. Under 15 the counts stay id's, the engine the protocol
  is id's own for; QuakeSpasm keeps its own there too. A QuakeWorld or Hexen II server's are
  its game's (QW-2.1, H2-4.8) whatever the setting. A server whose builtins are vkQuake's keeps
  vkQuake's precache lists (BUILTIN-18.3).

## NET-7 Several clients

**Source:** id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: `WinQuake/host.c`,
`Host_FindMaxClients`, `SV_ClientPrintf`, `SV_BroadcastPrintf`, `SV_DropClient`,
`Host_ServerFrame`; `WinQuake/net_main.c`, `MaxPlayers_f`; `WinQuake/sv_main.c`,
`SV_ConnectClient`, `SV_CheckForNewClients`, `SV_SaveSpawnparms`; `WinQuake/sv_user.c`,
`SV_RunClients`, `SV_ReadClientMove`; `WinQuake/host_cmd.c`, `Host_Name_f`, `Host_Say`,
`Host_Tell_f`, `Host_Status_f`, `Host_Ping_f`, `Host_Kick_f`, `Host_Savegame_f`;
`WinQuake/server.h`, `client_t`. Novum/vkQuake@27789d7333a46674474d871137bb71e056719628:
`Quake/pr_ext.c`, `PF_spawnclient`, `PF_dropclient`, `PF_clienttype`; `Quake/sv_user.c`,
`SV_RunClients`; `Quake/sv_main.c`, `SV_SendClientDatagram`.

The server has a slot for each client, `svs.clients`, and the preview host plays coop and
deathmatch with its players on one machine and with bots (ADR-0031).

### Behaviour

- **NET-7.1** The server has `svs.maxclients` slots, 1 to `MAX_SCOREBOARD` (16). The host
  chooses them before the map loads, as `Host_FindMaxClients` starts at 1 and clamps a
  `-listen` count to 16. The console's `maxplayers`, `MaxPlayers_f`, prints "`\"maxplayers\" is
  \"%u\"`" with no argument; with one it prints "`maxplayers can not be changed while a server is
  running.`" while a map runs (`if (sv.active)`), which a world always is. `MaxPlayers_f` and
  `Host_FindMaxClients` also set `deathmatch` to 1 for more than one slot and to 0 for one;
  the host sets the settings it loads the map with.
- **NET-7.2** Slot `i`, from 0, is client edict `i + 1`, and `sv.num_edicts` starts at
  `svs.maxclients + 1` ("leave slots at start for clients only"). The messages name a client by
  its slot, the byte `host_client - svs.clients`.
- **NET-7.3** A local client is joined to its slot through the in-process loopback connection, whose
  address is `LOCAL`. A bot `spawnclient` made has no connection (vkQuake's `netconnection` is
  `NULL`). It is sent no datagram ("botclient, shouldn't be sent anything.") and it reads no move.
  As it thinks its view angles are its edict's `v_angle` ("`if (!host_client->netconnection)`" in
  `SV_RunClients`), the rest of its move 0. vkQuake keeps a bot's reliable message, which nothing
  sends, until it overflows and drops the bot; the preview host drops the message as it would be
  sent instead, so a bot stays in a long game.
- **NET-7.4** `SV_CheckForNewClients` gives a new connection the first slot not active; with
  every slot active id stops the server ("Host_CheckForNewClients: no free clients"), and the
  world refuses the client instead, as stopping would end the host's game. `SV_ConnectClient`
  clears the slot (`memset`), marks it active and not spawned, writes the serverinfo (NET-2.2)
  and sets its spawn parms: a saved game's (`sv.loadgame`), what it carries from the last level
  (NET-7.8), else `SetNewParms`'. What the slot's connection already brought, its string
  commands not yet read, stays to be read. Before `spawn` the first local client sends the
  host's `_cl_name` and `_cl_color` (PHYS-10.8); another keeps `SV_ConnectClient`'s name,
  `unconnected`, until it sends its own. A slot never connected has an empty name, as
  `svs.clients` starts zeroed.
- **NET-7.5** The `spawn` message (NET-2.4) gives every slot's name, `old_frags` and colours,
  in slot order, each slot's own, and `colormap` is the client's edict number
  ("`ent->v.colormap = NUM_FOR_EDICT(ent);`").
- **NET-7.6** `SV_ClientPrintf` writes `svc_print` (8) and the text to one client's message;
  `SV_BroadcastPrintf`, which `bprint` and `pause` use, to every active, spawned one. A client's
  `say` and `say_team` (`Host_Say`) print "`\x01<name>: `" and `Cmd_Args`, then a line feed. A
  leading `"` and the last byte are dropped when it starts with one. It is cut so the whole fits
  `text[64]` with its line feed and terminator. It goes to every active, spawned client, `say_team`
  with `teamplay` set only to those whose `team` is the sender's. `tell <name> <text>`
  (`Host_Tell_f`) prints "`<name>: `" and the text, cut the same way, to the first active, spawned
  client whose name `Q_strcasecmp` matches. `Host_Name_f` reports "`<old> renamed to <new>`" on the
  host's console when the client had a name, not `unconnected`, and it changes. `status`
  (`Host_Status_f`) prints to the client it is from, and from the console to the console:
  - `host:    <hostname>`, `version: 1.09`, `map:     <map>`, `players: <n> active (<max> max)` and
    an empty line;
  - for each active slot "`#%-2u %-16.16s  %3i  %2i:%02i:%02i`" of its number from 1, name, frags
    and time connected, then `   <address>`:

  `LOCAL` for a local client and `BOT` for a bot. The time is always `0:00:00`, as the preview host
  keeps no wall clock. `ping` (`Host_Ping_f`) prints "`Client ping times:`", then for each active
  client "`%4i %s`" of the mean of its 16 ping times in milliseconds, truncated, and its name.
  `SV_ReadClientMove` keeps each move's "`sv.time - MSG_ReadFloat ()`", the time the loopback client
  read in the last datagram sent to it. A bot's ping times stay 0. `kick` (`Host_Kick_f`) works so:
  - From a client it is refused in deathmatch (`pr_global_struct->deathmatch &&
    !host_client->privileged`, and no client is privileged).
  - It finds the client by "`# <n>`", `Q_atof (n) - 1` truncated, or by a name `Q_strcasecmp`
    matches, an active one.
  - A client cannot kick itself ("can't kick yourself!"). The console, which names `_cl_name` and no
    slot of its own, can kick any.
  - The kicked client is told "`Kicked by <who>`", or with more than two words "`Kicked by <who>:
    <reason>`". The reason is what follows the name, or the number past the `#` and its spaces, with
    its leading spaces dropped.
  - Then it is dropped (NET-7.9).
- **NET-7.7** `SV_RunClients` runs each active client in slot order: its string commands, then,
  once spawned, its move and `SV_ClientThink` "`if (!sv.paused && (svs.maxclients > 1 ||
  key_dest == key_game) )`", `sv.paused` read as each client thinks, so a `pause` a client sends
  stops the clients after it. A client not yet spawned has its move cleared ("clear client
  movement until a new packet is received"). With more than one slot the game never pauses for
  the console or a menu. The physics then runs unless `sv.paused`, under the same rule.
- **NET-7.8** `SV_SaveSpawnparms` runs `SetChangeParms` with `self` each active client's edict and
  keeps its `parm1` to `parm16`; a slot not active keeps nothing, and connects anew on the next
  level with `SetNewParms`. A client of the next level takes its slot's parms. vkQuake carries a bot
  `spawnclient` made to the next map. There, with no connection to send its signon, it never spawns
  again. The preview host carries no bot, and makes its bots again on each level.
- **NET-7.9** `SV_DropClient (false)`: The steps are:
  - `svc_disconnect` (2) is sent with what the client's message holds.
  - With the client spawned, `ClientDisconnect` runs with `self` its edict, `self` put back after.
  - The slot is not active, its name is empty and `old_frags` is -999999. Its edict is left in the
    world ("the body stays around").
  - Every active client's message gets `svc_updatename` with the slot and an empty name,
    `svc_updatefrags` with 0 and `svc_updatecolors` with 0.

  A local client leaving and `kick` drop a client so.
- **NET-7.10** `Host_Savegame_f` refuses a server with more than one slot, "`Can't save
  multiplayer games.`" (`if (svs.maxclients != 1)`), after "Not playing a local game.", and
  with any active client's health 0 or less, "Can't savegame with a dead player".
- **NET-7.11** `setspawnparms(e)` (BUILTIN-8.7) copies client `e`'s 16 spawn parms, those its
  slot connected with or `SetChangeParms` last kept, to `parm1` to `parm16`.
- **NET-7.12** In id's engine each local client is its own host with its own console, whose `Cbuf`
  and `Cmd_ForwardToServer` are that client's. The preview host's other local players each have a
  console of their own in the same way (ADR-0031):
  - The lines a player's keys run go to its buffer and run there.
  - What a `wait` leaves runs on it in the next frame.
  - A command it forwards goes to that player's slot ("`Can't \"<name>\", not connected`" when the
    slot is not active).
  - The client's commands it meets, its buttons and impulses among them, are that player's.

  Its `name` and `color` go to its slot as typed, and leave the host's `_cl_name` and `_cl_color`,
  the first player's, as they are. A setting or an alias its console sets is its own too, as each of
  id's hosts has its own `cvar_vars` and `cmd_alias`. Its moves and its view read it, and the host's
  stays as it is. One its console never set is the host's. Both stay over a level change. A player
  leaving takes its console with it. Every other line, typed or from the progs, the bridge or the
  menus, is the first client's. This is the preview host's own rule; id's source has no second local
  client.
- **NET-7.13** The preview host has 1 to 4 local players. The first enters as a map loads. Each
  other one joins after it, in the first free slot on the first map. On each later level it joins in
  the slot it had, before the bots come back to theirs, so each takes the parms its own slot carried
  (NET-7.8). Each sends its name, `player<n>`, as it joins. A level whose load a spawn function
  holds (WORLD-9.7) brings them in once it is loaded to its end.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `MAX_SCOREBOARD` | 16 | `quakedef.h` |
| `NUM_PING_TIMES` | 16 | `server.h` |
| `svc_disconnect` | 2 | `protocol.h` |
