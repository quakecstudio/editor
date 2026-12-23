# Navigation

Prefix: `NAV` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how a player gets round a level: a bot, an agent and the smoke test's player alike
([ADR-0036](../adr/0036-one-navigation-system.md)). It is this project's design, not engine
behaviour. The prior art is Quake III Arena's Area Awareness System
(`id-Software/Quake-III-Arena@dbe4ddb10315479fc00086f08e25d968b4b43c49`, `code/bspc/` and
`code/botlib/`), which cuts a level into areas and links them by moves. Implemented by `qs-nav`.

## NAV-1 Areas

**Source:** this design, after `code/bspc/aas_create.c` (`AAS_Create`).

### Behaviour

- **NAV-1.1** The areas of a level are the leaves of its world's hull 1 that are not
  `CONTENTS_SOLID`. That is the hull a player moves in (WORLD-1.2, WORLD-1.4). Quake III makes such a tree for
  its areas: it expands each brush by the player's box (`AAS_ExpandMapBrush`). A Quake map's hull 1
  was expanded so by `qbsp`. Each area is convex, so a player in it goes to any other point of it in a
  straight line.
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
  water, slime or lava (PHYS-8.4, BOT-2.49), as the world's hull 0 has them, and its box fits. There it
  goes between points of the liquid, not floors: one in each cube of 48 units on a side in which it
  swims at the cube's middle, or else at a point off that by 16 aside, or by 8, 16 or 23 up or down, or
  by several of these. A swimmer is
  at the nearest of these, in its cube or one of the 26 round it, that it swims straight to. A level
  has at most 200,000 of them.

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
- **NAV-2.4** A leap is proposed from a point of an edge past which the floor drops by more than a step.
  It goes to the middle of another floor, or to a point beside one of its corners, that is
  no more than 60 degrees aside of straight out from the edge. A player at its top speed gets there
  before it falls to that height, and fits along the way at each tenth of the flight. The 14 nearest
  are proposed from each point.
- **NAV-2.5** Of the moves of one way between the same two floors, the three shortest are proposed whose
  starts are 16 units or more apart: one may fail where another does not.
- **NAV-2.6** From each point of a liquid, a swim is proposed to each point in the 26 cubes round it
  that the player swims straight to. From one no more than 64 units under the surface, a climb out is
  proposed in each of 16 directions. It goes to the nearest floor 24, 40, 56 or 72 units across, that
  is under the lowest of 20, 40 and 64 units over a player at the surface at which the player fits,
  and no more than 24 under that player. A fall into a liquid ends where the player first swims.

## NAV-3 Moves made

**Source:** this design. Quake III tries a jump before it keeps it (`code/botlib/be_aas_move.c`,
`AAS_PredictClientMovement`), with movement code of its own. Here the game itself makes the move.

### Behaviour

- **NAV-3.1** A move is made from how the player moves now: where it is, taken 24 above its feet
  whatever its game, as a Quake player's origin is; how fast it moves; whether it stands on something;
  and the numbers the level moves it by (BOT-4.16).
- **NAV-3.2** Each frame the player faces the end of the move and runs.
- **NAV-3.3** In the air, no more than a step below the end's height, it runs back when its speed
  would carry it more than 8 units past the end by the time it falls to that height.
- **NAV-3.4** A jump is pressed on the ground while the end is a step or more above or below. A leap is
  pressed once, on the ground, when the player is as far along the move as the edge. Neither is
  pressed in two frames in a row, as id's `PlayerJump` wants the button let go first.
- **NAV-3.5** A move is made once the player stands on the floor that it goes to, wherever on it.
- **NAV-3.6** A move is tried in a copy of the game, by the same routine that makes it. The player is put
  at its start, at rest, or for a leap at its top speed. The trial says that the player made the move,
  or where it ended. It ends when the player was sent more than 60 units in a frame, when the level
  ended, when the player stood still for more than 40 frames, or after 160 frames and as many as a
  jump is in the air. The game it was copied from does not change. A player sent in the first frame was
  put in something solid, as a shut door, and is back where it was before (PHYS-8.7): the move was
  not tried.
- **NAV-3.7** A move may be made, and tried, from anywhere on the floor that it starts on and however
  the player moves then. The player first runs straight over the floor to within 8 units of the move's
  start.

- **NAV-3.8** A swimmer goes straight to its move's end, and swims up or down until it is within 2 units
  of the end's height. One that climbs out swims up with the jump held until it is out, as id's
  `CheckWaterJump` lifts it over a rim that it faces (QW-10.11).

## NAV-4 The way from one floor to another

**Source:** this design, after `code/botlib/be_ai_move.c` (`BotMoveToGoal`, `BotAddToAvoidReach`).

### Behaviour

- **NAV-4.1** A player on its way makes one move after another. Before each it tries the move in a copy
  of the game as it is then, from where it is (NAV-3.7), and makes the move only when the trial made
  it, ended the level, or was sent somewhere. So the trial has in it what a door or a lift does at
  that moment, and no move is tried that no one is about to make. In the air it waits to land. On the
  floor of the place it goes to it runs straight there, and has arrived within 24 units.
- **NAV-4.2** The route is the quickest over the moves proposed, tried or not. A move takes the time to
  run its length at 320 units a second, and besides 0.02 seconds for a walk or a fall, 0.3 for a jump
  and 0.9 for a leap, as each is more likely to fail.
- **NAV-4.3** A move whose trial fails, or that takes the player a second longer than its trial, is kept
  out of its routes for 6 seconds, then 12, and twice as long each time up to 96. Quake III keeps a
  move out for 6 (`AVOIDREACH_TIME`). A player tries at most 4 moves a frame. With no route left it
  has no way there.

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
  more than 1 unit from those already seen, its floors are new places. At most 8 rests of one thing are
  kept.
- **NAV-5.3** A player at a thing's rest is at a place of that rest when the thing is there now, does not
  move, and is the highest thing under the player. The world's floor is its place otherwise.
- **NAV-5.4** For a new rest these moves are proposed:
  - the moves of NAV-2.3 and NAV-2.4 between its floors and the world's no more than 300 units across
    from it, with the thing in the way as it rests;
  - the same between its floors and those of each other thing as near that is at a rest now;
  - from each of its floors, a ride to the same floor at each other rest of the thing, and one back.
- **NAV-5.5** A move on to a thing that is not there now is in a route only when the thing was seen at
  two rests or more. Such a move costs 3 seconds more, and a ride costs 3 seconds. The player waits at
  the move's start until the thing is there. For a ride it goes to the middle of the floor and stands
  until the thing has come to the other rest. A player that has yet to set out from a thing that moves stands, and one on its way off runs on.
- **NAV-5.6** In a trial a player may wait for up to 10 seconds besides the time of NAV-3.6. It waits for
  a thing as NAV-5.5 has it. It also waits while it is stopped and a thing moves within 64 units of it,
  as a door that opens.
