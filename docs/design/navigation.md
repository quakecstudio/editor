# Navigation

How `crates/qs-nav` gets a player round a level: a bot, an agent and the player that checks a map
alike. Read this before changing the crate. The behaviour, statement by statement, is
[`docs/spec/navigation.md`](../spec/navigation.md), and why there is one such crate is
[ADR-0036](../adr/0036-one-navigation-system.md).

## The idea

The design is Quake III's. A level is cut into **places**, the floors that a player stands on and the
points of the water that it swims at. **Moves** lead from one place to another: a walk, a jump, a
fall, a leap, a swim, a ride. A move is only a guess, made from the shape of the level. Just before
the player makes a move, it tries the move in a copy of the game. What the copy does decides.

A player does not get to see the whole level, as Quake III's bots do. It knows the places and the
entities that it has had in sight. So it explores: it goes to what may show it the way, until it knows
the way to its goal.

## The parts

The crate has six parts. Each answers one question, and uses only the parts above it in this table.
The test `navigation_parts` in `qs-tests` fails when one uses a part below it.

| Part | The question it answers | Spec |
| --- | --- | --- |
| `areas` | Where can a player be? | NAV-1 |
| `moving` | Where are the lifts and the doors now, and what is in the way? | NAV-5.1 to 5.3 |
| `reachability` | What might lead from one place to another? | NAV-2, NAV-5.4 |
| `motion` | What does a player press to make one move, and does the move work? | NAV-3 |
| `route` | Which moves lead there, and what if one fails? | NAV-4 |
| `explore` | Where does the player want to go next? | NAV-6 |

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

A **move** is a `Reachability` in the code, and a trial of one is a `MovePrediction`.
[The words](#the-words) has all such names.

Two types are the way in:

- `Navigator` (`explore`) finds its way through a level that it has not seen, to a `Goal`.
- `Journey` (`route`) goes to a point by moves that it knows already.

## One frame

The caller gives `Navigator::step` the game as it is and a goal, and gets back a `Step`: a command for
this frame, that the player has arrived, or that it has no way. In order:

1. **It looks about** (`begin`). `Journey::look` finds out where the entities that move are. One at
   a rest that the player had not seen it at adds the places on it and the moves to and from them.
   `Memory::look` notes the places and the entities that are in sight, ten times a second.
2. **It goes on with what it uses** (`continue_activity`), as a button that it runs against.
3. **It notes what that moved** (`Memory::note_activations`), so that what it chooses next takes that in.
4. **It goes on its way** (`follow_route`), when it uses nothing. `Journey::advance` does this:
   - While the player makes a move, it gives the command of that move, and tries the next move from
     where the prediction of this one ended.
   - When the player has made the move, it asks `Memory::choose` for the first move of a new route. It
     tries that move, at most 24 frames of the prediction in one frame of the game. The player stands until
     the prediction is over.
   - When the prediction fails, the move is kept out of the player's routes for a while, and it asks again.
5. **It acts where it is**, when `choose` says that it is where it wants to be, or that nothing leads
   on. `Navigator::step` has the list of what it may do there, first to last: come to its goal, use an
   entity, take up what did not work before, run over the floor, get out from under a lift, wait, try all
   once more, give up.

## An example: a locked door

The player's goal is the exit, which it has not seen. It is in a hall with a shut door.

1. The door is in sight, and is an entity to push. `choose` has no way to the exit, so it goes down its
   list to "what is new" and picks the door, or a place it has not seen when that is nearer.
2. The player runs against the door. The door does not move, but the game has told the player which key
   the door wants. `note_tried` keeps that in the door's `keys`.
3. It goes on to what else is new. It sees a key, which is an entity to pick up. The key is the one that a
   locked door wants, so it now comes before all that is new (`KnownEntities::has_priority`).
4. It takes the key. `KnownEntities::note_items` sees a new bit in the player's items and has the door to be
   tried once more. The door comes first now, wherever the player is.
5. The door opens. `Activations` notes that the door moved as the player pushed it. The moves that the door
   stopped are in the player's routes again.
6. Behind the door the player sees the exit. `choose` has a way to its goal, the first on its list.

If the door shuts before the player is through, it stops the player in a move. `Activations::reopen_blocking` then
finds what opened the door the last time, and has the player use that again.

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

## Where a new rule goes

Find the first of these that fits:

| The rule is about | It goes in |
| --- | --- |
| a point where a player can stand or swim and is not taken to | `areas` |
| a way between two places that is never tried | the proposer in `reachability`: `steps`, `leaps`, `swims` or `rides` |
| a move that a person makes and the prediction fails at | `motion/travel.rs`, or `motion/player.rs` for how a player runs, stops and swims |
| a prediction that says yes or no too soon | `motion/prediction.rs` |
| a route that is too long, or goes through something bad | the costs in `reachability/cost.rs` and `route/planner.rs` |
| a move that failed and is tried again too soon, too late or never | `route/avoided.rs`, or `route/recent.rs` for a move that was made |
| an entity that the player does not go to, or goes to and should not | `explore/known_entity.rs` (`Action::of`) |
| what a player does once it is at an entity | `explore/navigator/activity.rs` |
| what set off what | `explore/activations.rs` |
| which of two entities the player goes to first | `explore/choose.rs`, at its place in the list |
| a kind of place that the player goes into only when it must | `Risk` in `route/planner.rs` |
| when a player tries again, or gives up | `explore/retries.rs` |

A rule is first a statement in the spec, with what in which level showed the need for it, and then a
test that cites the statement. After any change of behaviour, replay id's 32 levels with several seeds:
a rule that helps in one level has often cost the way in another.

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
