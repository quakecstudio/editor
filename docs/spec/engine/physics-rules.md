# The rules in which the engines' physics differ

Prefix: `PRULE` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Quake's, QuakeWorld's and Hexen II's servers and FTEQW all move things by one design, id's. This
file names each rule in which they differ, and says which engine takes which variant. One physics
frame that reads these rules can then stand in for all of them (`P8-09` and `P8-10` in
[`plan/`](../../../plan/README.md)). A behaviour that is in no statement here is the same in every
engine.

The four sources are read at these commits:

- `WinQuake/sv_phys.c`, `WinQuake/world.c`, `QW/server/sv_phys.c`, `QW/server/world.c` and
  `QW/client/pmove.c` of id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`;
- `engine/hexen2/sv_phys.c` and `engine/hexen2/world.c` of
  sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`;
- `engine/server/sv_phys.c`, `engine/server/world.c`, `engine/server/sv_user.c` and
  `engine/common/pmove.c` of fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`.

Each function that was compared, with its rule, is in the table of
[ADR-0037](../../adr/0037-game-profile.md#the-engines-physics-function-by-function). The behaviour
itself is written in the statements that each rule names. Below, an "engine" is the engine of a
game and engine pair (ENGT-3.16):

- "Quake's" is every engine for Quake but FTEQW. They run WinQuake's physics here.
- "QuakeWorld's" is id's QuakeWorld server.
- "Hexen II's" is uHexen2.

## PRULE-1 Rules of the three games' own engines

**Source:** the id and uHexen2 files above.

### Behaviour

- **PRULE-1.1** The speed limit, `SV_CheckVelocity`. Quake's and QuakeWorld's hold each part of the
  velocity to `sv_maxvelocity` (PHYS-6.3). Hexen II's holds its length (H2-12.3).
- **PRULE-1.2** Thinks in a frame, `SV_RunThink`. Quake's and Hexen II's run one (PHYS-2.1,
  H2-12.10). QuakeWorld's thinks again until the next think is past the frame (QW-6.1).
- **PRULE-1.3** Gravity, `SV_AddGravity`. Quake's and Hexen II's read `sv_gravity` each time and
  scale it by the entity's `gravity` field (PHYS-6.4). QuakeWorld's reads the level's
  `movevars.gravity`, with no scale (QW-6.2).
- **PRULE-1.4** A tossed entity on the ground that moves up, `SV_Physics_Toss`. In Quake's and Hexen
  II's it stays (PHYS-4.1). In QuakeWorld's it leaves the ground and moves (QW-6.3).
- **PRULE-1.5** The order of the frame, `SV_Physics`. Quake's and Hexen II's run every edict in turn
  in each host frame, the clients among them (PHYS-1.2). QuakeWorld's differs in these:
  - It waits for a clock of its own (QW-5.2).
  - It leaves the clients to their packets (QW-5.3).
  - It runs an edict once for each value of the clock (QW-5.4).
  - It runs the entity that `newmis` names at once, `SV_RunNewmis` (QW-5.5).
- **PRULE-1.6** What a pusher does to an entity in its way, `SV_PushMove`. Quake's and Hexen II's
  move the entity by a trace and advance `ltime` before the push (PHYS-3.2 to PHYS-3.5).
  QuakeWorld's `SV_Push` adds to its origin with no trace and may leave it where it was. `ltime`
  advances only after a push that was not blocked (QW-6.4, QW-6.5).
- **PRULE-1.7** A pusher moved by its own think, `SV_Physics_Pusher`. In QuakeWorld's it pushes the
  others along that move (QW-6.6). In Quake's and Hexen II's it does not.
- **PRULE-1.8** A pusher with an `avelocity`. Hexen II's turns, and carries what rides it, in
  `SV_PushRotate` (H2-12.5). Quake's and QuakeWorld's do not turn it.
- **PRULE-1.9** The player's move. Quake's and Hexen II's move the player in the frame, in
  `SV_Physics_Client` and `SV_WalkMove` (PHYS-8). QuakeWorld's moves it by each command, in
  `PlayerMove` (QW-10). Hexen II's also has `SV_FlyExtras` for a player that flies or swims (H2-12.6).
- **PRULE-1.10** The movetypes that `SV_Physics` knows. Quake's and QuakeWorld's stop the server at
  `MOVETYPE_BOUNCEMISSILE`, `MOVETYPE_PUSHPULL` and `MOVETYPE_SWIM` (PHYS-1.2, QW-5.4). Hexen II's
  moves all three (H2-12.1, H2-12.7).
- **PRULE-1.11** How an entity is traced and where it stops, `SV_PushEntity`. Hexen II's keeps a
  swimmer in water, leaves a bouncer that starts in solid where it was, and lets a `SOLID_PHASE`
  entity through monsters and walkers (H2-12.4). Quake's and QuakeWorld's have none of these cases
  (PHYS-3.6).
- **PRULE-1.12** A move chain. Hexen II's moves up to ten entities with the one that leads their
  `movechain` (H2-12.2). Quake's and QuakeWorld's have no chains.
- **PRULE-1.13** The sounds of a splash, `SV_CheckWaterTransition`, and of a landing,
  `SV_Physics_Step`. Quake's and QuakeWorld's start `misc/h2ohit1.wav` and `demon/dland2.wav`
  (PHYS-4.4, PHYS-5.1). Hexen II's starts `misc/hith2o.wav` and `fx/thngland.wav`, and none for a
  monster's landing (H2-12.8, H2-12.9).
- **PRULE-1.14** The contents of a current, `SV_PointContents`. Quake's and Hexen II's read it as
  water (WORLD-2.2). QuakeWorld's keeps it (QW-6.7).
- **PRULE-1.15** The hull of a brush model, `SV_HullForEntity`. Quake's and QuakeWorld's pick one of
  three by the box's width (WORLD-1.4). Hexen II's picks one of six by its size, or the one that the
  mover's `hull` names (H2-11.2). Its `SV_ClipToLinks` gives the entity that is hit as the mover, so
  there the hull is the one that the brush model's own `hull` names (H2-11.4).
- **PRULE-1.16** A brush model with angles, `SV_LinkEdict` and `SV_ClipMoveToEntity`. Hexen II's
  links it with a box that holds it at any angle, and clips a move in its frame (H2-11.5). Quake's
  and QuakeWorld's take no account of its angles (WORLD-4.1, WORLD-6.2).
- **PRULE-1.17** The order of an area node's children, `SV_ClipToLinks` and `SV_TouchLinks`. Quake's
  and QuakeWorld's go down the front one first (WORLD-6.6, WORLD-7.5). Hexen II's goes down the back
  one first (H2-11.4).
- **PRULE-1.18** The distance of a point from a plane that is not axial, `SV_HullPointContents` and
  `SV_RecursiveHullCheck`. Quake's and QuakeWorld's take it in `float` (WORLD-2.1). Hexen II's takes
  it in `double` (H2-11.3). The normal of a plane hit from behind then has -0 where Quake's has +0.
- **PRULE-1.19** A slide with no velocity, `SV_FlyMove`. Quake's and Hexen II's end before the
  first trace, so nothing blocks them (PHYS-7.1). QuakeWorld's traces from where the entity stands.
  One that is all in solid is then blocked, 3.
- **PRULE-1.20** A touch that unlinks the next trigger, `SV_TouchLinks`. Hexen II's goes on to the
  trigger after that one (H2-11.7). Quake's and QuakeWorld's follow the cleared link, which is
  undefined, and ours ends that list there (WORLD-6.7).

## PRULE-2 FTEQW's variants

**Source:** the FTEQW files above.

FTEQW runs all three games. It keeps id's rule as one branch and picks the branch by a setting or
by the game, `progstype`. A statement gives the variant that FTEQW's default settings pick, and the
setting that picks another.

### Behaviour

- **PRULE-2.1** Which player's move, `SV_NQPhysicsUpdate`. `sv_nqplayerphysics` is `auto`, which is
  settled in this order:
  - A program with `SV_RunClientCommand` has QuakeWorld's move (PRULE-1.9).
  - A program with `SV_PlayerPhysics` has Quake's, in the frame.
  - A QuakeWorld program has QuakeWorld's.
  - Any program has QuakeWorld's when the server is not dedicated and has more than one client slot.
  - Any other has Quake's.
- **PRULE-2.2** The speed limit, `WPhys_CheckVelocity`. With Quake's player's move it is Quake's, and
  with QuakeWorld's it is Hexen II's (PRULE-1.1). `sv_maxvelocity` is 10000, where the other engines
  have 2000. A toss is limited before its think, where the others limit it after.
- **PRULE-2.3** Thinks in a frame, `WPhys_RunThink`. For all three games it is QuakeWorld's
  (PRULE-1.2), but it also stops when the new `nextthink` is not later than the think that set it.
  With `sv_gameplayfix_multiplethinks` 0 it is Quake's.
- **PRULE-2.4** Gravity, `WPhys_AddGravity`. It pulls along the entity's `gravitydir`, or the
  program's own direction when that is 0. The entity's `gravity` scales it. With no `gravity` the
  scale is 1, or 0.5 for `MOVETYPE_BOUNCEMISSILE`. The floor and step tests of every mover use the
  same direction.
- **PRULE-2.5** A tossed or stepping entity on the ground, `WPhys_Physics_Toss` and
  `WPhys_Physics_Step`. It leaves the ground when it moves away from it at 1/32 or more.
- **PRULE-2.6** A bounce, `WPhys_Physics_Toss`. `bouncefactor` and `bouncestop` replace 0.5 and 60
  when they are not 0. `bouncestop` is then a share of gravity. `MOVETYPE_BOUNCEMISSILE` bounces as
  Hexen II's does, but in a program for the rerelease it is `MOVETYPE_BOUNCE` with gravity.
- **PRULE-2.7** A toss that does not move, `WPhys_Physics_Toss`. It is linked only when it is solid
  and has a `nextthink`, and it touches nothing by a trace.
- **PRULE-2.8** What a pusher does to an entity in its way, `WPhys_Push`. It is QuakeWorld's
  (PRULE-1.6) with these differences:
  - The box that the push covers is 1/32 wider on each side.
  - An entity still stuck is tried 1/8 further along the push.
  - An entity that stands on something else loses `FL_ONGROUND`.
  - A pusher whose `skin` is below 0 is contents and not solid. It carries and never blocks.
  - `MOVETYPE_FOLLOW` and `MOVETYPE_ANGLENOCLIP` are not pushed.
- **PRULE-2.9** A pusher moved or turned by its own think, `WPhys_Physics_Pusher`. It pushes as
  QuakeWorld's does (PRULE-1.7), for all three games.
- **PRULE-2.10** A pusher with an `avelocity`, `WPhys_PushAngles`. It turns, and carries what rides
  it, for all three games. This is not Hexen II's `SV_PushRotate`:
  - Each carried entity turns by all three angles.
  - It is tried moved, then where it was, then by a trace, then 1/8 off on every axis.
  - After a push that was not blocked, everything that moved touches its triggers.

  In a program for the rerelease the pusher does not turn.
- **PRULE-2.11** A slide, `WPhys_FlyMove`. It differs from Quake's (PHYS-7) in these:
  - No velocity does not end it before its first trace, as in QuakeWorld's (PRULE-1.19).
  - A plane within 0.01 of the first one is passed over.
  - The crease of two planes is normalized.
- **PRULE-2.12** A stepping entity, `WPhys_Physics_Step`. One with `FL_SWIM` falls while its
  `waterlevel` is 0. Its water is checked only when it moved. `sv_sound_land` and
  `sv_sound_watersplash` name the sounds, Quake's for all three games. A Hexen II monster lands
  without one.
- **PRULE-2.13** A player's walk in the frame, `WPhys_WalkMove`. It differs from Quake's (PHYS-8.3)
  in these:
  - Any floor sets `FL_ONGROUND`, unless the player moves away from it.
  - A step that makes no progress goes back to the move without it, with no `SV_TryUnstick`.
  - A `MOVETYPE_FLY` player walks this way too, where Quake's slides.
  - `pm_airstep` lets it step up in the air, and `sv_gameplayfix_stepdown` step down.
- **PRULE-2.14** A player's water, `WPhys_CheckWater`. It counts the contents of every brush model
  and not the world's alone. A ladder's contents with a wall 24 ahead set `PMF_LADDER`, which stops
  gravity.
- **PRULE-2.15** The order of the frame, `SV_Physics` and `World_Physics_Frame`. Every edict runs in
  turn. A client runs among them with Quake's player's move, and by its packets with QuakeWorld's.
  `newmis` runs at once for a program that has it, and the frame's time is then put back. A run is at
  least `sv_mintic` and at most `sv_maxtic`, and up to `sv_limittics` runs catch up. With Quake's
  player's move the least is 0.013 seconds. `EndFrame` runs last.
- **PRULE-2.16** The movetypes, `WPhys_RunEntity`. It knows Hexen II's for all three games
  (PRULE-1.10), and `MOVETYPE_FOLLOW`, `MOVETYPE_ANGLENOCLIP`, `MOVETYPE_FLY_WORLDONLY`,
  `MOVETYPE_WALK` for any entity and `MOVETYPE_PHYSICS`. `MOVETYPE_H2PUSHPULL` steps in Hexen II and
  pushes in the others. An unknown movetype does nothing, where the others stop the server. An entity
  with `customphysics` runs that function in place of its movetype.
- **PRULE-2.17** How an entity is traced and where it stops, `WPhys_PushEntity`. A `MOVETYPE_H2SWIM`
  entity stays in water, slime and lava, for all three games. A `SOLID_PHASEH2` one passes monsters
  and walkers in Hexen II alone. A bouncer that starts in solid is moved as any other.
- **PRULE-2.18** A move chain, `WPhys_MoveChain`. It moves up to 16 entities, for all three games,
  and links each one.
- **PRULE-2.19** Portals. A move that hits a `SOLID_PORTAL` entity goes on from the other side, with
  its velocity turned by the portal's `camera_transform`, in `WPhys_PortalTransform` and
  `PM_PortalTransform`. `World_PortalCSG` opens the world behind it. No other engine has them.
- **PRULE-2.20** What a move hits, `World_Move`. The solidity and flags of the mover make a mask of
  contents, and `hitcontentsmaski` replaces it. `dimension_hit` and `dimension_solid` must share a
  bit. `SOLID_CORPSE` is passed by players and corpses, but not in Hexen II. A `SOLID_NOT` entity or
  a trigger is tested for being stuck with `MOVE_NOMONSTERS`, in `World_TestEntityPosition`. The
  others test every entity with `MOVE_NORMAL` (WORLD-7.6).
- **PRULE-2.21** The nearest hit, `World_ClipToLinks`. A trace replaces the one so far only when its
  fraction is less. One that starts in solid and went as far only adds its `startsolid`, `allsolid`
  and contents. The search goes on when the trace so far is all in solid. The others are WORLD-7.3
  and WORLD-7.4.
- **PRULE-2.22** The hull of a brush model, `World_Move`. The mover's `hull` names the world's hull in
  each game. Without one the box's size picks it. Against any other brush model the size always picks
  it. With `sv_compatiblehulls` 0 the hull whose box is nearest in size is taken for the world.
- **PRULE-2.23** A brush model with angles, `World_LinkEdict` and `World_TransformedTrace`. It is
  linked and clipped as Hexen II's (PRULE-1.16), for all three games, at any angle but 0.
- **PRULE-2.24** Where an entity is linked, `World_LinkEdict`. A grid of 128 by 128 cells takes the
  place of the area nodes (WORLD-5). A `SOLID_NOT` entity is linked too, unless
  `sv_gameplayfix_nolinknonsolid` is 0. An item's box is 1 taller at each end, where Quake's is not
  (WORLD-6.2).
- **PRULE-2.25** Which triggers are touched, `World_TouchAllLinks`. The triggers are listed first, up
  to 2048, and then touched from the last to the first. `SOLID_BSPTRIGGER` is touched only by an
  entity inside its brushes. The others walk the lists as they touch (WORLD-6.6, WORLD-6.7).
- **PRULE-2.26** QuakeWorld's player's move, `PM_PlayerMove`. It differs from id's (QW-10) in these:
  - It moves along `gravitydir`, and knows `PM_FLY`, `PM_6DOF`, `PM_WALLWALK` and ladders.
  - A step in water is a slide with a step up, `PM_StepSlideMove`, not a press down from above.
  - Off the ground at more than 1000 a second it steps up too.
  - On the ground gravity is not added, unless `pm_slidefix` is set.
  - A water jump is timed in each move, and not only while the button is held.
  - A water jump looks for the edge by lines, `PM_CheckWaterJump`, and not by points.
  - A player in solid is tried further out, then up a step, and last at its old place,
    `PM_NudgePosition`.
  - A slope found under the player is followed down to look for a floor, `PM_CategorizePosition`.
  - A spectator with no speed to add still moves, `PM_SpectatorMove`, where id's stops. One of type
    `PM_OLD_SPECTATOR` stops as id's does.
- **PRULE-2.27** `PM_PlayerMove` has settings that no other engine has. Each is empty by default:
  - Empty is off for `pm_bunnyspeedcap`, `pm_ktjump`, `pm_slidefix`, `pm_airstep`, `pm_pground`,
    `pm_stepdown`, `pm_walljump`, `pm_slidyslopes`, `pm_bunnyfriction` and `pm_autobunny`.
  - Empty is id's 60 for `pm_watersinkspeed`.
  - Empty is id's 2 for `pm_edgefriction`, and the edge is then looked for with a box as id's does.
    A value looks for it with a line.
  - Empty is 4 for `pm_flyfriction`. It applies to `PM_FLY` and `PM_6DOF`, which id's does not have.
- **PRULE-2.28** What the program is told, `WPhys_Impact` and `SVPR_Event_Think`. The `trace_` globals
  are set before each touch. An entity with a `nextthink` and no `think` has a line printed about it,
  where the other engines run function 0 and stop. A program with no `StartFrame` runs none.
- **PRULE-2.29** How far a velocity goes in a frame, `VectorMA` and `VectorScale`. They are macros, so
  the time stays a `double` and a place is rounded once. In the others the time is a `float`.
- **PRULE-2.30** A monster's step, `World_movestep` and `World_CheckBottom`. It goes along the
  monster's own `gravitydir`, and up or down by `pm_stepheight`, where the others have 18 (MOVE-2.2).
  A swimmer that would leave the water tries again without the climb to its enemy, in all three games.
  A Hexen II monster with `FLH2_NOZ` or `FLH2_HUNTFACE` walks though it flies (H2-14.2). Its
  `FL_SET_TRACE` does nothing (H2-14.4). The return of `movetogoal` is not set (H2-14.5).
