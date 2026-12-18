# Level study

This page measures the levels of the Quake games, Hexen II and three community packs (L-241,
[#1449](https://github.com/quakecstudio/editor/issues/1449)). It sets 200 levels from the level
generator, `crates/qs-map-gen`, beside them. The generator's guessed numbers get replaced by
these measures in L-244, and its new shapes in L-242 and L-243 are sized from them.

The page holds aggregates only: no coordinate, entity or name from any level. So it carries no
game data, as `scripts/measure-textures.py` and its `MEASURED` table do not.

## How to run it

`cargo xtask level-study` reads the levels and prints the report. Each source is one column:

- `--quake <dir>` is a Quake game directory, its pak files and its loose `maps/` folder.
- `--hexen2 <dir>` is a Hexen II game directory, read by Hexen II's skill flags.
- `--packs <id>,...` names corpus packs from `corpus/manifest.toml`, fetched into the cache.
- `--seeds <n>` adds the generator's levels of seeds 0 to n-1, painted with the first Quake
  column's textures, compiled and run through vis.
- `--write` writes the report between the markers below.

The run that wrote this page:

```bash
G=~/Games/quake-enhanced-gog H=~/Games/hexen2-gog
cargo run --release -p xtask -- level-study \
  --quake $G/id1 --quake $G/hipnotic --quake $G/rogue --quake $G/dopa --quake $G/mg1 \
  --quake $G/mg3 --hexen2 $H/data1 --hexen2 $H/portals \
  --packs ritual-0.96,tremor-1.04,mc-q30th-jam --seeds 200 --write
```

## What each measure means

A level is a BSP directly in a `maps/` folder. Box models (`maps/b_*`) are not levels. A map
source is a `.map` file, except the `orig/` and `test/` folders of id's vault.

- **Walls** are the world's faces within 45 degrees of upright, by area. A wall is on the axes
  or at 45 degrees when its heading is within a degree of it. Floors and ceilings that slope
  are the faces nearer level that are not flat.
- **Faces in view** count, for each leaf a player reaches, the faces of that leaf and of every
  leaf its PVS holds. The count is an upper bound on what `r_speeds` reports there. Up to 400
  leaves of each level are counted.
- **Rooms and passages** come from the playability graph: the places a player reaches, 16
  units apart, from the start on normal skill. Each place has a clearance, its distance to the
  nearest wall. A shape of rock under 192 units across both ways, such as a pillar, does not
  count as a wall. A place is in a room when a disc 192 across, standing wholly on its floor,
  covers it. Otherwise it is narrow.
  - A room is a group of at least 32 room places that touch.
  - A passage is a group of at least 8 narrow places that touch, at least twice as long as it
    is wide. Its width is twice the clearance along its middle.
  - A passage bends when its places spread across its main line by more than 1.5 times its
    width.
  - Loops are the cycle rank of the graph of rooms: links, plus groups, less rooms.
  - A room with one way in is a room joined to one other.
  - The rooms on the way to the exit are those on the fewest room steps from the start's room
    to the room of the first `trigger_changelevel`, as a share of all rooms.
  - A room is seen two rooms ahead when the PVS of a room at least two room steps nearer the
    start holds one of its leaves.
  - Floor to ceiling is measured over every 16th place. Storeys are the 128-unit bands of
    floor height that hold at least 3% of the places. The rise runs from the 5th to the 95th
    centile of floor heights.
- **Entities** are counted as the game spawns them on each skill (EDICT-8.4): Quake's
  `spawnflags` 256, 512 and 1024, and Hexen II's own flags.
  - Items are the `item_`, `weapon_`, `art_` and `wp_` classes on normal, keys aside, for
    each monster on normal.
  - A monster in ambush has `spawnflags` 1.
  - A dim light has `light` under 200, where 300 is the default. A styled light has a `style`
    above 0.

<!-- level-study:start -->
<!-- level-study:end -->
