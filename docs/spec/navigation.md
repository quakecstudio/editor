# Navigation

Prefix: `NAV` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how a player gets round a level: a bot, an agent and the smoke test's player alike
([ADR-0036](../adr/0036-one-navigation-system.md)). It is this project's design, not engine
behaviour. The prior art is Quake III Arena's Area Awareness System
(`id-Software/Quake-III-Arena@dbe4ddb10315479fc00086f08e25d968b4b43c49`, `code/bspc/` and
`code/botlib/`), which cuts a level into areas and links them by moves. Implemented by `qs-nav`.
[`../design/navigation.md`](../design/navigation.md) says how the parts of it fit together. Read that
first.

## NAV-1 Areas

**Source:** this design, after `code/bspc/aas_create.c` (`AAS_Create`).

### Behaviour

- **NAV-1.1** The areas of a level are the leaves of its world's hull 1 that are not `CONTENTS_SOLID`.
  That is the hull a player moves in (WORLD-1.2, WORLD-1.4). Quake III makes such a tree for its areas:
  it expands each brush by the player's box (`AAS_ExpandMapBrush`). A Quake map's hull 1 was expanded so
  by `qbsp`. Each area is convex, so a player in it goes to any other point of it in a straight line.
- **NAV-1.2** A point is in the area of the leaf that `SV_HullPointContents` comes to from the
  player's origin there (WORLD-2.1). A point in solid is in no area.
- **NAV-1.3** A floor of an area is where the area is over a plane of the hull and solid is under it,
  and the plane's normal, on the area's side, points up by more than 0.7, as a player stands on no
  steeper one (PHYS-7.2). Its corners are where the player's origin is as it stands there, not where
  its feet are.
- **NAV-1.4** What a player falling from a point stops on is the first solid straight below its
  origin in hull 1. In a point in solid it falls nowhere.
- **NAV-1.5** A map with no hull 1, or whose clipnodes are no tree, has no areas. Neither has one
  whose floors come to more than 4,000,000 pieces.
- **NAV-1.6** A player goes between floors, not areas. One area may be over two floors with a pit
  between them, so a straight line in it is no way to walk. A floor is flat and has no gap, so a
  player walks from any point of it to any other. Quake III cuts such an area in two instead
  (`AAS_GravitationalSubdivision`).
- **NAV-1.7** A player stands on the floor that is no more than 20 units below its origin's place on
  it, in one of the areas over that place, and that the place is on or at most 1 unit outside. Of
  several it is the one the place is farthest inside.
- **NAV-1.8** A player swims where the point 1 above its feet and the middle of its box are both in
  water, slime or lava (PHYS-8.4), as the world's hull 0 has them, and its box fits. There it
  goes between points of the liquid, not floors: one in each cube of 48 units on a side in which it
  swims at the cube's middle, or else at a point off that by 16 aside, or by 8, 16 or 23 up or down, or
  by several of these. Two cubes side by side may have places that the player does not swim straight
  between, as at the mouth of a low passage. They get one more place, a point of either cube that it
  swims straight to from both. When there is none, they get two: a point of each cube, straight across
  from each other. A swimmer is at the nearest of these, in its cube or one of the 26 round it, that it
  swims straight to. A level has at most 200,000 of them.

## NAV-2 Moves proposed

**Source:** this design, after `code/botlib/be_aas_reach.c`
(`AAS_Reachability_Step_Barrier_WaterJump_WalkOffLedge`, `AAS_Reachability_Jump`).

### Behaviour

- **NAV-2.1** A move leads from a place on one floor to a place on another. It is made in one
  of these ways:
  - a walk, whose end is at most a step, 18, above or below its start;
  - a jump, up more than a step and at most 45;
  - a fall, down more than a step;
  - a leap, a running jump over a drop;
  - a swim, through a liquid;
  - a climb out of a liquid, over a rim;
  - a ride, on a thing that moves (NAV-5.4).
- **NAV-2.2** Moves are proposed from points along each edge of each floor, one for each 48 units of the
  edge, and at least one and at most 8. A walk, a jump or a fall starts 12 units back from the point,
  or 4 or 1 where the player does not stand on the same floor 12 back. A leap starts 40 units back
  from it, or 24, 10 or 3, for the player to run at the edge.
- **NAV-2.3** Out over each point of an edge, 2, 8, 16 and 24 units, the player is put at the lowest of
  these heights over the edge at which it fits: 1, a step, a jump. The move goes to where it comes down
  from there, when that is on another floor and no more than a jump up. The way back between the same
  two places is proposed too, as a narrow floor's edge may lie between the points of a wide one's.
  A jump ends 8 units further in when the floor goes on there. On the very edge of a ledge a player
  that has struck its side slips off again.
- **NAV-2.4** A leap is proposed from a point of an edge past which the floor drops by more
  than a step and a unit, 19. It goes to the nearest of these points of another floor that is no more
  than 60 degrees aside of straight out from the edge: 16 units in from the points along its edges (NAV-2.2), beside its
  corners, and its middle. A player at its top speed gets there before it falls to that height, and
  fits along the way at each tenth of the flight. Those to the 14 nearest floors are proposed from each
  point. Quake III's `AAS_Reachability_Jump` goes between the closest points of two floors' edges.
  Under a low ceiling a leap rises no higher than a player fits over the start, looked at each 8 units
  up. Such a leap is shorter.
- **NAV-2.5** Of the moves of one kind between the same two floors that head the same way, the three
  shortest are proposed whose starts are 16 units or more apart. One may fail where another does not.
  The ways are the four of the compass, each move having the nearest. So a doorway with one floor on
  both sides has moves out of each side.
- **NAV-2.6** From each point of a liquid, a swim is proposed to each point in the 26 cubes round it
  that the player swims straight to. From one no more than 64 units under the surface, a climb out is
  proposed in each of 16 directions. It goes to the nearest floor 24, 40, 56 or 72 units across, that
  is under the lowest of 20, 40 and 64 units over a player at the surface at which the player fits,
  and no more than 24 under that player. A fall into a liquid ends where the player first swims.
- **NAV-2.7** Lava past an edge counts as a drop, however shallow it is. So a leap is proposed over it
  (NAV-2.4), and a player that runs at the edge jumps before it (NAV-3.4). For a player that stands in
  lava already it is a floor like any other. The red armour of id's
  `e3m6` lies on an island in lava 16 deep, and leaps are the way off it.
- **NAV-2.8** A leap is proposed only where the player has room to run fast enough for it. The run
  starts 40, 24, 10 or 3 units back from the edge, the first of these where the player stands on the
  floor. From rest it gains `sv_accelerate * sv_maxspeed` units a second in each second, up to
  `sv_maxspeed`. This rule is ours. Quake III's `AAS_Reachability_Jump` starts its jump at the speed
  that the jump needs.
- **NAV-2.9** A leap that enters water ends where the player first swims, not on the floor under the
  water. No leap is proposed into slime or lava. Quake III's `AAS_Reachability_Jump` stops its
  prediction at `SE_ENTERWATER` too, and refuses one that enters the others: "don't enter slime or
  lava and don't fall from too high".
- **NAV-2.10** A leap is proposed only when the player gets across though it leaves the ground a frame of
  a 72nd of a second before the edge (NAV-3.4). At 320 units a second that is up to 4.4 units of its
  way. In id's `e3m7` a leap over lava had 2 units to spare, and the player fell short.
- **NAV-2.11** Two floors share a part of an edge when all of these hold:
  - an edge of the one runs along an edge of the other, from the other side;
  - they do so for 1 unit or more;
  - the floors are at most a step apart in height there.

  When no walk is proposed from the one to the other, or back, one is proposed each way over the middle
  of each such part. The points of NAV-2.2 may all lie beside a short part. Quake III's
  `AAS_Reachability_EqualFloorHeight` (`code/botlib/be_aas_reach.c`) looks for areas that "`have ground
  faces with a common edge`", and its walk goes over the middle of that edge. A gate of id's `e2m7`
  stands where two floors share 40 units of edges 88 long. A player that ran at the gate had no move
  back.

## NAV-3 Moves made

**Source:** this design. Quake III tries a jump before it keeps it (`code/botlib/be_aas_move.c`,
`AAS_PredictClientMovement`), with movement code of its own. Here the game itself makes the move.

### Behaviour

- **NAV-3.1** A move is made from how the player moves now: where it is, taken 24 above its feet
  whatever its game, as a Quake player's origin is; how fast it moves; whether it stands on something;
  and the numbers the level moves it by (BOT-4.29).
- **NAV-3.2** Each frame the player faces the end of the move and runs.
- **NAV-3.3** In the air a player asks for the speed that it lacks to come down at the end: the way
  left over the time that it falls to the end's height, less its velocity. It asks for no more than
  it can gain in one command (PHYS-9.7), since at all its speed it would gain so much in one command
  that it lands past the end or short of it.
- **NAV-3.4** A jump is pressed on the ground while the end is a step or more above or below. A leap
  is pressed once, on the ground, in the last frame of a 72nd of a second before the player is as far
  along the move as the edge, or before the floor under it ends, when it runs beside the move's line
  and that is sooner. It ends where it drops by as much as at the edge that a leap is proposed from
  (NAV-2.4), and not where another floor goes on from it. On a thing that carries the player the edge alone counts. A frame later it may be in the
  air: QuakeWorld looks for the ground after each move (`PM_CatagorizePosition`, `QW/client/pmove.c`).
  The button is held until the player is off the ground, and then let go, as id's `PlayerJump` wants
  it let go before the next jump. While the player still holds it as it lands, it does not press it
  again.
- **NAV-3.5** A move is made once the player stands on the floor that it goes to, wherever on it. A ride
  is made once the player stands on any floor of the thing at that rest, as it goes to the middle on the
  way (NAV-5.7).
- **NAV-3.6** A move is tried in a copy of the game, by the same routine that makes it. The player is
  put at its start, at rest, or for a leap at its top speed. The trial says that the player made the
  move, or where it ended. It ends when the player was sent more than 60 units in a frame and has
  landed, when the level ended, when the player stood still for more than 40 frames and was not in the
  air, or after 160 frames and as many as a run to its end takes. The frames of a flight after its
  first 72 are not counted, up to 20 seconds of them in all, as a wind may let the player down slowly.
  A jump takes fewer than 72, so a player that hops at a ledge too high for it soon gives up. The game
  it was copied from does not change. No one is sent datagrams from the copy, as no one plays it: that
  takes a third of a frame. No breakpoint stops it. A player sent in the first frame was put in
  something solid, as a shut door, and is back where it was before (PHYS-8.7): the move was not tried.
  A trial goes at the pace of the player's own client. QuakeWorld's client sends its commands in
  packets, so there the player's next command begins some frames later and lasts longer than a frame.
  What a player works out about its next command, as where it leaps, it works out for the place where
  that begins.
- **NAV-3.7** A move may be made, and tried, from anywhere on the floor that it starts on and however
  the player moves then. The player first runs straight over the floor to within 8 units of the move's
  start. Something may hold it up (NAV-3.10) no more than 32 units from the start, as a shut door that
  the floor runs under. It then makes the move from where it is. A player whose slide would take it
  past the start in its next command is at the start already. One that is to walk or fall does not
  turn back for a start that it has gone by, no more than 32 units from it. A player at the start of a
  leap that slides more than 60 units a second to a side or back first stops, as it would leave the
  edge beside its line and too slow. It does so only where it has 24 units or more to run before the
  edge, which bring it back to its speed, and where it does not slide over an edge as it stops. In the
  air it hardly gains speed: id's `SV_AirAccelerate` has "`if (wishspd > 30)`", "`wishspd = 30;`"
  (`WinQuake/sv_user.c`).

- **NAV-3.8** A swimmer goes straight to its move's end, and swims up or down until it is within 2 units
  of the end's height. One that climbs out swims up with the jump held until it is out, as id's
  `CheckWaterJump` lifts it over a rim that it faces (QW-10.11).
- **NAV-3.9** A player on the ground stops within 6 units of its move's end once it is on the floor that
  the move goes to. Short of that floor it runs on, as a floor may be narrower than 6 units.
- **NAV-3.10** A player that runs over a floor may be held up by a thing that stands there, as a crate
  or another player. After 8 frames under 40 units a second along its way, it runs to its right for 20
  frames and then goes on. When it is held up on that side too, it runs to the other. It does not do
  so while it gains speed along its way, as it does when it turns round. Nor does it do so beside a
  thing that moves, as a door that opens for it. This is after Quake III's `BotAIBlocked`. While it
  goes to the side it does not brake, though that may take it away from where it is to go. When it is
  to go somewhere else that lies ahead too, as to another player who walks on, it goes on round the
  thing. When that lies behind it, it begins with none of this.
- **NAV-3.11** **Withdrawn** 2026-12-29: a drop counted from 36 units on, so a player went off a ledge
  28 above a slope into lava. Replaced by NAV-3.12.
- **NAV-3.12** A player that goes to a side (NAV-3.10) keeps off drops there. A side has a drop when
  the player, 8 units past where it would come to a stop, is over lava or more than a step below, 18
  units. Off such a drop it could not run back to its move (NAV-4.18). A walkway of id's `e4m5` is 28
  units above a steep slope, which goes down into lava.
  The player then goes to the other side for 20 frames. It runs straight on instead when either of
  these holds:
  - The other side has a drop too.
  - The player has turned from a drop already since it last ran straight on. So it does not run to and
    fro on a beam, or between a drop and a wall.

  Quake III's bots keep off drops too. "don't enter slime or lava and don't fall from too
  high" is a comment of `BotWalkInDirection` (`code/botlib/be_ai_move.c`), and `BotAIBlocked`
  (`code/game/ai_dmq3.c`) then tries the other side.
- **NAV-3.13** A trial fails when the player comes into lava or slime that the move is not meant to go
  through. The move is meant to when one of its ends is in such a liquid, or when the player is in it as
  the trial begins. Slime at an end does not allow lava. A player that rises faster than 10 units a
  second may graze the liquid. Without this rule a trial of a leap that fell short ran on over the
  bottom of a shallow pool of lava, got out on the far side, and said that the move works. In the game
  the player died there, in id's `e4m5`.

  Quake III's bots do the same: `AAS_PredictClientMovement` (`code/botlib/be_aas_move.c`) looks
  "`//check for a liquid at the feet of the bot`" "`if (frame_test_vel[2] <= 10)`", and ends the
  prediction for `SE_ENTERLAVA` and `SE_ENTERSLIME`.

- **NAV-3.14** A move is not made yet when the player has come to the floor that it goes to, but would
  slide on into lava even if it ran against its speed. The player then brakes. The move is made once the
  player can stop before the lava. In a trial the player may come into the lava first, and the trial has
  then failed (NAV-3.13). On a slope the player brakes less, and gravity pulls it down: the plane of the
  slope takes its share from both, as `ClipVelocity` does (`WinQuake/sv_phys.c`).

  A steep slope throws back a player that falls on it. The foot of one in id's `e4m5` is over lava. A
  player that fell on it at 241 units a second slid off it at 110, and the trial of that leap had said
  that it works.

- **NAV-3.15** A player on its way to the start of its move brakes when both of these hold:
  - It would slide into lava even if it ran against its speed, as in NAV-3.14.
  - It slides more than 60 units a second to a side of the line of the move, or back. A player that runs
    along that line needs its speed for the move.

  The start of a leap in id's `e4m5` is 8 units from the side of a walkway over lava. A player that ran
  there at full speed went over the side. In the trial it came down on the walkway's rim and got back on.
  In the game, two hundredths of a second later, it fell into the lava.

- **NAV-3.16** A player that is about to leap does not when all of these hold:
  - At the speed that it has it would come down more than 32 units short of the move's end.
  - It would come down there in lava, or on no floor that it can fall to (NAV-2.7).
  - It can still stop before it slides into lava.

  It stops, goes back to the start of the leap and runs again. In id's `e3m7` a foe stood on the start
  of a leap. The player leapt from beside the foe at 173 units a second, which is half its speed, and fell
  into the lava.

## NAV-4 The way from one floor to another

**Source:** this design, after `code/botlib/be_ai_move.c` (`BotMoveToGoal`, `BotAddToAvoidReach`).

### Behaviour

- **NAV-4.1** A player on its way makes one move after another. Before each it tries the move in a copy
  of the game as it is then, from where it is (NAV-3.7), and makes the move only when the trial made
  it or ended the level. So the trial has in it what a door or a lift does at
  that moment, and no move is tried that no one is about to make. In the air it waits to land. On the
  floor of the place it goes to it runs straight there, and has arrived within 24 units.
- **NAV-4.2** **Withdrawn** 2026-12-29: a leap cost 0.9 seconds and a jump 0.3 besides its length, so a
  player leapt over lava with a bridge beside it; replaced by NAV-4.21.
- **NAV-4.3** A move whose trial fails, or that takes the player a second longer than its trial, is kept
  out of its routes for 6 seconds, and for 12 when it fails again. When it fails a third time the player
  gives it up, as what is in the way, a shut door or a stair that has risen, does not go by itself. Once
  three moves to a place have failed, the player gives up each other move there as it fails first. A
  player that explores takes such moves up again when it goes back to the things that did nothing
  (NAV-6.5) and when it has nothing left (NAV-6.7). A move that fails again then is given up again at
  once. It sits out the next time that the player takes its moves up, then three times, then seven,
  unless no other move is left to take up. A move that has been given up costs 60 seconds more in a
  route from then on, until the player has made it, so that any other way comes first. The player takes
  up those that a thing stopped as soon as it finds out that the thing moves (NAV-6.13). Quake III keeps
  a move out for 6 seconds (`AVOIDREACH_TIME`), and only once it has been tried more than 4 times
  (`AVOIDREACH_TRIES`). With no route left the player has no way there.

  When a move fails the player tries another in the same frame. With one exception: when a thing that moves
  stopped it, the player chooses in its next frame. It has learnt by then what to do about that thing, as to
  shoot a shutter again (NAV-6.13).
- **NAV-4.4** A player's frame has in it at most 24 frames of trials, so that no frame of the game waits
  on a long trial. The trial goes on in the player's next frame. These rules keep the player moving
  meanwhile:
  - While it makes a move, the player tries the next one. It does so in the game as the trial of the
    first move left it.
  - Where it has no move to make yet, it stops: it runs against the way that it still slides, until it
    is slower than 60 units a second. So it does not slide off a ledge while it thinks. In water it
    faces where no wall is within 24 units: `CheckWaterJump` in the game's `client.qc` throws up a
    swimmer that faces a wall that is open over it, though it presses nothing. It asks for a speed up of
    1 unit a second there, as `SV_WaterMove` (`WinQuake/sv_user.c`) has a player that asks for none
    sink, and what a trial says would soon hold no more.
  - What a trial says holds only for a player that is within 24 units of where the trial began, and
    within 60 units a second of its velocity then. Otherwise the move is tried again. With two
    exceptions, whatever its speed is now:
    - A player that stood still as the trial began, and that a blow has given a speed since, goes on
      with the trial, as a blow a second would have it begin for ever anew.
    - A player that wants to leave follows a trial that ended the level, as the way out may not wait: it
      may lead elsewhere soon (NAV-6.16).
  Its command to stop takes off no more speed than it has, so it does not run back.
- **NAV-4.5** A trial may end with the player at rest at another place than the move goes to, as on a
  lift that it did not know or past a teleporter. The player then knows a new move, which leads to that
  place. It makes the new move as it was tried and waits for nothing first. The new move costs 3 seconds
  more than the first.
- **NAV-4.6** A player on the ground or swimming may be at no place, as on top of a crate or of a door
  that has no floor of its own. It may be at one that no move leads from, as a strip of floor along a
  wall. It then goes straight to the nearest point of a place, by a move that it tries first. When that
  fails it tries the next nearest, up to 64 of them within 256 units. With none left it goes on to what
  it does with nothing else to do (NAV-6.7), and later begins again. The game does not count a player on
  top of a crate or a monster as on the ground, so one that does not move counts as standing here.
- **NAV-4.7** No route goes into lava. Going into slime costs 60 seconds more, so a player does that
  when it has nowhere else to go. One that is in slime or lava already goes on through it to get out. So
  does a player that explores, has tried what it can, and has a move from where it is to no place but
  through lava, as on the stub of a bridge that is drawn in. It comes out or it dies. A place, on a
  thing as on the world's floor, is in a liquid when the player's feet are, 1 unit up, at its middle.
  Quake III's bots go into neither: its `TFL_DEFAULT` (`code/game/be_aas.h`) has `TFL_WATER` in it and
  not `TFL_SLIME` or `TFL_LAVA`.
- **NAV-4.8** A move that a player makes more than 4 times, each within 6 seconds of the last, has
  failed as in NAV-4.3, though each was made: the player goes to and fro, as one that comes to the top
  of a thing and slides on to the next. A move has not failed the player any more once the player has
  made it and is at rest where the move goes to. To come there the fifth time does not count: else a
  player that comes to rest on both sides of an edge would go to and fro over it for ever. A player that
  slides down a slope is not at rest, however slowly. A move that leaves the player elsewhere three
  times, with none between that took it where the move goes to, has failed too, however long it is
  between them: it slides off a narrow rim each time. Quake III counts each use of a move so
  (`BotAddToAvoidReach`, `code/botlib/be_ai_move.c`).
- **NAV-4.9** Each failure of a move to a place adds 3 seconds to the cost of every move there, until
  the player has come to the place, or has moved what stopped it (NAV-6.13). So a player that cannot
  come down on a floor from one edge tries what else it has left before all the other edges. The stairs
  of id's `e1m6` have hundreds over one pit.
- **NAV-4.10** A move may fail because a thing that does not move stands across it, as a shut gate. Then
  every other move that walks or swims straight through that thing has failed with it, and is kept out
  of routes or given up as in NAV-4.3. A move goes through a thing when the player's middle does. One
  from a place beside the thing, where only the player's box touches it, may still lead away from it.
  What lies under a player stops only one that swims, as a hatch over the bottom of a pool. These do not
  add to the cost of NAV-4.9. So a player tries a gate under water once, and not from each of the
  hundreds of places before it. Quake III's bots do the same: they take the areas that a shut door
  stands in out of their routes until they have opened it (`BotEnableActivateGoalAreas`,
  `code/game/ai_dmq3.c`).
- **NAV-4.11** A player may be in the air with no move under way, as after a blow, or past the top of a
  slope that it ran down. It asks to go against the way that it flies until it lands, as it does on the
  ground (NAV-4.4), so that it does not fly over a ledge. When it has not landed for 3 seconds,
  something holds it up, as the winds of id's `e3m5` do. Then it steers one way for 4 seconds, and then
  the next, 135 degrees round, until it lands. So it does in the trial of a move into what sends it
  elsewhere (NAV-6.10), and as it makes that move.
- **NAV-4.12** A player keeps out of where it knows no way back from, as a pit. How it does so
  depends on what it wants there (NAV-6.8):
  - On the way to its goal such a move costs 60 seconds more, so it goes down when nothing else
    leads there.
  - While it looks for a way out of the level, or goes everywhere, the same holds.
  - While it only looks for a way to a point, or for what there is to see, it makes no such move.

  Whether there is a way back goes by the moves that the player knows as it asks for the route.
- **NAV-4.13** A run over one floor fails too, as when a shut door stands across the floor. It has
  failed when the player has come no 8 units nearer for 2 seconds. It is then kept out of the
  player's way like a move that failed (NAV-4.3), for as long as what stopped it is between the
  player and the point. When nothing that the player knows of was in the way, that is taken to be a
  box 64 units wide round where the player was stopped. A run that the player left off for more than
  0.2 seconds begins anew.
- **NAV-4.14** What stops a player may go away by itself. It does in each of these cases:
  - a thing moves within 64 units of where the trial ended, as a door that still opens;
  - a monster or another player that is alive is no further than 32 units across from the player there;
  - the player has made the move before, so that it can be made.

  A move that fails then is kept out for 6 seconds, for 12 the next time and then for 24. That does not
  count as a failure (NAV-4.3). Else a knight that stands in a corridor would close the corridor for
  good. A fourth time the thing has not gone away, as a boss that stands in its pool does not, and the
  move has failed. But a move that the player has made before is kept out for 48 seconds that time. Only
  from then on does it fail as one that the player has never made. It may have been made by chance: in
  the lava of id's `e1m7` a player that no jump takes out of the pool is thrown out of it by what the
  boss throws.
- **NAV-4.15** A player may stop where it stands, to fight there (BOT-6.8). It drops the move that it
  was making, and the move has not failed. It runs against the way that it still slides, as in NAV-4.4,
  so that it does not slide off a ledge. It does not stop in any of these cases:
  - in the air, or on a moving thing;
  - where it swims;
  - in lava or slime, however shallow;
  - while it uses something.
- **NAV-4.26** Nor does a player stop to fight (NAV-4.15) when it would slide over an edge as it brakes.
  Such an edge has lava past it, or a drop of more than two steps, 36 units. The player goes on with its
  move, and fights on the way. In id's `e4m5` a player saw a foe 4 units before it was to leap over lava.
  It stopped, and slid into the lava.
- **NAV-4.16** No route goes into the way of a moving thing that would kill the player there. That
  holds for where a move ends, for the run to its start and for a run over one floor. A thing that the
  player can only use by such a run counts as tried (NAV-6.5). A player that would slide into such a
  way brakes in time. The way
  of a thing is all that it passes through between the rests that the player knows of (NAV-6.18). The
  thing would kill the player when its `dmg` is as much as the player lives through with the health and
  the armour that it has: `T_Damage` (`combat.qc`) has "`save = ceil(targ.armortype*damage);`", at most
  `armorvalue`, and "`take = ceil(damage-save);`", and `door_blocked` (`doors.qc`) calls it with
  "`self.dmg`". It counts only when it would come to the player before the player is out from under it.
  The player takes 0.5 seconds to turn round and then goes 200 units a second to the nearest side, and
  the thing comes at its `speed`. A thing that has no `speed` always counts. One that rises lifts the
  player, and never does. Two things are allowed:
  - to stand on such a thing, as on top of a crusher that has come down;
  - to go on from such a place, and to go into one when a player would go through lava (NAV-4.7).

  The crusher of id's `e4m2` comes down on whoever steps on the plate before it, 0.12 seconds later,
  with a `dmg` of 100. No player gets past under it in that time. It rests for two seconds, and the way
  is over it then. The bridge of id's `e2m2` has a `dmg` of 100 too. It takes 4 seconds to come down on
  a player that swims under it, and the only way out of the water is there.
- **NAV-4.17** A player that looks about goes into slime only when nothing is left that it can come to
  dry. It goes to the first of these that it knows a way to:
  1. its goal, by a way that keeps out of slime, or else through slime;
  2. what has priority (NAV-6.14), by such a way, or else through slime;
  3. what is new, or a place that it has seen and not been to (NAV-6.2), by a way that keeps out of
     slime;
  4. all that NAV-6.2 lists, by ways through slime too, at the cost of NAV-4.7.

  In id's `e4m5` a pool of slime 16 units deep lies before the door of the silver key. A player that
  went into slime last of all had the key, and later knew the exit, and went to all the rest of the level
  first, for 13 minutes. Two rules go with this:
  - A player that is in slime already may go on through it.
  - A player that was sent to a place goes through slime for that place alone. One that only explores
    does not go into slime.

  Quake III's bots keep out of slime in the same way, unless they are in it: its AI nodes
  (`code/game/ai_dmnet.c`) set "`bs->tfl = TFL_DEFAULT;`", and then "`if (BotInLavaOrSlime(bs)) bs->tfl
  |= TFL_LAVA|TFL_SLIME;`".
- **NAV-4.24** A player in slime or in lava gets out before it looks about. While it is in there it goes
  only to these, in order:
  1. its goal, and then what comes first (NAV-6.14);
  2. what it looks for that is dry, or the place that it went in for;
  3. the nearest place that is dry.

  It waits in slime for a ride only when it knows no other way for any of these.

  In the pool of id's `e1m6` a player that went on from one place in the slime to the next died there.
  A platform of id's `e2m4` goes down into a moat of slime and is away for half a minute.
- **NAV-4.27** A player in slime or in lava may know no way out, when every way to a dry place has
  failed. Then it goes to the nearest place there that it has not seen, as the way out may be in sight
  from there. In the pool of id's `e2m5` a player tried the same walls again and again until it died. A
  lift further on leads out.
- **NAV-4.28** A player on dry ground waits before it goes into slime or lava only to look about, while
  a thing that set off in the last 10 seconds may open a dry way. A thing that goes to and fro by itself
  does not count, as in NAV-6.25. The player waits where the move into the liquid begins. In id's `e2m5`
  the steps over a pool of slime come out one after another as a player comes near. A player went into
  the slime before the fourth was out, and died there.
- **NAV-4.29** The time for a move (NAV-4.3) may be over when either of these holds:
  - The player is in the air.
  - It would slide into lava even if it ran against its speed, as in NAV-3.14.

  The player then goes on with the move for up to 3 seconds more. A player that braked in the middle of
  a leap in id's `e3m7` fell into the lava.

  Quake III's bots look at the time for a move, `reachability_time`, only with one of these flags:
  "`(MFL_ONGROUND|MFL_SWIMMING|MFL_AGAINSTLADDER)`". In the air they go on with `BotFinishTravel_Jump` or
  its like (`BotMoveToGoal`, `code/botlib/be_ai_move.c`).
- **NAV-4.25** No route makes a move that ends inside a thing which has come to rest away from its first
  rest. There are two exceptions:
  - The move is to a place on that thing.
  - The thing moves again by itself, which is when its `nextthink` is above 0. A gate of id's `e1m3`
    shuts a player in and opens after 20 seconds. The player waits for that (NAV-6.25).

  The steps of id's `e1m6` sink into a pit and become
  stairs. They then stand on most of the pit's floor, and the way on is over the part that is left. A
  player that leapt at the rest of that floor failed each time, and so gave up the whole floor
  (NAV-6.26).
- **NAV-4.18** A player runs over a floor to the start of its move. The move has failed as in NAV-4.3
  when both of these hold, as when the player was pushed off a ledge:
  - The player stands or swims at another place than the one that the move starts from.
  - The start is more than a step, 18 units, above the player. So the player cannot run there.

  The player then chooses anew from where it is. A player in the air, or on a thing that carries it, goes
  on with its move. So does one that only runs over another floor on its way. The way out of id's `e1m7`
  begins behind a door that has sunk into the floor, and the top of that door is a step.

  Quake III's bots drop a move then too: `BotMoveToGoal` (`code/botlib/be_ai_move.c`) asks for a new one
  when "`ms->lastareanum != ms->areanum`". It does so for any other area, and does not count the move as
  failed.
- **NAV-4.19** While a thing moves, its way is also all that it has left to go. `SUB_CalcMove`
  (`subs.qc`) has "`self.nextthink = self.ltime + traveltime;`", so that is its `velocity` for the time
  from its `ltime` to its `nextthink`. A player keeps out of that way as in NAV-4.16 when one of these
  is true, whatever rests it knows of:
  - the thing would kill it by one blow, as in NAV-4.16;
  - the thing has a `dmg` and a `wait` below 0. It never turns back: `door_blocked` (`doors.qc`) says
    "`so let it just squash the object to death real fast`";
  - the thing has a `dmg` and its `classname` is `train` or `func_train`. id's `func_train` (`plats.qc`)
    names itself "`train`", and in some mods it keeps its name. It never turns back either: all that
    `train_blocked` does, twice a second, is "`T_Damage (other, self, self, self.dmg);`". In id's `e3m3` a
    train with a `dmg` of 30 goes up and down over a button without a stop. There is a hollow in its
    underside that comes down round the player's head and holds the player fast.

  Unlike in NAV-4.16, it does not go into such a way even when it would go through lava (NAV-4.7). The
  thing is past in a while, and the player waits for that (NAV-6.18, NAV-6.25).

  A player that comes to such a way stops before it until the thing is past. So does one that runs over a
  floor to something that it uses, which does not count as tried then. The doors before the exit of id's
  `e4m5` have a `wait` of -1 and open as the player comes. A player that took the exit for tried went to
  all the rest of the level first.

  A player that is in such a way when the thing sets off first goes to the nearest place out of it. NAV-4.30
  says when.
  That is the place nearest to where the player would run on to in the 0.5 seconds that turning round
  takes (NAV-4.16), as far as that is still in the way. So a player that has nearly run through does
  not turn back. Behind a gate of id's `e2m7` a block with a `dmg` of 1000 goes up and down without a
  stop, 224 units in 0.9 seconds.

  A place that the thing stands before is not out of its way: the player would run into the thing to get
  there. The crusher of id's `e1m6` is a `func_train` that fills a corridor and goes from one end to the
  other. The nearest place out of its way may be the end that it comes from. The shape of the thing
  counts for this and not the box round it. The box round the bridge of id's `e2m2` holds a player that swims
  under the bridge, and no place at all would be out of its way.

  A thing that rises lifts the player, and is not kept away from by this rule. The bridge of id's `e2m2`
  sinks at 10 units a second on a player that swims under it, and takes 9 seconds to come down.
- **NAV-4.20** A dead end is a place that only lava leads on from, with no way back that the player knows
  (NAV-4.12). Up to 32 such places that lead to each other are one dead end. A player does not go to one
  only to look about, as in NAV-6.2, items 3, 4 and 6, until it has used each thing again for two
  minutes and learnt nothing (NAV-6.7). A move that is kept out of its routes may come back in that
  time, or a lift may come down. It goes there at once for any of these:
  - its goal;
  - a door or a key that comes first (NAV-6.14);
  - a thing that it can use from there.

  To a player that is in lava already no place is a dead end.

  The top of a thing that the player has raised (NAV-6.14) may be a dead end too. It then waits as the
  others do. An electrode of id's `e1m7` that has come down is one: a player that leaps on it can only
  burn.

  id's `e3m7` has a pool of lava with low ledges in it. The way on is a teleporter on a higher ledge. A
  player that leaps down to a low one can only burn.
- **NAV-4.22** A move that someone who is alive stopped (NAV-4.14, the second case) comes back into the
  player's routes once nobody stands there any more, before its time is over. It then counts as a move
  that has not failed. A move that is given up stays out (NAV-4.3). In id's `e3m7` one doorway leads on,
  and zombies that follow the player stand in it in turn.
- **NAV-4.31** NAV-4.22 counts only someone who stands there in the game itself when the move fails. A
  monster may come there in the trial alone, as it walks to where the trial has the player. Such a move
  stays out for its whole time (NAV-4.14). It would come back at once otherwise, and the player would
  try it again for ever.
- **NAV-4.32** The someone of NAV-4.14 and NAV-4.22 is never the player itself, wherever its origin is.
  Hexen II has a player's origin at its feet (NAV-3.1).
- **NAV-4.23** A thing that nothing can set off again does not count for NAV-4.16, so the player goes
  through its way. That holds when all of these are true:
  - the thing rests, and its `nextthink` is 0;
  - it has a `targetname`, which no edict in the game has as its `target`;
  - its `health` and its `items` are 0, so that no shot and no key sets it off;
  - no other edict has it as its `owner` or its `enemy`, and its own `owner` is itself or nobody. id's
    doors are linked by these fields, and `spawn_field` (`doors.qc`) makes the door the `owner` of the
    field round it.

  `SUB_UseTargets` (`subs.qc`) says of what a trigger sets off: "`Search for (string)targetname in all
  entities that match (string)self.target and call their .use function`". A `trigger_once` is gone once
  it has fired: `multi_trigger` (`triggers.qc`) has "`self.think = SUB_Remove;`". The player learns of
  the way of a thing only as it moves, so it still takes a trap that has not sprung for a wall. In id's
  `e1m3` spiked bars shut the door of a room for 20 seconds, once. The way to the door of the gold key
  leads through that room.
- **NAV-4.21** The route is the quickest over the moves proposed, tried or not. Two runs count besides the
  moves, as they do for Quake III's `AAS_AreaTravelTime`:
  - the run from where the player comes to a floor to where the next move starts;
  - the run over the last floor to the point that the player goes to.

  A move takes the time to run its length at 320 units a second, and more by its kind:

  | Move | Seconds more | Quake III's setting |
  | --- | --- | --- |
  | a walk, a stroke | 0.02 | |
  | a walk off a ledge | 0.7 | `rs_startwalkoffledge` |
  | a jump up a step | 1 | `rs_barrierjump` |
  | a leap | 3 | `rs_startjump` |
  | a jump out of water | 0.3 | not `rs_waterjump`, 4 seconds |

  Quake III's settings are in hundredths of a second (`AAS_InitSettings`, `code/botlib/be_aas_move.c`).
  A jump out of water costs less here. At 4 seconds a player that explores a pool would swim to all of it
  before it tries the far shore (NAV-6.6).

  So a player walks over a bridge beside a pit, and leaps over the pit only when the way round is long.
  The leap over the lava of id's `e3m7` is 302 units long and fails about as often as not, and there is
  a walk beside it.

  A run that a thing stands across costs 3 seconds more while that thing stands elsewhere than it did
  first. So once the stairs of id's `e2m6` have risen the player goes round to their foot, and not through
  the pit that they fill.
- **NAV-4.30** A player under a thing that comes straight down leaves only when it has to, as in NAV-4.16.
  The player takes 0.5 seconds to turn round and then goes 200 units a second to the nearest side. While
  the thing takes longer than that to come to the player, the player goes on with what it does. It takes
  no move to another place under the thing (NAV-4.19). The place where the thing meets the player is
  found to 16 units, and the player counts with the sooner end.

  From a thing that comes from the side a player goes away at once, because the nearest side of the thing
  says nothing about the way out of its path.

  A bar shuts the player in a room of id's `e1m3`, and the ceiling comes down 444 units at 35 units a
  second. The player has 12 seconds to shoot the button that lets it out.

## NAV-5 Things that move

**Source:** this design. Quake III works out an elevator's two ends from the map's entities
(`code/botlib/be_aas_reach.c`, `AAS_Reachability_Elevator`). Here a player goes by what it has seen
the thing do, so one rule serves a lift, a train, a bridge and a floor that a trigger raises.

### Behaviour

- **NAV-5.1** The areas and the floors of a brush model are cut from its own hull 1 as the world's are
  (NAV-1.1, NAV-1.3), about its own origin. In the level they are where its entity's `origin` puts
  them. A thing's angles are not taken in.
- **NAV-5.2** Ten times a second a player looks where the things that move are: the entities with a
  brush model whose `solid` is `SOLID_BSP`. One whose `velocity` is 0 is at rest. At each rest that is
  more than 1 unit from those already seen, its floors are new places, those that a player fits on
  somewhere and does not swim over. The point nearest a floor's middle where the player fits is where it
  stands to ride. At most 8 rests of one thing are kept.
- **NAV-5.3** A player at a thing's rest is at a place of that rest when the thing is there now, does
  not move, and is the highest thing under the player. The world's floor is its place otherwise. A
  player that swims over the thing is at a place of the water (NAV-1.8).
- **NAV-5.4** For a new rest these moves are proposed:
  - the moves of NAV-2.3 and NAV-2.4 between its floors and the world's no more than 300 units across
    from it, with the thing in the way as it rests. The points of NAV-2.2 along an edge of the thing
    are only in the parts of it where a player fits, as a door fills an opening narrower than itself;
  - from each of its floors, a ride to the same floor at each other rest of the thing, and one back.

  The same moves as between it and the world are proposed between it and each rest of another thing as
  near, when the player first sees both things at those rests together. Two trains that meet may each
  have been seen there before.
- **NAV-5.5** A move on to a thing that is not there now is in a route only when the thing was seen to
  come to that rest from elsewhere. A lift comes back, and a floor that has sunk for good, as those of
  id's `e1m6`, does not. Such a move costs 3 seconds more, and a ride costs 3 seconds. The player waits
  at the move's start until the thing is there. For a ride it goes to the middle of the floor and stands
  until the thing has come to the other rest. A player that has yet to set out from a thing that moves
  stands, and one on its way off runs on.
- **NAV-5.6** In a trial a player may wait for up to 20 seconds besides the time of NAV-3.6. It waits
  for a thing as NAV-5.5 has it. It also waits while it is stopped and a thing moves within 64 units of
  it, as a door that opens. It waits for no more than a second for a thing to come that nothing is about
  to move. Such a thing is at rest, and the game is not to have it think: its `nextthink` is not over 0.
  The shutters of id's `e4m2` stand so until they are shot, and are open for 3 seconds then. A player
  that waited for one in a trial would use up that time.
- **NAV-5.7** A player that waits while something carries it goes to the middle of that thing. Over the
  thing's edge its box may catch on what the thing goes by, and id's `plat_crush` (`plats.qc`) turns a
  lift back each time.
- **NAV-5.8** A thing may set off again with a player on it before the player has found out how to leave
  it, as a ferry that stops for a tenth of a second. From then on the player tries moves off the thing
  while it moves. They are those that NAV-5.4 proposes to the world's floors from where the thing is
  now, the shortest first, when there is a route on from where they lead. The trial says whether the
  thing is near enough by the time that the player jumps. Such a move is made once, and is no part of a
  route.
- **NAV-5.9** Something may be in the way of the thing that carries the player, as a lift that is held
  by a block over the player's head. The game leaves the thing its velocity, so it looks as if it moves.
  When it has been at one point for 2 seconds, the player gets off it as in NAV-5.8. When it has been
  there for 20 seconds, the player has no way on from there.
- **NAV-5.15** A player on a thing that has been at one point for 0.1 seconds, as in NAV-5.9, jumps.
  It does so also on a thing that has carried it off again (NAV-5.8). While the player is in the air
  the time goes on that the thing has been at one point.

  The player itself may be what the thing is stuck on. On a slow lift that goes down for long, each
  frame rounds the height of the player and that of the lift on its own. So the player sinks into the
  lift by less than a thousandth of a unit, `SV_PushMove` (`WinQuake/sv_phys.c`) finds it in solid, and
  the lift stops and hurts it in each frame. The lift of id's `e2m6` does so to a player that stands
  still on it for 16 seconds.
- **NAV-5.10** At a rest a thing may be where no player stands on it. Two examples:
  - the lifts of id's `e2m6`, which rest under water;
  - the lift of id's `e4m1`, which comes up out of the floor of a pool.

  On the way from there to a rest where the player stands on its top, the thing takes along a player
  that is in its way. So a ride also starts at the first point of that way where a player fits at a
  place, 16 units apart. In water the player comes to the height of that point and stays at it until the
  thing comes.
- **NAV-5.11** A thing may move out from under a player that runs over it, as the floor of id's `e4m3`
  that slides away. Where the player may walk straight on from the thing to a floor of the world, a leap
  is proposed too. It begins 224 units before the edge, where the thing still is by then. The player
  does not wait for a thing that sets off under it before such a leap, as it does before other moves
  (NAV-5.5). Nor does it wait before a walk or a jump off a thing that is still within 56 units of where
  it rested: it runs off. The thing may carry it aside, so the leap then begins as soon as the player is
  level with the start.
- **NAV-5.12** Where a step off a thing leads into a liquid (NAV-2.6), a climb out of the liquid on to
  the thing is proposed too, unless its top is more than 64 units over the player that swims there. So a
  player comes on to the lift in the basin of id's `e2m2`, whose top is under the surface, and on to the
  bridge there that sinks.
- **NAV-5.13** A player that waits for a thing to come stands 32 units back from the move's start,
  where the floor goes on there. At the edge it may touch what sends the thing off, and so hold it
  away. When the thing is on its way down to that rest already, the player does not wait: it drops
  after the thing and stands in its middle.
- **NAV-5.16** A lift may pick up a player that swims over it (NAV-5.10). What the player tried as it
  swam then no longer holds, and the player rides. In the pool of slime of id's `e2m5` a player swam on
  to the lift that leads out. Its next move, tried before the lift set off, took it back off into the
  slime.
- **NAV-5.14** A thing may set off under a player that has come to it, as a button sinks that is
  stood on. While it is no more than a step, 18, from its rest and on its way out, the player that
  it carries is still at the place there.

## NAV-6 Finding the way through a level

**Source:** this design. Quake III's bots know the whole level from its AAS file. Here a player knows
only what it has seen, as a person does, so that a bot does not cheat and a way found shows that a
person can find one.

What each statement is about:

| About | Statements |
| --- | --- |
| What a player knows | NAV-6.1, NAV-6.12 |
| What it is sent to | NAV-6.8, NAV-6.9, NAV-6.11, NAV-6.19 |
| What it goes to next, and in which order | NAV-6.2, NAV-6.6, NAV-6.14, NAV-6.15, NAV-6.21, NAV-6.22, NAV-6.26, NAV-6.29, NAV-6.31, NAV-6.33, NAV-6.35 |
| The things that it uses, and how | NAV-6.3, NAV-6.4, NAV-6.20, NAV-6.27, NAV-6.28, NAV-6.30 |
| What sends it elsewhere | NAV-6.10, NAV-6.16 |
| What moved what | NAV-6.13, NAV-6.17, NAV-6.36 |
| When it tries again, waits or gives up | NAV-6.5, NAV-6.7, NAV-6.18, NAV-6.25, NAV-6.32, NAV-6.37 |

### Behaviour

- **NAV-6.1** A player knows a place once a line from its eye to the middle of the place meets nothing,
  within 2048 units. It knows a thing once a line from its eye meets nothing but that thing, to one of
  two points: the middle of the thing's box, or the point of the box nearest the eye. The middle of a
  box around an altar is in the stone. The player looks ten times a second, at up to 256 places each
  time. What it knows, it knows until the level ends.
- **NAV-6.2** A route goes only through places that the player knows. It may end at one that it does not
  know. The player goes to the first of these that has a route:
  1. its goal, when it knows it (NAV-6.8), though it knows no way back from there (NAV-4.12);
  2. what comes first (NAV-6.14);
  3. a place that it does not know, or a thing that it has not used;
  4. a floor of the world's that it has seen and has not been on, when it looks for the way out or for
     all there is (NAV-6.8). The top of a thing that moves is no such floor at each of the places where
     it stops;
  5. a thing that it has used, and means to use again (NAV-6.5, NAV-6.7). Those that it has used least
     often come first, so that two doors near the player that never open do not keep it from a button
     further off, as in id's `e1m7`;
  6. a part of a floor where it has not been.

  Of several of one kind it goes to the nearest, unless it has set out for another (NAV-6.21).
- **NAV-6.3** These are the things that a player uses, each in its way:
  - An exit is run over. So is an item, a trigger with a model that does not move.
  - A brush model with a `touch` function is run against, as a door or a button. It is so only where it
    was at rest first. The same holds for one that is shot at: a shot at a door that stands open would
    only keep it open. Elsewhere something has set it off already, as a button that is in, a door that
    stands open or a stair that has risen: the player goes on by it while it may. One that the player
    means to press, and that moves before it has, counts as pressed, as a door that opens when someone
    comes near. Else the player would come back to it each time that it had shut.
  - A brush model or a box with no model that takes damage is shot at from where the player saw it, as a
    button that no one reaches. A player whose best weapon strikes only what is before it, as an axe,
    goes up to the thing.
  - The top of a thing that moves is stood on, in its middle: a lift of the game's goes up only when the
    player touches the box in its middle (`plat_spawn_inside_trigger`, `plats.qc`). To one that rests
    under water the player swims down.
  - A teleporter and a thing that pushes are entered (NAV-6.10).

  The way of a thing may change, as id's secret door takes damage only while it is shut. Then the player
  uses it in the way of now, and still knows whether it has tried it and whether it did something.
- **NAV-6.4** A thing is used from the places that a player touches it from. The tops of other things
  that move are among them. The player runs there over the floor, and round what holds it up
  (NAV-3.10), until it is there or has failed (NAV-4.13). It is there too once it is against a thing
  that it is to touch. Then it runs against the thing for 1.5 seconds, stands on one for 3 and shoots
  at one for 6. Before it shoots it comes to rest, so that it does not slide off a ledge meanwhile. In
  water it swims up as it shoots, so that it does not sink.

  The player presses a thing from where the thing itself stops it, when there is such a point. Beside
  a button that is flush with a wall the player's box meets the wall as well. Then the wall may stop
  the player, and the game never tells the button that it was touched (`SV_Impact` is called with what
  stopped the player). Such a button that is 48 wide leaves 16 units to press it from, as in id's
  `e3m3`. A step before the thing is no wall. Of those points the player takes the one nearest to the
  thing's middle. From there it runs straight at the nearest point of the thing. The middle of a wide
  door may lie so far along it that a player that ran at that would slide by the door and never touch
  it. It stops sooner when an item is touched or gone, when a thing shot at takes no more damage, or
  when the thing moves. A thing that it ran against or shot at, and that moves, it waits for until
  that is at rest, for a second at most. A button of id's uses its targets only once it is all the way
  in (`button_wait`, `buttons.qc`). So a player that stands on a lift is still there when the button
  sends the lift up.

  A player that shoots at a thing leaves its foes alone meanwhile, as Quake III's bots do
  (`AINode_Seek_ActivateEntity`, `code/game/ai_dmnet.c`, sets `bs->enemy = -1`). It aims at the middle
  of the thing. With an axe it aims at the nearest point of the thing.
- **NAV-6.5** A thing may do nothing when the player uses it, as a door that wants a key. When another
  thing has worked for the first time since, the player goes back to each that did nothing. So it does
  when it has an item more, as a key that stays where it lies in a game of several players. It does not
  go back so to what is elsewhere than where it saw it first, as a door that a button has opened
  (NAV-6.17).
- **NAV-6.6** The parts of a floor are squares of 64 units. A trigger in a large room is crossed by a
  player that goes over all of them. It leaves out those where it would touch an exit that it knows,
  or slide into one. The parts of a liquid are its places. A swimmer has been at each that it knows in
  its cube and the 26 round it, when it swims straight there (NAV-1.8), so that it does not swim to
  every one. A trigger may lie in one that it has only swum by. So a player that looks for the way out
  goes over those too before it says that there is none, once trying again what it has tried has shown
  it nothing (NAV-6.7). That gives it two minutes more, as they may show it something. A player on its
  way to a point goes over them too, but not within 10 seconds after a thing set off: that may be
  about to let it by.
- **NAV-6.7** Before it goes over the parts of the floors, the player goes once into each thing that
  it knows to send it to a place. It has tried that only in a copy of the game (NAV-6.10), and what it
  touches on the way in may open a door. With nothing left, it uses each thing again, as what a thing
  does may depend on the time. It does not do so with an item, nor with a thing that cannot be shot
  now, as a secret door that stands open, though it waits for that to shut while it moves or the game
  is to have it think. Nor does it stand once more on a thing that moves. A thing that it has gone
  into it only tries again in a copy of the game, and goes in when that leads elsewhere now
  (NAV-6.16). It has no way out in any of these cases:
  - it knows no such thing;
  - it has used them again, and has come no further than 32 units from where it was for 30 seconds, on a
    floor that goes no more than 64 units from there: it is under a crusher that can neither kill it nor
    pass it;
  - it is at no place, and has come to none for two minutes (NAV-4.6);
  - it has used them again for two minutes, and since then has seen no new place and had nothing work
    that had not worked before.

  While a move is only kept out of its routes for a time (NAV-4.3), it waits for that move to come back,
  though the two minutes are over. With nothing else to do it does not wait longer than 6 seconds after
  the move failed.

  When it dies the two minutes begin anew, as it begins again elsewhere.
- **NAV-6.8** A player has one of four goals:
  - Out of the level. Its goal is then each exit, a `trigger_changelevel`, that it knows.
  - A point on a floor. It comes to the floor and then runs over it to the point.
  - Anywhere, to see what there is.
  - Everywhere, to see all that there is. It goes about as a player does that looks for the way out:
    also where it knows no way back from (NAV-4.12), over every part of the floors (NAV-6.6) and to each
    thing again (NAV-6.7).

  With any of the last three it does not use an exit, and makes no move whose trial ends the level.
  With the third it has no way once it has seen all that it can and has used each thing once: it does
  neither of what NAV-6.6 and NAV-6.7 say.
  A player on its way to a point stays where it can come back from while it looks for the way
  (NAV-4.12). It has no way there once it has done all that a player does that goes anywhere, and
  nothing that it waits for may open one (NAV-6.18).
- **NAV-6.9** A player that has several points to choose from asks how long the way to each is. It first
  looks about, so that one that has just come into a level knows where it stands. A way's
  length is what the player runs, at 320 units a second, in the time that its moves are taken to take
  (NAV-4.21). A point that it knows no way to has none.
- **NAV-6.10** A player that comes to a `trigger_teleport` or a `trigger_push` that it knows tries going
  into it in a copy of the game. When it hangs over the floor by up to 40 units more than the player's
  height, the player jumps up into it. Once over its top the player lets itself be sent. When the player
  comes to rest at another place it knows a new move there (NAV-4.5), and goes that way when its route
  leads there. Quake III has a kind of move for each (`AAS_Reachability_Teleport`,
  `AAS_Reachability_JumpPad`).
- **NAV-6.11** A player with nothing else to do asks for one of the places that it has seen, by its
  number among them, to go there.
- **NAV-6.12** A player that dies leaves off what it was doing. It knows the level as before. It goes
  for the items again that are still there, as it has lost what it had. It leaves alone an item that
  lies only where it was when it had no way on, as it would be trapped there once more. A key it goes
  for all the same. What it begins again with is no item more (NAV-6.5). It does not go on using again
  what it had used before (NAV-6.7), as that may be where it was trapped.
- **NAV-6.13** A player learns which of the things that it uses moves which other thing, and uses the
  first again when the second is in its way.

  What moved a thing:
  - What sets off while a player uses a thing, or within 3.5 seconds after, was moved by that thing. The
    use begins when the player is at it. So a door that opens as the player runs against it was not
    opened by the item that the player took a second before.
  - A thing that begins to move less than half a second after it last did has not set off again. It goes
    on, as a lift that comes down on a player turns back again and again.
  - A player knows all the things that have moved a thing, as two buttons may move one door.
  - A thing may go back to where it was first by itself, as a door that shuts after a while. The player
    learns after how long, from the first time that nothing else moved it. When it goes back after as
    long, nothing that the player uses has moved it. When it goes back sooner, something has, as the
    bolt of id's `e1m7` sends its electrodes back.
  - An item that the player took, or the top of a lift that it stood on, counts only when nothing else
    is known to move the thing.
  - A thing may have set off by chance just as the player used another. When the player has used that
    other twice in a row and the thing has not set off, the other is no longer taken to move it. Once is
    not enough, as a button may still be in then.

  When the player uses a thing again:
  - One thing may undo what another did. The player means to use the other again then, up to three times
    for each. The electrodes of id's `e1m7` need that: two buttons set them and a third fires them.
    Without an end to it, two buttons that move one door would send the player to and fro for ever.
  - A move may fail for something that a thing has moved before. The player may be against it, as a door
    that has shut again. Or it may not be there to go on to, as the stairs of id's `e2m6` that a button
    raises for ten seconds. The player then uses each thing that moves it once more. The move is in its
    routes again as soon as the door opens or the stairs rise.
  - Such a door may itself be shot open, or a part of it that touches it. The game makes one door of
    those that touch (`LinkDoors`, `doors.qc`). The player shoots it from where the move starts that it
    stopped, when it has seen the door from there, and makes the move at once. Else it shoots from where
    the door stopped it. From further off the door would be shut again before the player is there.
  - A move that fails for the third time is given up all the same (NAV-4.3), and the player uses nothing
    more for it. It is in the routes again when the player uses the thing for another reason and the
    door opens or the lift rises.
  - What the player used may itself have put the thing in the way, as raised stairs stand before a
    ledge. The player does not use it again for that until the thing has gone back, or has stood there
    for 30 seconds, as one does that moves only when it is used.

  A thing may set off while the player uses nothing, as when the player runs through a trigger that no
  one sees. The player notes where it was then, a little further on the way that it ran, as it had only
  come to the edge of what it touched. When the thing has gone back and stops the player, the player
  goes back to that point, once for each time that it is stopped.

  Quake III's bots go back to what opens a door that blocks them (`BotAIBlocked` and
  `BotGetActivateGoal`, `code/game/ai_dmq3.c`).
- **NAV-6.14** A door that a player ran at, and that did not open, has said which key it wants: the bits
  of its `items`. These come before anything else that the player looks for but its goal:
  1. the door, once the player has the key;
  2. an item that gave the player such a key before, when the player has lost the key.

  With the door and the key comes the top of a thing that the player has set off by what it used, where
  that stands now: the player goes up on it where it has never stood. So it does not leap on the
  electrodes of id's `e1m7`, which hang over lava, each time that it has set them. It does so until the
  thing sets off again, or for 30 seconds. The stairs of id's `e2m6` stand for ten.
- **NAV-6.15** Of several things that a player can use from the place where it is, it uses the nearest
  first, after an exit that it wants and what comes first (NAV-6.14). What is new comes before what it
  has used, and of that what it has used least often.
- **NAV-6.16** A teleporter's destination may move, as the train that is one in id's `end` does. The
  player finds that out when it is about to go in again (NAV-6.7) and the trial does not come to where
  the teleporter led before. It then stands by the teleporter for up to 30 seconds, and tries again
  and again where that leads. It goes in at once when a trial takes it out of the level and that is
  its goal. It does this again each time that it uses again what it has used. A teleporter that has
  once led out in a trial is not done with while the player looks for the exit: it waits by that one
  until it leads out again, also when it leads to a place that the player knows. A player on its way
  to the exit goes in at once where one leads to a place that it has not been on and knows no other
  way to, as the wind of id's `e3m5` leads to the floor of the exit only now and then. It comes to
  rest before it tries where one leads, as what it finds out while it still runs does not hold for
  where it stops. It brakes by the thing for a second at most before a try, as a wind may hold it
  against a wall or carry it on. It does not go in while one leads into lava, as the one of id's `end`
  does for most of the train's way. It stands by until the train is where the teleporter ends the
  level. One that sends it to no place that it knows has worked too, and may lead on later.
- **NAV-6.17** A thing that the player tried in vain may move later, as the bars of id's `e1m6` do once
  the player has the key. When it moves for the first time, the player means to go there once more, to
  see what it hid. That comes after the things that the player has not used and the floors that it has
  not been on (NAV-6.2). The stairs of id's `e2m6` stand for ten seconds, and lead to a button: the
  player runs up to that, and not to the side of each stair. An item that has moved is no longer where
  the player means to take it. It is new to the player once it sees it again, as the silver key of id's
  `e3m2`, which falls with the pillar under it.
- **NAV-6.18** A player with nothing left to try may only have to wait. These come before it says
  that it has no way:
  1. It may stand where a thing comes to, and hold it up with its box, as a lift that would come down on
     it. It goes to the nearest point of its floor where none comes to, or else to the nearest such
     floor, whatever its goal is.
  2. A player on its way to a point stands still while a move is only kept out of its routes for a
     time (NAV-4.3), and for 10 seconds after a thing set off, as a lift comes back by itself.
- **NAV-6.25** A player that looks for the way out or for all there is waits as in NAV-6.18, item 2,
  once it has also used each thing again (NAV-6.7). It does not wait for a thing that went off twice
  within 10 seconds, as that goes to and fro by itself. Its moves are in the routes already, or are kept
  out for a time. Else a lift that goes round would keep a player in a pit from ever saying that it has
  no way out. Quake III's bots do not give up on a thing that is
  on its way either: "`this isn't a failure... just wait till the elevator comes down`"
  (`BotTravel_Elevator`, `code/botlib/be_ai_move.c`).
- **NAV-6.19** A point that a player is to go to is at a place of the world, or at one of any rest
  of a thing that the player has seen, though the thing is away. It is no place when no player fits
  there.
- **NAV-6.20** A player may shoot at a thing in vain, as from the far end of another room. It shoots at
  the thing again once it has seen it from no more than half as far.
- **NAV-6.21** A player keeps the place that it has set out for while it still wants to go there and has
  a way there. It goes to a nearer place first when that is on its way: when the way on from there takes
  no longer than the way that it has left. Without this a player may go to and fro for ever between two
  places that are each the nearer one in turn. Quake III's bots keep a long-term goal in the same way.
  They leave it for a nearby item only "if the travel back is possible and doesn't take too long", which
  is `t <= ltg_time` (`BotChooseNBGItem`, `code/botlib/be_ai_goal.c`).
- **NAV-6.22** No place takes up a player's time for ever. A player that goes for one place for more
  than a minute leaves it off. From when it leaves a place off, or goes for another instead, it leaves
  that place alone for 30 seconds. Both times are doubled each time that it has set out for the place
  before. A thing that can be used from several places is left alone while any one of them is. Else the
  player would go for those places in turn and for nothing else. The player goes to such a place all the
  same when nothing else is left to do, or once it has seen something new to use there.
- **NAV-6.23** **Withdrawn** 2026-12-29: a player that did what comes first still went to the place that it
  had set out for. Replaced by NAV-6.33 and NAV-6.35.
- **NAV-6.24** A `trigger_teleport` or a `trigger_push` that sent the player nowhere is tried again
  once something has moved and gives a new place to enter it from. The player tries it only from the
  new places. The first air tube of id's `e3m5` has a lid over it, and a player that comes to it
  before the lid opens goes nowhere. This rule is ours. A Quake III bot has its moves from a file that
  is worked out before the level is played.
- **NAV-6.26** A place is put off when three moves to it have failed since the player was last there
  (NAV-4.3). The player does not go there only to look about, as in NAV-6.2, items 3, 4 and 6, while
  anything else on that list is left. It goes there as before when a thing that was in the way sets off
  (NAV-4.3), and when it comes there by another way. In id's `e3m7` a floor under a lift's rim took up
  400 seconds.
- **NAV-6.27** A player leaves alone a door that has said which key it wants (NAV-6.14) for as long as it
  does not have that key. This holds against NAV-6.5 and NAV-6.7 too. The door cannot open for it.
- **NAV-6.28** A player may have seen a thing for the first time when that was away from its first rest,
  as a door that stood open. When the player begins the level again, the thing is back at its first rest.
  The player then learns anew, once it sees the thing, from where it can use it. What it knows of what
  the thing did stays.
- **NAV-6.29** A player that goes through lava because nothing else is left (NAV-4.7) may die there. So it
  first notes the places that it can still go to, as one that has no way on does (NAV-6.12), and leaves
  those for last when it begins again (NAV-6.35). It does not note them when it is in lava already.
- **NAV-6.30** A player may run at a door or a button for its whole time (NAV-6.4) and never come against
  it. Such a run does not count as a use. The player leaves out the point that it ran from, and uses the
  thing from another. When it has left out every point it knows them all again, and the run counts. A
  button of id's `e1m1` is under a ledge: a player that runs at it from there goes over its top.
- **NAV-6.31** A player says when nothing new is left that it knows a way to. That is while it goes to one
  of these, which it has seen already:
  - a floor that it has not been on (NAV-6.2, item 4);
  - a thing to use again (NAV-6.2, item 5);
  - a part of a floor where it has not been (NAV-6.2, item 6), or where it was when something opened
    (NAV-6.13).
- **NAV-6.32** A thing that the player stands on has worked once the player has seen it at a second rest.
  Until then it counts as one that did nothing, and the player goes back to it as in NAV-6.5. Something
  may stop a lift on its way up, and id's `plat_crush` (`plats.qc`) then sends it down again. A demon
  that stands at the lift of id's `e3m7` does so.

  A second rest is further from the first than the thing moves in a tenth of a second. A lift that is
  stopped just after it set off has less than that to go back. Then `SUB_CalcMove` (`subs.qc`) does not
  move it but has it stand still: "`if (traveltime < 0.1)`", "`self.velocity = '0 0 0';`",
  "`self.nextthink = self.ltime + 0.1;`". That is no place that the lift takes a player to.

- **NAV-6.33** A player that goes to its goal or to what comes first (NAV-6.14) no longer has the place that
  it had set out for. It chooses anew afterwards, from where it then is. It may choose the same place
  again, as it does not leave that alone (NAV-6.22). So a player that goes into a shutter that has
  opened goes on into the room behind it, which is then the nearest. A player that gets out of slime
  still has its place (NAV-4.24). Else it would go in for the same place again and again, and its time
  for that place would never be over.

  In id's `e4m5` a player opened the door to the exit with the silver key. It turned back at the exit for
  a place that it had set out for before that, and came back 15 minutes later.

  Quake III's bots do so for a fight: "`//empty the goal stack`", "`trap_BotEmptyGoalStack(bs->gs);`"
  (`AINode_Seek_LTG`, `code/game/ai_dmnet.c`). They choose a new long-term goal every 20 seconds besides:
  "`if (bs->ltg_time < FloatTime())`", "`bs->ltg_time = FloatTime() + 20;`" (`BotGetItemLongTermGoal`).
- **NAV-6.34** A thing sets off too when it is somewhere else all at once and had no speed. id's
  `SUB_CalcMove` (`subs.qc`) does that to a thing with less than a tenth of a second to go:
  "`if (traveltime < 0.1)`", "`self.velocity = '0 0 0';`", "`self.nextthink = self.ltime + 0.1;`". The five steps over the slime
  of id's `e2m5` come out of the wall so, and a player that did not know it went into the slime. When a
  level begins again its things are back where they were first, and none of them has set off.
- **NAV-6.35** A player that begins again leaves the places that it was trapped in for last. These are the
  places that it could still go to when it had no way on (NAV-6.12). A move into one of them from outside
  costs 60 seconds more. A key that lies there does not come before all else (NAV-6.14). None of this
  holds for the player's goal, nor for anything else that comes first.
- **NAV-6.36** When a player dies in single player, the level begins again (PHYS-10.6), and all that the
  player did in it is undone. The player then uses again each thing that it pushed or shot and that moved
  another thing (NAV-6.13), as if it had not used it. It leaves alone a thing that it can use only from
  places that it was trapped in (NAV-6.35). In a game that goes on after a death, as in coop, it does
  not do this.

  In id's `e3m7` a target that is shot opens a hatch over a shaft. A shut hatch is a floor to walk on, so
  it never stops the player, and NAV-6.13 has the player shoot the target again only for what stops it.
- **NAV-6.37** A player that has nowhere to go may be held up only by a thing that moves now and would
  crush it (NAV-4.19). That is so when a place that it cannot come to is at the end of a move that is
  not kept out for another reason, and the thing is in the way of that move or of the run to its start.
  The player then stands still. In a while the thing is past, or it goes up, and the move is in the
  routes again. This holds for a player that only explores too. Without it the player takes the moment for a
  dead end (NAV-6.12). Behind the gate of id's `e2m7` that NAV-4.19 tells of, the only way back is under
  the block.

## Constants

Each is named by its module of `crates/qs-nav/src/` and its name there. Where a value comes from is one
of these:

- the game: id's source or QuakeC has it;
- Quake III: `code/botlib/` has it;
- worked out from: it follows from a player's size, speed or jump. Under another gravity a trial (NAV-3)
  still says what a player can do, but a move may not be proposed;
- chosen: this design's own, by judgement and by what id's levels showed. No source has it. A trial
  decides what a move does, so a poor value makes a player slower or has it miss a way.

| Name | Value | Source | What it is |
| --- | --- | --- | --- |
| `areas::PLAYER_HULL` | `1` | the game: `SV_HullForEntity`, WORLD-1.4 | The hull a player moves in (`SV_HullForEntity`, WORLD-1.4) |
| `areas::CONTENTS_SOLID` | `-2` | the game: `bspfile.h` | `CONTENTS_SOLID` |
| `areas::MIN_FLOOR_NORMAL` | `0.7` | the game: `SV_FlyMove`, PHYS-7.2 | A floor's normal points up by more than this for a player to stand on it (`SV_FlyMove`, PHYS-7.2) |
| `areas::WORLD_EXTENT` | `65536.0` | chosen | How far from the origin a plane's winding reaches before it is cut: past any map's edge |
| `areas::PLANE_TOLERANCE` | `0.02` | chosen | How near a plane a corner is taken to be on it, in units |
| `areas::MIN_CORNERS` | `3` | worked out from: a triangle | The corners of the least piece of a plane that has an area |
| `areas::FLOOR_DEPTH` | `20.0` | worked out from: a step, 18, and a little | How far down a player that stands on a floor may be above it, as on a step's edge |
| `areas::EDGE_TOLERANCE` | `1.0` | chosen | How far outside a floor's edge a point is still taken to be over it, in units, and how far apart two edges are that run along each other (NAV-2.11) |
| `areas::CONTACT_INSET` | `14.0` | worked out from: half a player's box, 16, less 2 | How far to the side of a thing's box a player's origin is once the player has run into the thing by a unit or two (NAV-6.4) |
| `areas::MAX_FLOOR_SQUARES` | `128` | chosen | The most squares along a floor |
| `areas::MAX_PIECES` | `4000000` | chosen | The most pieces the floors are cut into before the map is refused |
| `reachability::JUMP_RISE` | `45.0` | worked out from: 270 a second under id's gravity, 800 | How high a ledge a player jumps onto: what `JUMP_SPEED` under id's gravity rises, 45.6, less what the game's frames take off it |
| `steps::HEADROOM_STEP` | `8.0` | chosen | How far apart the heights are that the room over a jump is looked for at |
| `floor::EDGE_POINT_SPACING` | `48.0` | chosen | How far apart the points of an edge that a move is proposed from are |
| `floor::MAX_EDGE_POINTS` | `8` | chosen | The most points of one edge |
| `floor::EDGE_PART_LENGTH` | `4.0` | chosen | The length of the parts of an edge of a thing that are looked at for whether a player fits there, and the most of them |
| `floor::MAX_EDGE_PARTS` | `256` | chosen | as the one above |
| `floor::EDGE_SETBACKS` | `[12.0, 4.0, 1.0]` | chosen | How far back from an edge a move starts, the farthest first that is over the same floor |
| `steps::EDGE_OFFSETS` | `[2.0, 8.0, 16.0, 24.0]` | chosen | How far out over an edge a move goes, in the order tried |
| `steps::LANDING_MARGIN` | `8.0` | chosen | How much further in a jump ends when the floor goes on there |
| `leaps::MIN_LEAP_DROP` | `19.0` | worked out from: a step, 18, and what a player stands off its floor, 1/32, rounded up | How deep the floor drops at an edge that a player leaps from (NAV-2.4, NAV-3.4) |
| `leaps::RUN_UPS` | `[40.0, 24.0, 10.0, 3.0]` | chosen | How far back from an edge a leap starts, to jump at the edge at a run |
| `steps::FLOOR_SEARCH_DEPTH` | `60.0` | chosen | How far below the height it was sought at a floor is taken for the one by an edge |
| `steps::MAX_FALL` | `8192.0` | chosen | How far down a player may fall: the height of a map |
| `steps::MAX_CLIMB_OUT` | `64.0` | worked out from: `water::RIM_RISES` | How far over a player that swims beside a thing it may still climb out on to that |
| `areas::ABOVE_FLOOR` | `0.05` | chosen | How far over a floor a point is, to be in the area over it |
| `floor::MIN_EDGE` | `1.0` | chosen | The shortest edge that a move is proposed over |
| `proposed::MAX_PER_HEADING` | `3` | chosen | The most moves of one kind between two floors |
| `proposed::START_SPACING` | `16.0` | chosen | How far apart, at least, the starts of two of them are |
| `landings::CELL_SIZE` | `128.0` | chosen | How wide a square of the index of the places a leap may land on is |
| `landings::CELL_RADIUS` | `3` | chosen | How many squares off a leap may land |
| `leaps::MIN_LEAP` | `24.0` | chosen | The shortest leap: a shorter one is a step or a fall |
| `leaps::MAX_LEAPS` | `14` | chosen | The most leaps proposed from one point of an edge, the shortest first |
| `leaps::MAX_LEAP_SLOPE` | `0.5` | chosen | How far to a side of straight out from an edge a leap may go: half its length |
| `leaps::EARLY_TAKEOFF` | `1/72` | worked out from: a frame of a 72nd of a second | How much sooner than at the edge a player may leave the ground (NAV-2.10, NAV-3.4) |
| `leaps::FLIGHT_POINTS` | `10` | chosen | The points of a leap's flight at which it is looked whether the player fits there |
| `leaps::SWIM_POINTS` | `60` | chosen | How many points of a leap's flight are looked at, to see where the player falls into a liquid |
| `floor::CORNER_INSET` | `0.3` | chosen | How far a corner of a floor is drawn in toward its middle, for a leap to land beside the corner |
| `floor::LANDING_INSET` | `16.0` | worked out from: half a player's width, 16 | How far in from an edge of a floor, toward its middle, a leap over that edge lands |
| `water::LIQUIDS` | `CONTENTS_LAVA..=-3` | the game: `bspfile.h` | `CONTENTS_LAVA`, `CONTENTS_SLIME` and `CONTENTS_WATER` |
| `water::CONTENTS_LAVA` | `-5` | the game: `bspfile.h` | as the one above |
| `water::CONTENTS_SLIME` | `-4` | the game: `bspfile.h` | as the one above |
| `water::WATER_CUBE_SIZE` | `48.0` | chosen | The side of the cubes that a liquid has a place in each of |
| `water::POINT_OFFSETS` | `[0.0, -16.0, 16.0]` | chosen | The points of a cube tried for its place, by how far from its middle along each axis |
| `water::POINT_HEIGHTS` | `[0.0, -8.0, 8.0, -16.0, 16.0, -23.0, 23.0]` | chosen | The same along the height, closer together, as in a shallow pool a player swims in a thin layer |
| `water::FEET` | `-23.0` | the game: PHYS-8.4 | Where a player's feet and its middle are, from its origin: with a liquid 1 over the one and at the other, it swims (PHYS-8.4) |
| `water::MIDDLE` | `4.0` | the game: PHYS-8.4 | as the one above |
| `water::LIQUID_SAMPLE_STEP` | `4.0` | chosen | How far apart the points of a way through a liquid are that are looked at |
| `swims::SURFACE_DISTANCE` | `64.0` | chosen | How far a player swims up to the surface from a place that it climbs out from |
| `swims::RIM_DISTANCES` | `[24.0, 40.0, 56.0, 72.0]` | chosen | How far across a rim that a player climbs out over is from the place |
| `swims::RIM_DIRECTIONS` | `16` | chosen | The directions in which a rim is sought |
| `swims::RIM_HEIGHTS` | `[20.0, 40.0, 64.0]` | worked out from: a jump out of water and a step | How far over a player at the surface a rim is looked for from, the lowest at which the player fits: more than a jump out of the water rises, 31, and a step |
| `swims::MAX_RIM_DROP` | `24.0` | chosen | How far under a player at the surface the floor past a rim is at most |
| `water::MAX_WATER_PLACES` | `200000` | chosen | The most places of a level's liquids before the map is refused |
| `player::FL_ONGROUND` | `512.0` | the game: `server.h` | `FL_ONGROUND` |
| `player::WAIST_DEEP` | `2.0` | the game: PHYS-8.4 | The `waterlevel` from which a player swims (PHYS-8.4) |
| `travel::RUN_COMMAND_SPEED` | `400.0` | worked out from: above `sv_maxspeed`, 320 | The speed a player asks for, more than any game lets it run at |
| `travel::JUMP_BUTTON` | `2` | the game: `button2`, the bit 2 of a move | The button a jump holds |
| `player::FRAMES_A_SECOND` | `72.0` | the game: `Host_FilterTime`, `host.c` | The frames of a second of a trial |
| `prediction::MAX_FRAMES` | `160` | chosen | The most frames of a trial besides those of a run to its end: over two seconds |
| `prediction::FIRST_FRAME_LIMIT` | `1.5` | chosen | Under this many frames a trial has run one |
| `prediction::MAX_STILL_FRAMES` | `40` | chosen | How many frames in a row a player may stand still before the trial has failed |
| `prediction::START_TOLERANCE` | `24.0` | chosen | How near where a trial began, and how near its speed, a player is for the trial to hold for it |
| `player::SAME_SPEED` | `60.0` | chosen | as the one above |
| `prediction::MAX_WAIT_FRAMES` | `1440.0` | chosen | The most frames of a trial that the player waits in, for a thing to come, to take it along or to let it by: twenty seconds |
| `prediction::FREE_FLIGHT_FRAMES` | `72.0` | chosen | The frames of one flight that are taken off the trial's: a second, longer than a jump (NAV-3.6) |
| `prediction::MAX_EXTRA_FLIGHT_FRAMES` | `1440.0` | chosen | The most frames in the air besides those: twenty seconds (NAV-3.6) |
| `prediction::RISING_SPEED` | `10.0` | Quake III: `AAS_PredictClientMovement`, `be_aas_move.c` | A player that rises faster than this may graze a liquid in a trial, in units a second (NAV-3.13) |
| `prediction::IDLE_WAIT_FRAMES` | `72.0` | chosen | The frames of a trial that the player waits in for a thing that nothing is about to move: a second (NAV-5.6) |
| `prediction::STILL_DISTANCE` | `0.2` | chosen | How far a player moves in a frame, at least, not to be still |
| `prediction::TELEPORT_DISTANCE` | `60.0` | chosen | How far a player goes in a frame at most, unless something sends it |
| `travel::START_TOLERANCE` | `8.0` | chosen | How near a move's start across a player is at it |
| `travel::MAX_PLATFORM_TRAVEL` | `56.0` | the game: a player's height | How far a thing has gone at most for a player to run off it all the same |
| `travel::STAND_BACK_DISTANCE` | `32.0` | worked out from: a player's width, 32 | How far back from a move's start a player waits for what it goes on to |
| `travel::END_TOLERANCE` | `6.0` | chosen | How near its end across a player on the ground stops |
| `player::STILL_SPEED` | `1.0` | chosen | Under this speed a player that is not on the ground stands on something all the same |
| `travel::MIDDLE_TOLERANCE` | `24.0` | chosen | How near the middle of what carries it a player stands |
| `player::MIN_RUN_SPEED` | `100.0` | chosen | The slowest a player is taken to run, to time a move by |
| `travel::HEIGHT_TOLERANCE` | `2.0` | chosen | How near its end's height a swimmer is at it |
| `travel::HOVER_SPEED` | `1.0` | the game: `SV_WaterMove`, `sv_user.c` | The speed up that a player asks for to stay at its height in water: id's `SV_WaterMove` (`WinQuake/sv_user.c`) has one that asks for no speed at all sink ("`wishvel[2] -= 60;`") |
| `player::MAX_FALL_TIME` | `3.0` | worked out from: under id's gravity, 800, a fall comes to the game's highest speed, 2000, in 2.5 seconds | How long a player is in the air before something holds it up there, and how long it then steers one way, in seconds (NAV-4.11) |
| `player::AIR_STEER_TIME` | `4.0` | chosen | as the one above |
| `player::AIR_STEER_TURN` | `135.0` | chosen | How far round the next way is, in degrees: the eight of the compass in turn, each far from the last |
| `travel::SHORT_LEAP_DISTANCE` | `32.0` | the game | A player's width. A leap that comes down further than this before its end is too slow (NAV-3.16) |
| `travel::RUN_UP_DISTANCE` | `24.0` | chosen | How far a player at rest runs until it is about as fast as it goes, under id's `sv_accelerate` of 10 (NAV-3.7) |
| `travel::DEEP_EDGE` | `36.0` | chosen | How deep the floor drops at an edge that a player does not slide over: two steps (NAV-3.7, NAV-4.26) |
| `travel::START_AREA` | `32.0` | worked out from: a player's width, 32 | How near the start of its move a player makes the move from where it is, when something keeps it from the start: a player's width |
| `player::CLEAR_AHEAD` | `9.0` | the game: `CheckWaterJump`, `client.qc` | How far ahead of its middle a player's box is clear when no wall is within the 24 units that the game looks for one to throw it up at: its half width less, and a little |
| `player::SWIM_YAWS` | `[0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0]` | chosen | Where a player in water may face, in degrees |
| `sidestep::BLOCKED_SPEED` | `40.0` | chosen | Under this speed along its way a player is held up |
| `sidestep::SPEED_GAIN` | `1.0` | chosen | How much faster than in the last frame it is when it gains speed |
| `sidestep::BLOCKED_FRAMES` | `8` | chosen | How many frames in a row it is held up for before it goes to the side |
| `sidestep::SIDESTEP_FRAMES` | `20` | chosen | How many frames it then goes to the side for: about 90 units at Quake's 320 a second |
| `sidestep::SIDE_CLEARANCE` | `8.0` | worked out from: two frames at 320 units a second, rounded down | How much floor there must be to the side, past where the player would come to a stop |
| `rests::SOLID_BSP` | `4.0` | the game: `server.h` | `SOLID_BSP` |
| `rests::REST_TOLERANCE` | `1.0` | chosen | How near a rest a thing's origin is for it to be there, in units |
| `planner::MAX_DEAD_END_PLACES` | `32` | chosen | The most places that are a dead end together (NAV-4.20). More are a part of the level |
| `rests::LEAVE_DELAY` | `0.5` | chosen | How long a player takes to turn round and leave when a thing comes at it, in seconds (NAV-4.16) |
| `rests::LEAVE_SPEED` | `200.0` | worked out from: the speed of a player that swims, 224 | How fast a player gets out of the way, in units a second (NAV-4.16) |
| `rests::SHORTEST_TRIP` | `0.1` | the game: `SUB_CalcMove`, `subs.qc` | A thing that has less far to go than it moves in this time stands still for as long, in seconds (NAV-6.32) |
| `rests::MAX_RESTS` | `8` | chosen | The most rests of one thing that are kept |
| `rests::LANDING_DISTANCE` | `300.0` | worked out from: a running jump under id's gravity | How far across from a thing the floors lie that moves lead on to it from: a running jump's length |
| `rides::MAX_EDGE_DISTANCE` | `1500.0` | chosen | How far across from a thing a floor has a corner that may have an edge as near as that |
| `scene::CONTACT_DISTANCE` | `18.0` | worked out from: half a player's width, 16 | How far across from a player's origin what its box is against is, and a little more, and how far that box goes under its origin, with a step that stops no one, and over it |
| `scene::CONTACT_BELOW` | `6.0` | worked out from: the bottom of a player's box and a step, 24 and 18 | as the one above |
| `scene::CONTACT_ABOVE` | `32.0` | worked out from: the top of a player's box | as the one above |
| `rides::JUMP_OFF_DISTANCE` | `224.0` | worked out from: a running jump under id's gravity | How far before its edge, in units, a player jumps off a thing that may be on its way out from under it: as far as a running jump goes with a player's box still on the edge at each end |
| `scene::PATH_POINT_SPACING` | `16.0` | chosen | How far apart, in units, the points of a thing's way are where a player may get on it |
| `scene::MAX_PATH_POINTS` | `256` | chosen | The most points of one way that are looked at |
| `scene::ACTOR_DISTANCE` | `32.0` | worked out from: a player's width, 32 | How far off, across, someone may be that has stopped a player (NAV-4.14) |
| `scene::NEARBY_DISTANCE` | `64.0` | chosen | How near a player, in units, a thing that moves may be about to let it by |
| `avoided::AVOID_TIME` | `6.0` | Quake III: `AVOIDREACH_TIME`, `be_ai_move.c` | How long, in seconds, a move that failed is kept out of a route, doubled each time it fails again (NAV-4.3) |
| `activations::MIN_REST_TIME` | `0.5` | chosen | How long, in seconds, a thing has to have stood to set off anew (NAV-6.13) |
| `goals::GOAL_TIMEOUT` | `60.0` | chosen | How long, in seconds, a player goes for a place before it leaves that alone, doubled each time it has set out for it (NAV-6.22) |
| `goals::AVOID_GOAL_TIME` | `30.0` | Quake III: `AVOID_DEFAULT_TIME`, `be_ai_goal.c` | How long, in seconds, a player leaves a place alone that it has set out for, doubled each time (NAV-6.22) |
| `avoided::MAX_TRIES` | `3` | chosen | How many times a move fails before it is given up |
| `recent::MAX_REPEATS` | `4` | Quake III: `AVOIDREACH_TRIES`, `be_ai_move.c` | How many times in a row, each within `KEPT_OUT` of the last, a player makes a move before that counts as a failure: it goes to and fro |
| `journey::PREDICTION_FRAMES` | `24` | chosen | The most frames of trials in a frame of the player's: past them it stands, and goes on with the trial in its next (NAV-4.4) |
| `journey::TRAVEL_TIME_MARGIN` | `1.0` | chosen | How much longer than its trial a move may take before it has failed |
| `floor_run::PROGRESS_TIMEOUT` | `2.0` | chosen | How long a player runs over a floor and comes no nearer before the run has failed, in seconds (NAV-4.13) |
| `floor_run::RUN_EXPIRY` | `0.2` | chosen | How long after a player left a run off it begins anew, in seconds |
| `floor_run::PROGRESS_DISTANCE` | `8.0` | chosen | How much nearer counts, in units |
| `avoided::BLOCKED_AREA` | `Vec3::splat(32.0)` | worked out from: a player's width, 32 | How far round the point where a run was stopped by nothing known it is stopped again |
| `floor_run::ARRIVAL_DISTANCE` | `24.0` | chosen | How near the place it goes to a player is there, across |
| `ways_back::RECOVERY_DISTANCE` | `256.0` | chosen | How far a player at no place looks for one, and the most points that it tries in turn |
| `ways_back::MAX_RECOVERY_POINTS` | `64` | chosen | as the one above |
| `cost::RUN_SPEED` | `320.0` | worked out from: `sv_maxspeed` | The speed a move's length is turned into a time by |
| `cost::STEP_COST` | `20` | chosen | What a walk or a stroke is taken to cost, in milliseconds besides its length (NAV-4.21) |
| `cost::LEDGE_COST` | `700` | Quake III: `rs_startwalkoffledge` | The same for a walk off a ledge |
| `cost::BARRIER_JUMP_COST` | `1000` | Quake III: `rs_barrierjump` | The same for a jump up a step |
| `cost::WATER_JUMP_COST` | `300` | chosen | The same for a jump out of water |
| `cost::LEAP_COST` | `3000` | Quake III: `rs_startjump` | The same for a leap |
| `cost::RIDE_COST` | `3000` | chosen | The same for a ride, and for a thing that is to come first |
| `avoided::FAILURE_COST` | `3000` | chosen | The same for each move to a place that has failed since the player was there |
| `avoided::GIVEN_UP_COST` | `60000` | chosen | The same for a move that was given up before (NAV-4.3) |
| `planner::SLIME_COST` | `60000` | chosen | The same for going into slime, so much that a player does it when it has nowhere else to go |
| `planner::DETOUR_COST` | `3000` | chosen | The same for a run that something which has moved there stands across: the way round it, or a try in vain (NAV-4.21) |
| `planner::TRAP_COST` | `60000` | chosen | The same for going where the player knows no way back from (NAV-4.12), and into a place that it was trapped in before (NAV-6.35) |
| `platform::JUMP_TIMEOUT` | `0.1` | chosen | How long the thing that carries a player is stuck before the player jumps, in seconds (NAV-5.15) |
| `platform::GET_OFF_TIMEOUT` | `2.0` | chosen | How long the thing that carries a player is stuck before the player gets off it, and before that has no way on from there, in seconds (NAV-5.9) |
| `platform::GIVE_UP_TIMEOUT` | `20.0` | chosen | as the one above |
| `journey::LOOK_INTERVAL` | `0.1` | chosen | How often, in seconds, a player looks about, and where the things that move are |
| `explored::MAX_SIGHT_LINES` | `256` | chosen | The most places a look is cast at |
| `explored::SIGHT_DISTANCE` | `2048.0` | chosen | How far a player sees a place, in units |
| `known_entity::SOLID_TRIGGER` | `1.0` | the game: `server.h` | `SOLID_TRIGGER` |
| `known_entity::EXIT_CLASS` | `b"trigger_changelevel"` | the game: the games' QuakeC | The class of what ends a level, in each of the games |
| `known_entity::TELEPORTER_CLASSES` | `[b"trigger_teleport", b"trigger_push"]` | the game: the games' QuakeC | The classes of what sends a player elsewhere, in each of the games |
| `known_entity::JUMP_REACH` | `40.0` | worked out from: a jump under id's gravity, 800 | How much higher than it stands a player's box is at the top of a jump, and a little less |
| `ground::TOUCH_MARGIN` | `20.0` | worked out from: half a player's width, 16 | How far to the side of a thing's box a player's origin is as it touches it, and a little more |
| `known_entities::HALF_WIDTH` | `16.0` | the game: half a player's width | How far to the side of it a player's origin is when it stops the player |
| `known_entities::TOUCH_DISTANCE` | `15.0` | worked out from: half a player's width, 16 | How far to the side of it a player's origin is with its box in it |
| `ground::TOUCH_BELOW` | `32.0` | worked out from: the top of a player's box | How far under and over a thing's box a player's origin is as it touches it |
| `ground::TOUCH_ABOVE` | `24.0` | worked out from: the bottom of a player's box | as the one above |
| `known_entities::MELEE_DEPTH` | `60.0` | worked out from: `W_FireAxe`, `weapons.qc` | How far under a thing's box a player's origin is as it strikes it from beside it: the 64 units that `W_FireAxe` reaches, less what the thing is off to the side, from 16 over the origin |
| `ground::POINT_SPACING` | `12.0` | chosen | How far apart the points round a thing that a player may touch it from are |
| `ground::CLOSE_POINT_SPACING` | `4.0` | worked out from: a button 36 wide less a player's width, 32 | How far apart they are for a thing that is pressed (NAV-6.4) |
| `ground::MAX_POINTS` | `24` | chosen | The most of those points along one side |
| `ground::MAX_CLOSE_POINTS` | `72` | worked out from: as far along as `POINTS`, 24 * 12 / 4 | The most of the close ones along one side |
| `scene::EXPLORE_CELL_SIZE` | `64.0` | chosen | The side of the squares that a player goes over a level by |
| `known_entity::PUSH_TIME` | `1.5` | chosen | How long, in seconds, a player runs at a thing to touch it, and stands on one to be taken along |
| `known_entity::STAND_TIME` | `3.0` | chosen | as the one above |
| `known_entity::TELEPORTER_WATCH_TIME` | `30.0` | chosen | How long, in seconds, a player tries again and again where a teleporter leads that leads elsewhere each time |
| `activations::ACTIVATION_DELAY` | `3.5` | chosen | How long, in seconds, after a player has used a thing another that sets off is moved by it: a button does what it does once it is in, and what it fires may have a `delay`, in id's levels mostly of 1 to 3 |
| `activations::MAX_FAILED_USES` | `2` | chosen | How often in a row a player uses a thing to no end before it is not what moves another: a button may still be in the first time |
| `known_entity::SHOOT_TIME` | `6.0` | chosen | How long, in seconds, it shoots at a thing |
| `known_entity::FL_CLIENT` | `8.0` | the game: `server.h` | `FL_CLIENT` and `FL_MONSTER` |
| `known_entity::FL_MONSTER` | `32.0` | the game: `server.h` | as the one above |
| `retries::CONFINED_TIMEOUT` | `30.0` | chosen | How long it does so on a floor that is no more than the spot where it stays, in seconds |
| `retries::STATIONARY_DISTANCE` | `32.0` | worked out from: a player's width, 32 | How far a player goes from a spot, in units, before it stays there no more (NAV-6.7) |
| `retries::STUCK_TIMEOUT` | `120.0` | chosen | How long a player goes on trying what it has tried when it learns nothing by that, in seconds |
| `activations::MAX_TIMES_UNDONE` | `3` | worked out from: the three hits that id's `e1m7` asks for | How often a player uses a thing again because another has undone what it did (NAV-6.13) |
| `activations::OPENING_WAIT` | `10.0` | chosen | How long after a thing set off a player waits for it to open a way, in seconds (NAV-6.18) |
| `activations::TRIGGER_DEPTH` | `32.0` | worked out from: a player's width, 32 | How much further on than where a player was as a thing set off it goes to set that off again (NAV-6.13) |
| `activations::RETURN_DISTANCE` | `16.0` | chosen | How far a thing is from where it was at rest first when it sets off for there: more than it goes in a frame (NAV-6.13) |
| `known_entities::MOVED_DISTANCE` | `1.0` | chosen | How far a thing is from where it was seen first when it has moved from there |
| `activity::BRAKE_TIMEOUT` | `1.0` | chosen | How long, in seconds, a player brakes at most by a thing before it finds out where that leads (NAV-6.16) |
| `activity::SETTLE_TIMEOUT` | `1.0` | chosen | How long, in seconds, a player waits at most for a thing that it has set going to come to rest (NAV-6.4) |
| `activity::LONGEST_FRAME` | `0.1` | `Host_FilterTime` in id's `host.c` | The longest frame that the game runs, in seconds. The player did something else in what is longer (NAV-6.16) |
| `activations::MAX_OPEN_DURATION` | `30.0` | chosen | How long, in seconds, a thing stays at most where another has moved it before it goes back by itself (NAV-6.13) |
| `activity::STRAIGHT_RUN_OFFSET` | `16.0` | worked out from: a player's width, 32 | How far to the side of the point that it touches a thing from a player runs straight at the thing |
