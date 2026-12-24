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
- **NAV-2.4** A leap is proposed from a point of an edge past which the floor drops by more than a step.
  It goes to the nearest of these points of another floor that is no more than 60 degrees aside of
  straight out from the edge: 16 units in from the points along its edges (NAV-2.2), beside its
  corners, and its middle. A player at its top speed gets there before it falls to that height, and
  fits along the way at each tenth of the flight. Those to the 14 nearest floors are proposed from each
  point. Quake III's `AAS_Reachability_Jump` goes between the closest points of two floors' edges.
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
  would carry it past the end by the time it falls to that height. It asks for no more speed back than
  takes off what is too much in a frame of a 72nd of a second (PHYS-9.7). At all its speed it would lose
  so much in one frame that it lands short.
- **NAV-3.4** A jump is pressed on the ground while the end is a step or more above or below. A leap is
  pressed once, on the ground, in the last frame of a 72nd of a second before the player is as far along
  the move as the edge. A frame later it may be in the air: QuakeWorld looks for the ground after each
  move (`PM_CatagorizePosition`, `QW/client/pmove.c`). Neither is
  pressed in two frames in a row, as id's `PlayerJump` wants the button let go first.
- **NAV-3.5** A move is made once the player stands on the floor that it goes to, wherever on it.
- **NAV-3.6** A move is tried in a copy of the game, by the same routine that makes it. The player is put
  at its start, at rest, or for a leap at its top speed. The trial says that the player made the move,
  or where it ended. It ends when the player was sent more than 60 units in a frame and has landed, when
  the level ended, when the player stood still for more than 40 frames, or after 160 frames and as many as a
  jump is in the air. The game it was copied from does not change. No one is sent
  datagrams from the copy, as no one plays it: that takes a third of a frame. A player sent in the first frame was
  put in something solid, as a shut door, and is back where it was before (PHYS-8.7): the move was
  not tried.
- **NAV-3.7** A move may be made, and tried, from anywhere on the floor that it starts on and however
  the player moves then. The player first runs straight over the floor to within 8 units of the move's
  start. Something may hold it up (NAV-3.10) no more than 32 units from the start, as a shut door
  that the floor runs under. It then makes the move from where it is.

- **NAV-3.8** A swimmer goes straight to its move's end, and swims up or down until it is within 2 units
  of the end's height. One that climbs out swims up with the jump held until it is out, as id's
  `CheckWaterJump` lifts it over a rim that it faces (QW-10.11).
- **NAV-3.9** A player on the ground stops within 6 units of its move's end once it is on the floor that
  the move goes to. Short of that floor it runs on, as a floor may be narrower than 6 units.
- **NAV-3.10** A player that runs over a floor may be held up by a thing that stands there, as a crate or
  another player. After 8 frames under 40 units a second along its way, it runs to its right for 20
  frames and then goes on. When it is held up on that side too, it runs to the other. It does not do so
  while it gains speed along its way, as it does when it turns round. Nor does it do so beside a thing
  that moves, as a door that opens for it. This is what Quake III's `BotAIBlocked` does.

## NAV-4 The way from one floor to another

**Source:** this design, after `code/botlib/be_ai_move.c` (`BotMoveToGoal`, `BotAddToAvoidReach`).

### Behaviour

- **NAV-4.1** A player on its way makes one move after another. Before each it tries the move in a copy
  of the game as it is then, from where it is (NAV-3.7), and makes the move only when the trial made
  it or ended the level. So the trial has in it what a door or a lift does at
  that moment, and no move is tried that no one is about to make. In the air it waits to land. On the
  floor of the place it goes to it runs straight there, and has arrived within 24 units.
- **NAV-4.2** The route is the quickest over the moves proposed, tried or not. Running from where the
  player comes to a floor to where the next move starts counts, as it does for Quake III's
  `AAS_AreaTravelTime`. A move takes the time to run its length at 320 units a second, and besides 0.02 seconds for a walk or a fall, 0.3 for a jump
  and 0.9 for a leap, as each is more likely to fail.
- **NAV-4.3** A move whose trial fails, or that takes the player a second longer than its trial, is kept
  out of its routes for 6 seconds, and for 12 when it fails again. When it fails a third time the player
  gives it up, as what is in the way, a shut door or a stair that has risen, does not go by itself.
  A player that explores takes such moves up again when it goes back to the things that did nothing
  (NAV-6.5) and when it has nothing left (NAV-6.7). It takes up those that a thing stopped as soon as it
  finds out that the thing moves (NAV-6.13). Quake III keeps a move out for 6 seconds
  (`AVOIDREACH_TIME`), and only once it has been tried more than 4 times (`AVOIDREACH_TRIES`). With no
  route left the player has no way there.
- **NAV-4.4** A player's frame has in it at most 24 frames of trials, so that no frame of the game waits
  on a long trial. The trial goes on in the player's next frame. These rules keep the player moving
  meanwhile:
  - While it makes a move, the player tries the next one. It does so in the game as the trial of the
    first move left it.
  - Where it has no move to make yet, it stops: it runs against the way that it still slides, until it is
    slower than 60 units a second. So it does not slide off a ledge while it thinks. In water it faces
    where no wall is within 24 units: `CheckWaterJump` in the game's `client.qc` throws up a swimmer
    that faces a wall that is open over it, though it presses nothing. It asks for a speed up of 1 unit a
    second there, as `SV_WaterMove` (`WinQuake/sv_user.c`) has a player that asks for none sink, and what
    a trial says would soon hold no more.
  - What a trial says holds only for a player that is within 24 units of where the trial began, and
    within 60 units a second of its velocity then. Otherwise the move is tried again. With one exception:
    a player that stood still as the trial began, and that a blow has given a speed since, goes on with
    the trial, as a blow a second would have it begin for ever anew.
- **NAV-4.5** A trial may end with the player at rest at another place than the move goes to, as on a lift
  that it did not know or past a teleporter. The player then knows a new move, which leads to that
  place. It makes the new move as it was tried and waits for nothing first. The new move costs 3
  seconds more than the first.
- **NAV-4.6** A player on the ground or swimming may be at no place, as on top of a crate or of a door that
  has no floor of its own. It may be at one that no move leads from, as a strip of floor along a wall.
  It then goes straight to the nearest point of a place, by a move that it
  tries first. When that fails it tries the next nearest, up to 64 of them within 256 units. With none
  left it goes on to what it does with nothing else to do (NAV-6.7), and later begins again. The game does not count a player on top of a crate or a monster as on the ground, so
  one that does not move counts as standing here.
- **NAV-4.7** No route goes into lava. Going into slime costs 60 seconds more, so a player does that when
  it has nowhere else to go. One that is in slime or lava already goes on through it to get out. So
  does a player that explores, has tried what it can, and has a move from where it is to no place but
  through lava, as on the stub of a bridge that is drawn in. It comes out or it dies. A place,
  on a thing as on the world's floor, is in a liquid when the player's feet are, 1 unit up, at its
  middle. Quake III's bots go into neither: its `TFL_DEFAULT` (`code/game/be_aas.h`) has `TFL_WATER`
  in it and not `TFL_SLIME` or `TFL_LAVA`.
- **NAV-4.8** A move that a player makes more than 4 times, each within 6 seconds of the last, has failed
  as in NAV-4.3, though each was made: the player goes to and fro, as one that comes to the top of a thing
  and slides on to the next. A move has not failed the player any more once the player has made it and is
  at rest where the move goes to. A player that slides down a slope is not at rest, however slowly. A move that leaves the player elsewhere three times, with none between
  that took it where the move goes to, has failed too, however long it is between them: it slides off a
  narrow rim each time. Quake III counts each use of a move so (`BotAddToAvoidReach`,
  `code/botlib/be_ai_move.c`).
- **NAV-4.9** Each failure of a move to a place adds 3 seconds to the cost of every move there, until the
  player has come to the place, takes its failed moves up again (NAV-4.3), or has moved what stopped it
  (NAV-6.13). So a player that cannot come
  down on a floor from one edge tries what else it has left before all the other edges. The stairs of id's
  `e1m6` have hundreds over one pit.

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
  somewhere and does not swim over. The point nearest a floor's middle where the player fits is where it stands to ride. At
  most 8 rests of one thing are kept.
- **NAV-5.3** A player at a thing's rest is at a place of that rest when the thing is there now, does not
  move, and is the highest thing under the player. The world's floor is its place otherwise. A player
  that swims over the thing is at a place of the water (NAV-1.8).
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
  id's `e1m6`, does not. Such a move costs 3 seconds more, and a ride costs 3 seconds. The player waits at
  the move's start until the thing is there. For a ride it goes to the middle of the floor and stands
  until the thing has come to the other rest. A player that has yet to set out from a thing that moves stands, and one on its way off runs on.
- **NAV-5.6** In a trial a player may wait for up to 20 seconds besides the time of NAV-3.6. It waits for
  a thing as NAV-5.5 has it. It also waits while it is stopped and a thing moves within 64 units of it,
  as a door that opens.
- **NAV-5.7** A player that waits while something carries it goes to the middle of that thing. Over the
  thing's edge its box may catch on what the thing goes by, and id's `plat_crush` (`plats.qc`) turns a
  lift back each time.
- **NAV-5.8** A thing may set off again with a player on it before the player has found out how to leave
  it, as a ferry that stops for a tenth of a second. From then on the player tries moves off the thing
  while it moves. They are those that NAV-5.4 proposes to the world's floors from where the thing is now,
  the shortest first, when there is a route on from where they lead. The trial says whether the thing is
  near enough by the time that the player jumps. Such a move is made once, and is no part of a route.
- **NAV-5.9** Something may be in the way of the thing that carries the player, as a lift that is held by a
  block over the player's head. The game leaves the thing its velocity, so it looks as if it moves. When
  it has been at one point for 2 seconds, the player gets off it as in NAV-5.8. When it has been there for
  20 seconds, the player has no way on from there.
- **NAV-5.10** At a rest a thing may be where no player stands on it. Two examples:
  - the lifts of id's `e2m6`, which rest under water;
  - the lift of id's `e4m1`, which comes up out of the floor of a pool.

  On the way from there to a rest where the player stands on its top, the thing takes along a player that
  is in its way. So a ride also starts at the first point of that way where a player fits at a place, 16
  units apart. In water the player comes to the height of that point and stays at it until the thing comes.
- **NAV-5.11** A thing may move out from under a player that runs over it, as the floor of id's `e4m3` that
  slides away. Where the player may walk straight on from the thing to a floor of the world, a leap is
  proposed too. It begins 224 units before the edge, where the thing still is by then. The player does
  not wait for a thing that sets off under it before such a leap, as it does before other moves
  (NAV-5.5). The thing may carry it aside, so the leap then begins as soon as the player is level with
  the start.

## NAV-6 Finding the way through a level

**Source:** this design. Quake III's bots know the whole level from its AAS file. Here a player knows only
what it has seen, as a person does, so that a bot does not cheat and a way found shows that a person
can find one.

### Behaviour

- **NAV-6.1** A player knows a place once a line from its eye to the middle of the place meets nothing,
  within 2048 units. It knows a thing once a line from its eye meets nothing but that thing, to one of
  two points: the middle of the thing's box, or the point of the box nearest the eye. The middle of a
  box around an altar is in the stone. The player looks ten times a second, at up to 256 places each
  time. What it knows, it knows until the level ends.
- **NAV-6.2** A route goes only through places that the player knows. It may end at one that it does not
  know. The player goes to the first of these that has a route:
  1. its goal, when it knows it (NAV-6.8);
  2. what comes first (NAV-6.14);
  3. the nearest place that it does not know, or thing that it has not used;
  4. the nearest part of a floor where it has not been.
- **NAV-6.3** These are the things that a player uses, each in its way:
  - An exit is run over. So is an item, a trigger with a model that does not move.
  - A brush model with a `touch` function is run against, as a door or a button.
  - A brush model or a box with no model that takes damage is shot at from where the player saw it, as a
    button that no one reaches. A player whose best weapon strikes only what is before it, as an axe,
    goes up to the thing.
  - The top of a thing that moves is stood on, in its middle: a lift of the game's goes up only when the
    player touches the box in its middle (`plat_spawn_inside_trigger`, `plats.qc`). To one that rests
    under water the player swims down.
  - A teleporter and a thing that pushes are entered (NAV-6.10).

  The way of a thing may change, as id's secret door takes damage only while it is shut. Then the player
  uses it in the way of now, and still knows whether it has tried it and whether it did something.
- **NAV-6.4** A thing is used from the places that a player touches it from. The tops of other things that
  move are among them. The player runs against a thing for 1.5 seconds, stands on one for 3 and shoots
  at one for 6, besides the time that it takes to run there over the floor. It stops sooner when the
  thing moves, when an item is touched or gone, or when a thing shot at takes no more damage.
- **NAV-6.5** A thing may do nothing when the player uses it, as a door that wants a key. When another thing
  has worked for the first time since, the player goes back to each that did nothing. So it does when
  it has an item more, as a key that stays where it lies in a game of several players. It does not go
  back so to what is elsewhere than where it saw it first, as a door that a button has opened
  (NAV-6.17).
- **NAV-6.6** The parts of a floor are squares of 64 units. A trigger in a large room is crossed by a player
  that goes over all of them. It leaves out those where it would touch an exit that it knows, or slide
  into one.
- **NAV-6.7** With nothing left, the player uses each thing again, as what a thing does may depend on the
  time. It does not do so with an item. It goes once into each thing that it knows to send it to a place,
  as it has tried that only in a copy of the game (NAV-6.10): what it touches on the way in may open a
  door. It has no way out in any of these cases:
  - it knows no such thing;
  - it is at no place, and has come to none for two minutes (NAV-4.6);
  - it has used them again for two minutes, and since then has seen no new place and had nothing work that
    had not worked before.

  While a move is only kept out of its routes for a time (NAV-4.3), it waits for that move to come back,
  though the two minutes are over.

  When it dies the two minutes begin anew, as it begins again elsewhere.
- **NAV-6.8** A player has one of three goals:
  - Out of the level. Its goal is then each exit, a `trigger_changelevel`, that it knows.
  - A point on a floor. It comes to the floor and then runs over it to the point.
  - Anywhere, to see what there is.

  With either of the last two it does not use an exit, and makes no move whose trial ends the level.
  With the last it has no way once it has seen all that it can and has used each thing once: it does
  neither of what NAV-6.6 and NAV-6.7 say.
- **NAV-6.9** A player that has several points to choose from asks how long the way to each is. It first
  looks about, so that one that has just come into a level knows where it stands. A way's
  length is what the player runs, at 320 units a second, in the time that its moves are taken to take
  (NAV-4.2). A point that it knows no way to has none.
- **NAV-6.10** A player that comes to a `trigger_teleport` or a `trigger_push` that it knows tries going
  into it in a copy of the game. When it hangs over the floor by up to 40 units more than the player's
  height, the player jumps up into it. Once over its top the player lets itself be sent. When the player
  comes to rest at another place it knows a new move there (NAV-4.5), and goes that way when its route
  leads there. Quake III has a kind of move for each (`AAS_Reachability_Teleport`,
  `AAS_Reachability_JumpPad`).
- **NAV-6.11** A player with nothing else to do asks for one of the places that it has seen, by its
  number among them, to go there.
- **NAV-6.12** A player that dies leaves off what it was doing. It knows the level as before. It goes for
  the items again that are still there, as it has lost what it had. What it begins again with is no item
  more (NAV-6.5). It does not go on using again what it
  had used before (NAV-6.7), as that may be where it was trapped.
- **NAV-6.13** What sets off while a player uses a thing, or within 1.5 seconds after, was moved by that
  thing. A move may fail for something that a thing has moved before. Either the player is against it, as
  a door that has shut again, or it is not there to go on to, as the stairs of id's `e2m6` that a button
  raises for ten seconds. The player then uses that thing once more, and at once has the move in its routes again
  when the door opens or the stairs rise. A door that is itself shot open is shot from where it stopped the player: from
  afar it would be shut again before the player is there. A move that fails for the third time is given
  up all the same (NAV-4.3). Quake III's bots go back to what opens a door that blocks them
  (`BotAIBlocked` and `BotGetActivateGoal`, `code/game/ai_dmq3.c`).
- **NAV-6.14** A door that a player ran at, and that did not open, has said which key it wants: the bits of
  its `items`. These come before anything else that the player looks for but its goal:
  1. the door, once the player has the key;
  2. an item that gave the player such a key before, when the player has lost the key.
- **NAV-6.15** Of several things that a player can use from the place where it is, it uses the nearest
  first, after an exit that it wants and what comes first (NAV-6.14).
- **NAV-6.16** A teleporter's destination may move, as the train that is one in id's `end` does. The player
  finds that out when it is about to go in again (NAV-6.7) and the trial does not come to where the
  teleporter led before. It then stands by the teleporter for up to 30 seconds, and tries again and again
  where that leads. It goes in at once when a trial takes it out of the level and that is its goal. It
  does this again each time that it uses again what it has used.
- **NAV-6.17** A thing that the player tried in vain may move later, as the bars of id's `e1m6` do once
  the player has the key. When it moves for the first time, the player means to use it once more, as it
  does a thing that it has just seen: the player sees then what it hid.
