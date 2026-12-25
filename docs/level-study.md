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
  leaves of each level are counted. A level with no graph has no count.
- **Rooms and passages** come from the level's floors (NAV-1): points of them 16 units
  apart, joined to the start by a player's moves and by teleporters. Each place has a clearance, its distance to the
  nearest wall. A shape of rock under 192 units across both ways, such as a pillar, does not
  count as a wall. A place is in a room when a disc 192 across, standing wholly on its floor,
  covers it. Otherwise it is narrow. It starts from the level's `info_player_start`
  alone, so an area only a deathmatch spawn stands in is left out.
  - A room is a group of at least 32 room places that touch.
  - A passage is a group of at least 8 narrow places that touch, at least twice as long as it
    is wide. Its width is twice the clearance along its middle.
  - A passage bends when its places spread across its main line by more than 1.5 times its
    width.
  - Loops are the cycle rank of the graph of rooms: links, plus groups, less rooms.
  - A room with one way in is a room joined to one other.
  - The rooms on the way to the exit are those on the fewest room steps from the start's room
    to the room of the first `trigger_changelevel`, as a share of all rooms. A start or an exit
    in a passage is in the first room a player walking out of it comes to.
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

| Measure | id1 (31, 11, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (18, 2, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (31, 1, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| walls on the axes | 88% (73% to 98%) | 82% (65% to 90%) | 76% (62% to 90%) | 91% (78% to 92%) | 89% (68% to 92%) | 84% (73% to 96%) | 91% (73% to 98%) | 86% (75% to 94%) | 75% (64% to 79%) | 79% (57% to 99%) | 81% (61% to 93%) | 97% (94% to 99%) |
| walls at 45 degrees | 4% (1% to 8%) | 8% (2% to 17%) | 7% (2% to 14%) | 6% (1% to 12%) | 5% (2% to 9%) | 8% (2% to 12%) | 4% (0% to 13%) | 2% (1% to 13%) | 15% (5% to 23%) | 10% (1% to 30%) | 7% (1% to 17%) | 3% (1% to 6%) |
| walls at other angles | 7% (0% to 22%) | 10% (2% to 14%) | 12% (7% to 24%) | 7% (2% to 8%) | 8% (1% to 26%) | 7% (3% to 20%) | 2% (0% to 22%) | 9% (4% to 16%) | 14% (10% to 17%) | 8% (0% to 25%) | 12% (3% to 27%) | 0% (0% to 0%) |
| floors and ceilings that slope | 7% (2% to 15%) | 11% (8% to 16%) | 19% (11% to 26%) | 8% (4% to 15%) | 10% (4% to 18%) | 8% (4% to 20%) | 9% (4% to 16%) | 13% (3% to 23%) | 13% (8% to 16%) | 5% (2% to 17%) | 12% (4% to 22%) | 7% (4% to 10%) |

### Faces in view: each reached leaf's faces and its PVS's

| Measure | id1 (31, 11, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (18, 2, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (31, 1, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| median leaf | 577 (389 to 840) | 617 (449 to 810) | 495 (380 to 736) | 882 (649 to 1119) | 6023 (2095 to 10636) | 4638 (984 to 25432) | 466 (378 to 645) | 503 (379 to 676) | 928 (887 to 1057) | 1008 (620 to 1460) | 4391 (790 to 22914) | 594 (483 to 700) |
| 90th centile leaf | 854 (709 to 1228) | 982 (809 to 1346) | 882 (680 to 1105) | 1416 (1107 to 1537) | 10194 (2433 to 18968) | 7459 (1304 to 40146) | 633 (484 to 827) | 744 (518 to 876) | 1464 (1256 to 1608) | 1616 (1040 to 2183) | 6949 (2023 to 28350) | 887 (718 to 1097) |

### Rooms and passages, from the player's graph

| Measure | id1 (31, 11, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (18, 2, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (31, 1, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| rooms | 10 (2 to 16) | 6 (3 to 13) | 10 (4 to 15) | 9 (3 to 11) | 7 (1 to 22) | 4 (1 to 14) | 6 (2 to 10) | 14 (1 to 19) | 15 (6 to 21) | 13 (3 to 24) | 9 (3 to 16) | 9 (5 to 13) |
| room floor area | 113920 (80896 to 786944) | 180736 (120832 to 339968) | 132864 (70912 to 2521088) | 118784 (71680 to 383488) | 153344 (12032 to 615680) | 294912 (54528 to 1140736) | 229632 (80384 to 2418432) | 125696 (39424 to 168960) | 133376 (76032 to 141568) | 119296 (66048 to 247296) | 189696 (53760 to 522240) | 180992 (140032 to 285952) |
| passages | 14 (5 to 23) | 11 (4 to 28) | 14 (5 to 29) | 14 (6 to 19) | 10 (0 to 36) | 5 (1 to 24) | 10 (3 to 23) | 15 (1 to 26) | 22 (6 to 39) | 21 (2 to 34) | 15 (5 to 35) | 11 (5 to 20) |
| passage width | 72 (53 to 123) | 72 (53 to 136) | 72 (53 to 104) | 72 (53 to 104) | 104 (0 to 104) | 80 (40 to 123) | 104 (53 to 136) | 104 (72 to 136) | 104 (53 to 109) | 104 (53 to 109) | 104 (40 to 104) | 104 (72 to 104) |
| passage length | 395 (240 to 596) | 384 (177 to 559) | 336 (227 to 592) | 495 (240 to 615) | 396 (0 to 618) | 329 (160 to 1665) | 402 (241 to 654) | 373 (227 to 724) | 431 (255 to 786) | 395 (256 to 656) | 375 (295 to 546) | 289 (224 to 368) |
| passages that bend | 62% (36% to 80%) | 64% (37% to 81%) | 59% (40% to 80%) | 67% (46% to 80%) | 46% (0% to 64%) | 60% (0% to 100%) | 50% (29% to 80%) | 54% (33% to 89%) | 67% (42% to 71%) | 63% (30% to 76%) | 60% (40% to 71%) | 23% (10% to 44%) |
| loops | 6 (0 to 16) | 3 (0 to 12) | 7 (0 to 16) | 3 (0 to 14) | 1 (0 to 18) | 0 (0 to 12) | 1 (0 to 10) | 4 (0 to 14) | 21 (5 to 55) | 9 (0 to 28) | 6 (0 to 18) | 3 (1 to 6) |
| rooms with one way in | 11% (0% to 40%) | 18% (0% to 50%) | 20% (0% to 50%) | 29% (0% to 67%) | 18% (0% to 83%) | 14% (0% to 100%) | 30% (0% to 100%) | 8% (0% to 28%) | 9% (0% to 17%) | 14% (0% to 67%) | 15% (0% to 40%) | 27% (14% to 44%) |
| rooms on the way to the exit | 33% (18% to 100%) | 44% (30% to 100%) | 33% (20% to 50%) | 40% (13% to 67%) | 36% (12% to 100%) | 38% (14% to 100%) | 25% (10% to 83%) | 7% (5% to 57%) | 17% (13% to 33%) | 26% (14% to 75%) | 33% (19% to 100%) | 25% (15% to 60%) |
| rooms seen two rooms ahead | 0% (0% to 19%) | 0% (0% to 8%) | 0% (0% to 11%) | 0% (0% to 9%) | 17% (0% to 31%) | 0% (0% to 14%) | 0% (0% to 33%) | 16% (0% to 40%) | 0% (0% to 24%) | 6% (0% to 42%) | 10% (0% to 44%) | 14% (0% to 29%) |
| floor to ceiling | 296 (208 to 488) | 280 (200 to 400) | 168 (152 to 600) | 432 (224 to 592) | 312 (200 to 552) | 336 (240 to 688) | 280 (184 to 464) | 248 (200 to 328) | 264 (200 to 456) | 328 (232 to 512) | 312 (200 to 464) | 296 (264 to 328) |
| storeys | 4 (3 to 5) | 4 (3 to 7) | 5 (3 to 7) | 5 (4 to 6) | 3 (1 to 10) | 4 (1 to 7) | 4 (2 to 7) | 4 (2 to 7) | 5 (4 to 8) | 6 (2 to 8) | 5 (3 to 8) | 3 (2 to 4) |
| rise, lowest to highest floor | 414 (270 to 634) | 376 (206 to 954) | 539 (192 to 927) | 514 (318 to 1136) | 792 (0 to 3584) | 592 (4 to 1086) | 384 (128 to 737) | 544 (176 to 872) | 576 (387 to 797) | 648 (190 to 1210) | 668 (224 to 1728) | 256 (128 to 349) |

### Entities

| Measure | id1 (31, 11, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (18, 2, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (31, 1, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| monsters on easy | 25 (16 to 43) | 37 (15 to 75) | 57 (33 to 103) | 49 (32 to 58) | 83 (11 to 122) | 129 (31 to 169) | 20 (7 to 32) | 22 (15 to 29) | 48 (32 to 66) | 52 (28 to 77) | 56 (27 to 98) | 25 (11 to 42) |
| monsters on normal | 42 (24 to 67) | 57 (30 to 85) | 80 (46 to 109) | 61 (39 to 72) | 104 (11 to 159) | 134 (37 to 223) | 23 (9 to 35) | 23 (17 to 36) | 76 (53 to 84) | 83 (47 to 113) | 81 (42 to 111) | 25 (11 to 42) |
| monsters on hard | 56 (34 to 88) | 65 (40 to 99) | 93 (51 to 127) | 69 (45 to 84) | 118 (11 to 172) | 142 (42 to 251) | 26 (12 to 41) | 29 (20 to 40) | 101 (69 to 114) | 95 (58 to 146) | 91 (48 to 133) | 25 (11 to 42) |
| easy's monsters against hard's | 46% (35% to 60%) | 72% (43% to 90%) | 73% (55% to 86%) | 70% (64% to 71%) | 67% (59% to 100%) | 72% (62% to 83%) | 78% (50% to 100%) | 79% (60% to 100%) | 50% (42% to 55%) | 53% (35% to 76%) | 68% (47% to 86%) | 100% (100% to 100%) |
| monsters in ambush | 13% (0% to 46%) | 67% (19% to 93%) | 57% (26% to 95%) | 34% (23% to 45%) | 22% (0% to 41%) | 14% (0% to 22%) | 26% (10% to 56%) | 0% (0% to 4%) | 35% (26% to 42%) | 38% (16% to 56%) | 35% (17% to 64%) | 16% (7% to 26%) |
| items for each monster, in tenths | 13 (9 to 18) | 11 (8 to 20) | 13 (10 to 22) | 7 (6 to 9) | 10 (6 to 22) | 12 (8 to 24) | 20 (11 to 35) | 16 (5 to 22) | 10 (6 to 12) | 10 (6 to 14) | 9 (6 to 15) | 6 (5 to 8) |
| secrets | 4 (2 to 5) | 5 (3 to 6) | 4 (1 to 6) | 5 (2 to 6) | 5 (2 to 10) | 9 (1 to 14) | 0 (0 to 0) | 0 (0 to 0) | 6 (5 to 9) | 6 (3 to 8) | 5 (3 to 8) | 1 (1 to 1) |
| keys | 1 (0 to 2) | 2 (1 to 2) | 1 (0 to 2) | 1 (0 to 2) | 2 (0 to 2) | 2 (0 to 2) | 0 (0 to 0) | 0 (0 to 0) | 2 (1 to 4) | 2 (0 to 4) | 2 (1 to 2) | 1 (0 to 2) |
| doors | 23 (12 to 44) | 24 (12 to 35) | 28 (13 to 41) | 25 (11 to 36) | 45 (20 to 64) | 55 (18 to 99) | 16 (6 to 23) | 17 (9 to 25) | 34 (22 to 62) | 46 (22 to 93) | 42 (18 to 75) | 4 (2 to 6) |
| plats | 3 (0 to 7) | 1 (0 to 2) | 0 (0 to 6) | 0 (0 to 0) | 0 (0 to 7) | 1 (0 to 4) | 0 (0 to 1) | 0 (0 to 0) | 5 (1 to 7) | 4 (1 to 8) | 2 (0 to 6) | 1 (0 to 3) |
| buttons | 6 (3 to 10) | 8 (2 to 11) | 9 (4 to 14) | 7 (4 to 9) | 11 (4 to 19) | 12 (2 to 31) | 2 (0 to 11) | 1 (0 to 7) | 6 (2 to 12) | 12 (7 to 19) | 8 (5 to 19) | 1 (0 to 1) |
| lights | 258 (149 to 400) | 379 (280 to 480) | 219 (116 to 265) | 446 (256 to 479) | 305 (91 to 562) | 394 (122 to 763) | 191 (84 to 332) | 284 (154 to 484) | 201 (128 to 348) | 311 (172 to 2027) | 283 (104 to 639) | 114 (71 to 174) |
| lights below 200 | 29% (20% to 45%) | 45% (29% to 59%) | 11% (6% to 23%) | 86% (82% to 92%) | 61% (32% to 77%) | 31% (9% to 72%) | 11% (1% to 28%) | 23% (10% to 37%) | 3% (1% to 7%) | 46% (12% to 78%) | 27% (4% to 75%) | 12% (9% to 16%) |
| lights with a style | 2% (0% to 6%) | 2% (1% to 6%) | 2% (2% to 5%) | 22% (7% to 45%) | 17% (0% to 25%) | 7% (0% to 25%) | 0% (0% to 5%) | 1% (0% to 6%) | 8% (2% to 13%) | 5% (2% to 24%) | 20% (3% to 46%) | 0% (0% to 0%) |

### Monsters on normal, by class

Each class's share of the column's monsters on normal, over all its levels together; a class under 2% of every column is left out.

| Class | id1 (31, 11, 0) | hipnotic (17, 1, 0) | rogue (15, 2, 0) | dopa (10, 3, 0) | mg1 (14, 11, 1) | mg3 (18, 2, 4) | data1 (34, 8, 0) | portals (17, 0, 0) | ritual-0.96 (10, 1, 0) | tremor-1.04 (31, 1, 1) | mc-q30th-jam (29, 1, 1) | generator (200, 0, 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| archer | 0% | 0% | 0% | 0% | 0% | 0% | 19% | 14% | 0% | 0% | 0% | 0% |
| archer_ice | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 31% | 0% | 0% | 0% | 0% |
| archer_lord | 0% | 0% | 0% | 0% | 0% | 0% | 13% | 1% | 0% | 0% | 0% | 0% |
| army | 7% | 14% | 12% | 9% | 12% | 7% | 0% | 0% | 12% | 6% | 10% | 15% |
| demodog | 0% | 0% | 0% | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% | 0% |
| demon1 | 10% | 3% | 4% | 6% | 3% | 3% | 0% | 0% | 4% | 8% | 4% | 6% |
| dog | 2% | 3% | 2% | 3% | 5% | 2% | 0% | 0% | 3% | 2% | 4% | 14% |
| eel | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| enforcer | 3% | 16% | 7% | 8% | 20% | 15% | 0% | 0% | 11% | 4% | 10% | 14% |
| fish | 3% | 3% | 0% | 1% | 0% | 3% | 1% | 0% | 0% | 3% | 3% | 0% |
| golem_iron | 0% | 0% | 0% | 0% | 0% | 0% | 2% | 0% | 0% | 0% | 0% | 0% |
| golem_stone | 0% | 0% | 0% | 0% | 0% | 0% | 2% | 2% | 0% | 0% | 0% | 0% |
| gremlin | 0% | 7% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| hell_knight | 9% | 6% | 11% | 18% | 9% | 8% | 0% | 0% | 14% | 11% | 8% | 6% |
| imp_fire | 0% | 0% | 0% | 0% | 0% | 0% | 4% | 0% | 0% | 0% | 0% | 0% |
| imp_ice | 0% | 0% | 0% | 0% | 0% | 0% | 8% | 5% | 0% | 0% | 0% | 0% |
| knight | 7% | 8% | 11% | 9% | 14% | 12% | 0% | 0% | 9% | 4% | 14% | 14% |
| knight_infected | 0% | 0% | 0% | 0% | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% |
| mummy_lord | 0% | 0% | 0% | 0% | 0% | 0% | 5% | 0% | 0% | 0% | 0% | 0% |
| ogre | 20% | 14% | 18% | 17% | 11% | 9% | 0% | 0% | 20% | 18% | 11% | 13% |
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
| wizard | 10% | 11% | 8% | 3% | 10% | 5% | 0% | 0% | 13% | 16% | 13% | 13% |
| wrath | 0% | 0% | 3% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 0% |
| yakman | 0% | 0% | 0% | 0% | 0% | 0% | 0% | 8% | 0% | 0% | 0% | 0% |
| zombie | 19% | 6% | 15% | 18% | 8% | 13% | 0% | 0% | 7% | 13% | 14% | 0% |

### Brush faces of the map sources, by area

| Source | Maps | On the axes | At 45 degrees | At other angles | Sloped floors |
| --- | --- | --- | --- | --- | --- |
| id1 | 11 | 92% | 3% | 5% | 8% |
| ritual-0.96 | 7 | 79% | 10% | 11% | 4% |
| mc-q30th-jam | 28 | 77% | 8% | 15% | 10% |

<!-- level-study:end -->

The columns `data1` and `portals` are Hexen II and its mission pack, Portal of Praevus. The
column `mc-q30th-jam` is Map-Center's Quake 30th anniversary jam. The run took 73 minutes on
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
- A crucified zombie is no monster: `monster_zombie` with `spawnflags` 1 hangs on a wall and
  is never counted in `total_monsters` (`quakec/monsters/zombie.qc` in
  id-Software/quake-rerelease-qc at 634eefab09a77eb7b5f5ca7078ba3d8784a91142).
- "Rooms seen two rooms ahead" is 0% at the median in most packs, and 10% to 17% in mg1,
  Portal of Praevus and the jam. It finds few windows onto later rooms, so nothing below rests
  on it.

## Ritual's and Tremor's rules against their levels

Ritual's readme and Zothique's article give these rules. Tremor's notes give the last two.

| Rule | What the numbers say |
| --- | --- |
| About 900 world polygons in view at most | Borne out. Ritual's median leaf sees 928 faces and its 90th centile 1464, as an upper bound. id1's are 577 and 854. |
| Small spaces | Not borne out by floor area: Ritual's median room is 133,376 square units, id1's 113,920. Ritual's passages are about as long as id1's, and wider (104 against 72). |
| Fewer monsters, each stronger | Not borne out by count: Ritual has 76 monsters on normal, id1 42. The mix is stronger: hell knights are 14% against id1's 9%, zombies 7% against 19%. |
| Fewer monsters on easy and normal | Borne out. Easy has 50% of hard's monsters and normal 75%, as id1 has 46% and 75%. The mission packs keep more on easy, 72% and 73%. |
| Darkness | Not by bright lights' share: 3% of Ritual's lights are under 200. Its levels have fewer lights than id1's (201 against 258). |
| Sightlines broken by walls and S-shaped corridors | Borne out. 67% of Ritual's passages bend, with dopa the most of any pack. 15% of its walls are at 45 degrees, against id1's 4%. Ritual has 21 loops, id1 6. |
| Tremor: WinQuake's limits raised by about half | Borne out. Tremor's faces in view are 1008 and 1616, about 1.7 and 1.9 times id1's. |
| Tremor: polygons kept low against greyflash | Its 10th to 90th centiles, 620 to 1460, stay far below the expansions that target modern engines (mg1's median is 6023). |

## What recurs, and how far the generator is from it

Each line gives what the levels have in common, the packs it holds for, and the generator's
number. Every pack here is id1, hipnotic, rogue, dopa, mg1, mg3, Ritual, Tremor and the jam
unless the line says otherwise.

1. **Passages that bend.** About half to two thirds of passages bend in every pack: 46% to
   67%. The generator's 23% is this measure's floor for straight passages. L-242 adds the
   jog and the elbow.
2. **Diagonal walls.** 4% to 15% of wall area is at 45 degrees. Ritual is highest at 15%, then
   Tremor 10% and hipnotic and mg3 8%. The generator has 3%, all of it in its eight-sided
   rooms. L-242 adds diagonal links.
3. **Walls at other angles: curves, arches and round towers.** 7% to 14% of wall area, and
   2% in Hexen II. The generator has none. L-243's tower and crypt use `qs-map`'s cylinders and
   arches.
4. **More passages than rooms.** id1 has 14 passages to 10 rooms, hipnotic 11 to 6, Ritual 22
   to 15. The generator has 11 to 9.
5. **Narrower passages in id's era.** id1, hipnotic, rogue and dopa measure 72 across. The
   later packs measure 80 to 104, as the generator's 112 passages do.
6. **Loops.** id1 has a median of 6 loops, rogue 7, Ritual 21, Tremor 9. The generator has 3.
   Rooms with one way in run from 8% to 30%; the generator's 27% is within that.
7. **Height.** Floors fill 4 to 6 storeys of 128 units (mg1, 3), rising 376 to 668 units from
   lowest to highest (mg1, 792). The generator fills 3, rising 256. Floor to ceiling is alike: 248 to
   336 in most packs against the generator's 296.
8. **Doors, buttons, plats and secrets.** id1 has 23 doors, 6 buttons, 3 plats and 4 secrets.
   Ritual has 34, 6, 5 and 6, Tremor 46, 12, 4 and 6. The generator has 4, 1, 1 and 1.
9. **Skill splits.** Easy has 46% to 73% of hard's monsters in the Quake packs, and Hexen II
   78% to 79%. The generator places the same monsters on every skill: 100%.
10. **Ambush.** 13% (id1) to 67% (hipnotic) of monsters wait in ambush. The generator has 16%.
11. **Monster mix.** Ogres and zombies are id1's commonest monsters, 20% and 19%, then wizards
    and fiends at 10%. The generator has no zombies, fish, spawn or vores. Its dogs are 14%
    against 2% to 5% in the packs.
12. **Light.** id1 has 258 lights a level, 29% of them under 200 and 2% styled. The expansions
    style more: dopa 22%, mg1 17%, the jam 20%. The generator has 114 lights, 12% under 200
    and none styled.
13. **Map sources.** id's vault sources keep 92% of their brush faces on the axes, Ritual's
    79% and the jam's 77%. Ritual's sources put 10% of brush faces at 45 degrees.

L-244 sets the generator's numbers from these. The architecture above has not yet been looked
at in the editor's 2D view; L-242 and L-243 do that as they build each shape.

## The generator after L-242

L-242 bends passages and runs some on the diagonal. The run below measured the generator's 200
levels again beside id1, with the same measures:

```bash
cargo run --release -p xtask -- level-study --quake ~/Games/quake-enhanced-gog/id1 --seeds 200
```

| Measure | id1 | Generator before | Generator after |
| --- | --- | --- | --- |
| passages that bend | 62% (36% to 80%) | 23% (10% to 44%) | 38% (20% to 60%) |
| walls at 45 degrees | 4% (1% to 8%) | 3% (1% to 6%) | 9% (4% to 15%) |
| passages | 14 (5 to 23) | 11 (5 to 20) | 12 (5 to 19) |
| passage length | 395 (240 to 596) | 289 (224 to 368) | 320 (272 to 385) |

The share of passages that bend stays under id1's median for two reasons:

- A passage bends only where its bend keeps in front of the walls of both its rooms. A
  junction or a narrow chamber keeps its passages straight.
- A bend that does not fit between two rooms even at their least size is made straight.

The generator's walls at 45 degrees are now above id1's and within Ritual's 5% to 23%.

## The generator after L-244

L-244 sets the generator's monsters, skills, items, lights and paints from these measures, and
gives each game a budget of faces seen. The runs below measured the generator's 200 levels
before and after, beside id1. Main's study has no table of textures and light, so its column
is empty there:

```bash
cargo run --release -p xtask -- level-study --quake ~/Games/quake-enhanced-gog/id1 --seeds 200
```

| Measure | id1 | Generator before | Generator after |
| --- | --- | --- | --- |
| monsters on easy | 25 (16 to 43) | 22 (12 to 40) | 18 (11 to 30) |
| monsters on normal | 42 (24 to 67) | 22 (12 to 40) | 29 (17 to 48) |
| monsters on hard | 56 (34 to 88) | 22 (12 to 40) | 38 (23 to 61) |
| easy's monsters against hard's | 46% (35% to 60%) | 100% (100% to 100%) | 46% (45% to 53%) |
| monsters in ambush | 13% (0% to 46%) | 17% (0% to 25%) | 14% (0% to 24%) |
| items for each monster, in tenths | 13 (9 to 18) | 6 (5 to 8) | 14 (12 to 15) |
| passages that bend | 62% (36% to 80%) | 38% (17% to 62%) | 40% (17% to 62%) |
| loops | 6 (0 to 16) | 2 (0 to 4) | 2 (0 to 5) |
| rooms with one way in | 11% (0% to 40%) | 33% (17% to 57%) | 33% (17% to 50%) |
| median leaf | 577 (389 to 840) | 544 (464 to 644) | 603 (517 to 718) |
| 90th centile leaf | 854 (709 to 1228) | 793 (670 to 966) | 873 (733 to 1060) |
| lights | 258 (149 to 400) | 106 (60 to 148) | 181 (95 to 264) |
| lights below 200 | 29% (20% to 45%) | 13% (10% to 16%) | 43% (29% to 51%) |
| lights with a style | 2% (0% to 6%) | 0% (0% to 0%) | 1% (0% to 2%) |
| textures | 30 (20 to 51) | | 18 (15 to 24) |
| walls in the most used texture | 54% (27% to 76%) | | 40% (30% to 50%) |
| mean light of the faces, 0 to 255 | 58 (47 to 76) | | 81 (72 to 92) |
| light of the darkest tenth of the faces | 14 (5 to 20) | | 22 (16 to 27) |
| light of the brightest tenth of the faces | 117 (90 to 179) | | 149 (127 to 171) |

The monsters on each skill, the skill split, the passages that bend, the loops, the faces seen,
the lights and the brightest faces now lie within id1's 10th to 90th centiles. Three measures do
not:

- **Mean light of the faces**: 81 against id1's 76 at the 90th centile, and **the darkest
  tenth** 22 against 20. Two rules hold the light up. Each item, weapon and monster the rooms'
  lights leave in the dark gets a small light of 152 over it, so none stands under the 24 the
  editor reports as dark (REND-4.11). And no room is dimmed below 70%, since rooms dimmed
  further left their walls black in the preview host: a light reaches only as far as it is
  bright (LIGHT-4.3).
- **Textures**: 18 against id1's 20. A theme paints only with textures id's levels put on
  such faces (`theme/tests.rs`), and a level of few rooms draws few of them.
