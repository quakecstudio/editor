# qs-map-gen

Makes a level that you can play. Give it a number, the **seed**, and `Request::generate` gives a `.map` with rooms on
several floors, a start and an exit, locked doors with their keys, a secret, monsters, weapons and lights. The same
seed always gives the same level.

It also makes one room or one passage alone, for somebody who builds a map by hand.

- **Layer:** L4 bridges.
- **Spec sections:** none. The design is our own, with ideas from OBLIGE and Unexplored. The entities follow id's own
  QuakeC.

The commands are `map.generate`, `map.build_room` and `map.build_passage`, in [`qs-map-edit`](../qs-map-edit/README.md).

## How a level is made

1. **Plan** (`layout.rs`). Rooms are put on a grid, each on a floor, and joined into a path from the start to the exit.
2. **Lock** (`mission.rs`). Locks are put along the path, and what opens each one goes in a room before it. Once a lock
   is open, it also opens a shorter way back.
3. **Choose** (`score.rs`). Eight plans are drawn, and the best is kept: the one with the most of what a designed level
   has, such as two floors, a loop and a secret.
4. **Dig** (`mass.rs`). Each room's place starts as solid rock, and the rooms and passages are cut out of it. So a
   level cannot have a leak: what was never cut is still rock.
5. **Build the rooms** (`rooms.rs` and `rooms/`) and **the passages** (`passage.rs`).
6. **Paint** (`theme.rs`). Each texture is used only where id's own levels use it: on floors, walls or ceilings.
7. **Fill** (`populate.rs`). Monsters, weapons, supplies and lights go in. How many there are comes from a study of
   real levels, [`level-study.md`](../../docs/level-study.md).

`kit.rs` has the single rooms and passages, as `RoomKit` and `PassageKit`. `rng.rs` has the random numbers.

## Rules that a change must keep

- **No traps that you cannot leave.** The liquid in a pit is close enough to the edge to climb out, and a pit of lava
  has rails.
- **Corners are on whole units.** Walls are straight, or at half a right angle. Otherwise the cuts would give corners
  that a `.map` cannot hold exactly.
- **Everything can be seen.** An item or a monster in the dark gets a small light.
- **Only what the game has.** An entity or texture that the mod does not define is not used.
- **The same seed, the same level**, on every computer.

## Tests

`random_levels.rs` and `room_kit.rs` in [`qs-tests`](../qs-tests/README.md) compile levels from many seeds and walk
through them. `cargo xtask entity-corpus --playable` has a bot play levels to the exit with real QuakeC.
