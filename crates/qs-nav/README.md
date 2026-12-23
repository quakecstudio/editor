# qs-nav

How a player gets round a level, for bots, agents and the player alike (ADR-0036). The design is
Quake III's: a level is cut into areas and their floors, and moves lead from one floor to another. A move
is kept once it was made in a copy of the game.

- **Layer:** L4 bridges (`layers.toml`). It depends on `qs-sim` (L4), `qc-progs`, `qs-bsp` and
  `qs-units` (L0). Its tests compile rooms with `qs-map` and `qs-map-bsp`. The moves made in a game
  are tested in `qs-tests`, `navigation`.
- **Spec:** [`docs/spec/navigation.md`](../../docs/spec/navigation.md), NAV-1 to NAV-3.
- **Shipped:** no crate that ships uses it yet.

## Public shape

- `Areas::of(bsp)`: the areas of a level, cut from the hull its player moves in.
- `Areas::at(point)`: the area that a player whose origin is at `point` is in, `None` in solid.
- `Areas::floors()`, `named_floors()` and `floor(id)`: the floors that a player stands on, each with its
  area and its corners. `Areas::stands_on(point)`: the one a player at `point` stands on.
- `Areas::floor_under(point, most)`: the height at which a player falling from `point` stops.
- `proposed(areas, motion)`: the `Move`s that may lead from one floor to another, each by a `Travel`:
  a walk, a jump, a fall or a leap.
- `tried(world, progs, id, move)`: the `Trial` of a move, made in a copy of the game.
- `Making`: a move being made. `Making::command` is the player's command for the next frame, from how
  it moves now (`Mover`), the same for a trial as for a bot.
