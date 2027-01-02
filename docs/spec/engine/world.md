# World collision

Prefix: `WORLD` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how the server finds what a moving box hits, as implemented by `WinQuake/world.c`
in [id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`, with the hulls `WinQuake/model.c` builds, the link
lists of `WinQuake/common.c` and `BoxOnPlaneSide` of `WinQuake/mathlib.c`. Implemented by
`qs-sim`.

The `#ifdef QUAKE2` blocks of `world.c` (rotated brush models) and `#ifdef PARANOID` are not
compiled into Quake and are not described. An `id386` build replaces `SV_HullPointContents`
with the assembly of `worlda.s`; this spec follows the C.

Every value is a C `float` unless it says otherwise, and each operation rounds to the type it
is stored in: `frac = (t1 + DIST_EPSILON)/(t1-t2)` is computed in `double`, since
`DIST_EPSILON` is a `double` constant, and rounded to `float` when stored. An x87 build can
keep more precision between operations; the engine differential (P3-25) is where that shows.

## WORLD-1 Hulls

**Source:** `WinQuake/model.c`, `Mod_LoadClipnodes`, `Mod_MakeHull0` and `Mod_LoadBrushModel`;
`WinQuake/world.c`, `SV_InitBoxHull`, `SV_HullForBox` and `SV_HullForEntity`.

A hull is a tree of clipnodes over planes, with the indices `firstclipnode` and
`lastclipnode` a walk may visit and the box `clip_mins`, `clip_maxs` it was built for.

### Behaviour

- **WORLD-1.1** Hull 0 of a brush model is its drawing nodes read as clipnodes
  (`Mod_MakeHull0`): clipnode `i` has node `i`'s plane, and each child is the child node's
  index, or, for a leaf, the leaf's `contents`. Its `firstclipnode` is the model's
  `headnode[0]` and its `lastclipnode` the BSP's node count less one. Its box is all zeros.
- **WORLD-1.2** Hulls 1 and 2 are the BSP's clipnodes (`Mod_LoadClipnodes`), with
  `firstclipnode` the model's `headnode[1]` and `headnode[2]` and `lastclipnode` the clipnode
  count less one. Hull 1's box is (-16, -16, -24) to (16, 16, 32), the player's; hull 2's is
  (-32, -32, -24) to (32, 32, 64). Every submodel of a BSP shares its nodes, clipnodes and
  planes and differs only in its head nodes.
- **WORLD-1.3** A box is turned into a hull of six clipnodes (`SV_InitBoxHull`, `SV_HullForBox`).
  Clipnode `i` uses plane `i`, whose type is `i>>1` and whose normal is 1 on that axis. Its child
  `i&1` is `CONTENTS_EMPTY`. Its other child is `i + 1`, or `CONTENTS_SOLID` for clipnode 5. The
  planes' distances are `maxs[0]`, `mins[0]`, `maxs[1]`, `mins[1]`, `maxs[2]`, `mins[2]`;
  `firstclipnode` is 0 and `lastclipnode` 5.
- **WORLD-1.4** `SV_HullForEntity (ent, mins, maxs)` gives the hull a box of `mins` to `maxs`
  is clipped against, and the offset to subtract from the box's points. For an entity whose
  `solid` is `SOLID_BSP` it fails with `Sys_Error ("SOLID_BSP without MOVETYPE_PUSH")` unless
  its `movetype` is `MOVETYPE_PUSH`, and with `Sys_Error ("MOVETYPE_PUSH with a non bsp
  model")` unless its model is a brush model. The hull is chosen by `size = maxs[0] -
  mins[0]`: hull 0 when `size < 3`, hull 1 when `size <= 32`, else hull 2; the offset is
  `clip_mins - mins + origin`. For any other entity it is the box hull of `ent.mins - maxs` to
  `ent.maxs - mins` and the offset is the entity's `origin`.

## WORLD-2 Point contents

**Source:** `WinQuake/world.c`, `SV_HullPointContents`, `SV_PointContents` and
`SV_TruePointContents`.

### Behaviour

- **WORLD-2.1** `SV_HullPointContents (hull, num, p)` walks from clipnode `num` while it is 0
  or more. A clipnode outside `firstclipnode` to `lastclipnode` fails with `Sys_Error
  ("SV_HullPointContents: bad node number")`. The distance is `p[type] - dist` for a plane of
  type 0 to 2, else `DotProduct (normal, p) - dist`; below 0 the walk takes child 1, else
  child 0. The contents value reached is the result. A negative stored plane type would read
  outside `p` in id's C; it is taken as a general plane here, our choice.
- **WORLD-2.2** `SV_PointContents (p)` is the contents of the world's hull 0 from clipnode
  0, with the currents `CONTENTS_CURRENT_0` (-9) to `CONTENTS_CURRENT_DOWN` (-14) read as
  `CONTENTS_WATER`. `SV_TruePointContents` keeps them.

## WORLD-3 A line through a hull

**Source:** `WinQuake/world.c`, `SV_RecursiveHullCheck`.

`SV_RecursiveHullCheck (hull, num, p1f, p2f, p1, p2, trace)` follows the line from `p1` to
`p2`, which runs from `p1f` to `p2f` of the whole move, and returns false once it has found
the impact.

### Behaviour

- **WORLD-3.1** At a contents value (`num < 0`) it returns true. For any contents but
  `CONTENTS_SOLID` it clears `allsolid` and sets `inopen` for `CONTENTS_EMPTY`, else
  `inwater`; for `CONTENTS_SOLID` it sets `startsolid`.
- **WORLD-3.2** A clipnode outside `firstclipnode` to `lastclipnode` fails with `Sys_Error
  ("SV_RecursiveHullCheck: bad node number")`.
- **WORLD-3.3** `t1` and `t2` are the distances of `p1` and `p2` from the clipnode's plane,
  as WORLD-2.1 computes them. When both are 0 or more the check goes on in child 0 only, and
  when both are below 0 in child 1 only, with the same arguments.
- **WORLD-3.4** Otherwise the crossing is put `DIST_EPSILON`, 1/32, on the near side: `frac =
  (t1 + DIST_EPSILON)/(t1-t2)` when `t1 < 0`, else `(t1 - DIST_EPSILON)/(t1-t2)`, then kept
  within 0 to 1. `midf = p1f + (p2f - p1f)*frac`, `mid[i] = p1[i] + frac*(p2[i] - p1[i])`, and
  `side` is 1 when `t1 < 0`, else 0.
- **WORLD-3.5** The check goes on in child `side` from `p1` to `mid`, returning false when
  that does. Then, when the contents of child `side^1` at `mid` (WORLD-2.1) is not
  `CONTENTS_SOLID`, it returns the check of child `side^1` from `mid` to `p2`, over `midf` to
  `p2f`.
- **WORLD-3.6** Else, when `allsolid` is set it returns false. Otherwise this is the impact: the
  trace's plane is the clipnode's for `side` 0 and its negation (normal and distance) for `side` 1.
  While the hull's contents at `mid` from `firstclipnode` is `CONTENTS_SOLID`, it does `frac -=
  0.1`. When `frac` is then below 0, the trace's `fraction` becomes `midf` and its `endpos` `mid`,
  and it returns false ("backup past 0"). Else `midf` and `mid` are computed again from the new
  `frac`. When `mid` is out of the solid, `fraction` is `midf`, `endpos` is `mid`, and it returns
  false.
- **WORLD-3.7** The negated plane of WORLD-3.6 is `VectorSubtract (vec3_origin, plane->normal,
  trace->plane.normal)` and `trace->plane.dist = -plane->dist`: each normal component is
  `0 - n`, so a zero component is +0, never -0, while the distance is negated (+0 becomes -0).
  The sign of a zero carries into the velocity the plane clips (PHYS-7).

## WORLD-4 Clipping a move to one entity

**Source:** `WinQuake/world.c`, `SV_ClipMoveToEntity`.

### Behaviour

- **WORLD-4.1** `SV_ClipMoveToEntity (ent, start, mins, maxs, end)` starts from a trace that
  is all zero but for `fraction` 1, `allsolid` set and `endpos` `end`. It takes the hull and
  offset of WORLD-1.4, runs WORLD-3 from the hull's `firstclipnode` with `p1f` 0 and `p2f` 1,
  from `start - offset` to `end - offset`, then adds the offset to `endpos` when `fraction` is
  not 1. The trace's entity is `ent` when `fraction < 1` or `startsolid` is set, else none.

## WORLD-5 Area nodes

**Source:** `WinQuake/world.c`, `SV_CreateAreaNode` and `SV_ClearWorld`; `WinQuake/common.c`,
`ClearLink`, `RemoveLink` and `InsertLinkBefore`.

The world's box is divided into area nodes, each holding the entities whose box crosses its
dividing plane, so a move tests only the entities near it.

### Behaviour

- **WORLD-5.1** `SV_ClearWorld` builds the nodes from the world model's `mins` and `maxs`, numbering
  them as they are made: a node, then its child 0's subtree, then its child 1's. A node at depth
  `AREA_DEPTH` (4) is a leaf with no axis. Any other node's axis is 0 when its box's size on x is
  greater than on y, else 1. Its `dist` is `0.5 * (maxs[axis] + mins[axis])`. Child 0 covers the
  part of its box from `dist` to `maxs[axis]` and child 1 the part from `mins[axis]` to `dist`. That
  makes 31 nodes of the `AREA_NODES` (32) id reserves.
- **WORLD-5.2** Each node keeps two lists, its triggers and its solids. Linking an entity
  puts it at the end of one (`InsertLinkBefore` the list's head), and unlinking takes it out,
  leaving the others in order. An entity is in at most one list.

## WORLD-6 Linking an entity

**Source:** `WinQuake/world.c`, `SV_UnlinkEdict`, `SV_LinkEdict`, `SV_FindTouchedLeafs` and
`SV_TouchLinks`; `WinQuake/mathlib.h`, `BOX_ON_PLANE_SIDE`; `WinQuake/mathlib.c`,
`BoxOnPlaneSide`.

### Behaviour

- **WORLD-6.1** `SV_LinkEdict (ent, touch_triggers)` first unlinks the entity when it is
  linked. The world, edict 0, and a free edict are not linked.
- **WORLD-6.2** The entity's `absmin` and `absmax` are `origin + mins` and `origin + maxs`,
  then widened: by 15 on x and y for an entity whose `flags` has `FL_ITEM` (256), "to make
  items easier to pick up", else by 1 on every axis.
- **WORLD-6.3** Its leaves are found again when its `modelindex` is not 0 (`SV_FindTouchedLeafs`
  from the world's node 0):
  - A leaf whose `contents` is `CONTENTS_SOLID` adds nothing.
  - Any other leaf adds its number less one, while the entity has fewer than `MAX_ENT_LEAFS` (16).
  - A node goes on into child 0 when `BOX_ON_PLANE_SIDE` of `absmin`, `absmax` and its plane has bit
    1, and into child 1 when it has bit 2.
- **WORLD-6.4** `BOX_ON_PLANE_SIDE (emins, emaxs, p)` for a plane of type 0 to 2 is 1 when `(p)->dist <=
  (emins)[(p)->type]`, else 2 when `(p)->dist >= (emaxs)[(p)->type]`, else 3. For any other plane it is
  `BoxOnPlaneSide`: `dist1` is the dot product of the normal with the corner whose coordinate on
  each axis is `emaxs` where the normal is 0 or more and `emins` where it is negative (the plane's
  `signbits`). `dist2` is the same with the opposite corner. Bit 1 is set when `dist1 >= p->dist`
  and bit 2 when `dist2 < p->dist`.
- **WORLD-6.5** An entity whose `solid` is `SOLID_NOT` is not put in a list. Any other is
  put in the first node, walking from node 0, that is a leaf or that its box crosses: the walk
  takes child 0 when `absmin[axis] > dist` and child 1 when `absmax[axis] < dist`. It goes in
  the node's triggers when its `solid` is `SOLID_TRIGGER`, else its solids.
- **WORLD-6.6** When `touch_triggers` is set, `SV_TouchLinks` runs from node 0. For each
  entity in the node's triggers, in order, it skips the entity itself, one whose `touch` is 0
  or whose `solid` is not `SOLID_TRIGGER`, and one whose box does not overlap the entity's
  (any `absmin` above the other's `absmax`). For the rest it saves `self` and `other`, sets
  `self` to the trigger, `other` to the entity and `time` to the server's time, runs the
  trigger's `touch`, and restores `self` and `other`. Then, at a node that is not a leaf, it
  goes on into child 0 when `absmax[axis] > dist` and into child 1 when `absmin[axis] < dist`.
- **WORLD-6.7** `SV_TouchLinks` takes the next entity of a list before it runs a `touch`. So
  entities a touch adds to the list after that next one are visited. The next one is visited even
  when the touch moves it to the end of the same list. The walk then goes on from there, and the
  entities it moved past are not visited. When a touch takes that next entity out of the list, id's
  loop follows its cleared links, which is undefined; here the rest of that list is skipped, our
  choice.
- **WORLD-6.8** `SV_UnlinkEdict` takes the entity out of its list; an entity not in one is
  left as it is.

## WORLD-7 Moving a box through the world

**Source:** `WinQuake/world.c`, `SV_Move`, `SV_MoveBounds`, `SV_ClipToLinks` and
`SV_TestEntityPosition`.

`SV_Move (start, mins, maxs, end, type, passedict)` is the trace of a box of `mins` to `maxs`
from `start` to `end`. `type` is `MOVE_NORMAL` (0), `MOVE_NOMONSTERS` (1) or `MOVE_MISSILE`
(2); `passedict` is an entity the move ignores, or none.

### Behaviour

- **WORLD-7.1** The trace starts as the move clipped to the world, edict 0 (WORLD-4). The box
  used against monsters is ±15 on every axis for `MOVE_MISSILE`, else `mins` to `maxs`. The
  bounds of the whole move are, on each axis, `start + mins2 - 1` to `end + maxs2 + 1` when
  `end > start`, else `end + mins2 - 1` to `start + maxs2 + 1`, with the monster box.
- **WORLD-7.2** `SV_ClipToLinks` from node 0 goes through each node's solids in order. It does this
  with an entity, in order:
  - It skips one whose `solid` is `SOLID_NOT` and the `passedict`.
  - It fails with `Sys_Error ("Trigger in clipping list")` at one whose `solid` is `SOLID_TRIGGER`.
  - It skips any but `SOLID_BSP` entities for `MOVE_NOMONSTERS`.
  - It skips one whose box does not overlap the move's bounds.
  - It skips one whose `size[0]` is 0 when the `passedict`'s is not ("points never interact").
- **WORLD-7.3** Before clipping to an entity, when the trace so far has `allsolid` set,
  `SV_ClipToLinks` returns at once. When there is a `passedict`, an entity whose `owner` is
  the `passedict`, and the `passedict`'s `owner`, are skipped. The entity is clipped with the
  monster box when its `flags` has `FL_MONSTER` (32), else with `mins` to `maxs`.
- **WORLD-7.4** The entity's trace replaces the trace so far when it has `allsolid` or
  `startsolid` set or a smaller `fraction`; it then names the entity, and keeps `startsolid`
  set when the trace so far had it. id's `else if (trace.startsolid)` after that test can
  never be reached.
- **WORLD-7.5** At a node that is not a leaf, `SV_ClipToLinks` goes on into child 0 when the
  move's `boxmaxs[axis] > dist` and into child 1 when `boxmins[axis] < dist`.
- **WORLD-7.6** `SV_TestEntityPosition (ent)` is the world when `SV_Move (origin, mins, maxs,
  origin, MOVE_NORMAL, ent)` starts in solid, else none.

## WORLD-8 The world builtins on the engine

**Source:** `WinQuake/pr_cmds.c`, `PF_setorigin`, `SetMinMaxSize`, `PF_setsize`,
`PF_setmodel`, `PF_traceline`, `PF_droptofloor`, `PF_walkmove`, `PF_checkbottom`,
`PF_pointcontents`; `WinQuake/pr_edict.c`, `ED_Free`.

The builtins of BUILTIN-9, BUILTIN-14 and BUILTIN-15 do what those sections say; these
statements are what each asks of the world.

### Behaviour

- **WORLD-8.1** `setorigin` links the entity without touching triggers (WORLD-6). `setsize`
  and `setmodel` set `mins`, `maxs` and `size` through `SetMinMaxSize` and then link it the
  same way; `SetMinMaxSize` ignores its `rotate` argument ("FIXME: implement rotation
  properly again"), so the bounds are used as given.
- **WORLD-8.2** `setmodel` takes its bounds from the server's model for the entry:
  - a brush model's `mins` and `maxs` as BSP-15.4 loads them, for the map, its submodels `*n` and
    any other BSP precached;
  - an alias model's (MDL-1.7);
  - a sprite's (SPR-1.7);
  - zero for entry 0.

  A precached BSP other than the map is a brush model the world clips against (WORLD-1.2).
- **WORLD-8.3** `ED_Free` unlinks the entity before it frees it, so `remove`, `makestatic` and
  the spawning of EDICT-8 take a freed entity out of the area.
- **WORLD-8.4** `traceline (v1, v2, nomonsters, forent)` is `SV_Move` of a point with
  `(int)nomonsters` as the kind and `forent` as the `passedict`, and writes the trace to the
  `trace_*` globals, `trace_ent` the world when the trace names no entity.
- **WORLD-8.5** `droptofloor` moves `self`'s box from `origin` to 256 below (`MOVE_NORMAL`, ignoring
  `self`). When that hits nothing or is all in solid it returns 0. Else:
  - `origin` becomes the end;
  - `self` is linked without touching triggers;
  - `flags` gains `FL_ONGROUND`;
  - `groundentity` becomes the entity hit;
  - it returns 1.
- **WORLD-8.6** `walkmove (yaw, dist)` is MOVE-2 with `relink` set, of the step of MOVE-3.1, for
  `self` when its `flags` has one of `FL_ONGROUND`, `FL_FLY` and `FL_SWIM`; it saves `self`
  before the step and restores it after, since a touch may change it. `checkbottom (e)` is
  MOVE-1 and `pointcontents (v)` is WORLD-2.2.
- **WORLD-8.7** `checkclient ()` is BUILTIN-14.3 on the map (`PF_checkclient`, `PF_newcheckclient`).
  The stored PVS is `Mod_LeafPVS` of the leaf at the chosen client's `origin + view_ofs` (BSP-21.1,
  BSP-6.2; leaf 0's is every leaf). `self`'s eye leaf `leaf` is in it when bit `(leaf - 1) & 7` of
  byte `(leaf - 1) >> 3` is set. Leaf 0 never is. The choice cycles from after the last over client
  edicts 1 to `maxclients`, skipping one that is free, has `health` 0 or less or has `FL_NOTARGET`,
  and stops at the last choice itself when none other qualifies.
- **WORLD-8.8** `aim (ent, speed)` (`PF_aim`) starts 20 above `ent`'s `origin`. A line along
  `v_forward` 2048 long (`SV_Move` of a point, `MOVE_NORMAL`, passing `ent`) that hits an edict
  whose `takedamage` is `DAMAGE_AIM` (2), not of `ent`'s team when `teamplay` is set and `ent`'s
  `team` is above 0, returns `v_forward`. Otherwise every edict from 1 below `num_edicts` with
  `takedamage` 2, not `ent`, and not a teammate as before, is tried:
  - Its centre is `origin + 0.5 * (mins + maxs)` (in double, PHYS-9.7). The direction to it is
    normalized and its dot product with `v_forward` taken.
  - One below the best so far (from `sv_aim`, 0.93) is skipped.
  - One a line to the centre hits becomes the best.

  With a best, the result is `v_forward` scaled by the dot product of (its origin less `ent`'s) with
  `v_forward`, its z replaced by that difference's z, normalized; without one, `v_forward`.


## WORLD-9 Debugging

**Source:** this project; id's engine has no debugger. VM-20 is the stop it is built on.

### Behaviour

- **WORLD-9.1** **Withdrawn** 2026-11-14: it ran the map's spawn functions without a debugger,
  so a breakpoint in one never stopped when a level loaded, where a modder setting it expects it
  to (P6-42); replaced by WORLD-9.6 and WORLD-9.7.
- **WORLD-9.2** A world is cloned before a frame a debugger may stop. A stop is gone on from by
  replaying the frame from that clone with a rule that skips the statements the stop's count covers.
  The world is deterministic (MOVE-6, DIFF-16), so the replay runs the same statements to the same
  state. The debugger stops where the rule next says. Replaying with no stop left runs the frame to
  its end, as the frame would have.
- **WORLD-9.3** The rules, each after the skipped statements:
  - at a breakpoint;
  - one statement (`statement`);
  - the next statement on another line or at another depth (`in`, which enters a call the line
    makes);
  - the next statement on another line at the same depth or any statement shallower (`over`, which
    runs the line's calls);
  - any statement shallower (`out`).

  `over` and `out` stop only in the run the engine started that they stepped from: past its end the
  engine runs functions that are not its callers. `in`, `over` and `out` stop at a breakpoint on the
  way. Without a `.lno` each statement is a line of its own. A step from between two frames stops at
  the next frame's first statement.
- **WORLD-9.4** A statement's location is its function's name and, with a `.lno` (LNO-1), its
  function's file (`s_file`) and the statement's line (BRIDGE-3.4). A breakpoint at a file and line
  is the first statement, by index, whose line is that line in a function whose file matches. A
  function's file matches when it is the file, when it ends with `/` and the file's name, or when
  its name ends with `/` and the file. A line no statement is on resolves to nothing (BRIDGE-4.5).
- **WORLD-9.5** A watch expression (BRIDGE-4.9, `evaluate`) is, after its surrounding spaces, a
  number, a vector `'x y z'`, a string `"..."`, or a name followed by any number of `.field`s.
  The name is a local of the frame's function (a definition within its locals, `parm_start` to
  `parm_start + locals`) before a global; each field is read from the entity the part before it
  gives, by the field's definition. Its value is a typed value (BRIDGE-5.1). A name nothing has,
  a field read from what is not an entity, or other text has no value. The frame's function's
  locals are read where they live, in the globals, so an outer frame of a recursive function
  reads the innermost one's.
- **WORLD-9.6** A world may run with a debugger. It is the VM's observer for every run a frame
  starts (thinks, touches, the client's functions, physics callbacks) and for each spawn function
  the level's load runs (EDICT-8.6). An entity spawned during play, by `entity/spawn` or a live
  edit, runs without it. The debugger counts from 0 the statements a frame, or the load's spawning,
  asks about. It stops the run before a statement its rule names. It records the count, the
  function, the statement, the call depth and the breakpoint if one. The frame, or the spawning,
  then fails with VM-20.1's `interrupted`. With no breakpoint and its rule to stop at breakpoints,
  or set to finish, it stops nothing and the world runs as without it.
- **WORLD-9.7** A level's load is its preparation, the world's fields and the globals (EDICT-4.1,
  EDICT-11.4), then the spawning of the map's entities (EDICT-8). A level started by `map`,
  `restart` or `changelevel` has the breakpoints before its spawning. A spawning that does not stop
  takes the debugger off, and the level settles and lets the player in as with no debugger. A stop
  holds the load. The host keeps the prepared world as the clone the stop is gone on from, as
  WORLD-9.2 keeps a frame's. It runs no frame. It replays the spawning from the clone with a rule
  that skips the statements the stop's count covers. Once a replayed spawning ends, the host loads
  the level again with no debugger, so the level that plays is the one a load with no breakpoint
  makes.
- **WORLD-9.8** The files that a program writes are on the disk, where no clone of the world has them
  (BUILTIN-18.52, FTEBI-11). So the host puts each file that a stopped frame, or a stopped spawning,
  changed back as it was before it replays the run. It does so again once a held load's spawning has
  ended, because the level loads again. What a frame has written stays once the frame has ended.

## WORLD-10 Reloading the progs

**Source:** this project's design (P3-03, [#91](https://github.com/quakecstudio/editor/issues/91)):
id's engine loads a progs only with a new map (`PR_LoadProgs` from `SV_SpawnServer`); the
preview host loads one over the running map, keeping its state as a savegame keeps it, by name
(`ED_WriteGlobals`, `ED_Write` and their parsers, `WinQuake/pr_edict.c`).

### Behaviour

- **WORLD-10.1** A reload makes a new machine for the new progs, whose globals start at the new
  progs' values. Its edicts are the running ones: `num_edicts`, each edict's free flag and
  `freetime` are kept. Every field slot of the new progs' layout starts at 0. The time, the
  settings, the engine strings and the collision links are the world's and stay. The builtin table
  is the one the new progs was patched with (RRE-4.2). The debugger and the profile counts, which
  number the old progs' statements and functions, are dropped.
- **WORLD-10.2** A named global keeps its running value, translated (WORLD-10.4), when the old progs
  and the new one name it once each, both with one type, and it is not a function's local. The
  exception is a value that is still its initial value in the old progs. It then has its initial
  value in the new one. So a constant, a function's or a field's own definition and an initialised
  global follow the edited code. What the game changed is kept, a function or field stored in a
  global variable included. One only the old progs has is reported removed, and one only the new
  progs has added. A function's or field's own definition is reported as that function or field. One
  of another type is reported with both types and has its new initial value. A name given to more
  than one global in either progs, as a compiler names its immediates, pairs nothing, and a name
  ending in `_x`, `_y` or `_z` is a vector's component only when that vector is defined.
- **WORLD-10.3** A field both progs name with one type is carried for every edict in use below
  `num_edicts`, each value translated. Any other field is reported:
  - One of another type is reported with both types and is 0.
  - One only the new progs has is reported added and is 0.
  - One only the old progs has is reported removed.
- **WORLD-10.4** A value is translated by its type:
  - An entity names the same edict in the new layout, whose edict size may differ.
  - A string of the old progs' table is the string of the new table with its text, else an engine
    string of it.
  - An engine string is itself.
  - A field and a function are those of their name. A name the new progs lacks is a lost reference.
    It is reported with where the value was (`edict 2 .think`, `global nextfn`), and the value is 0.
  - Any other value is its bits.

  The functions only one progs names are reported removed or added.
- **WORLD-10.5** The report counts the values carried and lists each change as its kind
  (`global`, `field` or `function`), its name and the reason: `removed`, `added`, `type changed
  from T to U`, or `removed, and PLACE named it: now 0`.
- **WORLD-10.6** With FTE's opcodes (FTEVM-1.1) a value of a pointer's type is translated too,
  instead of keeping its bits as WORLD-10.4 has it. The pointer then names the same thing in the
  new progs' memory:
  - A pointer into a named global, or into an edict's named field, is one to the global or field of
    that name, as far from its start.
  - A pointer to the start of a string of the old progs' table is one to the string of the new
    table with its text.
  - A pointer to what the new progs lacks is a lost reference, and so is one to a function's local
    or to a global with no name of its own. It is reported with where the value was, as in
    WORLD-10.4, and the value is 0.
  - A pointer into memory that the program allocated (FTEVM-25) keeps its bits. The blocks stay where
    they are, with what is in them.
    A string whose value is an address in one keeps it too.
  - A null pointer and a pointer to an engine string or temporary string keep their bits.
- **WORLD-10.7** What the engine calls by name, such as FTE's `EndFrame` (FTEBI-21.68), is looked for
  again in the new progs.
- **WORLD-10.8** A game whose program has added others (FTEVM-24) cannot be reloaded, because its
  values name things in all of them. The reload is refused, the game goes on, and the message names
  the files of the added programs.

## Constants

| Name | Value | Source |
| --- | --- | --- |
| `WORLD_DIST_EPSILON` | 0.03125 | `WinQuake/world.c`, `#define DIST_EPSILON (0.03125)` |
| `WORLD_AREA_DEPTH` | 4 | `WinQuake/world.c`, `#define AREA_DEPTH 4` |
| `WORLD_AREA_NODES` | 32 | `WinQuake/world.c`, `#define AREA_NODES 32` |
| `WORLD_MAX_ENT_LEAFS` | 16 | `WinQuake/progs.h`, `#define MAX_ENT_LEAFS 16` |
| `WORLD_ITEM_REACH` | 15 | `WinQuake/world.c`, `absmin[0] -= 15` in `SV_LinkEdict` |
| `WORLD_MISSILE_BOX` | 15 | `WinQuake/world.c`, `clip.mins2[i] = -15` in `SV_Move` |
| `WORLD_HULL1_MINS`, `WORLD_HULL1_MAXS` | (-16, -16, -24), (16, 16, 32) | `WinQuake/model.c`, `Mod_LoadClipnodes` |
| `WORLD_HULL2_MINS`, `WORLD_HULL2_MAXS` | (-32, -32, -24), (32, 32, 64) | `WinQuake/model.c`, `Mod_LoadClipnodes` |
| `WORLD_CONTENTS_EMPTY`, `_SOLID`, `_WATER` | -1, -2, -3 | `WinQuake/bspfile.h` |
| `WORLD_CONTENTS_CURRENT_0`, `_CURRENT_DOWN` | -9, -14 | `WinQuake/bspfile.h` |
| `WORLD_FL_MONSTER`, `WORLD_FL_ITEM` | 32, 256 | `WinQuake/server.h` |
| `WORLD_MOVE_NORMAL`, `_NOMONSTERS`, `_MISSILE` | 0, 1, 2 | `WinQuake/world.h` |
| `WORLD_DROP_DEPTH` | 256 | `WinQuake/pr_cmds.c`, `end[2] -= 256` in `PF_droptofloor` |
