# What FTE's server and client tell each other

Prefix: `FTENET` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

FTE's client and server agree on extensions to the protocols of Quake and QuakeWorld. The preview
host uses the ones that FTE uses when it plays its own game: this file describes them. They are
ported from `fte-team/fteqw` at the commit in [`docs/porting.md`](../porting.md#upstreams), and
implemented by `crates/qs-sim` and `crates/qs-client`. No other engine reads these messages from the
preview host, so where FTE has several forms for the same thing, only one is here.

## FTENET-6 The players on this computer

**Source:** `server/sv_send.c`, `SV_UpdateToReliableMessages`; `SV_SendClientDatagram`;
`server/sv_nchan.c`, `ClientReliableCheckBlock`; `common/net_chan.c`, `Netchan_Setup`,
`Netchan_CanPacket`, `Netchan_GetMaxUnreliable`; `client/cl_main.c`, `CL_SendConnectPacket`.

- **FTENET-6.1** Under FTE, a player of a QuakeWorld program on this computer has a link that holds
  back no packet, whatever the client's `rate`. A packet and a reliable message each have room for
  8182 bytes. That is `MAX_UDP_PACKET` without the packet's header and the number of its part. Up to
  16 more reliable messages wait for room. When the messages since the last packet do not fit beside
  the entities that the client sees, the entities go out without them.
  A demo of these packets plays too. Each may have up to 65536 bytes, which is `MAX_OVERALLMSGLEN`.
- **FTENET-6.2** After each frame, the server looks at what the program has changed of its players:
  - Another `clientcolors` becomes the player's `topcolor` and `bottomcolor`.
  - Another `netname` becomes the player's `name`, and the field gets the name that the server took.
  - Another `clientcamera` moves the player's eyes to that entity.

  Every client is told of the colours and the names.
- **FTENET-6.3** After each frame, the server also writes the field `ping` of each player, in milliseconds, and the field
  `ping_packetloss`, in hundredths. A program without one of the fields has nothing written.

## FTENET-7 What a client reads of the other messages

**Source:** `client/cl_parse.c`, `CLQW_ParseServerMessage`, `CL_ParsePrecache`; `client/cl_tent.c`,
`CL_ParseTEnt`, `CL_ParseTEnt_Sized`, `CLNQ_ParseParticleEffect`, `CL_ParseEffect`,
`CL_ParseTrailParticles`, `CL_ParsePointParticles`; `client/cl_screen.c`, `SCR_ShowPic_Create`.

The builtins that send these messages are in [`fte-builtins.md`](fte-builtins.md), FTEBI-27 to
FTEBI-30.

- **FTENET-7.1** A temporary entity is shown as particles, sounds, lights and sprites. One of an
  unknown kind ends the game with `CL_ParseTEnt: bad type - N`.
- **FTENET-7.2** Quake and QuakeWorld number some temporary entities differently. The two forms
  agree on every other number.

  | Kind | Quake | QuakeWorld |
  | --- | --- | --- |
  | One gunshot | 2 | 21 |
  | Gunshots with a count | 21 | 2 |
  | An explosion without its sprite | 3 | 20 |
  | An explosion with its sprite | 20 | 3 |
  | An explosion of given colours | 12 | 19 |
  | A grappling hook's beam | 13 | 18 |
  | A rail's trail | 15 | 17 |

- **FTENET-7.3** An explosion's light is as large as `r_explosionlight` says, and 0 is no light. It
  has the colours of `r_explosionlight_colour` and `r_explosionlight_fade`. `cl_expsprite` 0 takes
  the sprite away.
- **FTENET-7.4** `svcfte_temp_entity_sized` (91) has its length before the temporary entity. The
  highest bit of the length says that the entity is in Quake's form. More temporary entities may
  follow within the length. Bytes after them are skipped, and the console is told.
- **FTENET-7.7** An effect that the program shows by its number is the one of that name.
  `pointparticles` has fewer particles from `cl_part_density_fade_start` units on. One particle is
  lost for each further `cl_part_density_fade` units, and none when that is 0. FTE loses none when
  several play on one screen either, because its players share their particles. Each of ours has
  particles of its own, so the setting always counts.
- **FTENET-7.8** `svcfte_precache` (77) gives a model, a sound or an effect its number in the middle
  of a game. A number that is out of range is told to the console and does nothing.
- **FTENET-7.9** The other messages are read as the server writes them. FTE's client has two mistakes
  with pictures that ours does not:
  - It reads the zone of `movepic` before the slot, and its server writes the slot first. So no
    picture ever moves in FTE.
  - It takes the screen's height for its width in the zones 8 and 28, which count from the right.

## FTENET-8 The effects that a server's program makes

**Source:** `client/cl_tent.c`, `CL_ParseCustomTEnt`, `CL_SpawnCustomTEnt`, `CL_RunPCustomTEnts`.

`RegisterTempEnt` and `CustomTempEnt` (FTEBI-28) send these.

- **FTENET-8.1** A message about effect 255 says how another effect looks: its name, its mark, and
  its light. Each showing then has the parts that its style names, in this order: the place, the end
  of a beam, the count, and the speed or the direction. The light loses the size of the mark in the
  time that it lasts, as in FTE.
- **FTENET-8.2** A beam is a trail between its places. With a speed or a direction it is as many
  single bursts as its count, each somewhere in the box between the places.
- **FTENET-8.3** An effect that stays is shown again up to 60 times in a second, until it is taken
  away for the same entity. FTE compares the entity with the bit that says so, so nothing is ever
  taken away there. Ours takes it away.

## FTENET-11 How a client shows effects

**Source:** `client/p_classic.c`, `PClassic_FindParticleType`, `PClassic_RunParticleEffectState`,
`Classic_ParticleTrail`, `Classic_RunParticleEffect`; `client/cl_tent.c`, `CL_AddBeam`,
`CL_UpdateBeams`, `CL_UpdateExplosions`; `client/cl_ents.c`, `CL_DecayLights`.

An effect has a name, such as `te_explosion`. These are the ones that FTE's classic particles have.

- **FTENET-11.1** An effect may have several names, and the first that there is one of is shown.
  With none, the plain particles of id's client are shown, when the message has a colour and a count
  for them. Capital and small letters are the same. The names are:
  - `te_explosion`, `te_tarexplosion`, `te_lavasplash`, `te_teleport` and `ef_brightfield`, as in
    Quake.
  - `te_explosion2_<first>_<count>`, with a colour and how many follow it, each no more than 255.
  - `te_qwgunshot`, `te_qwblood` and `te_lightningblood`, with 20, 20 and 50 particles for each that
    is asked for.
  - `te_muzzleflash`, which is a light and no particles.
  - `tr_rocket`, `tr_altrocket`, `tr_slightblood`, `tr_grenade`, `tr_blood`, `tr_wizspike`,
    `tr_knightspike` and `tr_vorespike`, which are trails only.
- **FTENET-11.2** A trail has a particle every 3 units. `tr_altrocket` has one every 1.5 units and
  `tr_slightblood` one every 6. What is left of the way is added to the next trail of the same
  entity. An effect that is no trail is shown at the trail's end.
- **FTENET-11.3** A beam is a row of models, 30 units from each to the next, and lasts for 0.2
  seconds. A new beam of an entity takes the place of its last one. A beam of the client's own
  player starts where the player is.
- **FTENET-11.4** A light may lose some of each colour in every second, down to none.
- **FTENET-11.5** A model that an effect shows runs through its frames once. A sprite then shrinks
  to nothing in the time of one frame. Any other model fades out all the while.
- **FTENET-11.6** Rain, snow, boxes of particles and marks on walls show nothing with the classic
  particles and FTE's first settings.
