# qs-nav

Finding the way round a level. Each frame, a caller says where a player should go: to the exit, to a point,
or to everything it has not seen. This crate answers with what the player should press. Bots use it, an AI
agent that plays uses it, and so does the bot that checks whether a level can be finished.

The design is Quake III's. A level is cut into **places**: the floors that a player can stand on, and points
in the water. **Moves** lead from one place to another: a walk, a jump, a fall, a leap, a swim, a ride on a
lift. A route is a chain of moves.

Two things differ from Quake III:

- **A move is only a guess**, made from the shape of the level. Just before the player makes a move, this
  crate tries the move in a copy of the running game. When that fails, the player takes another way.
- **The player does not know the level.** It knows only what it has seen, so it explores until it sees a way
  to its goal.

- **Layer:** L4 bridges.

## Where things are

The crate has six parts. Each uses only the parts above it in this table, so they can be read in this order.

| Part | The question it answers | Main type |
| --- | --- | --- |
| `areas` | Where can a player be? | `Areas`, `PlaceId` |
| `moving` | Where are the lifts and doors now, and what is in the way? | `Scene`, `MovingEntities` |
| `reachability` | What might lead from one place to another? | `Reachability`: one move |
| `motion` | What does a player press to make one move, and does the move work? | `TravelState`, `MovePrediction` |
| `route` | Which moves lead there, and what if one fails? | `Journey`, `Planner` |
| `explore` | What does the player go to next? | `Navigator`, `Memory` |

A caller needs only a few of these:

- `LevelMap::of` cuts a level into places and works out its moves, once for all players.
- `Navigator::step` is one frame of a player that explores. Bots and agents use this.
- `Journey::step` is one frame of a player that goes to a point, and may use every move of the level. Only tests
  call it: they check moves and routes without the exploring.

## One frame

A player looks for the exit. It is running to a doorway, and the exit is not in sight yet:

1. The caller calls `Navigator::step` with the game as it is now and `Goal::Exit`.
2. The player looks round. `Journey::look` finds where the lifts and doors are. `Memory::look` notes the places
   and the entities that are in sight.
3. `continue_activity` goes on with an entity that the player is using, such as a button. Here there is none.
4. `Journey::advance` gives the command that takes the player on to the doorway.
5. In the same frame it prepares the next move. `Memory::choose` looks for a way to the exit and finds none, so
   it picks the nearest thing that is new: a room past the doorway.
6. `MovePrediction` tries the first move toward that room, in a copy of the game. A few frames of the copy run
   in each frame of the real game. When the player gets to the doorway, the answer is mostly there.
7. The caller gets `Step::Move` with the command, and gives it to the game.

When no route leads on, `Navigator::step` goes down a list instead: use an entity here, try again what failed
before, look over the rest of the floor, wait, give up.

## Where to add things

| To change | Go to |
| --- | --- |
| A spot where a player can stand or swim, but no route leads to | `areas` |
| A way between two places that is never tried | `reachability`: `steps`, `leaps`, `swims` or `rides` |
| A move that a person can make, but the player fails | `motion/travel.rs`, and `motion/player.rs` for running and stopping |
| A prediction that gives up too soon or too late | `motion/prediction.rs` |
| A route that is too long, or goes through something bad | `reachability/cost.rs`, and `Planner::cost_from` in `route/planner.rs` |
| When a move that failed is tried again | `route/avoided.rs` |
| Which entities the player uses, and how | `Action::of` in `explore/known_entity.rs` |
| What the player does once it is at an entity | `explore/navigator/activity.rs` |
| What the player learns about which button opens which door | `explore/activations.rs` |
| What the player goes to first | The numbered list in `explore/choose.rs` |
| When the player tries again or gives up | `explore/retries.rs` |

After any change of behaviour, play id's 32 levels with several seeds. A rule that helps in one level often
loses the way in another.

**More:** [a longer example, and the words the code uses](../../docs/design/navigation.md),
[the exact rules](../../docs/spec/navigation.md), and
[why there is one such crate](../../docs/adr/0036-one-navigation-system.md).
