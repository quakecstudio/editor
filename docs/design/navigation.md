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
things that it has had in sight. So it explores: it goes to what may show it the way, until it knows
the way to its goal.

## The parts

The crate has six parts. Each answers one question, and uses only the parts above it in this table.
The test `navigation_parts` in `qs-tests` fails when one uses a part below it.

| Part | The question it answers | Spec |
| --- | --- | --- |
| `areas` | Where can a player be? | NAV-1 |
| `moving` | Where are the lifts and the doors now, and what is in the way? | NAV-5.1 to 5.3 |
| `moves` | What might lead from one place to another? | NAV-2, NAV-5.4 |
| `motion` | What does a player press to make one move, and does the move work? | NAV-3 |
| `route` | Which moves lead there, and what if one fails? | NAV-4 |
| `explore` | Where does the player want to go next? | NAV-6 |

```mermaid
flowchart TD
  B[BSP: hulls 0 and 1] --> A[areas: places]
  G[the game now] --> V[moving: things at rest, the scene]
  A --> V
  A --> M[moves: proposed]
  V --> M
  M --> R[route: the first move of the way]
  T[motion: a trial in a copy of the game] --> R
  R --> E[explore: Navigator]
  E --> C[UserCmd]
```

Two types are the way in:

- `Navigator` (`explore`) finds its way through a level that it has not seen, to a `Goal`.
- `Journey` (`route`) goes to a point by moves that it knows already.

## One frame

The caller gives `Navigator::step` the game as it is and a goal, and gets back a `Step`: a command for
this frame, that the player has arrived, or that it has no way. In order:

1. **It looks about** (`begin`). `Journey::look` finds out where the things that move are. A thing at a
   rest that the player had not seen it at adds the places on it and the moves to and from them.
   `Memory::look` notes the places and the things that are in sight, ten times a second.
2. **It goes on with what it uses** (`go_on_using`), as a button that it runs against.
3. **It notes what that moved** (`Memory::note_causes`), so that what it chooses next takes that in.
4. **It goes on its way** (`go_on_way`), when it uses nothing. `Journey::advance` does this:
   - While the player makes a move, it gives the command of that move, and tries the next move from
     where the trial of this one ended.
   - When the player has made the move, it asks `Memory::choose` for the first move of a new route. It
     tries that move, at most 24 frames of the trial in one frame of the game. The player stands until
     the trial is over.
   - When the trial fails, the move is kept out of the player's routes for a while, and it asks again.
5. **It acts where it is**, when `choose` says that it is where it wants to be, or that nothing leads
   on. `Navigator::step` has the list of what it may do there, first to last: come to its goal, use a
   thing, take up what did not work before, run over the floor, get out from under a lift, wait, try all
   once more, give up.

## An example: a locked door

The player's goal is the exit, which it has not seen. It is in a hall with a shut door.

1. The door is in sight, and is a thing to press. `choose` has no way to the exit, so it goes down its
   list to "what is new" and picks the door, or a place it has not seen when that is nearer.
2. The player runs against the door. The door does not move, but the game has told the player which key
   the door wants. `note_tried` keeps that in the door's `keys`.
3. It goes on to what else is new. It sees a key, which is a thing to take. The key is the one that a
   locked door wants, so it now comes before all that is new (`Usables::comes_first`).
4. It takes the key. `Usables::note_items` sees a new bit in the player's items and has the door to be
   tried once more. The door comes first now, wherever the player is.
5. The door opens. `Causes` notes that the door moved as the player pressed it. The moves that the door
   stopped are in the player's routes again.
6. Behind the door the player sees the exit. `choose` has a way to its goal, the first on its list.

If the door shuts before the player is through, it stops the player in a move. `Causes::open_again` then
finds what opened the door the last time, and has the player use that again.

## The words

| Word | What it is |
| --- | --- |
| place | A floor of the world, a floor on top of a thing at one of its rests, or a point in water. `PlaceId` numbers them |
| moving thing | A brush model that stops a player: a door, a lift, a train, a button. `MovingThings` has them |
| rest | Where a moving thing stands still. A lift has two. Each rest has places of its own |
| scene | The game at one moment, with what the player knows of the things in it |
| usable | A thing that a player goes to for what it does: a button, a key, a teleporter, the exit, a thing to shoot, a lift to stand on |
| move | A guess that a player gets from one place to another in one way |
| trial | A move made in a copy of the game |
| route | The moves to a place, one after another. Only the first is kept, as the player plans anew after it |
| goal | What the player was sent to: the exit, a point, or all there is |
| cause | What the player used that set a moving thing off |

The names of methods say what they do to the player's knowledge. `note_*` records something, `choose`
and `begin_*` decide, `go_on_*` goes on with what was decided, and `is_*` and `has_*` only ask.

## Where a new rule goes

Find the first of these that fits:

| The rule is about | It goes in |
| --- | --- |
| a point where a player can stand or swim and is not taken to | `areas` |
| a way between two places that is never tried | the proposer in `moves`: `steps`, `leaps`, `swims` or `rides` |
| a move that a person makes and the trial fails at | `motion/attempt.rs`, or `motion/player.rs` for how a player runs, stops and swims |
| a trial that says yes or no too soon | `motion/trial.rs` |
| a route that is too long, or goes through something bad | the costs in `moves/cost.rs` and `route/planner.rs` |
| a move that failed and is tried again too soon, too late or never | `route/failures.rs`, or `route/made.rs` for a move that was made |
| a thing that the player does not go to, or goes to and should not | `explore/usable.rs` (`Use::of`) |
| what a player does once it is at a thing | `explore/navigator/using.rs` |
| what set off what | `explore/causes.rs` |
| which of two things the player goes to first | `explore/choose.rs`, at its place in the list |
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
| `moving/rests.rs` | `MovingThings`: each thing at each rest that it was seen at |
| `moving/ground.rs` | the world with some of the rests in it: what is under a point, what touches a box |
| `moving/scene.rs` | `Scene`: the place of a point now, what is there now, what is in the way |
| `moves.rs`, `moves/cost.rs` | `Move` and its kinds; what each costs in a route |
| `moves/steps.rs`, `moves/leaps.rs`, `moves/swims.rs`, `moves/rides.rs`, `moves/ways_back.rs` | the proposers, each of its own kinds of move |
| `moves/proposed.rs`, `moves/links.rs` | the best few of the moves proposed between two places; which places lead to which |
| `moves/level_map.rs` | `LevelMap`: a level's areas with its moves, worked out once for all its players |
| `motion/level.rs`, `motion/player.rs` | the game that a player is in; how the player moves, and what it can press |
| `motion/attempt.rs`, `motion/sidestep.rs`, `motion/trial.rs` | a move being made; getting round what holds a player up; a move made in a copy of the game |
| `route/known_moves.rs` | the moves that one player goes by: the level's and those that it found |
| `route/planner.rs` | the search for a route, and all that it reads |
| `route/failures.rs`, `route/made.rs`, `route/goals.rs` | the moves that failed and until when; the moves made lately; what the player set out for lately |
| `route/journey.rs`, `route/journey/finding.rs` | `Journey`: making one move and trying the next; finding out where a teleporter leads |
| `route/floor_run.rs`, `route/carrier.rs` | the run over the last floor to a point; the lift that a player is on |
| `explore/memory.rs` | `Memory`: all that a player knows, in the four parts that follow |
| `explore/seen.rs` | the places that it has seen and been to, and the floor that is left |
| `explore/usable.rs`, `explore/usables.rs` | a thing to use, and what came of it; all of them, and what the player has |
| `explore/causes.rs` | what set each thing off |
| `explore/retries.rs` | what it tries again, and when it gives up |
| `explore/choose.rs` | what it goes to next, as one ordered list |
| `explore/navigator.rs`, `explore/navigator/using.rs` | `Navigator`: a frame from start to end; using one thing |
