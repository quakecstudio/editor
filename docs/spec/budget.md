# A map's budget

Prefix: `BUDGET` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how much of the target engine's limits the open map uses (L-79, MAP-38). For each limit of
[`engine-targets.md`](engine-targets.md) ENGT-5 it gives what the map uses of it and the share, for
the project's target engine and for id's. It also gives issues to `map.issues`. It is this project's
design: the limits are the engines' (ENGT-5), and what the map uses is measured in the BSP a compile
writes and in the map spawned by the game's own code, never estimated from the `.map`. Implemented
by `qs-workbench` (`map_budget`, the command `map.budget`). BUDGET-4 does the same for an alias
model's limits (L-97, `model_budget`, the command `model.budget`).

Prior art: The prior art is:

- Hammer's Map, Show Information, which lists the counts of a compiled map against the compiler's
  limits;
- the counts qbsp, vis and light print at the end of a run;
- the QuakeSpasm lineage's developer warnings when a lump is past id's limit (ENGT-5.8).

The model followed is Hammer's table, made for the engine the project targets and kept beside the
compile.

## BUDGET-1 The command

**Source:** this design.

### Behaviour

- **BUDGET-1.1** `map.budget` is a command of the registry that reads and changes nothing. It needs
  an open map, takes `answer` and refuses any other parameter. With `answer` `now`, the default, it
  answers the budget. With `later` it answers null at once and makes the spawns on their own thread.
  `map.budget_found` then answers the budget once it is made. After that it answers the one kept
  (BUDGET-3.3) while it is current. It answers null while one is being made or none is kept. A
  budget made later is the one made at once.
- **BUDGET-1.2** It answers for the project's engine, and then for id's, Vanilla, when that is
  another; with no project open, for Vanilla alone. The project's engine is that of the server
  module the spawn runs (BUDGET-2.3), by ENGT-3.17. For each engine it
  gives whether it reads BSP2 (ENGT-5.6) and a line for each limit of ENGT-5.4:
  - the limit;
  - what the map uses;
  - the engine's bound for the map's format (ENGT-5.7) with what the engine does past it and where
    the bound is stated;
  - the share;
  - its standing.
- **BUDGET-1.3** The share is what the map uses over the bound. The standing is:
  - past, when it uses more than the bound;
  - near, when the share is at least `BUDGET_NEAR_SHARE` (0.9);
  - unknown, when the bound is unknown or the use is not measured;
  - within otherwise, or when the engine sets no bound (ENGT-5.7).
- **BUDGET-1.4** The lines are in order of standing, past first, then near, within and
  unknown; past, near and within lines with a share by the share, largest first; lines of one
  standing and share in the order of ENGT-5.4.

## BUDGET-2 What the map uses

**Source:** this design; the counts are ENGT-5.4's.

### Behaviour

- **BUDGET-2.1** The lumps, `visleafs` and the face extent come from one of these:
  - The last compile's report (`map.compile`, `map.find_leaks`), while the map has not been edited
    since.
  - The BSP itself, for a map opened from one. The entities and their text are then those the editor
    holds, as the spawn reads them.

  Before a compile they are not measured. A compile neither lights nor vises the map, so its
  lighting and visibility are not measured. The face extent is the one id's rule gives for Vanilla
  and the FitzQuake lineage's for the other engines. It is read as an unsigned 16-bit value, so an
  extent that wraps the engine's `short` counts as what it is. A BSP opened is measured by its
  loader's rule for both.
- **BUDGET-2.2** The format is the compile's: BSP2 when a lump was too wide for BSP29
  (QBSP-14.4), BSP29 otherwise, and the BSP's own for a map opened from one; BSP29 before a
  compile.
- **BUDGET-2.3** The edicts, precached models, precached sounds and light styles are measured by
  spawning the map with the project's server program as `map.entities_removed_by_skill` spawns it:
  the module played (PRJ-3.13), else the first server module.
  That is done on each skill 0 to 3 in single player, and runs the two frames that settle a started
  game:
  - The edicts are `num_edicts` (EDICT-1.4), the world and the client slots among them.
  - The precaches are each list's names after its empty entry 0 (LIMIT-6.2), the world and its
    submodels among the models.
  - The light styles are the styles the program set (BUILTIN-12.6). Where one more than the highest
    style set passes an engine's bound, that number is given instead, since the bound is on a
    style's number.

  Each is the most of the four skills, with the first skill that uses that most.
- **BUDGET-2.4** The spawn has room past the bounds of the engines answered for, id's among them
  (EDICT-1.10, LIMIT-6.3, LIMIT-6.4). It has one more edict and one more light style than the
  largest bound. Each precache list has one more name than the largest bound, besides its empty
  entry 0. So a map past id's limit and inside the target's is counted exactly. A skill's spawn may
  run out of that room: ED_Alloc's `no free edicts`, a full precache list or a light style past the
  array. It then counts that limit as at least one more than the room held, past every bound
  answered for, and counts nothing else on that skill. A limit no skill counted is not measured, and
  the reason names the limit the spawns ran out of.
- **BUDGET-2.5** With no project, or a server program that does not build, or a spawn that
  fails on some skill other than by running out of room, the edicts, precaches and light
  styles are not measured, with the reason.

## BUDGET-3 Issues

**Source:** this design.

### Behaviour

- **BUDGET-3.1** Each line of the target engine that is past its bound is an issue of
  `map.issues`, for the whole map: `N <limit> is past <Engine>'s limit of M`, `N` being `at
  least N` for a spawn that ran out of room (BUDGET-2.4), and what the
  engine does (ENGT-5.5): `<Engine> refuses it`, `<Engine> loads it with a warning`, `id's
  compiler cannot write it`, or `<Engine> writes past its array, which is undefined`. Each
  near line is one too: `N <limit> is P% of <Engine>'s limit of M`, `P` the share rounded
  down to a whole percent.
- **BUDGET-3.2** A map the compile wrote as BSP2 is an issue naming the lump BSP29 could not
  hold: with a target that reads BSP2, `the <lump> are too many for BSP29, so the map is
  compiled as BSP2, which <Engine> reads`; with one that does not, `the <lump> are too many
  for BSP29, so the map is compiled as BSP2, which <Engine> does not read: it will not load`;
  with KEX, `..., and whether KEX reads BSP2 is not known`.
- **BUDGET-3.3** The issues and the budget are those of the last `map.budget`, kept while each of
  these is what it was made of:
  - the map's text;
  - the server module spawned, its game and its engine;
  - the project's sources.

  A change to any of them leaves no issue and no budget kept, as it does to `map.logic_issues`'
  (FIRE-5.3).

## BUDGET-4 A model's budget

**Source:** this design; the model limits of ENGT-5.10 to ENGT-5.13.

### Behaviour

- **BUDGET-4.1** `model.budget` is a command of the registry that reads and changes nothing. It
  takes the path of an alias model (MDL) and refuses any other parameter. It answers for the engines
  of BUDGET-1.2, each with the release its bounds were read at (ENGT-1.6), none for id's. It has a
  line for each model limit of ENGT-5.10:
  - the limit;
  - what the model uses;
  - the engine's bound (ENGT-5.12), with what the engine does past it and where the bound is stated;
  - the share and the standing, as BUDGET-1.3 gives them.

  The lines are in BUDGET-1.4's order, and lines of one standing and share are in the limits' own
  order. A file that cannot be read, or is no alias model (MDL), is an error.
- **BUDGET-4.2** A model uses its header's `numverts` vertices, `numtris` triangles,
  `numframes` frames, `numskins` skins and `skinheight` texels of skin height, and a pose for
  each single frame and each frame of a frame group (ENGT-5.10).
- **BUDGET-4.3** Each line past its bound is an issue, worded as BUDGET-3.1 words it for a map. It
  says what the model uses, the limit, the engine's bound, the release it was read at (`id's source`
  for id's) and what the engine does. The difference is for warned: `<Engine> loads it, with a
  warning only under `developer` (or Ironwail's `map_checks`)`, since the engines' model warnings
  are `Con_DWarning`, printed under `developer`, and Ironwail's under `developer` or `map_checks`
  (ENGT-5.13). Each line near its bound is an issue saying the share as a whole percentage. The
  target engine's issues come before id's.
- **BUDGET-4.4** `model.import` answers the budget of the model it wrote, as `model.budget`
  answers it for the model's path.
- **BUDGET-4.5** A model whose `skinwidth` is no multiple of 4 is read whole (MDL-1.12). It is an
  issue for each engine of the budget whose loader refuses it: `a skin <width> wide is no multiple
  of 4: <Engine> refuses the model`, with id's error. The engines that refuse it are id's and
  QuakeWorld, whose software clients make the check (`WinQuake/model.c`, `QW/client/model.c`). An
  engine that loads it, or whose source is not known (KEX), gives no such issue.
