# qs-map-gen

Makes a random playable level from a seed (L-48, L-74): `Request::generate` gives a `.map`
on several floors with a start, an exit, loops, locks and what opens them, a secret, lights,
monsters and weapons, and no trap a player cannot leave. One seed gives one level. Its
playability check (`playable`, L-77) tells whether any compiled map can be finished, and its
graph (`playable::Graph`, `Ground::graph` and `Ground::path`, BOT-2 of
[`bots.md`](../../docs/spec/bots.md)) is the places a player reaches and the moves between
them, which the bots of `qs-bots` route along, with `Ground::fire_unjudged` taking an entity the
check does not follow to fire its target once seen.

- **The plan** (`layout`): rooms on a grid of columns, each on a storey 128 apart, joined into
  a path from the start to the exit. The path hooks back onto an atrium's balcony, a place
  seen before it is reached and dropped from one way, since OBLIGE's author found a generator
  for Quake needs its floors in the plan from the start. A passage that climbs a storey may
  have a lift (`func_plat`).
- **The mission** (`mission`), as Dormans' grammars and Unexplored's cyclic generator have it:
  locks spread along the path (the silver and the gold key, a button opening a door
  elsewhere, an arena whose monsters' deaths fire a `trigger_counter`), what opens each off a
  room before it, a secret room behind a `func_door_secret`, a teleporter back to the start,
  monsters in ambush past a lock, and loops between rooms the same locks have opened.
- **The score** (`score`): the best of eight plans drawn from the seed is kept. Plans rank
  first by how many of a designed level's things they have: two floors, a loop, two kinds of
  lock, a teaser and a secret. Then they rank by their loops, floors, teasers, secret, kinds of
  lock and shapes of room, the corridors a way runs through not counted as shapes.
- **The rock** (`mass`): each room's cell starts as a solid block, and every room and passage
  is subtracted from the blocks it reaches (`qs_map::Brush::subtract`), so a level is sealed by
  what was never removed. Spaces have their corners on whole units and faces that are level,
  upright or at half a right angle, so every corner the subtraction makes is on the grid
  (MAP-3.3).
- **The rooms** (`rooms`) are the stock shapes of id's levels as presets: a pillared hall, an
  eight-sided chamber under a stepped dome, a hall around a pit of liquid crossed by bridges,
  a room on two levels joined by stairs, a courtyard under the sky, two aisles crossing under
  a lantern, a long room under a pitched vault, an atrium with a balcony, a hall turned half a
  right angle (`rooms/halls`, a diamond) and a long gallery with its corners cut. Some cells
  of the path are corridors a way runs through and nowhere else (`rooms/ways`): a corridor
  turning a corner with its corner cut, a low arcade under a run of round arches, and a round
  stair tower climbing one or two storeys around a pillar where the path climbs. A tower's
  ring wall, steps and pillar, and round columns, are `qs-map`'s grid curves (MAP-10.9),
  standing as solids in a space already taken out (`rooms/round`). **Their parts**
  (`rooms/parts`) build on a preset by a grammar: bays grow its footprint, braziers sprout in
  them, cornices, skirtings, round columns, arches and beams decorate it, chosen by the theme
  within a brush budget, and every room has lamps of the theme's light texture where its lights are and
  frames around its doorways, as id's rooms do. **Passages** (`passage`) are square or arched,
  with stairs or a lift where the floors differ and a door at the higher end. Each is a run of
  convex pieces taken out of the rock in turn, in one of three forms drawn from the seed:
  straight; a jog, out at half a right angle to one side and back to the middle line; or an
  elbow, an S of square bends. A bent passage keeps its stairs on the run between its bends
  and its light at its first bend, a long straight one has a light every 192 units along it,
  and a bent one gives way to a straight one where the rooms leave
  too little room for it. A doorway may stand off the middle of its wall (`WallDoor`), as far
  as its room's walls allow; a straight passage between doorways that are not opposite is an
  elbow, and every bend keeps in front of the walls of both its rooms. A step of the path may also go to the cell that touches its own at a
  corner: the rooms at both ends are then chambers, and a straight passage on the diagonal
  joins their cut corners. It crosses the two cells beside both, which hold no room, and its
  rock comes from its own shell (`Passage::shell`).
- **No traps.** A pit's liquid is within `CLIMB_OUT` (28) of its rim, the most a swimmer
  climbs out over (`client.qc`, `CheckWaterJump`), and a pit of lava, which kills before a
  player climbs out, has rails along its edge and its bridges. `map.generate` (in
  `qs-map-edit`) compiles each level and checks it with the playability check below and the
  generator's moves, and a seed whose level holds a trap gives way to the next;
  `crates/qs-tests` checks the levels of many seeds the same way (`no_trap.rs`,
  `random_levels.rs`) and measures the climb out of water in `qs-sim` (`water_escape.rs`).
- **The playability check** (`playable`, L-77, MAP-36) reads a compiled map as the game does,
  its hulls and entity lump, and searches the places a player reaches from the start: whether
  the exit is reached, each key, weapon, item and secret never reached, each place from which
  the exit no longer is, and each entity it could not judge. It follows id's QuakeC
  (`qcc/v101qc`: `doors.qc`, `plats.qc`, `buttons.qc`, `triggers.qc`, `items.qc`, `subs.qc`)
  for doors, plats, trains, buttons, triggers, relays, counters, keys, secrets and items, and
  the engine for what a skill removes (EDICT-8.4). The player's moves are the generator's (no
  jump) or a player's, whose jump onto a ledge (`JUMP`, 43) and across a gap (`LEAP`, 240) are
  measured from id's `PlayerJump` in `qs-sim` (`crates/qs-tests/tests/it/jump_ledge.rs`); in
  QuakeWorld, whose `JumpButton` climbs less, the ledge is `QW_JUMP`, 40, measured by a player
  of `qs-game`'s QuakeWorld host.
  `map.playability` in `qs-workbench` runs it on the open map; `cargo xtask entity-corpus
  --playable` on a corpus's maps.
- **The textures** (`theme`) are a theme's, chosen from the names the game has: themes for
  id's levels and for LibreQuake's, else any plain textures. Each theme paints a floor or a
  wall only with a texture the game's own levels mostly put on such faces, and a ceiling with
  one they put on ceilings a third of the time or more, by area measured from their BSPs
  (`scripts/measure-textures.py`, `theme/tests.rs`). A room takes its own wall, floor,
  ceiling, trim and support from the theme in one room of two, and a room 192 or more high
  has a lower band of another theme wall and a trim strip along its walls, as id's rooms do.
  **The entities** (`populate`) are
  id's classnames (`qcc/v101qc`), and only those the game defines are placed. Their numbers
  come from the level study (`docs/level-study.md`, `cargo xtask level-study`): each room's
  monsters are split by skill, about half on every skill, a quarter more on Normal and Hard,
  and the last on Hard alone (`spawnflags` 256 and 512, EDICT-8.4); id1's mix of monsters;
  supplies in level passages as well as rooms. **The lights** are each room's own, dimmed by a
  mood drawn for the room and by how many lamps it has, but each bright enough to reach the
  floor under it, with a small light inside each doorway; a light in about one room in six
  flickers (`style` 1, or 10 in a base); and each item, weapon and monster those lights leave
  in the dark gets a small light over it. A room's spare items stand beside its monsters, on
  floor clear of its rock, its solids and its triggers, with floor under them.

- **The kit** (`kit`, L-49) builds one room or one passage on its own, for a map built by
  hand or by an agent: `RoomKit::build` gives a room in a block of rock of its own, sealed but
  for the doorways asked for, and `PassageKit::build` joins two doorways, with stairs where
  their floors differ. Rooms and passages that meet at a doorway seal each other. The commands
  are `map.build_room` and `map.build_passage`, in `qs-map-edit`; the shapes are compiled and
  walked in `crates/qs-tests/tests/it/room_kit.rs`.

- **Layer:** L4 bridges, on `qs-map`, `qs-bsp`, `qs-sim` (the engine's hulls and skill
  inhibition) and `qs-units` (the `Vec3` of each place and move, and the `DVec3` and
  `DBounds` of the brushes it writes).
- **Spec sections:** [BOT-2](../../docs/spec/bots.md) (the graph of places a player reaches).
  The generator itself implements no spec section: it is a design of this project.

Nothing is ported; the entity rules followed are quoted in
`docs/agent-reference/triggers.md` ("Puzzles from id's entities"). The command is `map.generate`, in `qs-map-edit`; the levels are
compiled and walked in `crates/qs-tests/tests/it/random_levels.rs`.
