# What FTE's server and client tell each other

Prefix: `FTENET` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

FTE's client and server agree on extensions to the protocols of Quake and QuakeWorld. The preview
host uses the ones that FTE uses when it plays its own game: this file describes them. They are
ported from `fte-team/fteqw` at the commit in [`docs/porting.md`](../porting.md#upstreams), and
implemented by `crates/qs-sim` and `crates/qs-client`. No other engine reads these messages from
the preview host, so where FTE has several forms for the same thing, only one is here.

## FTENET-1 The entities

**Source:** `server/sv_ents.c`, `SVFTE_EmitPacketEntities`, `SVFTE_DeltaCalcBits`,
`SVFTE_WriteUpdate`, `SV_EmitDeltaEntIndex`; `client/cl_ents.c`, `CLFTE_ParseEntities`,
`CLFTE_ReadDelta`; `common/common.c`, `MSG_WriteSize16`.

FTE calls this `PEXT2_REPLACEMENTDELTAS`. It takes the place of the entities, the players and the
baselines of both protocols.

- **FTENET-1.1** A message about the entities is `svcfte_updateentities` (86), the server's time as a float, each
  entity that has changed by rising numbers, and the number 0. A client knows an entity that is not in the
  message as it knew it before. The first message starts with the world being gone, which has the
  client forget every entity.
- **FTENET-1.2** An entity's number is followed by one to four bytes that say which parts follow, then by the parts.
  - A new entity has every part that is not as in an entity of which nothing is known.
  - One that the client knows has the parts that have changed.
  - A player that moved in the last message has its place too. It also has its angles, unless it is the client's own.
- **FTENET-1.3** An entity that the client is not to see any more is told to be gone, unless its `pvsflags` have the flag
  128. With the flag the client keeps it as it was.
- **FTENET-1.4** An entity's number has two bytes. The highest bit says that the entity is gone. From number 16384 up the next bit is set,
  and a third byte has the highest bits.
- **FTENET-1.5** The size of a solid is one byte for no solid, for the size of its model, and for the two boxes of id's maps.
  Other sizes take three bytes when that loses nothing, else five. FTE also uses three bytes for a box whose top is over
  472 units up, and loses the top.
- **FTENET-1.6** The client's own player and the one that it follows are sent with more:
  - One that the client follows has the way that it looks. A client takes any other player to look the way that its model
    leans, times -3 for the pitch.
  - The client's own player has its velocity whenever it is not 0.
- **FTENET-1.7** A message that ends too early ends the game with `msg_badread in packetentities`, one with an unknown part with
  `ent update bit 0x40000000`, one with an unknown size with `Solid+Size encoding not known`, and one with unknown bones with
  `unsupported entity delta info`.
- **FTENET-1.8** No message is lost between the preview host's own server and client. So a message has everything that has
  changed. FTE's limit on the size of a message, its repeats after a lost one and its
  baselines are not here.

## FTENET-2 Which entities a client is told of

**Source:** `server/sv_ents.c`, `SV_WriteEntitiesToClient`, `SV_Snapshot_SetupPVS`, `SV_Snapshot_BuildQ1`, `Cull_Traceline`,
`SV_GibFilterInit`, `SV_GibFilter`.

- **FTENET-2.1** For each message, the server goes through all the entities that are in use, and tells the client of those that pass
  every check of this section. Free entities and the world are never told.
- **FTENET-2.2** A client sees what any of its eyes sees. With `sv_nopvs` other than 0, it sees everything. Its eyes are:
  - its own player, or the entity that `setview` or `clientcamera` gave it, at `view_ofs` over that entity's origin;
  - the player that it follows, at the client's own `view_ofs` over it;
  - the entity in its `view2`, at that entity's origin;
  - the camera of the sky room, when the map has one.

  An entity that one of the eyes belongs to is always told.
- **FTENET-2.3** The program hides an entity from a client in these ways:
  - `customizeentityforclient` returns 0. It runs for each entity that has it and for each client, with the entity in `self` and the
    player in `other`, before the other checks.
  - `nodrawtoclient` is the client's player.
  - `drawonlytoclient` is another entity than the client's player.
  - The player's `dimension_see` has no bit of the entity's `dimension_seen` or `dimension_ghost`.
  - `viewmodelforclient` is another player. An entity with the client's own player there is always near enough.
- **FTENET-2.4** In Quake and Hexen II, a muzzle flash in `effects` is taken away when the server has seen it, and all the clients
  of that frame are told of it. QuakeWorld's programs send their flashes as messages.
- **FTENET-2.5** The engine does not tell of an entity with no model, unless its `pflags` has the bit 128, for a light, or its
  `skin` is below 0, for a volume. An entity that has a `SendEntity` is told without a model too, to a client whose program is running.
- **FTENET-2.6** An entity has to be in a leaf of the map that the client sees, with these exceptions:
  - One whose `effects` has the bit 8192 is told always.
  - The lowest two bits of `pvsflags` say more. With 2, it is enough that the client's player could hear it, and with 3, it is
    told always.
  - For one that is held by another through `tag_entity`, the leaf of the one that holds it counts. One that the client's own
    player holds is told always.
- **FTENET-2.7** With `sv_cullentities_trace`, or `sv_cullplayers_trace` for players, the server leaves out what is behind a wall. It
  does so for entities that have the usual `pvsflags`, no light and no brush model. `sv_cullentities_trace` tries random places
  in the entity's box: 8 for a player, which then counts as seen for 0.2 seconds, and 2 for others, for 1 second. Otherwise the
  origin and the corners of the box are tried.
- **FTENET-2.8** A client whose user info has `nogib` other than 0 is not told of gibs. `gibfiltr.cfg` lists them: a first frame, a last
  frame, which is -1 for all, and a model. Without that file, they are `progs/gib1.mdl` to `progs/gib3.mdl` and `progs/h_player.mdl`.

## FTENET-3 What a client is told of an entity

**Source:** `server/sv_ents.c`, `SV_Snapshot_BuildStateQ1`; `server/pr_cmds.c`, `PF_makestatic`; `common/mathlib.c`, `Bones_To_PosQuat4`.

- **FTENET-3.1** Most parts are the field of the same name. Some fields are sent as small whole numbers:

  | Field | What 1 is sent as | Kept inside |
  | --- | --- | --- |
  | `scale` | 16 | 1 to 255 |
  | `alpha` | 254 | 1 to 254 |
  | `colormod` | 32 | 0 to 255 |
  | `glowmod` | 32 | none |
  | `abslight` | 255 | none |
  | `glow_size` | 1/4 | none |
  | `color` | 1024 | none |

  A `scale` of 0 is 1, an `alpha` of 0 says nothing of the opacity, and a `colormod` or `glowmod` of 0 in every part is 1 in each.
  `abslight` is sent only when the low three bits of `drawflags` are 6 or 7 (`SVFTE_WriteUpdate`).
- **FTENET-3.2** A player that moves is sent with its velocity in eighths of a unit and the way that its player looks. When it has moved by commands,
  it is sent with its `movetype` too, whether it stands on the ground, and whether it holds the jump key. Other players than the client's own also
  have what their last command asked for, and its age.
- **FTENET-3.3** The solid size is what a client predicts its moves with. An entity that the client's player owns is not solid to it.
  One with `SOLID_BSP` has the size of its model. So has a volume, whose `skin` is below 0, when it has a model or is not solid. One with `SOLID_BBOX`
  or `SOLID_SLIDEBOX`, and any other volume, has its own box. The rest are not solid.
- **FTENET-3.4** `modelflags` are the highest 8 bits of the effects that are sent. A program of the re-release has other lights in `effects`:
  16 becomes blue, 32 becomes red, and 64 is left out.
- **FTENET-3.5** A program without the field `drawflags` has 96 sent for it in Quake and QuakeWorld, which has a scaled model grow from its
  origin. In Hexen II it is 0.
- **FTENET-3.6** A player that sees an entity through `dimension_ghost` alone sees a ghost of it. Its opacity is
  `dimension_ghost_alpha` of what it is, or half when that is 0.
- **FTENET-3.7** In Hexen II, these change what is sent:
  - An entity whose `flags` has the bit 2097152 has the model for the player's class. The fifth letter from the end of the name is the class.
  - One whose `effects` has the bit 128 has no model and no effects.
  - A player's `effects` bits 16 and 32 are not sent, and 16 takes its model away.
  - A dim light becomes red for one with the pentagram, and blue for one with the quad damage.
- **FTENET-3.8** `makestatic` tells all the clients of an entity once, through a message that they are sure to get, and frees it. The message is
  number 21. In Hexen II, whose number 21 is rain, ours is number 66, which FTE has for baselines that ours does not send. A client that comes
  in later is told of all of them.
- **FTENET-3.9** `gravitydir` is sent as a pitch and a yaw, in 256ths of a turn. One that points straight down is sent as 0 and 0.

## FTENET-4 The entities of a client's own program

**Source:** `server/sv_ents.c`, `SV_EmitCSQCUpdate`, `SV_ProcessSendFlags`, `SV_CleanupEnts`; `server/sv_user.c`, `SV_EnableClientsCSQC`,
`SV_DisableClientsCSQC`; `server/pr_cmds.c`, `PF_setsendneeded`.

- **FTENET-4.1** An entity with a function in `SendEntity` is told by the program itself, to each client whose own program is running.
  Clients without one are told of it by the engine. A client says that its program runs with the command `enablecsqc`, and that it does not
  with `disablecsqc`. After `enablecsqc` it is told of every entity again.
- **FTENET-4.2** Such an entity is told when it is new to the client, and later when it has flags. At the start of the messages of a frame,
  `SendFlags` is added to the flags of each client that listens, and at the end it is 0 again. When the program has changed `Version`, `SendFlags` becomes -1, which is all the flags.
- **FTENET-4.3** The message is number 76. It has each entity's number and what `SendEntity` wrote, an entity that is gone with the
  highest bit of its number, and 0 at the end. An entity is gone when the client does not see it any more, unless its `pvsflags` has the bit 128. With
  `sv_csqcdebug`, the message is number 92, and the length of each entity's part comes before it. An entity that wrote nothing is then warned of.
- **FTENET-4.4** `SendEntity` is called with the entity in `self`, the player as its first parameter, and the flags as a vector, 24 in each part. What it
  writes to `MSG_ENTITY` is for this client. When it returns 0, the client does not get the entity, and loses it if it has it.
- **FTENET-4.5** `setsendneeded` adds flags for one client, or for all when it is given the world.

## FTENET-5 The numbers about a player

**Source:** `server/sv_send.c`, `SV_CalcClientStats`, `SV_UpdateClientStats`, `SV_UpdateQCStats`, `SV_QCStatEval`; `server/pr_cmds.c`, `PF_clientstat`,
`PF_globalstat`, `PF_pointerstat`, `PR_LoadGlabalStruct`, `PF_h2updateinfoplaque`.

- **FTENET-5.1** A client has 256 numbers and 256 texts. It is told of the ones that have changed. A number with a fraction is message 79, a byte and a float. A whole
  one is message 3, a byte and a long, and so is any with `dpcompat_stats`, which cuts the fraction. FTE has shorter messages for small whole
  numbers in QuakeWorld, which ours does not use. A text is message 78.
- **FTENET-5.2** The engine's own numbers are the health, the weapon, the ammunition, the items and the view of the player, or
  of the one that it follows. The items have `items2` from bit 23 on. A program with no such field has the runes of `serverflags` from bit 28 on.
- **FTENET-5.3** The numbers from 225 and from 238 to 254 are the rules of the client's own moves: the server's frictions, speeds, accelerations and gravity.
- **FTENET-5.4** `clientstat`, `globalstat` and `pointerstat` add a number of the program's: a field of the player, a global, or a place in memory.
  A vector takes three numbers, and a wide whole number two. The same number given again takes the place of the first, and a text has its own numbers. After
  256 of them, the console says `Too many stat types`.
- **FTENET-5.5** A Hexen II client is told of 50 fields of its player from number 32 on, those that the program has. Numbers 83 and 84 are the objectives that
  `updateinfoplaque` sets.

## FTENET-6 The players on this computer

**Source:** `common/net_chan.c`, `Netchan_CanReliable`; `server/sv_user.c`, `SV_ExecuteUserCommand`.

- **FTENET-6.1** Under FTE, a player on this computer has a link that holds back no packet and takes messages of up to 65536 bytes. A packet's length
  does not count against the client's `rate`. Other engines' QuakeWorld links are modelled as they were ([`quakeworld-server.md`](quakeworld-server.md), QW-12).
- **FTENET-6.2** After each frame, the server looks at what the program has changed of its players:
  - Another `clientcolors` becomes the player's `topcolor` and `bottomcolor`.
  - Another `netname` becomes the player's `name`, and the field gets the name that the server took.
  - Another `clientcamera` moves the player's eyes to that entity.

  Every client is told of the colours and the names.

## FTENET-7 What a client reads of the other messages

**Source:** `client/cl_parse.c`, `CLQW_ParseServerMessage`, `CLNQ_ParseStartSoundPacket`, `CL_ParseStaticSound`,
`CL_ParsePrecache`, `CL_ParsePortalState`; `client/cl_tent.c`, `CL_ParseTEnt`, `CL_ParseTEnt_Sized`, `CLNQ_ParseParticleEffect`,
`CL_ParseEffect`, `CL_ParseTrailParticles`, `CL_ParsePointParticles`; `client/cl_screen.c`, `SCR_ShowPic_Create`;
`client/pr_csqc.c`, `CSQC_ParseGamePacket`.

The builtins that send these messages are in [`fte-builtins.md`](fte-builtins.md), FTEBI-26 to FTEBI-32.

- **FTENET-7.1** A temporary entity is shown as particles, sounds, lights, marks and sprites. They are the same effects that a client
  program can show itself ([`csqc-menuqc.md`](csqc-menuqc.md), CSM-15). One of an unknown kind ends the game with `CL_ParseTEnt: bad type - N`.
- **FTENET-7.2** Quake and QuakeWorld number some temporary entities differently. The two forms agree on every other number.

  | Kind | Quake | QuakeWorld |
  | --- | --- | --- |
  | One gunshot | 2 | 21 |
  | Gunshots with a count | 21 | 2 |
  | An explosion without its sprite | 3 | 20 |
  | An explosion with its sprite | 20 | 3 |
  | An explosion of given colours | 12 | 19 |
  | A grappling hook's beam | 13 | 18 |
  | A rail's trail | 15 | 17 |

- **FTENET-7.3** An explosion's light is as large as `r_explosionlight` says, and 0 is no light. It has the colours of
  `r_explosionlight_colour` and `r_explosionlight_fade`. `cl_expsprite` 0 takes the sprite away.
- **FTENET-7.4** `svcfte_temp_entity_sized` (91) has its length before the temporary entity. The highest bit of the length says that the
  entity is in Quake's form. More temporary entities may follow within the length. Bytes after them are skipped, and the console is told.
- **FTENET-7.5** A client program is asked before the engine about a temporary entity, and has it when it takes it.
  - A packet for the program (`svcfte_cgamepacket`, 83) ends the game when no program can read it.
  - One with its length (`svcfte_cgamepacket_sized`, 90) is skipped instead, and the console is told `Unable to parse gamecode packet`.
- **FTENET-7.6** A sound says in its first byte which parts follow. One whose name the client does not know yet is not heard. Number 0
  ends what the entity plays on the channel. A sound that never ends is as loud as `cl_staticsounds` says.
- **FTENET-7.7** An effect that the program shows by its number is the one of that name. `pointparticles` has fewer particles from
  `cl_part_density_fade_start` units on. One particle is lost for each further `cl_part_density_fade` units. No particles are lost when that is 0, or
  when several play on one screen.
- **FTENET-7.8** `svcfte_precache` (77) gives a model, a sound or an effect its number in the middle of a game. A number that is out of range
  is told to the console and does nothing.
- **FTENET-7.9** The other messages are read as the server writes them. FTE's client reads the zone of `movepic` before the slot, and its
  server writes the slot first, so no picture ever moves in FTE. Ours reads what the server writes. A portal's state changes nothing, because the
  game's own server has changed it already.
- **FTENET-7.10** A message that ends too early ends the game.

## FTENET-8 The effects that a server's program makes

**Source:** `client/cl_tent.c`, `CL_ParseCustomTEnt`, `CL_SpawnCustomTEnt`, `CL_RunPCustomTEnts`.

`RegisterTempEnt` and `CustomTempEnt` (FTEBI-28) send these.

- **FTENET-8.1** A message about effect 255 says how another effect looks: its name, its mark, and its light. Each showing then has the
  parts that its style names, in this order: the place, the end of a beam, the count, and the speed or the direction. The light loses the size of the
  mark in the time that it lasts, as in FTE.
- **FTENET-8.2** A beam is a trail between its places. With a speed or a direction it is as many single bursts as its count, each somewhere in the box
  between the places.
- **FTENET-8.3** An effect that stays is shown again up to 60 times in a second, until it is taken away for the same entity. FTE compares
  the entity with the bit that says so, so nothing is ever taken away there. Ours takes it away.

## FTENET-9 Where a client shows the server's entities

**Source:** `client/cl_ents.c`, `CL_TransitionPacketEntities`, `CL_UpdateNetFrameLerpState`, `CL_LerpNetFrameState`,
`CompareAngles`; `client/pr_skelobj.c`, `rag_lerpdeltaent`.

A client draws more often than the server tells it of the entities. It shows each entity on its way between two messages.

- **FTENET-9.1** An entity moves in a straight line from the place that it was going to before to the one that the latest message has.
  The move takes as long as the time since the last one started, and no more than `cl_lerp_maxinterval` (0.3 s). Each angle
  goes the shorter way round.
- **FTENET-9.2** An entity is at its new place at once when any of these holds:
  - The client did not know it in the frame before.
  - It has gone more than `cl_lerp_maxdistance` (200 units).
  - It looks more than 45 degrees away from where it looked, roll aside.
  - It has another model.
  - The flag 2097152 of its `effects` has changed.
- **FTENET-9.3** An entity that steps has a move that starts at the message before the latest one. It takes as long as the step
  before it did.
- **FTENET-9.4** An entity with a `movetype`, as players have, is where the latest message has it. FTE's client predicts where such a
  player is by now. The preview host's server is on the same computer, so its latest message is of now.
- **FTENET-9.5** A new frame fades in while the last one fades out. That takes as long as the last frame was there, and no more than
  `cl_lerp_maxinterval`. Two rules go beside it:
  - The frame starts again when the flag 1048576 of `effects` changes, though its number is the same.
  - The bones before `basebone` fade between base frames. FTE shows them as they were before the change, for a mistake in
    `CL_LerpNetFrameState`: it reads the other animation's weight.
- **FTENET-9.6** The bones that the server moves go from their last places and turns to their new ones.
- **FTENET-9.7** A QuakeWorld client predicts its own player from that player's entity (`CL_EntStateToPlayerState`,
  `CL_PredictMovePNum`). Three rules go with it:
  - The other entities that have a size or a model stop the player, and so do the other players (`CL_SetSolidEntities`). A part of
    the map stops it as if the part had no angles.
  - A player that `setview` gives the eyes of another entity sees from where that entity is shown. FTE predicts that entity too, by
    the player's own keys, when it has a `movetype`. The preview host does not.
  - The way that a player looks is always its own.

## FTENET-10 What a client draws for the server's entities

**Source:** `client/cl_ents.c`, `CL_LinkPacketEntities`, `CL_LinkStaticEntities`, `CL_RotateAroundTag`,
`CL_AddVWeapModel`; `client/r_part.c`, `P_DefaultTrail`.

- **FTENET-10.1** An entity is drawn with its size, tint, alpha and skin. The pitch and the roll of a model that is not the map's are
  multiplied by `r_meshpitch` (-1) and `r_meshroll` (1). These are not drawn:
  - an entity without a model, or whose model could not be read;
  - one with the flag 16 of `effects`;
  - one that the client's program draws itself;
  - a portal, which FTE's client shows as a view of another place.
- **FTENET-10.2** The entity that the player looks out of is seen by others and in mirrors only, and so is one that the server's program
  marks as `exteriormodeltoclient`. One for `viewmodelforclient` is in the player's hand. A `colormap` is the number of a player whose
  colours the entity has, or two rows of the palette.
- **FTENET-10.3** The flags of `effects` for lights give the entity one light. Its colour is the sum of the colours of blue, red and
  green, or of the plain lights when it has none of those. It reaches as far as the farthest of them. Up to 31 units are added,
  which change 20 times in a second, unless `r_lightflicker` is 0. With `r_powerupglow` 0 no player glows.
- **FTENET-10.4** An entity with the flag 128 of `pflags` has a light of its own, with the colour, the radius and the light style that the
  program gives. Without a radius it is 350 units. A light that only has a glow around it lights nothing, and no glow is drawn.
- **FTENET-10.5** An entity with a `tag_entity` is told from the tag of that one's model, or from the entity when it has no such tag. The
  holder may be held itself. What is held by something in the player's hand is in the hand too.
- **FTENET-10.6** An entity that moves leaves a trail when it has an effect of its own for it, or flags that stand for one. The flags are the
  model's and those in the high byte of `effects`. The flag 8388608 leaves the model's out. An entity that has only come, or has gone
  over 128 units along an axis, leaves none. A rocket has a light too. A steady effect is the entity's own, else the model's.
- **FTENET-10.7** A model with the flag 8 turns by 100 degrees in a second and has no angles of its own. With `cl_model_bobbing` it moves up
  and down. A second model is drawn at the same place, with the same frame.
- **FTENET-10.8** An entity that stays as it is shows its frame by the client's clock. It has no lights and leaves no trail.

FTE has settings that change what other players look like: `cl_gibfilter`, `cl_deadbodyfilter`, `cl_r2g`, `gl_simpleitems`,
`r_torch` and `v_powerupshell`. Each is off when FTE starts, and the preview host does not have them.

## FTENET-11 How a client shows effects

**Source:** `client/p_classic.c`, `PClassic_FindParticleType`,
`PClassic_RunParticleEffectState`, `Classic_ParticleTrail`, `Classic_RunParticleEffect`; `client/cl_tent.c`,
`CL_AddBeam`, `CL_UpdateBeams`, `CL_UpdateExplosions`; `client/cl_ents.c`, `CL_DecayLights`;
`client/cl_pred.c`, `CL_CalcClientTime`.

An effect has a name, such as `te_explosion`. These are the ones that FTE's classic particles have.

- **FTENET-11.1** An effect may have several names, and the first that there is one of is shown. With none, the plain particles
  of id's client are shown, when the message has a colour and a count for them. Capital and small letters are the same. The names are:
  - `te_explosion`, `te_tarexplosion`, `te_lavasplash`, `te_teleport` and `ef_brightfield`, as in Quake.
  - `te_explosion2_<first>_<count>`, with a colour and how many follow it, each no more than 255.
  - `te_qwgunshot`, `te_qwblood` and `te_lightningblood`, with 20, 20 and 50 particles for each that is asked for.
  - `te_muzzleflash`, which is a light and no particles.
  - `tr_rocket`, `tr_altrocket`, `tr_slightblood`, `tr_grenade`, `tr_blood`, `tr_wizspike`, `tr_knightspike` and `tr_vorespike`,
    which are trails only.
- **FTENET-11.2** A trail has a particle every 3 units. `tr_altrocket` has one every 1.5 units and `tr_slightblood` one every 6. What is left of
  the way is added to the next trail of the same entity. An effect that is no trail is shown at the trail's end.
- **FTENET-11.3** A beam is a row of models, 30 units from each to the next, and lasts for 0.2 seconds. A new beam of an entity takes the place of its last
  one. A beam of the client's own player starts where the player is.
- **FTENET-11.4** A light may lose some of each colour in every second, down to none.
- **FTENET-11.5** A model that an effect shows runs through its frames once. A sprite then shrinks to nothing in the time of one frame.
  Any other model fades out all the while.
- **FTENET-11.6** Rain, snow, boxes of particles and marks on walls show nothing with the classic particles and FTE's first settings.
- **FTENET-11.7** A part of the map that moves is drawn with the map. All the other entities are drawn after it.
- **FTENET-11.8** The game goes on when a model is missing, and the console says `Unable to load` and its name. The map has to be there.
- **FTENET-11.9** The clock that the entities are shown by goes from the time of the message before to that of the latest one. It takes as long
  as lies between them, but no more than 0.1 seconds, and then stands still.
- **FTENET-11.10** With one player, for a spectator and in a demo of QuakeWorld, the clock goes by itself. It is drawn a little to the times of the messages, is never
  later than the latest one, and is no more than half a second behind the one before.

## FTENET-12 A demo that starts in the middle of a level

**Source:** `client/cl_demo.c`, `CL_Record_f`, `CL_Record_ParticlesStaticsBaselines`, `CL_Record_Lightstyles`,
`CL_RecordInitialStats`; `client/cl_tent.c`, `CL_WriteCustomTEnt`.

- **FTENET-12.1** Such a demo starts with what the client knows: the names and the looks of the effects, the entities that stay as they are, the
  coloured light styles, the stats and the entities. FTE's client has the server send the entities again instead. Neither has the brushes and the pictures
  that the server has added.
- **FTENET-12.2** A stat with a fraction is written as a float. FTE writes its whole part as a long, where its own reader expects a float.

## FTENET-13 What a client shows its program

**Source:** `client/pr_csqc.c`, `CSQC_DrawView`, `CSQC_ChangeLocalPlayer`; `client/cl_ents.c`, `CL_SetSolidEntities`;
`client/cl_parse.c`, `CL_ProcessUserInfo`, `CLNQ_CheckPlayerIsSpectator`, `CL_SetStatMovevar`; `client/cl_main.c`,
`CL_CheckServerInfo`.

- **FTENET-13.1** A client's program sees the clocks of the client and of the server, the times of the last two messages, and
  the entities of the latest one. Before the first message there are no entities.
- **FTENET-13.2** It sees the name, frags, number and clothes of each player. In QuakeWorld they are those of the player's info
  string, and a player with `*spectator` in it only watches. In the other games they are those of the scoreboard, the
  number is the player's slot from 0 on, and a player with -999 or -99 frags only watches. FTE does not know when a player
  of those games came in, and says 0. This client says when it first heard the name.
- **FTENET-13.3** The first `setview` of a level names the client's own player. A later one changes whose eyes the view is from,
  and the player stays the same.
- **FTENET-13.4** The rules of moving are those of FTENET-5.3 once the server has sent them. Before that they are the ones that a
  QuakeWorld server sends when a client joins, and in the other games the usual ones: a gravity of 800, a top speed of 320.
- **FTENET-13.5** A solid entity of the latest message is a box, or it has the shape of its model. One that is to have the shape
  of its model but has no model is not solid.
- **FTENET-13.6** In QuakeWorld it sees the last 64 moves that were sent, when each was sent, and the last that the server has
  answered. In the other games the host sends the moves, so it is the host that shows them.
- **FTENET-13.7** The speed of the game is the server's info `*gamespeed`, a percentage. One below 10 counts as 100. The other
  games have no such info, and their speed is 1.

## FTENET-14 What a client's program hears first

**Source:** `client/cl_parse.c`, `CL_ParsePrint`, `CL_PrintChat`, `CL_ParseStuffCmd`, `CL_ParseStartSoundPacket`,
`CLNQ_ParseStartSoundPacket`, `CL_ProcessUserInfo`; `client/view.c`, `V_ParseDamage`; `client/cl_screen.c`, `SCR_CenterPrint`;
`client/cl_main.c`, `CL_CheckServerInfo`.

- **FTENET-14.1** The program hears of these messages of the server before the client does what they say: a text for the console or for the middle of the
  screen, a sound, a hit, new angles, and a console command. The client does nothing about one that the program takes.
- **FTENET-14.2** In Quake and Hexen II a text for the console that starts with the byte 1 or 2 is chat, whose level is 3. The program gets
  it with the byte 1 in front. Any other text has level 2. QuakeWorld's server says the level itself.
- **FTENET-14.3** The program hears a console command once its line has ended, without the end of the line. It does not hear those that FTE's client sees to
  itself, such as `fullserverinfo` and `//paknames`.
- **FTENET-14.4** The face of the status bar shows a hit that the program took. The colour of the screen and the kick of the view do not.
- **FTENET-14.5** The program is told when the name, the colours or another word of a player changes, and when one of the server's does. In Quake and
  Hexen II it hears of a player when the colours come, not when the name or the frags do.
- **FTENET-14.6** While the program reads its part of a message, it sees the clocks as the messages before it left them.
- **FTENET-14.7** The program starts when the client knows the names of the level's models, sounds and effects. The client then
  tells the server `enablecsqc` when the program runs, and `disablecsqc` when there is none. (`CL_LoadModels`)
