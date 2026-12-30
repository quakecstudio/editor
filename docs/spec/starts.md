# Player starts

Prefix: `START` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes where id1's QuakeC puts a spawning player and when that player telefrags another, and
the checks of a coop or deathmatch map's starts that follow from it (L-88, MAP-39). The QuakeC
is id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73 `qcc/v101qc/client.qc`
(`SelectSpawnPoint`, `PutClientInServer`), `triggers.qc` (`spawn_tdeath`, `tdeath_touch`) and
`defs.qc` (`VEC_HULL_MIN`, `VEC_HULL_MAX`); the engine is id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d
`WinQuake/world.c` (`SV_LinkEdict`, `SV_TouchLinks`). Implemented by `qs-workbench`
(`map_starts.rs`), for `map.issues`, and `qs-map-edit` (`solid.rs`), for the solid brushes and
`map.place_entity`.

## START-1 Where a player spawns

**Source:** `client.qc`, `SelectSpawnPoint` and `PutClientInServer`.

### Behaviour

- **START-1.1** In coop, `SelectSpawnPoint` takes the `info_player_coop` after the last one
  taken, `lastspawn = find(lastspawn, classname, "info_player_coop");`, and when there is none
  after it the first `info_player_start`, `if (lastspawn == world) lastspawn = find (lastspawn,
  classname, "info_player_start");`. The coop starts and the first `info_player_start` are the
  starts coop players take in turn; with no `info_player_coop` every coop player spawns at the
  first `info_player_start`.
- **START-1.2** In deathmatch it takes the `info_player_deathmatch` after the last one taken,
  wrapping to the first (`lastspawn = find(lastspawn, classname, "info_player_deathmatch"); if
  (lastspawn == world) lastspawn = find (lastspawn, classname, "info_player_deathmatch");`), so
  with fewer deathmatch starts than players two players share one. With none it falls through to
  `spot = find (world, classname, "info_player_start");`, and every player spawns there.
- **START-1.3** `PutClientInServer` puts the player at `spot.origin + '0 0 1'` with the box
  `VEC_HULL_MIN` to `VEC_HULL_MAX`, `'-16 -16 -24'` to `'16 16 32'`, and calls `spawn_tdeath
  (self.origin, self)`. A start whose box there is in solid leaves the player stuck.
- **START-1.4** Hexen II's `PutClientInServer` puts the player at `spot.origin + '0 0 1'` too, with
  the box `'-16 -16 0'` to `'16 16 56'` (`setsize (self, '-16 -16 0', '16 16 56');`). So its origin
  is at the player's feet, and the checks below use this box in a project for Hexen II. The code is
  Hexen II's own, `client.hc` of the `hexen2` codebase of the conformance corpus.
- **START-1.5** In coop, Hexen II's `SelectSpawnPoint` takes the next `info_player_coop` of the
  entrance the players arrive by that has no player within 64 units (`thing =
  findradius(spot.origin, 64);`). The entrance is `startspot`, the name `changelevel` was given. A
  start is of an entrance when either holds:
  - its `targetname` is the entrance's name (`spot.targetname == startspot`);
  - the entrance has no name, as where a game begins, and the start has the flag `DEFAULT`
    (`startspot == string_null && spot.spawnflags & 1`).

  When
  there is none it resorts to the `info_player_start`, `lastspawn = find (lastspawn, classname,
  "info_player_start");`.
- **START-1.6** In deathmatch, Hexen II's takes the next `info_player_deathmatch` that has no player
  within 64 units. When each has one, it takes the last one taken again, `if (spot == lastspawn)
  return lastspawn;`. With no `info_player_deathmatch` its `loop` never ends, so the engine stops the
  game with a runaway loop error as the first player spawns.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `VEC_HULL_MIN` | `'-16 -16 -24'` | `defs.qc` |
| `VEC_HULL_MAX` | `'16 16 32'` | `defs.qc` |
| The spawn lift | `'0 0 1'` | `client.qc`, `PutClientInServer` |

## START-2 Telefragging at a start

**Source:** `triggers.qc`, `spawn_tdeath` and `tdeath_touch`; `world.c`, `SV_LinkEdict` and
`SV_TouchLinks`.

### Behaviour

- **START-2.1** `spawn_tdeath` makes a trigger the spawning player's box grown by 1 each way
  (`setsize (death, death_owner.mins - '1 1 1', death_owner.maxs + '1 1 1');`) at the player's
  origin, whose touch kills any other player with health (`T_Damage (other, self, self,
  50000);`).
- **START-2.2** `SV_LinkEdict` grows every linked box that is not an item by 1 more each way
  ("we must fully check even when bounding boxes don't quite touch"), and `SV_TouchLinks` runs
  a trigger's touch unless one box is wholly past the other (`ent->v.absmin[0] >
  touch->v.absmax[0] || ...`), so boxes that only touch count. A player spawning at one start
  therefore telefrags a player standing at another when the starts are at most 35 units apart
  on each of x and y and at most 59 apart on z: 16 + 16 + 1 + 1 + 1 across, and 24 + 32 + 1 + 1
  + 1 up and down.

## START-3 The checks of a map's starts

**Source:** this project's design, from START-1 and START-2.

### Behaviour

- **START-3.1** A deathmatch map, one with an `info_player_deathmatch` or played as deathmatch,
  needs a deathmatch start for each player and bot of a deathmatch chosen, else for 4; fewer is
  an issue quoting START-1.2, with no fix.
- **START-3.2** **Withdrawn** 2026-12-29: it asked a coop game for one `info_player_coop` alone,
  however many players it had; replaced by START-3.6.
- **START-3.3** A start (`info_player_start`, `info_player_start2`, `info_player_coop`,
  `info_player_deathmatch` or `testplayerstart`) whose player box (START-1.3) shares a volume with a
  solid brush is an issue. A solid brush is one with a face that is not a liquid (`*`), and it
  belongs to one of these:
  - the world;
  - a `func_group`, or a `func_detail` other than `func_detail_illusionary`, which the extended
    dialect merges into the world;
  - a `func_` brush entity other than `func_illusionary`.

  Boxes that only touch share none. Its fix moves the start to the nearest height within 64 units,
  above first, where a player stands and telefrags none of its group's starts.
- **START-3.4** Two starts of one group that telefrag (START-2.2) are an issue on the later one:
  the deathmatch starts are one group, and the coop starts with the first `info_player_start`
  another (START-1.1). Its fix moves the later one to the first place of START-3.6's eight around
  it where a player stands and telefrags none of the group.
- **START-3.5** A player stands at a place when a solid brush shares a volume with the 16 units
  below its box's bottom.
- **START-3.6** Coop chosen for more than one player and bot needs a start for each of them. The
  `info_player_coop` and the first `info_player_start` count (START-1.1). Fewer is an issue. Its fix
  places an `info_player_coop` beside the first `info_player_start`, facing as that one does. It is
  at the first of the eight places 64 units away (east, west, north, south, then the diagonals)
  where a player stands and telefrags none of the coop starts. When none of the eight is free, or
  the map has no `info_player_start`, the fix tries beside each coop start in turn.
- **START-3.7** In a project for Hexen II, the issues of START-3.1 and START-3.6 say what Hexen II's
  code does with too few starts (START-1.5, START-1.6), and quote it in place of id's.
- **START-3.8** In a project for Hexen II, START-3.6 counts for each entrance by itself. The
  entrances are the one with no name, where a game begins, and each `targetname` of an
  `info_player_coop` or `info_player_start`. The first `info_player_start` counts for each. The fix
  gives the new start the entrance's name. In START-3.4 only coop starts of the same entrance are
  of one group.
- **START-3.9** Hexen II's player stands at a place when a solid brush shares a volume with the 40
  units below its box's bottom, in place of START-3.5's 16. A start is drawn from 24 below its origin
  (`/*QUAKED info_player_coop (1 0 1) (-16 -16 -24) (16 16 24) DEFAULT`), so a start on the floor has
  that player's feet, which are at its origin, 24 above the floor.

## START-4 An entity in solid

**Source:** this project's design, from START-3.3. The class's box is the size its
`/*QUAKED*/` comment gives (MAP-8), which is the box the map editor draws; the game's own box
is the one its spawn function sets.

### Behaviour

- **START-4.1** A point entity that is not a start (START-3.3), whose class has a box, is in
  solid when that box placed at its origin shares a volume with a solid brush (START-3.3); boxes
  that only touch share none. Each such entity is an issue, and `map.place_entity` says so in its
  answer (`in_solid`) for the entity it places, start or not. An entity whose class has no box,
  or that has brushes, is not checked.
- **START-4.2** **Withdrawn** 2026-12-29: across, it tried places 64 units away alone, which for an
  entity by a wall may be behind the wall; replaced by START-4.6.
- **START-4.3** A class whose spawn function stores into `self.origin` its own value plus, or
  minus, a constant vector has its box tested where that moves it: at the map's origin plus the
  vector. id's `info_teleport_destination` (`Quake-Tools@c0d1b91c`, `qcc/v101qc/triggers.qc`)
  raises itself so, with `self.origin = self.origin + '0 0 27';`, so one placed on the floor is
  clear. The way out of START-4.6 is given as the origin the map writes.
- **START-4.4** A class is static when its own spawn function calls `makestatic` before any
  jump or return, as id's `light_torch_small_walltorch` does (`Quake-Tools@c0d1b91c`,
  `qcc/v101qc/misc.qc`: `makestatic (self);`). `makestatic` sends the entity to the clients and
  then frees it (BUILTIN-12.8). So nothing of it stays in the world to be stuck. A static class's
  entity is tested at its origin alone, in place of START-4.1's box: it is in solid only when its
  origin is inside a solid brush. A call after a jump may not run, as one an `if` guards, so the
  class it is in is tested by its box.
- **START-4.5** An `info_teleport_destination` is tested with the box of the game's player (START-1.3,
  START-1.4) in place of its class's, which is smaller. id's `teleport_touch` puts the player at it
  (`Quake-Tools@c0d1b91c`, `qcc/v101qc/triggers.qc`: `setorigin (other, t.origin);`). A player who is
  in solid there is put back at `oldorigin` by `SV_CheckStuck` (PHYS-8.7), so the teleporter only
  turns them round. The box is moved as START-4.3 has it.
- **START-4.6** The way out of solid is the first of these places where the box shares no volume with
  a solid brush, in this order:
  - the nearest height within 64 units, a unit at a time, above first;
  - the nearest place across, 8 units at a time up to 64, in START-3.6's eight directions.

  When no such place is free, there is no way out. The issue's fix moves the entity there, and
  `map.place_entity`'s answer gives it as `free`.
- **START-4.7** A class whose `/*QUAKED*/` comment gives a box is a point class. Its code may still
  pass `self.model` to `setmodel`, which makes a class with no box a brush class. Hexen II's monsters
  do so: `monster_archer` gives a box, and a function it reaches sets its model again.
- **START-4.8** A class that sets `self.hull` to 1 (`HULL_POINT` in Hexen II's `constant.hc`) while it
  spawns moves as a point (H2-11.2), as Hexen II's items do. It is tested at its origin alone, as a
  static class is (START-4.4). So an item placed near the floor is not in solid, though the box its
  comment gives, `(-8 -8 -45) (8 8 20)`, reaches below the floor.
