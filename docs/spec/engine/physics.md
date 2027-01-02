# Server physics

Prefix: `PHYS` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the server frame, the thinking it runs and how each kind of entity moves, as
implemented by `WinQuake/sv_phys.c` in [id-Software/Quake](https://github.com/id-Software/Quake)
at commit `bf4ac424ce754894ac8f1dae6a3981954bc9852d`, on the world queries of
[`world.md`](world.md). Implemented by `qs-sim`.

The `#ifdef QUAKE2` blocks are not compiled into Quake and are not described. `frametime` is
`host_frametime`, the frame's length in seconds; `sv.time` is a `double`, and every other value
is a `float` unless a statement says otherwise. A movetype is compared as the float it is
stored as. The sounds the frame starts are recorded for the client; `SV_StartSound`'s
message is not described here.

## PHYS-1 The frame

**Source:** `WinQuake/sv_phys.c`, `SV_Physics`.

### Behaviour

- **PHYS-1.1** A frame first sets `self` and `other` to the world and `time` to `sv.time`, and
  runs `StartFrame`.
- **PHYS-1.2** Then every edict from 0 to `num_edicts - 1` that is not free, in order: when
  `force_retouch` is not 0 it is linked touching triggers (WORLD-6); then edicts 1 to
  `maxclients` run client physics (PHYS-8), and any other by its `movetype`: `MOVETYPE_PUSH`
  (7) PHYS-3, `MOVETYPE_NONE` (0) PHYS-2.2, `MOVETYPE_NOCLIP` (8) PHYS-2.3,
  `MOVETYPE_STEP` (4) PHYS-5, and `MOVETYPE_TOSS` (6), `MOVETYPE_BOUNCE` (10),
  `MOVETYPE_FLY` (5) and `MOVETYPE_FLYMISSILE` (9) PHYS-4. Any other movetype is
  `Sys_Error ("SV_Physics: bad movetype %i")` with the movetype truncated to an int.
- **PHYS-1.3** After the last edict, `force_retouch` is lowered by 1 when it is not 0, and
  `sv.time` advances by `frametime`. `num_edicts` is read at each step, so an edict spawned
  during the frame is moved in the same frame.

## PHYS-2 Thinking

**Source:** `WinQuake/sv_phys.c`, `SV_RunThink`, `SV_Physics_None`, `SV_Physics_Noclip`.

### Behaviour

- **PHYS-2.1** `SV_RunThink (ent)` does nothing when `nextthink` is 0 or less or later than
  `sv.time + frametime`. Otherwise `nextthink` becomes 0, `time` is `nextthink` raised to
  `sv.time` if earlier ("don't let things stay in the past"), `self` is the entity and `other`
  the world, and `think` runs. It reports whether the entity is still in use.
- **PHYS-2.2** `MOVETYPE_NONE` only thinks.
- **PHYS-2.3** `MOVETYPE_NOCLIP` thinks, and when still in use adds `frametime * avelocity` to
  `angles` and `frametime * velocity` to `origin` and links without touching triggers.

## PHYS-3 Pushers

**Source:** `WinQuake/sv_phys.c`, `SV_Physics_Pusher`, `SV_PushMove`, `SV_PushEntity`.

Doors, platforms and trains are `SOLID_BSP` with `MOVETYPE_PUSH`. Their clock is their own,
`ltime`, which advances only while they move.

### Behaviour

- **PHYS-3.1** `SV_Physics_Pusher` takes `movetime = nextthink - ltime`, at least 0, when
  `nextthink < ltime + frametime`, else `frametime`. When `movetime` is not 0 it pushes
  (PHYS-3.2). Then, when `nextthink` is later than `ltime` before the push and no later than
  `ltime` after it, `nextthink` becomes 0, `time` is `sv.time`, `self` the pusher, `other` the
  world, and `think` runs.
- **PHYS-3.2** `SV_PushMove (pusher, movetime)` with no `velocity` only adds `movetime` to
  `ltime`. Otherwise `move = velocity * movetime`; the pusher's `origin` moves by it, `ltime`
  advances by `movetime`, and the pusher is linked without touching triggers.
- **PHYS-3.3** Then each edict from 1 in order that is in use and not `MOVETYPE_PUSH`,
  `MOVETYPE_NONE` or `MOVETYPE_NOCLIP` is checked. One standing on the pusher (`FL_ONGROUND`
  with the pusher as `groundentity`) is moved. Any other is skipped when its `absmin` is at or
  past the moved pusher's `absmax`, or its `absmax` at or before the moved `absmin`, on any
  axis, or when it is not in solid where it stands (WORLD-7.6).
- **PHYS-3.4** A moved entity loses `FL_ONGROUND` unless it is `MOVETYPE_WALK` (3), its old
  `origin` is kept, and, with the pusher `SOLID_NOT` meanwhile and `SOLID_BSP` after,
  `SV_PushEntity (check, move)` moves it.
- **PHYS-3.5** It may still be in solid after that. One whose `mins[0]` equals its `maxs[0]` is left
  where it was pushed. A `SOLID_NOT` or `SOLID_TRIGGER` one ("corpse") gets `mins[0]`, `mins[1]`,
  `maxs` all 0 on x and y and `maxs` equal to `mins`, and is left. Any other blocks. These steps
  follow:
  - It goes back to its old `origin` and is linked touching triggers.
  - The pusher goes back, is linked without touching, and loses `movetime` from `ltime`.
  - The pusher's `blocked` runs, when it has one, with `self` the pusher and `other` the entity.
  - Every entity moved before it goes back to its old `origin`, linked without touching.
  - The push ends.
- **PHYS-3.6** `SV_PushEntity (ent, push)` moves the entity's box by `push`: with
  `MOVE_MISSILE` for `MOVETYPE_FLYMISSILE`, `MOVE_NOMONSTERS` for a `SOLID_TRIGGER` or
  `SOLID_NOT` entity, else `MOVE_NORMAL`, ignoring itself. Its `origin` becomes the trace's end,
  it is linked touching triggers, and when the trace names an entity the two touch (PHYS-6.1).
  `velocity` is not changed.
- **PHYS-3.7** Not id's: a pusher whose model is no brush model keeps the `solid` that it had when it
  pushes something, in each of the three games (PHYS-3.4, QW-6.4, H2-12.5). id's makes it `SOLID_BSP`,
  and the next trace against it stops the engine with `MOVETYPE_PUSH with a non bsp model` (WORLD-1.4).
  id's own `end` has such a pusher, the ball of its `misc_teleporttrain`, which is `SOLID_NOT`.
  QuakeSpasm puts the `solid` back too (`Quake/sv_phys.c`, `SV_PushMove`, at the commit in
  `docs/porting.md`).

## PHYS-4 Toss, bounce and fly

**Source:** `WinQuake/sv_phys.c`, `SV_Physics_Toss`, `SV_CheckWaterTransition`.

### Behaviour

- **PHYS-4.1** The entity thinks (PHYS-2.1) and stops when no longer in use. One with
  `FL_ONGROUND` stops there.
- **PHYS-4.2** Otherwise its velocity is bounded (PHYS-6.3) and, unless it is `MOVETYPE_FLY` or
  `MOVETYPE_FLYMISSILE`, gravity is added (PHYS-6.4). `angles` gain `frametime * avelocity`,
  and it is pushed by `velocity * frametime` (PHYS-3.6).
- **PHYS-4.3** When the push went the whole way, or freed the entity, that is all. Otherwise
  `velocity` is clipped against the plane hit (PHYS-6.2) with an overbounce of 1.5 for
  `MOVETYPE_BOUNCE`, else 1. When the plane's normal z is above 0.7 and the velocity's z is
  below 60 or it is not `MOVETYPE_BOUNCE`, it lands: `FL_ONGROUND` is set, `groundentity` is
  the entity hit, and `velocity` and `avelocity` become 0.
- **PHYS-4.4** Then, after a move that hit something, the water is checked, with `cont` the contents
  at `origin` (WORLD-2.2):
  - A `watertype` of 0 ("just spawned here") becomes `cont` with `waterlevel` 1.
  - Else a `cont` of `CONTENTS_WATER` or below makes `watertype` `cont` and `waterlevel` 1.
  - Any other makes `watertype` `CONTENTS_EMPTY` and `waterlevel` `cont`.

  Crossing into or out of liquid starts the sound `misc/h2ohit1.wav`.

## PHYS-5 Stepping monsters

**Source:** `WinQuake/sv_phys.c`, `SV_Physics_Step`.

### Behaviour

- **PHYS-5.1** A `MOVETYPE_STEP` entity with none of `FL_ONGROUND`, `FL_FLY` and `FL_SWIM` falls.
  Gravity is added, and the velocity bounded. It slides for `frametime` (PHYS-7) and is linked
  touching triggers. The sound `demon/dland2.wav` starts when it then has `FL_ONGROUND` and its
  velocity's z before the fall was below `sv_gravity * -0.1`.
- **PHYS-5.2** Then, falling or not, it thinks (PHYS-2.1) and its water is checked (PHYS-4.4).

## PHYS-6 Contact and forces

**Source:** `WinQuake/sv_phys.c`, `SV_Impact`, `ClipVelocity`, `SV_CheckVelocity`,
`SV_AddGravity`.

### Behaviour

- **PHYS-6.1** `SV_Impact (e1, e2)` sets `time` to `sv.time`, runs `e1`'s `touch` with `self`
  `e1` and `other` `e2` when it has one and is not `SOLID_NOT`, then `e2`'s the other way round
  on the same terms, and restores `self` and `other`.
- **PHYS-6.2** `ClipVelocity (in, normal, out, overbounce)` is `out = in - normal * backoff`
  per axis, with `backoff = DotProduct (in, normal) * overbounce`, each component between -0.1
  and 0.1 (`STOP_EPSILON`), exclusive, made 0. It returns 1 when the normal's z is above 0
  ("floor") and 2 when it is 0 ("step"), or both bits.
- **PHYS-6.3** `SV_CheckVelocity` sets a NaN component of `velocity` or `origin` to 0 and
  bounds each component of `velocity` to `±sv_maxvelocity` (2000).
- **PHYS-6.4** `SV_AddGravity` lowers `velocity[2]` by `gravity * sv_gravity * frametime`,
  `gravity` the entity's progs field of that name when the progs has it and it is not 0, else 1;
  `sv_gravity` is 800.
- **PHYS-6.5** The arithmetic is C's for `ent->v.velocity[2] -= ent_gravity * sv_gravity.value *
  host_frametime;`: `gravity * sv_gravity` is a float product; it is widened to double and
  multiplied by `host_frametime`, a double; `velocity[2]` is widened to double, the difference
  taken in double, and the result rounded to float once.

- **PHYS-6.6** `SV_CheckVelocity`'s NaN test is id's `IS_NAN(x)`, `((*(int *)&x) & nanmask) ==
  nanmask` with `nanmask` `255<<23` (`WinQuake/mathlib.h`, `mathlib.c`): every exponent bit
  set, so an infinity counts as a NaN and becomes 0 too. A velocity component is zeroed first
  and then bounded: `if (velocity > sv_maxvelocity) velocity = sv_maxvelocity; else if
  (velocity < -sv_maxvelocity) velocity = -sv_maxvelocity;`, two comparisons, so a negative
  `sv_maxvelocity` gives `sv_maxvelocity` for every component above it.
## PHYS-7 Sliding

**Source:** `WinQuake/sv_phys.c`, `SV_FlyMove`.

`SV_FlyMove (ent, time, steptrace)` moves the entity's box along its velocity for `time`,
sliding along what it hits, and returns what blocked it: 1 a floor, 2 a wall or step, 4 a dead
stop.

### Behaviour

- **PHYS-7.1** It makes up to 4 moves. Each stops the loop when `velocity` is 0 on every axis;
  else moves the box from `origin` toward `origin + time_left * velocity` (`MOVE_NORMAL`,
  ignoring itself). All in solid sets `velocity` to 0 and returns 3. A move that covered any
  distance sets `origin` to the trace's end, remembers `velocity` as the original and forgets
  the planes. A move that went the whole way stops the loop.
- **PHYS-7.2** A move that hit names an entity (else `Sys_Error ("SV_FlyMove: !trace.ent")`).
  A plane whose normal z is above 0.7 sets bit 1 and, when the entity hit is `SOLID_BSP`,
  `FL_ONGROUND` with that entity as `groundentity`; a normal z of 0 sets bit 2 and stores the
  trace as `steptrace`. The two touch (PHYS-6.1), and when that freed the entity the loop stops.
  `time_left` loses `time_left * fraction`.
- **PHYS-7.3** A sixth plane sets `velocity` to 0 and returns 3. Else the plane is added, and
  the original velocity is clipped against each plane in turn (PHYS-6.2, overbounce 1) until
  one gives a velocity not into any other plane (dot product below 0): that becomes `velocity`.
  When none does, two planes give `velocity` as their crease, the cross product of their
  normals scaled by its dot product with `velocity`; any other number sets `velocity` to 0 and
  returns 7.
- **PHYS-7.4** When the new `velocity` is against the velocity the move started with (dot
  product 0 or less), it becomes 0 and the blocked bits so far are returned. After the moves,
  the blocked bits are returned.

## PHYS-8 Clients

**Source:** `WinQuake/sv_phys.c`, `SV_Physics_Client`, `SV_WalkMove`, `SV_CheckWater`,
`SV_CheckStuck`, `SV_WallFriction`, `SV_TryUnstick`.

### Behaviour

- **PHYS-8.1** A client slot whose client is not connected does nothing in the frame
  ("unconnected slot"). A connected client runs `PlayerPreThink` with `self` the client and
  `time` the server's, has its velocity bounded (PHYS-6.3), moves by its movetype as an int,
  is linked touching triggers, and runs `PlayerPostThink` the same way.
- **PHYS-8.2** By movetype: The move types are:
  - `MOVETYPE_NONE` thinks.
  - `MOVETYPE_WALK` thinks, adds gravity, checks it is not stuck, and walks (PHYS-8.3). It adds no
    gravity when `SV_CheckWater` reports it waist deep or its `flags` has `FL_WATERJUMP` (2048).
  - `MOVETYPE_TOSS` and `MOVETYPE_BOUNCE` are PHYS-4.
  - `MOVETYPE_FLY` thinks and slides for the frame (PHYS-7).
  - `MOVETYPE_NOCLIP` thinks and moves by `frametime * velocity`.

  A think that freed the client ends its frame before the link. Any other movetype is `Sys_Error
  ("SV_Physics_client: bad movetype %i")`.
- **PHYS-8.3** `SV_WalkMove` clears `FL_ONGROUND` and slides for the frame, keeping the trace of any
  vertical wall hit. When that was not blocked by a step (bit 2), or the player was not on the
  ground and is not in water, or is no longer `MOVETYPE_WALK`, or has `FL_WATERJUMP`, that is the
  move. Otherwise these steps follow from the start:
  - It is pushed up 18 (`STEPSIZE`) and slid again with the old horizontal velocity and no vertical.
  - When that made less than 1/32 of progress on both x and y, it is unstuck (PHYS-8.6).
  - A wall then hit slows it (PHYS-8.5).
  - It is pushed down by `-18 + oldvel[2] * frametime`.

  When the ground below is a floor (normal z above 0.7) and the player's own `solid` is `SOLID_BSP`,
  which it never is, `FL_ONGROUND` and `groundentity` are set; when it is not a floor, the move
  without the step is kept.
- **PHYS-8.4** `SV_CheckWater` sets `waterlevel` 0 and `watertype` `CONTENTS_EMPTY`, then from
  the contents 1 above the feet: liquid makes `watertype` those contents and `waterlevel` 1,
  liquid at the box's middle 2, and liquid at `view_ofs` 3. It reports `waterlevel` above 1.
- **PHYS-8.5** `SV_WallFriction`: with `d` the dot product of the wall's normal and the
  forward of `v_angle`, plus 0.5, when `d` is below 0 the velocity's x and y become those of
  its part along the wall times `1 + d`.
- **PHYS-8.6** `SV_TryUnstick` pushes the player 2 along x, y, -x, -y and the four diagonals in
  turn, and slides 0.1 with the old horizontal velocity. It keeps the first that moved it more than
  4 on x or y, returning its blocked bits. Else it puts it back each time and, after all eight,
  stops it and returns 7.
- **PHYS-8.7** `SV_CheckStuck`: a player not in solid has its `origin` kept as `oldorigin`. One in
  solid is tried at `oldorigin`. It is then tried at its `origin` moved by -1 to 1 on x and y and 0
  to 17 up, x outermost after z. It is linked touching triggers at the first not in solid. When none
  is free it stays where it was. With `developer` set the console says "Unstuck." of the one and
  "player is stuck." of the other.

## PHYS-9 The client's command

**Source:** `WinQuake/sv_user.c`, `SV_ReadClientMessage`, `SV_ReadClientMove`,
`SV_ClientThink`, `SV_AirMove`,
`SV_WaterMove`, `SV_WaterJump`, `SV_UserFriction`, `SV_Accelerate`, `SV_AirAccelerate`,
`DropPunchAngle`; `WinQuake/view.c`, `V_CalcRoll`; `WinQuake/common.c`, `MSG_WriteAngle`,
`MSG_ReadAngle`; `WinQuake/cl_input.c`, `CL_SendMove`.

### Behaviour

- **PHYS-9.1** `SV_ClientThink` does nothing for `MOVETYPE_NONE`. Otherwise it takes on-ground
  from `FL_ONGROUND`, shortens `punchangle` by `10 * frametime` (not below 0), and stops for a
  player whose `health` is 0 or less. The roll of `angles` becomes 4 times `V_CalcRoll`: the
  velocity's part along the right of `angles`, its sign kept, scaled by 2/200 below 200 and 2
  from there (`cl_rollangle`, `cl_rollspeed`). Unless `fixangle` is set, the pitch becomes
  `-v_angle[0]/3` and the yaw `v_angle[1]`, `v_angle` with `punchangle` added. A player with
  `FL_WATERJUMP` water-jumps (PHYS-9.5), one at `waterlevel` 2 or more that is not
  `MOVETYPE_NOCLIP` swims (PHYS-9.5), and any other air-moves (PHYS-9.2).
- **PHYS-9.2** `SV_AirMove` takes forward and right from `angles`, the forward move 0 when
  `sv.time` is before `teleport_time` and it is backward, and wishes for
  `forward * forwardmove + right * sidemove`, its z `upmove` unless `MOVETYPE_WALK`, then 0.
  The wish is bounded to `sv_maxspeed` (320). `MOVETYPE_NOCLIP` takes it as its velocity; on
  the ground friction then acceleration apply (PHYS-9.3, PHYS-9.4); off it air acceleration.
- **PHYS-9.3** `SV_UserFriction`: with `speed` the horizontal speed, when not 0, a point 16
  ahead along it at the feet is traced 34 down (`MOVE_NOMONSTERS`); hitting nothing makes the
  friction `sv_friction * edgefriction`, 4 times 2, else 4. The speed loses
  `frametime * max(speed, sv_stopspeed) * friction`, `sv_stopspeed` 100, not below 0, and the
  velocity is scaled to it.
- **PHYS-9.4** `SV_Accelerate` adds `min(sv_accelerate * frametime * wishspeed, wishspeed -
  velocity . wishdir)` along the wish when that is above 0, `sv_accelerate` 10.
  `SV_AirAccelerate` does the same toward a wish of at most 30, with `sv_accelerate *
  wishspeed * frametime` for the step, `wishspeed` the bounded speed of PHYS-9.2.
- **PHYS-9.5** `SV_WaterMove` wishes along `v_angle`'s forward and right, its z less 60 with no
  move at all ("drift towards bottom"), else plus `upmove`; the wish's length is bounded to 320
  and scaled by 0.7. The speed loses `frametime * speed * sv_friction`, not below 0; then,
  when the wish is not 0, `min(sv_accelerate * wishspeed * frametime, wishspeed - newspeed)`
  is added along the wish when that is above 0. A water
  jump clears `FL_WATERJUMP` and `teleport_time` once `sv.time` passes `teleport_time` or the
  player is out of water, and keeps the velocity's x and y at `movedir`'s.
- **PHYS-9.6** A command arrives as `CL_SendMove` sends it: each view angle through
  `MSG_WriteAngle`, `((int)f*256/360) & 255`, read back as a signed byte times `360.0/256`;
  each move through `MSG_WriteShort`, the float to an int kept to 16 bits. It sets `v_angle`,
  `button0` from bit 0 and `button2` from bit 1, and `impulse` when it is not 0.
- **PHYS-9.7** `host_frametime` is a C `double`, so each expression that uses it is evaluated in
  double and rounded to float once, where it is stored: `DropPunchAngle`'s `len -=
  10*host_frametime`; `SV_UserFriction`'s `speed - host_frametime*control*friction`;
  `SV_Accelerate`'s `sv_accelerate.value*host_frametime*wishspeed`; `SV_AirAccelerate`'s and
  `SV_WaterMove`'s `sv_accelerate.value*wishspeed * host_frametime`, whose first product is a
  float one; `SV_WaterMove`'s `speed - host_frametime * speed * sv_friction.value`;
  `SV_WalkMove`'s `-STEPSIZE + oldvel[2]*host_frametime`; and `SV_Physics_Pusher`'s
  `thinktime < ent->v.ltime + host_frametime`, compared in double. A function that takes it as
  a `float` parameter (`SV_FlyMove`, `VectorMA`, `VectorScale`) gets it rounded to float.
- **PHYS-9.8** A move is read once, by the first frame after it arrives: `SV_ReadClientMessage`
  reads each message `NET_GetMessage` gives, a `clc_move` by `SV_ReadClientMove
  (&host_client->cmd)`, and returns when there is none. So of several moves that arrive before a
  frame, a non-zero impulse stands through the later ones that carry none (`if (i)
  host_client->edict->v.impulse = i;`) and the last one's angles, movement and buttons stand; and
  a frame no move arrived before reads none: `SV_ClientThink` moves by the movement kept (`cmd =
  host_client->cmd;`), the button fields are as they were, and the impulse is not set again. The
  host's `set_command` is a move arriving.

## PHYS-10 Entering the game

**Source:** `WinQuake/sv_main.c`, `SV_ConnectClient`, `SV_WriteClientdataToMessage`,
`SV_SaveSpawnparms`, `SV_SpawnServer`; `WinQuake/host_cmd.c`, `Host_Spawn_f`,
`Host_Changelevel_f`, `Host_Restart_f`, `Host_SavegameComment`, `Host_Savegame_f`, `Host_Loadgame_f`;
`WinQuake/pr_edict.c`, `PR_UglyValueString`, `ED_Write`, `ED_WriteGlobals`, `ED_ParseGlobals`,
`ED_ParseEdict`; `WinQuake/cmd.c`, `Cbuf_Execute`; `WinQuake/host.c`, `Host_ServerFrame`, `Host_FilterTime`.

### Behaviour

- **PHYS-10.1** A client connecting runs `SetNewParms` and keeps `parm1` to `parm16`. Spawning,
  its edict's fields are all cleared, `colormap` becomes its number, `team` its colour plus 1,
  `netname` its name; the kept parms are copied back; `time` is the server's and `self` the
  client; and `ClientConnect` then `PutClientInServer` run.
- **PHYS-10.2** After each frame, while the client's `fixangle` is set, its `angles` are sent
  to the client through `MSG_WriteAngle`, which takes them as its view, and `fixangle` is
  cleared.
- **PHYS-10.3** A server frame sets the `frametime` global, runs each spawned client's
  command (PHYS-9), then the physics (PHYS-1).
- **PHYS-10.4** `changelevel` appends `changelevel <map>` to the host's command buffer
  (BUILTIN-11.6). `Cbuf_Execute` runs that as commands split at a line end or at a `;` outside
  quotes ("don't break if inside a quoted string"). Each is tokenized by `Cmd_TokenizeString` into
  `COM_Parse`'s words (a quoted run one word, `{ } ( ) ' :` each a word, `//` to the line's end a
  comment) and its name matched with `Q_strcasecmp`. `Host_Changelevel_f` takes it only with exactly
  one argument (`if (Cmd_Argc() != 2)`, the usage message otherwise). It then runs
  `SV_SaveSpawnparms ()` and `SV_SpawnServer (level)`. `SV_SaveSpawnparms` keeps `svs.serverflags =
  pr_global_struct->serverflags` and, for each active client (`if (!host_client->active) continue;`,
  so one not yet active keeps its parms), sets `self` to its edict, runs `SetChangeParms` and keeps
  `parm1` to `parm16` in its `spawn_parms`. `SV_SpawnServer` sets `pr_global_struct->serverflags =
  svs.serverflags` ("serverflags are for cross level information (sigils)") before the entities
  spawn. A client already connected is not connected again, so `SetNewParms` does not run;
  `Host_Spawn_f` copies its kept `spawn_parms` into `parm1` to `parm16` before `ClientConnect` and
  `PutClientInServer` (PHYS-10.1). `qs-sim` takes the level and the kept parms through
  `World::take_host_command` and `World::save_spawn_parms`; the host loads the next world with them.
- **PHYS-10.5** `Host_Savegame_f` refuses in three cases:
  - no game ("Not playing a local game.");
  - an intermission ("Can't save in intermission.", the host's to check, as `cl.intermission` is the
    client's);
  - a dead player ("Can't savegame with a dead player").

  It writes, in order:
  - `SAVEGAME_VERSION` 5;
  - the comment, `SAVEGAME_COMMENT_LENGTH` 39 characters of spaces, with the level's name from the
    start and `kills:%3i/%3i` of the monsters killed and the total from 22, every space then `_`
    ("convert space to _ to make stdio happy");
  - each of the 16 spawn parms as `%f`;
  - `current_skill` as `%d`;
  - `sv.name`;
  - `sv.time` as `%f`;
  - the 64 light styles, `m` for one not set;
  - `ED_WriteGlobals`: `{`, each global with `DEF_SAVEGLOBAL` of type string, float or entity as
    `"name" "value"`, and `}`;
  - `ED_Write` of each edict below `num_edicts`:

  `{`, for a used one every field definition from the second whose name's last but one character is
  not `_` ("skip _x, _y, _z vars") and whose slots are not all 0, `}`. Only a global whose type is
  exactly string, float or entity is written, and a field of a type id's tables do not have is
  written `bad type <n>`. `PR_UglyValueString` writes a string's text, an entity's edict number, a
  function's or a field's name, `void`, a float `%f` and a vector three. `Host_Loadgame_f` reads
  with `fscanf` the version ("Savegame is version %i, not %i"), the comment, the parms, the skill as
  `(int)(tfloat + 0.1)` ("so we can load 1.06 save files"), the map and the time. It spawns the map
  with `SV_SpawnServer` and reads the 64 styles. It then reads the blocks:
  - A block is the bytes up to and including its first `}`, or to the end, at most 32767 ("Loadgame
    buffer overflow"). A zero byte also ends it (`if (r == EOF || !r) break;`), with `while
    (!feof(f))` reading on after it.
  - A block's first token must be `{` ("First token isn't a brace").
  - The first block is `ED_ParseGlobals`: each key is a global by `ED_FindGlobal` (one naming none
    passed over) read through `ED_ParseEpair`.
  - Each later block is an edict `entnum`, cleared, `free` false, and read by `ED_ParseEdict`. That
    frees one with no pair (`if (!init) ent->free = true;`). It is linked when not free.

  Then come `sv.num_edicts = entnum`, `sv.time` and the client's spawn parms. With `sv.loadgame`,
  `SV_ConnectClient` keeps the client's parms and `Host_Spawn_f` runs nothing ("loaded games are
  fully inited allready"). The preview host plays at skill 1, so a save holds 1 and a load spawns
  the map at skill 1. A value naming nothing, which `PR_UglyValueString` reads past an array for, is
  an error. A freed edict's `freetime` is 0.

The frame's length is the host's: `Host_FilterTime` runs a frame once 1/72 of a second has
passed since the last, its `frametime` the time passed, 0.001 to 0.1. `qs-sim` takes the
frametime it is given; the viewer paces its frames that way.
- **PHYS-10.6** `restart` runs `Host_Restart_f`. Single player's `respawn` appends it with
  `localcmd` after a death. With a server active it copies `sv.name` and runs `SV_SpawnServer
  (mapname)` without `SV_SaveSpawnparms`. So the client spawns again with the `spawn_parms` it
  entered the level with (`SetNewParms`' in a new game). Its arguments are not read. `qs-sim` gives
  it as `HostCommand::Restart`, with `World::map` and `World::carried` for the host to load the
  level again.


- **PHYS-10.7** A client enters in four stages, each run by the server in its own frame after the
  frame's discarded draw (MOVE-6.2) and `frametime`, before its moves and physics: The stages are:
  - `SV_ConnectClient` from `SV_CheckForNewClients` (the slot active, the serverinfo sent, the spawn
    parms chosen as PHYS-10.1 and PHYS-10.4 say).
  - The client's string command `prespawn` (the map's signon data sent, `Host_PreSpawn_f`).
  - `spawn` (the edict cleared, named with the client's name, and `ClientConnect` and
    `PutClientInServer` run, `Host_Spawn_f`).
  - `begin` (`Host_Begin_f`), after which its moves are thought.

  A local client answers each stage's signon message in the next frame (`CL_SignonReply`), so the
  four take frames 1 to 4. From the first stage the client is active, so the frames' physics run
  `PlayerPreThink` and `PlayerPostThink` on its edict before it has spawned (`SV_Physics_Client`
  tests `active`, not `spawned`).
- **PHYS-10.8** Before `spawn` the client sends its name and colours, as QuakeSpasm's
  `CL_SignonReply` does at its second stage ("`va("name \"%s\"\n", cl_name.string)`" and "`va("color
  %i %i\n", ((int)cl_color.value)>>4, ((int)cl_color.value)&15)`", `Quake/cl_main.c`,
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). The server runs them as PHYS-11.7
  says. So a `name` or `color` the startup configuration set (INPUT-3.7) before the client connected
  is the spawned player's: `Host_Spawn_f` gives the edict `netname` the client's name and `team`
  "`(host_client->colors & 15) + 1`". The host's `World::connect` runs the four stages at once. It
  sends them before the `spawn` stage and ends that stage as its frame ends, with
  `SV_UpdateToReliableMessages` (NET-1.4). So their `svc_updatename` and `svc_updatecolors` follow
  the spawn message, as they do in id's engine.
## PHYS-11 The client's string commands

**Source:** `WinQuake/sv_user.c`, `SV_ReadClientMessage`; `WinQuake/host_cmd.c`, `Host_God_f`,
`Host_Notarget_f`, `Host_Noclip_f`, `Host_Fly_f`, `Host_Kill_f`, `Host_Give_f`, `Host_Name_f`,
`Host_Color_f`, `Host_Pause_f`; `WinQuake/cmd.c`, `Cmd_TokenizeString`, `Cmd_ExecuteString`.

### Behaviour

- **PHYS-11.1** A string command the client sent is read in the next server frame, in the order
  sent, before the client's move, whether or not it has spawned, once the client is active
  (`SV_RunClients` reads every active client's messages). It runs only when its text starts, ASCII
  case-insensitively, with one of `status`, `god`, `notarget`, `fly`, `name`, `noclip`, `say`,
  `say_team`, `tell`, `color`, `kill`, `pause`, `spawn`, `begin`, `prespawn`, `kick`, `ping`, `give`
  or `ban` (`Q_strncasecmp (s, "<name>", <length>)`). `Cmd_TokenizeString` then splits its first
  line into words with `COM_Parse` (a `;` separates nothing, at most 80 words), keeping the text
  from the second word on as `cmd_args`. The first word names the command, matched ASCII
  case-insensitively. A word the server has no command for does nothing.
- **PHYS-11.2** `god`, `notarget`, `noclip`, `fly` and `give` do nothing when the `deathmatch`
  global is not 0: they test `pr_global_struct->deathmatch && !host_client->privileged`, and no
  server file sets `privileged`.
- **PHYS-11.3** `god` toggles `FL_GODMODE` (64) in the player's `flags` and `notarget`
  `FL_NOTARGET` (128); each prints `godmode ON`, `godmode OFF`, `notarget ON` or `notarget OFF`
  and a line feed to the client. `noclip` sets `movetype` to `MOVETYPE_NOCLIP`, or to
  `MOVETYPE_WALK` when it is already that, printing `noclip ON` or `noclip OFF`; `fly` the same
  with `MOVETYPE_FLY` and `flymode`.
- **PHYS-11.4** `kill`, for a player whose `health` is above 0, sets `time` to the server's
  time and `self` to the player and runs `ClientKill`; otherwise it prints "Can't suicide --
  allready dead!" and a line feed to the client.
- **PHYS-11.5** `prespawn` and `spawn` run their signon stage (PHYS-10.7) unless the client has
  spawned ("prespawn not valid -- allready spawned", "Spawn not valid -- allready spawned"),
  and `begin` runs its stage. `status`, `say`, `say_team`, `tell`, `ping`, `kick` and `ban`
  change no edict or global; `qs-sim` runs none of them.
- **PHYS-11.6** `give <what> <n>` is, with `n` read by C's `atoi`, in the original game (the
  `-rogue` and `-hipnotic` variants, which `qs-sim` does not tell apart, are not described):
  - A digit 2 to 9 adds `IT_SHOTGUN << (digit - 2)` to `items`.
  - `s`, `n`, `r`, `h` and `c` set `ammo_shells`, `ammo_nails`, `ammo_rockets`, `health` and
    `ammo_cells` to `n`.
  - Anything else does nothing.
- **PHYS-11.7** `name` with one argument makes it the client's name, with more `cmd_args`, cut
  to 15 bytes (`newName[15] = 0`); the player's `netname` becomes it and `svc_updatename`, the
  slot and the name go in the reliable datagram. `color <top> [<bottom>]` reads each with
  `atoi`, one giving both, keeps each `& 15` and at most 13, sets the player's `team` to
  `bottom + 1`, and puts `svc_updatecolors`, the slot and `top * 16 + bottom` in the reliable
  datagram. With no argument neither changes anything.
- **PHYS-11.8** `pause`, with the `pausable` setting 0, prints "Pause not allowed." to the
  client; otherwise it toggles `sv.paused`, prints "`<netname>` paused the game" or "unpaused
  the game" to the client and puts `svc_setpause` and the new state in the reliable datagram.
  While paused the client's move is read but its think does not run and no physics runs, so
  the server's time stands (`SV_RunClients`, `Host_ServerFrame`: `if (!sv.paused ...)`).
- **PHYS-11.9** In single player the game pauses too while the client's keys go to the console
  or a menu rather than the game, for as long as they do: `Host_ServerFrame` runs the physics
  and `SV_RunClients` the client's think only `if (!sv.paused && (svs.maxclients > 1 ||
  key_dest == key_game) )`, under id's comment "always pause in single player if in console or
  menus" (id-Software/Quake@bf4ac424, `WinQuake/host.c`, `WinQuake/sv_user.c`). The client's
  move is still read and the messages sent, as under `pause` (PHYS-11.8). The preview host,
  always single player, gives the world its key destination before each frame, in the window
  and in a view script alike.

## PHYS-12 The server's settings

**Source:** `WinQuake/sv_main.c`, `SV_Init`; `WinQuake/host.c`, `Host_InitLocal`; the
`cvar_t` declarations of `sv_phys.c`, `sv_user.c`, `pr_cmds.c` and `host.c`.

### Behaviour

- **PHYS-12.1** A world has the settings `SV_Init` and `Host_InitLocal` register, with the defaults
  they are declared with: The settings and their values are:
  - `sv_maxvelocity` 2000, `sv_gravity` 800, `sv_friction` 4, `edgefriction` 2 and `sv_stopspeed`
    100;
  - `sv_maxspeed` 320, `sv_accelerate` 10, `sv_idealpitchscale` 0.8, `sv_aim` 0.93 and `sv_nostep`
    0;
  - `host_framerate` 0, `host_speeds` 0, `sys_ticrate` 0.05 and `serverprofile` 0;
  - `fraglimit` 0, `timelimit` 0, `samelevel` 0 and `noexit` 0;
  - `developer` 0, `pausable` 1 and `temp1` 0;
  - besides these, `skill`, `deathmatch`, `coop` and `teamplay` (BUILTIN-11.8).

  `cvar` reads them and `cvar_set` changes them.
- **PHYS-12.2** The physics read a setting's value where id's code reads `<setting>.value`
  (its text read by `Q_atof`, BUILTIN-11.7), each frame: `sv_gravity` (PHYS-6.4),
  `sv_maxvelocity` (PHYS-6.3), `sv_friction`, `edgefriction` and `sv_stopspeed` (PHYS-9.3),
  `sv_maxspeed` and `sv_accelerate` (PHYS-9.2, PHYS-9.4, PHYS-9.5), `sv_idealpitchscale`
  (NET-4.2), `sv_aim` (WORLD-8.8) and `sv_nostep`, which ends `SV_WalkMove` before it tries
  to step up (PHYS-8.3). A progs that sets one, as `worldspawn` sets `sv_gravity` to 100 on
  e1m8, changes the game from then on.
- **PHYS-12.3** The settings belong to the host, not the level: a level change or a restart
  keeps them as they were (`Cvar_Set` writes the process's `cvar_t`).
- **PHYS-12.4** `PR_Init` registers eleven settings the engine does not read, for the progs to
  keep values in, each "`"0"`": `nomonsters`, `gamecfg`, `scratch1` to `scratch4`,
  `savedgamecfg` and `saved1` to `saved4`, the last five archived ("`cvar_t saved1 = {"saved1",
  "0", true};`", `WinQuake/pr_edict.c`), so the configuration keeps them (INPUT-4.1). uHexen2
  registers the same (`engine/h2shared/pr_edict.c`); QuakeWorld's server has none of them, its
  `QW/server/pr_edict.c` registering no setting, so there `cvar` of one returns 0 (QW-7.6).

## PHYS-13 The console

**Source:** `WinQuake/cmd.c`, `Cbuf_Execute`, `Cmd_ExecuteString`, `Cmd_Wait_f`,
`Cmd_Echo_f`, `Cmd_Alias_f`, `Cmd_Exec_f`, `Cmd_StuffCmds_f`, `Cmd_ForwardToServer`;
`WinQuake/cvar.c`, `Cvar_Command`, `Cvar_FindVar`, `Cvar_SetValue`; `WinQuake/host_cmd.c`,
`Host_InitCommands` and the commands it adds; `WinQuake/pr_edict.c`, `ED_Print`,
`ED_PrintEdicts`, `ED_PrintEdict_f`, `ED_Count`, `PR_ValueString`; `WinQuake/pr_exec.c`,
`PR_Profile_f`, `PR_ExecuteProgram`; `WinQuake/common.c`, `COM_Path_f`; `WinQuake/cl_main.c`
and `WinQuake/net_main.c` for `_cl_name`, `_cl_color` and `hostname`.

The console runs the text a person types, or the progs' `localcmd` adds, on the single-player
host: a client and a server in one process (`cmd_source == src_command`).

### Behaviour

- **PHYS-13.1** `Cbuf_Execute` runs the buffer a line at a time until it is empty. A line ends at a
  line feed. It also ends at a `;` when the `"` counted from the start of the buffer are even (a `;`
  inside a quoted string does not end it). `Cmd_ExecuteString` splits the line with
  `Cmd_TokenizeString` (PHYS-11.1) and does nothing with no words; else the first word, ASCII
  case-insensitively, names a command; failing that an alias (PHYS-13.12); failing that a setting
  (PHYS-13.3). The commands are `cmd.c`'s (`stuffcmds`, `exec`, `echo`, `alias`, `cmd`, `wait`),
  `Host_InitCommands`' and `PR_Init`'s and `COM_Init`'s debug prints. `echo` prints each argument
  and a space, then a line feed.
- **PHYS-13.2** **Withdrawn** 2026-12-11: it said the preview host has no command-line `+`
  commands for `stuffcmds` to run; replaced by PHYS-13.12 and PHYS-13.13.
- **PHYS-13.3** A first word that is no command or alias names a setting by its exact name
  (`Q_strcmp`): alone it prints `"<name>" is "<text>"`, with arguments the first becomes its
  text. A word that is none of these prints `Unknown command "<word>"`.
- **PHYS-13.4** `god`, `notarget`, `fly`, `noclip`, `give`, `kill`, `pause`, `say`, `say_team`,
  `tell` and `ping` from the console go to the server (`Cmd_ForwardToServer`) as a string command
  (PHYS-11.1). That is the command's name and a space, then `Cmd_Args` when there is an argument and
  a line feed when there is none. `cmd` sends only its arguments, or a line feed. With no connection
  each prints `Can't "<name>", not connected`. `name` alone prints `"name" is "<_cl_name>"`. Else
  the one argument, or with more `Cmd_Args`, is cut to 15 bytes and becomes `_cl_name` unless it
  already is. When connected the command then goes to the server as above (the server gets the cut
  name only when it was `Cmd_Args`, which `newName[15] = 0` wrote into). `color` alone prints
  `"color" is "<top> <bottom>"` from `_cl_color` and the usage `color <0-13> [0-13]`; else it reads
  the colours as PHYS-11.7 does and sets `_cl_color` to `top * 16 + bottom` printed with `%f`
  (`Cvar_SetValue`), and when connected forwards the command. `_cl_name` starts as "player",
  `_cl_color` as "0" and `hostname` as "UNNAMED".
- **PHYS-13.5** **Withdrawn** 2026-11-27: it gave `status` one slot, `(1 max)`, and said
  `kick` from the console changed nothing; both now follow the server's slots. Replaced by
  PHYS-13.10 and NET-7.6.
- **PHYS-13.6** `map <name>`, `changelevel <name>` (exactly one argument, else its usage
  "changelevel <levelname> : continue game on a new level"), `restart`, `save <name>` and
  `load <name>` (exactly one argument, else "save <savename> : save a game" and "load
  <savename> : load a game"), and `quit` are carried out by the host. `save` refuses a name
  holding `..` with "Relative pathnames are not allowed.". The buffer stops at such a command
  and the rest of it runs once the host has carried it out. The frame that met it runs no
  server frame and gives back its `rand ()` draw: id runs the command and then the server
  frame in one host frame with one draw, and the host runs that server frame once it has
  acted.
- **PHYS-13.7** `edict <n>` (`Q_atoi`) prints `ED_Print` of edict `n`, or "Bad edict number" for an
  `n` at or past `num_edicts`; `edicts` prints "`<num_edicts>` entities" and each edict. `ED_Print`
  prints "FREE" for a free edict. Else it prints an empty line and `EDICT <n>:`. It then goes
  through each field def after the first whose name's second last byte is not `_` and whose slots
  (three for a vector, else one) are not all zero. For each it prints the name padded with spaces to
  15 bytes and its `PR_ValueString`, which is one of:
  - a string's text;
  - `entity <n>`, `<function>()`, `.<field>` or `void`;
  - a float `%5.1f` or a vector `'%5.1f %5.1f %5.1f'`;
  - `pointer` or `bad type <n>`.

  `edictcount` prints `num_edicts`, `active`, `view`, `touch` and `step`, each `:%3i`: the edicts,
  those in use, those with a `model`, a `solid` and `movetype` `MOVETYPE_STEP`. `profile` prints the
  ten functions that ran the most statements since it last ran (`pr_xfunction->profile++` for each
  statement), most first and the first of equals by index. For each it prints `%7i` of the count and
  the name. It then sets every count to 0. `path` prints "Current search path:" and each element, an
  archive as `<file> (<n> files)`.
- **PHYS-13.8** **Withdrawn** 2026-11-21: it listed `demos`, `startdemos` and `stopdemo` among
  the commands the preview host lacks because it played no demos; it plays them now
  (CLIENT-10.11 to CLIENT-10.13). Replaced by PHYS-13.9.
- **PHYS-13.9** **Withdrawn** 2026-11-27: it said `kick` does nothing, and the console's `kick`
  now drops the client it names (NET-7.6). Replaced by PHYS-13.11.
- **PHYS-13.10** `status` prints what NET-7.6 says, for every slot. `version` prints
  `Version 1.09` and an `Exe:` line. `prespawn`, `spawn` and `begin` print "`<name>` is not
  valid from the console". `kick` from the console drops the client it names, as NET-7.6 says.
- **PHYS-13.11** Where the preview host differs from id's host, deliberately: The differences from
  id's are:
  - `version`'s `Exe:` line names QuakeC Studio and its version instead of the build's `__TIME__`
    and `__DATE__`.
  - `status` prints the connected time as `0:00:00`, since id's is `Sys_FloatTime`'s wall clock.
  - `edict` with an `n` below 0 prints "Bad edict number", where id's `ED_PrintNum` reads outside
    the edicts.
  - A field name of one byte is printed, where id's `name[strlen(name)-2]` reads before it.
  - `map` with no name does nothing, where id's spawns `maps/.bsp` and fails.
  - The profile counts do not wrap at `2^31`.

  `connect`, `reconnect`, `changelevel2`, `please`, `viewmodel`, `viewframe`, `viewnext`, `viewprev`
  and `mcache` are not part of the preview host, which has no remote server, and print `Unknown
  command`. The demo commands are CLIENT-10's.
- **PHYS-13.12** `wait` stops the buffer after its line; the rest runs in the next frame. `alias`
  does this:
  - With no name it prints "Current alias commands:" and `<name> : <text>` for each, the newest
    first.
  - With a name of 32 bytes or more it prints "Alias name is too long".
  - Else the alias's text is each argument after the name followed by a space, then a line feed. It
    replaces the text of an alias of exactly that name (`strcmp`), or is added first.

  An alias runs by putting its text before the rest of the buffer (`Cbuf_InsertText`), and is found
  ASCII case-insensitively. `exec <file>` prints "couldn't exec `<file>`" when the file is not
  found, else "execing `<file>`" and puts the file's text before the rest of the buffer; with other
  than one argument it prints its usage, "exec <filename> : execute a script file".
- **PHYS-13.13** `stuffcmds` runs the command line's `+` commands (`Cmd_StuffCmds_f`,
  `WinQuake/cmd.c`). The words after the program's name are joined with a space between each. The
  text from each `+` to the next `+` or `-` character, or the end, is a line of the text put before
  the rest of the buffer: "`for (j=i ; (text[j] != '+') && (text[j] != '-') && (text[j] != 0) ;
  j++)`". A `-` inside a command's argument so ends it. WinQuake's prints "stuffcmds : execute
  command line parameters" and runs nothing when given an argument; QuakeWorld's (`QW/client/cmd.c`)
  has no such check. The preview host's command line is its engine words: `--basedir`, `--game`,
  `--rogue` and `--hipnotic` as `-basedir`, `-game`, `-rogue` and `-hipnotic`, then the words after
  `--`; the map it starts on is the host's own (INPUT-3.7).
- **PHYS-13.14** A level whose spawn functions, settling or first client's connection stop in the
  QuakeC does not end the host. id's `PR_RunError` ends in `Host_Error` (`WinQuake/host.c`), which
  prints "`Con_Printf ("Host_Error: %s\n",string);`", shuts the server down "`if (sv.active)
  Host_ShutdownServer (false);`", disconnects the client and returns to the host loop, "`longjmp
  (host_abortserver, 1);`", with the console still taking commands. The preview host prints
  "`Host_Error: `" and the load's message (BRIDGE-3.4). It keeps the level loaded with its server
  stopped, as a failed frame stops it (BRIDGE-3.3): no frame runs, no client connects and the IDE
  hears `qc/error`. The console and the menu go on, so a `map`, `load` or menu's new game starts
  another level. A map that cannot be read at all still stops the first level's load with its error.
  So does a stopped spawn in a host started with no startup script (headless, a view script,
  `--timerefresh`), which has no one at its console to start another. With the server stopped,
  `Host_ShutdownServer`'s "`sv.active = false;`" holds for the commands and builtins that read it.
- **PHYS-13.15** With no server, `changelevel` refuses: "`if (!sv.active || cls.demoplayback)
  { Con_Printf ("Only the server may changelevel\n"); return; }`" (`Host_Changelevel_f`,
  `WinQuake/host_cmd.c`), as Hexen II's `changelevel2` does, and `restart` does nothing: "`if
  (cls.demoplayback || !sv.active) return;`" (`Host_Restart_f`). `map` starts a new game, and
  takes the keys from the console and the menu: "`key_dest = key_game; // remove console or
  menu`" (`Host_Map_f`); a level change leaves them where they are.

## Constants

| Name | Value | Source |
| --- | --- | --- |
| `PHYS_GRAVITY` | 800 | `WinQuake/sv_phys.c`, `sv_gravity = {"sv_gravity","800"}` |
| `PHYS_MAXVELOCITY` | 2000 | `WinQuake/sv_phys.c`, `sv_maxvelocity = {"sv_maxvelocity","2000"}` |
| `PHYS_FRICTION` | 4 | `WinQuake/sv_phys.c`, `sv_friction = {"sv_friction","4"}` |
| `PHYS_STOPSPEED` | 100 | `WinQuake/sv_phys.c`, `sv_stopspeed = {"sv_stopspeed","100"}` |
| `PHYS_STOP_EPSILON` | 0.1 | `WinQuake/sv_phys.c`, `#define STOP_EPSILON 0.1` |
| `PHYS_MAX_CLIP_PLANES` | 5 | `WinQuake/sv_phys.c`, `#define MAX_CLIP_PLANES 5` |
| `PHYS_BUMPS` | 4 | `WinQuake/sv_phys.c`, `numbumps = 4` in `SV_FlyMove` |
| `PHYS_BOUNCE` | 1.5 | `WinQuake/sv_phys.c`, `backoff = 1.5` in `SV_Physics_Toss` |
| `PHYS_MAXSPEED` | 320 | `WinQuake/sv_user.c`, `sv_maxspeed = {"sv_maxspeed", "320"}` |
| `PHYS_ACCELERATE` | 10 | `WinQuake/sv_user.c`, `sv_accelerate = {"sv_accelerate", "10"}` |
| `PHYS_EDGEFRICTION` | 2 | `WinQuake/sv_user.c`, `sv_edgefriction = {"edgefriction", "2"}` |
| `PHYS_ROLLANGLE`, `PHYS_ROLLSPEED` | 2, 200 | `WinQuake/view.c`, `cl_rollangle`, `cl_rollspeed` |
| `PHYS_STEPSIZE` | 18 | `WinQuake/sv_phys.c`, `#define STEPSIZE 18` before `SV_WalkMove` |
| `PHYS_MAXFPS` | 72 | `WinQuake/host.c`, `realtime - oldrealtime < 1.0/72.0` in `Host_FilterTime` |
