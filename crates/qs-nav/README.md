# qs-nav

How a player gets round a level, for bots, agents and the player alike (ADR-0036). The design is
Quake III's: a level is cut into areas and their floors, and moves lead from one floor to another. A move
is kept once it was made in a copy of the game.

- **Layer:** L4 bridges (`layers.toml`). It depends on `qs-sim` (L4), `qc-progs`, `qs-bsp` and
  `qs-units` (L0). Its tests compile rooms with `qs-map` and `qs-map-bsp`. The moves made in a game
  are tested in `qs-tests`, `navigation`.
- **Spec:** [`docs/spec/navigation.md`](../../docs/spec/navigation.md), NAV-1 to NAV-6.
- **Used by:** `qs-bots` for the bots and for the player that checks a level, and `qs-game` for an agent's
  `game.goto`.

## Where to begin

[`docs/design/navigation.md`](../../docs/design/navigation.md) explains the crate: its six parts, one
frame of a player from start to end, the words that the code uses, and where a new rule goes. The parts
are `areas`, `moving`, `reachability`, `motion`, `route` and `explore`, and each uses only those before it.

## Public shape

- `Areas::of(bsp)`: the areas of a level, cut from the hull its player moves in.
- `Areas::at(point)`: the area that a player whose origin is at `point` is in, `None` in solid.
- `Areas::floors()`, `named_floors()` and `floor(id)`: the floors that a player stands on, each with its
  area and its corners. `Areas::place_at(point)`: the one a player at `point` stands on.
- `Areas::floor_under(point, most)`: the height at which a player falling from `point` stops.
- `LevelMap::of(bsp)`: the areas of a level with its moves, which are worked out once for all of its
  players.
- `Areas::reachabilities(motion)`: the moves that may lead from one floor to another, each a `Reachability` with
  its `TravelType`:
  a walk, a jump, a fall, a leap, a swim, a climb out of the water or a ride.
- `MovingEntities`: the entities that move, as a player has seen them at rest. `Scene`: the game at one moment with
  what the player knows of it. `Scene::place_at(point)` is the place that a player is at then.
- `Reachability::predict(scene, id)`: the `PredictionResult` of a move from its start, made in a copy of the
  game. `TravelState::predict` tries one from where the player is.
- `TravelState`: a move being made. `TravelState::command` is the player's command for the next frame, from how
  it moves now (`Player`), the same for a prediction as for a bot.
- `Journey`: a player's way from one floor to another. `Journey::step` is what it does this frame: a
  command, that it has arrived, or that it has no way. It tries each move just before it makes it.
- `Navigator`: a player that finds its way through a level that it has not seen. `Navigator::step(level,
  goal)` is what it does this frame to come to its `Goal`: the exit, a point, or all that it has not seen.
  It knows only what it has had in sight.
