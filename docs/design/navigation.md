# Navigation

This page goes with the [README of `crates/qs-nav`](../../crates/qs-nav/README.md). Read that first: it has the
idea, the six parts, one frame from start to end, and where to add things. Here are how the parts pass data
to one another, a longer example, the words that the code uses, and a map of the modules.

The exact rules are in [`docs/spec/navigation.md`](../spec/navigation.md). Why there is one such crate is in
[ADR-0036](../adr/0036-one-navigation-system.md).

## How the parts fit together

```mermaid
flowchart TD
  B[BSP: hulls 0 and 1] --> A[areas: places]
  G[the game now] --> V[moving: entities at rest, the scene]
  A --> V
  A --> M[reachability: moves proposed]
  V --> M
  M --> R[route: the first move of the way]
  T[motion: a prediction in a copy of the game] --> R
  R --> E[explore: Navigator]
  E --> C[UserCmd]
```

Each part uses only the parts before it: `areas`, `moving`, `reachability`, `motion`, `route`, `explore`. The test
`navigation_parts` in `qs-tests` fails when one uses a part after it.

## An example: a locked door

The player's goal is the exit, which it has not seen. It is in a hall with a shut door.

1. The player sees the door, which is an entity to push. `Memory::choose` finds no way to the exit. So it picks
   what is new, and the door is the nearest.
2. The player runs against the door, and the door does not move. The game has told the player which key the door
   wants. `note_tried` keeps that in the door's `keys`.
3. The player goes on to other new things, and sees a key. The key is the one that the door wants, so it now comes
   before all that is new (`KnownEntities::has_priority`).
4. The player takes the key. `KnownEntities::note_items` sees a new bit in the player's items, and marks the door
   as not tried. Now the door has priority, wherever the player is.
5. The player runs against the door again, and the door opens. `Activations` notes that the player moved the door by
   pushing it. The moves that the door stopped are back in the player's routes.
6. Behind the door the player sees the exit. `choose` finds a way to the goal, which is first on its list.

The door may shut before the player is through, and stop the player's move. Then `Activations::reopen_blocking`
looks up what opened the door the last time, and has the player use that again.

## The words

The names of the types are Quake III's where it has the same idea. Its source is
`id-Software/Quake-III-Arena`: the bot library in `code/botlib/` and the bots in `code/game/`. The
spec says the same in plain words, which the first column has.

| Word in the spec | In the code | What it is | In Quake III |
| --- | --- | --- | --- |
| place | `PlaceId` | A floor of the world, a floor on top of an entity at one of its rests, or a point in water | an area number |
| move | `Reachability` | A guess that a player gets from one place to another in one way | `aas_reachability_t` |
| walk, jump, fall, leap, swim, climb out, ride | `TravelType` | How it gets there | `TRAVEL_WALK`, `TRAVEL_BARRIERJUMP`, `TRAVEL_WALKOFFLEDGE`, `TRAVEL_JUMP`, `TRAVEL_SWIM`, `TRAVEL_WATERJUMP`, `TRAVEL_ELEVATOR` |
| trial | `MovePrediction` | A move made in a copy of the game | `AAS_PredictClientMovement` |
| a move kept out of the routes | `AvoidedReachability` | A move that failed, and until when it is avoided | `avoidreach` in `bot_movestate_t` |
| goal | `Goal` | What the player was sent to: the exit, a point, or all there is | `bot_goal_t` |
| a place left alone | `AvoidedGoal` | A place that the player went for in vain, and until when it is avoided | `avoidgoals` in `bot_goalstate_t` |
| the use of a thing | `ActivateGoal` | The entity to use, how, and from where | `bot_activategoal_t` |
| thing that moves | `MovingEntities` | The brush models that stop a player: doors, lifts, trains, buttons | `aas_entityinfo_t` |
| rest | `Rest` | Where a moving entity stands still. A lift has two. Each rest has places of its own | none |
| thing to use | `KnownEntity` | An entity that the player has seen and may use: a button, a key, a teleporter, the exit | none |
| what sets a thing off | `Activator` | An entity that moves another when the player uses it | none |
| scene | `Scene` | The game at one moment, with what the player knows of the entities in it | none |
| route | `Route` | The moves to a place. Only the first is kept, as the player plans anew after it | `aas_predictroute_t` |

The names of methods say what they do to the player's knowledge. `note_*` records something, `choose`
and `begin_*` decide, `continue_*` goes on with what was decided, and `is_*` and `has_*` only ask.
A field that ends in `_time` is a time of the game, in seconds.

## Adding a rule

A new rule is made in three steps:

1. Write the rule as a statement in the spec, with the level that showed the need for it.
2. Change the code. The README's table says where.
3. Write a test that cites the statement.

## Module map

| Module | Holds |
| --- | --- |
| `lib.rs` | the parts, lowest first, and the crate's public names |
| `areas.rs` | `Areas`: the leaves of hull 1 and their floors, and which place a point is at |
| `areas/floor.rs`, `areas/landings.rs`, `areas/water.rs` | a floor and its edges; an index of the floors by where a leap lands; the places in water, and what a liquid does to a player |
| `moving/edicts.rs` | reading the fields of the game's entities |
| `moving/rests.rs` | `MovingEntities`: each entity at each rest that it was seen at |
| `moving/ground.rs` | the world with some of the rests in it: what is under a point, what touches a box |
| `moving/scene.rs` | `Scene`: the place of a point now, what is there now, what is in the way |
| `moving/vitals.rs` | `Vitals`: the health and armour of the player, and whether a blow kills it |
| `reachability.rs`, `reachability/cost.rs` | `Reachability` and its `TravelType`; what each costs in a route |
| `reachability/steps.rs`, `reachability/leaps.rs`, `reachability/swims.rs`, `reachability/rides.rs`, `reachability/ways_back.rs` | the proposers, each of its own kinds of move |
| `reachability/proposed.rs`, `reachability/links.rs` | the best few of the moves proposed between two places; which places lead to which |
| `reachability/level_map.rs` | `LevelMap`: a level's areas with its moves, worked out once for all its players |
| `motion/level.rs`, `motion/player.rs` | the game that a player is in; how the player moves, and what it can press |
| `motion/travel.rs`, `motion/sidestep.rs`, `motion/prediction.rs` | a move being made; getting round what holds a player up; a move made in a copy of the game |
| `route/known_reachabilities.rs` | the moves that one player goes by: the level's and those that it found |
| `route/planner.rs` | the search for a route, and all that it reads |
| `route/avoided.rs`, `route/recent.rs`, `route/goals.rs` | the moves that failed and until when; the moves made lately; what the player set out for lately |
| `route/journey.rs`, `route/journey/finding.rs` | `Journey`: making one move and trying the next; finding out where a teleporter leads |
| `route/floor_run.rs`, `route/platform.rs` | the run over the last floor to a point; the lift that a player is on |
| `explore/memory.rs` | `Memory`: all that a player knows, in the four parts that follow |
| `explore/explored.rs` | the places that it has seen and been to, and the floor that is left |
| `explore/known_entity.rs`, `explore/known_entities.rs` | an entity to use, and what came of it; all of them, and what the player has |
| `explore/activations.rs` | what set each entity off |
| `explore/retries.rs` | what it tries again, and when it gives up |
| `explore/choose.rs` | what it goes to next, as one ordered list |
| `explore/navigator.rs`, `explore/navigator/activity.rs` | `Navigator`: a frame from start to end; using one entity |
