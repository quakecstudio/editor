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

Each cell is the median over the column's single player levels, then the 10th to the 90th centile. A level with no monster on hard is left out: deathmatch levels, start maps and end maps. The column's name gives the levels measured, then those left out, then those measured whose search passed a million places and states, which have no rooms and passages.

### Walls and floors, by area

| Measure | id1 (32, 10, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (19, 1, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (32, 0, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| walls on the axes | 88% (73% to 98%) | 82% (65% to 90%) | 76% (62% to 90%) | 91% (78% to 92%) | 89% (68% to 92%) | 82% (73% to 96%) | 91% (73% to 98%) | 86% (75% to 94%) | 75% (64% to 79%) | 79% (57% to 99%) | 81% (61% to 93%) | 97% (94% to 99%) |
| walls at 45 degrees | 4% (1% to 8%) | 8% (2% to 17%) | 7% (2% to 14%) | 6% (1% to 12%) | 5% (2% to 9%) | 8% (2% to 12%) | 4% (0% to 13%) | 2% (1% to 13%) | 15% (5% to 23%) | 11% (1% to 30%) | 7% (1% to 17%) | 3% (1% to 6%) |
| walls at other angles | 7% (0% to 22%) | 10% (2% to 14%) | 12% (7% to 24%) | 7% (2% to 8%) | 8% (1% to 26%) | 7% (3% to 20%) | 2% (0% to 22%) | 9% (4% to 16%) | 14% (10% to 17%) | 9% (0% to 25%) | 12% (3% to 27%) | 0% (0% to 0%) |
| floors and ceilings that slope | 9% (2% to 15%) | 11% (8% to 16%) | 19% (11% to 26%) | 8% (4% to 15%) | 10% (4% to 18%) | 8% (4% to 20%) | 9% (4% to 16%) | 13% (3% to 23%) | 13% (8% to 16%) | 6% (2% to 17%) | 12% (4% to 22%) | 7% (4% to 10%) |

### Faces in view: each reached leaf's faces and its PVS's

| Measure | id1 (32, 10, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (19, 1, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (32, 0, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| median leaf | 577 (397 to 840) | 628 (524 to 753) | 495 (416 to 664) | 882 (649 to 1119) | 6079 (2266 to 11224) | 5303 (1245 to 25432) | 459 (378 to 592) | 521 (446 to 689) | 928 (887 to 1057) | 1008 (620 to 1460) | 4193 (790 to 22914) | 594 (483 to 700) |
| 90th centile leaf | 908 (727 to 1228) | 958 (822 to 1223) | 882 (680 to 1067) | 1416 (1107 to 1537) | 12653 (4719 to 26786) | 9437 (2042 to 42032) | 682 (532 to 821) | 770 (623 to 876) | 1464 (1256 to 1608) | 1689 (1040 to 2412) | 6949 (2023 to 40602) | 887 (718 to 1097) |

### Rooms and passages, from the player's graph

| Measure | id1 (32, 10, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (19, 1, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (32, 0, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| rooms | 11 (5 to 18) | 11 (6 to 16) | 12 (9 to 19) | 9 (3 to 11) | 16 (5 to 30) | 4 (1 to 26) | 9 (2 to 16) | 15 (6 to 19) | 15 (6 to 21) | 13 (3 to 24) | 12 (6 to 16) | 9 (5 to 13) |
| room floor area | 110592 (71936 to 326656) | 179712 (98304 to 265216) | 122624 (70912 to 305152) | 118784 (71680 to 383488) | 132608 (79360 to 240640) | 161536 (47104 to 1140736) | 213504 (81408 to 2181888) | 138496 (78592 to 264960) | 133376 (76032 to 141568) | 119296 (66048 to 247296) | 170496 (71680 to 489728) | 180992 (140032 to 285952) |
| passages | 16 (9 to 24) | 21 (11 to 30) | 26 (12 to 40) | 14 (6 to 19) | 32 (9 to 49) | 8 (1 to 31) | 15 (7 to 23) | 19 (14 to 29) | 22 (6 to 39) | 20 (2 to 34) | 20 (11 to 37) | 11 (5 to 20) |
| passage width | 72 (53 to 104) | 72 (53 to 104) | 72 (53 to 104) | 72 (53 to 104) | 104 (53 to 109) | 80 (40 to 136) | 104 (40 to 123) | 104 (53 to 136) | 104 (72 to 109) | 104 (53 to 109) | 99 (53 to 104) | 104 (72 to 104) |
| passage length | 386 (240 to 596) | 387 (272 to 528) | 335 (272 to 625) | 495 (240 to 615) | 432 (192 to 576) | 329 (182 to 1665) | 442 (241 to 664) | 454 (259 to 645) | 431 (336 to 786) | 389 (224 to 656) | 378 (295 to 546) | 289 (224 to 368) |
| passages that bend | 60% (42% to 78%) | 54% (35% to 68%) | 59% (44% to 81%) | 67% (46% to 80%) | 48% (38% to 67%) | 60% (0% to 100%) | 53% (33% to 86%) | 53% (37% to 74%) | 67% (42% to 71%) | 60% (20% to 76%) | 62% (49% to 73%) | 23% (10% to 44%) |
| loops | 7 (0 to 22) | 6 (3 to 12) | 13 (3 to 17) | 3 (0 to 14) | 9 (0 to 25) | 0 (0 to 42) | 3 (0 to 13) | 6 (0 to 14) | 21 (5 to 55) | 9 (0 to 28) | 7 (1 to 21) | 3 (1 to 6) |
| rooms with one way in | 12% (0% to 43%) | 12% (8% to 27%) | 17% (0% to 36%) | 29% (0% to 67%) | 27% (14% to 50%) | 6% (0% to 100%) | 23% (0% to 100%) | 15% (5% to 43%) | 9% (0% to 17%) | 14% (0% to 67%) | 15% (6% to 30%) | 27% (14% to 44%) |
| rooms on the way to the exit | 28% (17% to 60%) | 36% (27% to 40%) | 33% (14% to 42%) | 67% (57% to 67%) | 33% (8% to 67%) | 29% (15% to 38%) | 12% (9% to 50%) | 9% (5% to 14%) | - | 24% (18% to 43%) | 33% (20% to 36%) | 25% (15% to 60%) |
| rooms seen two rooms ahead | 0% (0% to 17%) | 0% (0% to 0%) | 0% (0% to 14%) | 0% (0% to 0%) | 0% (0% to 33%) | 0% (0% to 18%) | 0% (0% to 25%) | 0% (0% to 16%) | 0% (0% to 0%) | 0% (0% to 20%) | 0% (0% to 36%) | 14% (0% to 29%) |
| floor to ceiling | 296 (200 to 448) | 264 (224 to 376) | 168 (152 to 544) | 432 (224 to 592) | 280 (200 to 680) | 328 (240 to 688) | 256 (184 to 440) | 248 (208 to 328) | 264 (200 to 456) | 320 (232 to 512) | 288 (200 to 456) | 296 (264 to 328) |
| storeys | 5 (4 to 6) | 6 (4 to 7) | 6 (3 to 8) | 5 (4 to 6) | 6 (3 to 8) | 4 (1 to 7) | 5 (3 to 7) | 5 (3 to 7) | 5 (4 to 8) | 6 (2 to 8) | 6 (3 to 8) | 3 (2 to 4) |
| rise, lowest to highest floor | 480 (304 to 924) | 733 (369 to 1216) | 659 (308 to 1040) | 514 (318 to 1136) | 1136 (491 to 3840) | 640 (4 to 1186) | 448 (258 to 946) | 608 (304 to 872) | 576 (387 to 797) | 625 (190 to 1210) | 765 (311 to 2480) | 256 (128 to 349) |

### Entities

| Measure | id1 (32, 10, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (19, 1, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (32, 0, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| monsters on easy | 25 (16 to 43) | 37 (15 to 75) | 57 (33 to 103) | 49 (32 to 58) | 83 (11 to 122) | 107 (7 to 169) | 20 (7 to 32) | 22 (15 to 29) | 48 (32 to 66) | 54 (28 to 77) | 56 (27 to 98) | 25 (11 to 42) |
| monsters on normal | 42 (23 to 67) | 57 (30 to 85) | 82 (46 to 109) | 61 (39 to 72) | 104 (11 to 159) | 134 (9 to 223) | 23 (9 to 35) | 23 (17 to 36) | 76 (53 to 84) | 83 (45 to 116) | 81 (42 to 113) | 25 (11 to 42) |
| monsters on hard | 56 (31 to 88) | 65 (40 to 99) | 95 (51 to 127) | 69 (45 to 84) | 118 (11 to 172) | 140 (11 to 251) | 26 (12 to 41) | 29 (20 to 40) | 101 (69 to 114) | 95 (57 to 147) | 91 (48 to 133) | 25 (11 to 42) |
| easy's monsters against hard's | 46% (35% to 76%) | 72% (43% to 90%) | 73% (55% to 86%) | 70% (64% to 71%) | 67% (59% to 100%) | 73% (62% to 93%) | 78% (50% to 100%) | 79% (60% to 100%) | 50% (42% to 56%) | 53% (36% to 79%) | 68% (47% to 86%) | 100% (100% to 100%) |
| monsters in ambush | 16% (0% to 60%) | 67% (19% to 93%) | 57% (26% to 95%) | 34% (23% to 45%) | 22% (0% to 41%) | 17% (0% to 36%) | 26% (10% to 56%) | 0% (0% to 4%) | 35% (26% to 42%) | 40% (16% to 69%) | 35% (17% to 64%) | 16% (7% to 26%) |
| items for each monster, in tenths | 13 (8 to 18) | 11 (8 to 20) | 13 (10 to 21) | 7 (6 to 9) | 10 (6 to 22) | 12 (8 to 24) | 20 (11 to 35) | 16 (5 to 22) | 10 (6 to 12) | 10 (5 to 14) | 9 (6 to 15) | 6 (5 to 8) |
| secrets | 4 (2 to 5) | 5 (3 to 6) | 4 (1 to 6) | 5 (2 to 6) | 5 (2 to 10) | 7 (1 to 14) | 0 (0 to 0) | 0 (0 to 0) | 6 (5 to 9) | 6 (3 to 8) | 5 (3 to 8) | 1 (1 to 1) |
| keys | 1 (0 to 2) | 2 (1 to 2) | 1 (0 to 2) | 1 (0 to 2) | 2 (0 to 2) | 2 (0 to 2) | 0 (0 to 0) | 0 (0 to 0) | 2 (1 to 4) | 2 (0 to 4) | 2 (1 to 2) | 1 (0 to 2) |
| doors | 23 (11 to 44) | 24 (12 to 35) | 28 (13 to 41) | 25 (11 to 36) | 45 (20 to 64) | 51 (13 to 99) | 16 (6 to 23) | 17 (9 to 25) | 34 (22 to 62) | 46 (20 to 93) | 42 (18 to 75) | 4 (2 to 6) |
| plats | 3 (0 to 7) | 1 (0 to 2) | 0 (0 to 6) | 0 (0 to 0) | 0 (0 to 7) | 0 (0 to 4) | 0 (0 to 1) | 0 (0 to 0) | 5 (1 to 7) | 4 (1 to 8) | 2 (0 to 6) | 1 (0 to 3) |
| buttons | 6 (3 to 10) | 8 (2 to 11) | 9 (4 to 14) | 7 (4 to 9) | 11 (4 to 19) | 11 (1 to 31) | 2 (0 to 11) | 1 (0 to 7) | 6 (2 to 12) | 12 (6 to 19) | 8 (5 to 19) | 1 (0 to 1) |
| lights | 263 (149 to 400) | 379 (280 to 480) | 219 (116 to 265) | 446 (256 to 479) | 305 (91 to 562) | 308 (95 to 763) | 191 (84 to 332) | 284 (154 to 484) | 201 (128 to 348) | 311 (160 to 2027) | 283 (104 to 639) | 114 (71 to 174) |
| lights below 200 | 30% (20% to 45%) | 45% (29% to 59%) | 11% (6% to 23%) | 86% (82% to 92%) | 61% (32% to 77%) | 31% (9% to 72%) | 11% (1% to 28%) | 23% (10% to 37%) | 3% (1% to 7%) | 49% (12% to 78%) | 27% (4% to 75%) | 12% (9% to 16%) |
| lights with a style | 2% (0% to 7%) | 2% (1% to 6%) | 2% (2% to 5%) | 22% (7% to 45%) | 17% (0% to 25%) | 6% (0% to 25%) | 0% (0% to 5%) | 1% (0% to 6%) | 8% (2% to 13%) | 6% (2% to 24%) | 20% (3% to 46%) | 0% (0% to 0%) |

### Monsters on normal, by class

Each class's share of the column's monsters on normal, over all its levels together; a class under 2% of every column is left out.

| Class | id1 (32, 10, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (19, 1, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (32, 0, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| archer | 0% | 0% | 0% | 0% | 0% | 0% | 19% | 14% | 0% | 0% | 0% | 0% |
| archer_ice | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 31% | 0% | 0% | 0% | 0% |
| archer_lord | 0% | 0% | 0% | 0% | 0% | 0% | 13% | 1% | 0% | 0% | 0% | 0% |
| army | 7% | 14% | 12% | 9% | 12% | 7% | 0% | 0% | 12% | 6% | 10% | 15% |
| demodog | 0% | 0% | 0% | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% | 0% |
| demon1 | 10% | 2% | 4% | 6% | 3% | 3% | 0% | 0% | 4% | 8% | 4% | 6% |
| dog | 1% | 3% | 2% | 3% | 5% | 2% | 0% | 0% | 3% | 2% | 4% | 14% |
| eel | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| enforcer | 3% | 16% | 7% | 8% | 20% | 15% | 0% | 0% | 11% | 4% | 10% | 14% |
| fish | 3% | 3% | 0% | 1% | 0% | 3% | 1% | 0% | 0% | 3% | 3% | 0% |
| golem_iron | 0% | 0% | 0% | 0% | 0% | 0% | 2% | 0% | 0% | 0% | 0% | 0% |
| golem_stone | 0% | 0% | 0% | 0% | 0% | 0% | 2% | 2% | 0% | 0% | 0% | 0% |
| gremlin | 0% | 7% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| hell_knight | 9% | 6% | 11% | 18% | 9% | 8% | 0% | 0% | 14% | 11% | 7% | 6% |
| imp_fire | 0% | 0% | 0% | 0% | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% |
| imp_ice | 0% | 0% | 0% | 0% | 0% | 0% | 8% | 5% | 0% | 0% | 0% | 0% |
| knight | 7% | 8% | 11% | 9% | 14% | 11% | 0% | 0% | 9% | 4% | 14% | 14% |
| knight_infected | 0% | 0% | 0% | 0% | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% |
| mummy_lord | 0% | 0% | 0% | 0% | 0% | 0% | 5% | 0% | 0% | 0% | 0% | 0% |
| ogre | 20% | 14% | 17% | 17% | 11% | 9% | 0% | 0% | 20% | 18% | 11% | 13% |
| ogre_rocket | 0% | 0% | 0% | 0% | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% |
| pentacles | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 15% | 0% | 0% | 0% | 0% |
| scorpion_yellow | 0% | 0% | 0% | 0% | 0% | 0% | 5% | 0% | 0% | 0% | 0% | 0% |
| scourge | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| shalrath | 3% | 2% | 1% | 4% | 3% | 2% | 0% | 0% | 2% | 6% | 4% | 0% |
| shambler | 3% | 2% | 1% | 4% | 3% | 2% | 0% | 0% | 4% | 5% | 3% | 6% |
| spider_red_large | 0% | 0% | 0% | 0% | 0% | 0% | 12% | 9% | 0% | 0% | 0% | 0% |
| spider_red_small | 0% | 0% | 0% | 0% | 0% | 0% | 3% | 1% | 0% | 0% | 0% | 0% |
| spider_yellow_large | 0% | 0% | 0% | 0% | 0% | 0% | 3% | 2% | 0% | 0% | 0% | 0% |
| spider_yellow_small | 0% | 0% | 0% | 0% | 0% | 0% | 6% | 2% | 0% | 0% | 0% | 0% |
| tarbaby | 4% | 0% | 2% | 0% | 2% | 1% | 0% | 0% | 1% | 4% | 2% | 0% |
| werejaguar | 0% | 0% | 0% | 0% | 0% | 0% | 5% | 1% | 0% | 0% | 0% | 0% |
| weresnowleopard | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 2% | 0% | 0% | 0% | 0% |
| wizard | 10% | 11% | 8% | 3% | 10% | 5% | 0% | 0% | 13% | 15% | 13% | 13% |
| wrath | 0% | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| yakman | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 8% | 0% | 0% | 0% | 0% |
| zombie | 20% | 7% | 15% | 18% | 8% | 14% | 0% | 0% | 7% | 15% | 15% | 0% |

### Brush faces of the map sources, by area

| Source | Maps | On the axes | At 45 degrees | At other angles | Sloped floors |
| --- | --- | --- | --- | --- | --- |
| id1 | 11 | 92% | 3% | 5% | 8% |
| ritual-0.96 | 7 | 79% | 10% | 11% | 4% |
| mc-q30th-jam | 28 | 77% | 8% | 15% | 10% |

<!-- level-study:end -->

The columns `data1` and `portals` are Hexen II and its mission pack, Portal of Praevus. The
column `mc-q30th-jam` is Map-Center's Quake 30th anniversary jam. The run took 86 minutes on
a 10-core Mac; the generator's 200 levels took most of it.

## How to read the numbers

- A passage's width comes in steps of about 16 units, since the places stand 16 apart. So
  several columns share the same width, and a width is good to about 16 units.
- A straight passage reads as bent about a fifth of the time: the generator's passages are all
  straight, and 23% of them bend by this measure. A pack's share of bent passages is
  meaningful above that floor.
- Faces in view count every face of every leaf the PVS holds. That is more than the engine
  draws, since it also culls faces outside the view. So it is a bound to compare columns by,
  not a `wpolys` count.
- Hexen II's secrets and keys are other classes than Quake's (its puzzle pieces among them),
  so both read 0 for its columns.
- The measure finds no exit room in Ritual's levels, from a `trigger_changelevel`'s model, so
  its route to the exit reads none.
- "Rooms seen two rooms ahead" is 0% at the median in every pack. This measure finds few
  windows onto later rooms, so it does not decide anything below.

## Ritual's and Tremor's rules against their levels

Ritual's readme and Zothique's article give these rules. Tremor's notes give the last two.

| Rule | What the numbers say |
| --- | --- |
| About 900 world polygons in view at most | Borne out. Ritual's median leaf sees 928 faces and its 90th centile 1464, as an upper bound. id1's are 577 and 908. |
| Small spaces | Not borne out by floor area: Ritual's median room is 133,376 square units, id1's 110,592. Ritual's passages are as long as id1's, and wider (104 against 72). |
| Fewer monsters, each stronger | Not borne out by count: Ritual has 76 monsters on normal, id1 42. The mix is stronger: hell knights are 14% against id1's 9%, zombies 7% against 20%. |
| Fewer monsters on easy and normal | Borne out. Easy has 50% of hard's monsters and normal 75%, as id1 has 46% and 75%. The mission packs keep more on easy, 72% and 73%. |
| Darkness | Not by bright lights' share: 3% of Ritual's lights are under 200. Its levels have fewer lights than id1's (201 against 263). |
| Sightlines broken by walls and S-shaped corridors | Borne out. 67% of Ritual's passages bend, the most of any pack with id1's look. 15% of its walls are at 45 degrees, against id1's 4%. Ritual has 21 loops, id1 7. |
| Tremor: WinQuake's limits raised by about half | Borne out. Tremor's faces in view are 1008 and 1689, about 1.7 and 1.9 times id1's. |
| Tremor: polygons kept low against greyflash | Its 10th to 90th centiles, 620 to 1460, stay far below the expansions that target modern engines (mg1's median is 6079). |

## What recurs, and how far the generator is from it

Each line gives what the levels have in common, the packs it holds for, and the generator's
number. Every pack here is id1, hipnotic, rogue, dopa, mg1, mg3, Ritual, Tremor and the jam
unless the line says otherwise.

1. **Passages that bend.** About half to two thirds of passages bend in every pack: 48% to
   67%. The generator's 23% is this measure's floor for straight passages. L-242 adds the
   jog and the elbow.
2. **Diagonal walls.** 4% to 15% of wall area is at 45 degrees. Ritual is highest at 15%, then
   Tremor 11% and hipnotic and mg3 8%. The generator has 3%, all of it in its eight-sided
   rooms. L-242 adds diagonal links.
3. **Walls at other angles: curves, arches and round towers.** 7% to 14% of wall area, and
   2% in Hexen II. The generator has none. L-243's tower and crypt use `qs-map`'s cylinders and
   arches.
4. **More passages than rooms.** id1 has 16 passages to 11 rooms, rogue 26 to 12, Ritual 22 to
   15. The generator has 11 to 9.
5. **Narrower passages in id's era.** id1, hipnotic, rogue and dopa measure 72 across. The
   later packs measure 104, as the generator's 112 passages do.
6. **Loops.** id1 has a median of 7 loops, rogue 13, Ritual 21, Tremor 9. The generator has 3.
   One room in eight to one in four has one way in. The generator has 27%.
7. **Height.** Floors fill 5 to 6 storeys of 128 units, rising 480 to 765 units from lowest to
   highest. The generator fills 3, rising 256. Floor to ceiling is alike: 264 to 320 against
   the generator's 296.
8. **Doors, buttons, plats and secrets.** id1 has 23 doors, 6 buttons, 3 plats and 4 secrets.
   Ritual has 34, 6, 5 and 6, Tremor 46, 12, 4 and 6. The generator has 4, 1, 1 and 1.
9. **Skill splits.** Easy has 46% to 73% of hard's monsters in the Quake packs, and Hexen II
   78%. The generator places the same monsters on every skill: 100%.
10. **Ambush.** 16% (id1) to 67% (hipnotic) of monsters wait in ambush. The generator has 16%.
11. **Monster mix.** Ogres and zombies are id1's commonest monsters, 20% each, then wizards and
    fiends at 10%. The generator has no zombies, fish, spawn or vores. Its dogs are 14%
    against 1% to 5% in the packs.
12. **Light.** id1 has 263 lights a level, 30% of them under 200 and 2% styled. The expansions
    style more: dopa 22%, mg1 17%, the jam 20%. The generator has 114 lights, 12% under 200
    and none styled.
13. **Map sources.** id's vault sources keep 92% of their brush faces on the axes, Ritual's
    79% and the jam's 77%. Ritual's sources put 10% of brush faces at 45 degrees.

L-244 sets the generator's numbers from these. The architecture above has not yet been looked
at in the editor's 2D view; L-242 and L-243 do that as they build each shape.
