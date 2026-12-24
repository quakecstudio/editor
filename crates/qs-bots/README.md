# qs-bots

The bots the preview host plays coop and deathmatch with (L-87, ENG-18, ADR-0031). A bot is a
client slot with no connection (`qs-sim`'s `addbot`) whose moves come from here, so the mod's
own player QuakeC plays it: bots work with any mod, id1 and LibreQuake included, and the
server stays id-exact.

- **Layer:** L4 bridges (`layers.toml`). It depends on `qs-sim` and `qs-map-gen` (L4), and
  `qc-progs`, `qc-vm`, `qs-bsp` and `qs-units` (L0 and L1, `Vec3` for where a bot is and
  aims); its tests compile maps with `qs-map` and
  `qs-map-bsp`.
- **Spec:** [`docs/spec/bots.md`](../../docs/spec/bots.md), BOT-2 to BOT-9 and BOT-10.3 to
  BOT-10.7, Hexen II's bots, this project's design; BOT-1, BOT-10.1 and BOT-10.2 are `qs-sim`'s.
- **Shipped:** yes, in the preview host (`qs-game`) and `scenario.run` (`qs-workbench`).

## Public shape

- `Bots::graph_of(bsp, deathmatch)`: the map's `Graph`, every place a player reaches from its
  spawns with the playability check's moves (BOT-2); seconds on a large map, so the game makes
  it on a thread of its own.
- `Bots::new(graph)`, `with_weapons` and `with_seed`, then `Bots::drive(world, progs,
  frametime)` before each server frame: a `Mind` for each bot the server brought in, none for
  each it dropped, and each bot's move from its mind (BOT-9.1). `Bots` is a
  `qs_sim::scenario::Driver`, so a scenario plays its bots. `Bots::minds` copies every bot's
  mind as `BotMinds` and `Bots::set_minds` puts them back, for an agent's checkpoint of the
  running game (AGPLAY-3.5). `Bots::graph` lends the graph out, for an agent's walk.
- `Walk`: a route walked as a bot walks it (BOT-4.8, BOT-4.27): the places come to, whether it is
  stuck, and each `Stride` toward the next place, running, jumping (`Leap`), swimming up or
  down (`Swim`) or waiting on a lift. A bot's `Mind` walks with it, and so does an agent's `goto`
  (AGPLAY-4.16). `Mode::of` and `Mode::foes_seen` give the foes a player sees (BOT-3.2), and
  `standing` where a body stands in the graph's heights (BOT-10.7).
- `Mind::decide(view, graph, weapons)`: one bot's move from what it sees (`View`): the foe it
  fights (BOT-3), the goal it needs most weighed by the route's length (`choose`, over
  `item_need` and `follow_need` inside the crate, BOT-4), its aim at its skill (`Aim`, BOT-5), the weapon it holds
  (`Weapons`, id's by default, Hexen II's per class with `Weapons::hexen2`, and a game's own with
  `Weapons::of`, BOT-6, BOT-10.3), the chase of its foe with a blade or a fist in hand (`Reach`,
  BOT-6.4), the health flask a hurt Hexen II bot drinks (BOT-10.5), its moves along the route (BOT-7), and fire pressed in
  turn to respawn (BOT-3.3). Each bot's random numbers are its own (`BotRng`, BOT-8).
