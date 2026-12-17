# Visibility (vis)

Prefix: `VIS` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what id's `vis` does: reading the portal file `qbsp` writes (QBSP-12), finding which
leaves each leaf may see, compressing each leaf's row into the BSP's visibility lump (BSP-6),
and setting each leaf's ambient sound levels. It is the contract for our `qs-map-vis` (P6-05) and
the vis half of the map compiler differential (P6-07). The engine's side, decompressing a row,
is BSP-6.

`vis` is in `qutils/` of id-Software/Quake-Tools, which is not a portable upstream until the
license review rules on it ([`../porting.md`](../porting.md#upstreams), P4-22). It may be read
and run as an oracle (`cargo xtask oracles maps`), so its behaviour is described from it and no
code is ported:

| Short name | Repository and commit | Files read |
| --- | --- | --- |
| vis | [id-Software/Quake-Tools](https://github.com/id-Software/Quake-Tools)@`c0d1b91c74eb654365ac7755bc837e497caaca73` | `qutils/VIS/VIS.C`, `VIS.H`, `FLOW.C`, `SOUNDPVS.C`; `qutils/COMMON/BSPFILE.H` |
| ericw-tools | [ericwa/ericw-tools](https://github.com/ericwa/ericw-tools)@`36eec1da2a194467e6baac2f444c2dd04b57d266` | `common/prtfile.cc`, `vis/vis.cc` (VIS-7 only) |

VIS-7 is ericw-tools' portal file numbered by cluster of leaves, which its qbsp and ours write
for a map with detail (QBSP-15.52); it is ported from ericw-tools (ADR-0025).

`vis` is built without `DOUBLEVEC_T`, as `qbsp` is (QBSP), so `vec_t` is `float`.

## VIS-1 The run and its modes

**Source:** vis `VIS.C`, `main`, `CalcVis`, `CalcPortalVis`.

### Behaviour

- **VIS-1.1** `vis [-threads n] [-level 0-4] [-fast] [-v] file` reads `file` with its extension
  replaced by `.bsp`, and the portal file with it replaced by `.prt`; any other option starting
  with `-` stops the run with `Unknown option "<option>"`. It writes the visibility lump, the
  leaves' `visofs` and their ambient levels back into the BSP.
- **VIS-1.2** A portal file that cannot be opened prints `LoadPortals: couldn't read <name>` and
  `No vising performed.` and exits with status 1, leaving the BSP unchanged.
- **VIS-1.3** The fast mode, `-fast`, takes each portal's visible leaves to be the leaves it
  might see (VIS-3), with no portal flow. The full mode, the default, runs the portal flow
  (VIS-4) at test level `-level`, 2 when not given.
- **VIS-1.4** Our `qs-map-vis` offers the same two modes: fast is VIS-1.3's fast mode, full its
  full mode at level 2. Levels 0, 1, 3 and 4 are options of the full mode.

## VIS-2 Reading the portal file

**Source:** vis `VIS.C`, `LoadPortals`, `PlaneFromWinding`.

### Behaviour

- **VIS-2.1** **Withdrawn** 2026-11-14: `qs-map-vis` reads ericw-tools' `PRT2` too, which this
  statement refused (ADR-0025); replaced by VIS-2.8.
- **VIS-2.2** Each portal is its point count, two leaf numbers and its points, each read as a
  `double` and stored as a `float`. A point count over `MAX_POINTS_ON_WINDING`, or a leaf number
  greater than the number of leaves (as unsigned, so a negative number too), stops the run.
- **VIS-2.3** Each portal of the file becomes two one-way portals: one in the first leaf,
  looking into the second, on the plane of its winding negated; one in the second leaf, looking
  into the first, on the winding's plane. Their plane is the winding's as QBSP-12.3 computes it
  (`cross(p0 - p1, p2 - p1)`, normalised, through `p0`).
- **VIS-2.4** A leaf given more than `MAX_PORTALS_ON_LEAF` portals stops the run with
  `Leaf with too many portals`.
- **VIS-2.5** Each leaf's row of visible leaves is `bitbytes` bytes in memory, the leaf count
  rounded up to a multiple of 64 and divided by 8; the row written to the BSP is
  `(leafs + 7) >> 3` bytes before compression (BSP-6.2).
- **VIS-2.6** A leaf number equal to the number of leaves passes VIS-2.2's check but names a leaf
  past the end of vis's array. That is undefined in C. This spec fixes the answer: it stops the run
  as a greater one does. Both one-way portals share the file portal's winding, its points in the
  file's order.
- **VIS-2.7** `ON_EPSILON` (`VIS.H`) and `EQUAL_EPSILON` (`COMMON/MATHLIB.H`) are `double`
  constants, so every `float` distance or difference compared with them is widened first: a
  distance of exactly `0.1f`, which is a little over 0.1, is beyond `ON_EPSILON`. The sums of
  squares in `VectorNormalize` and the `1/sqrt(length)` of `ClipToSeperators` are worked in
  `double` too, and stored as `float`.
- **VIS-2.8** The file starts with the text `PRT1`, the number of vis leaves and the number of
  portals (QBSP-12.2), or with `PRT2`, read as VIS-7.1. Another first word stops the run with
  `LoadPortals: not a portal file` once the two numbers after it are read, and a header not read
  stops it with `LoadPortals: failed to read header`.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `VIS_ON_EPSILON` | 0.1 | `VIS.H`, `ON_EPSILON` |
| `VIS_MAX_POINTS_ON_WINDING` | 64 | `VIS.H`, `MAX_POINTS_ON_WINDING` |
| `VIS_MAX_PORTALS_ON_LEAF` | 128 | `VIS.H`, `MAX_PORTALS_ON_LEAF` |

## VIS-3 What a portal might see

**Source:** vis `FLOW.C`, `BasePortalVis`, `SimpleFlood`.

A first-order bound: the leaves a flood through portals that face each other can reach.

### Behaviour

- **VIS-3.1** For a portal `p`, another portal `t` is a candidate when some point of `t`'s
  winding is more than `ON_EPSILON` in front of `p`'s plane, and some point of `p`'s winding is
  more than `ON_EPSILON` behind `t`'s plane.
- **VIS-3.2** `p` might see the leaf it looks into, and every leaf a flood from it reaches
  through candidate portals only, each leaf entered once. The count of such leaves orders the
  portal flow (VIS-4.1).

## VIS-4 The portal flow

**Source:** vis `VIS.C`, `GetNextPortal`, `LeafThread`; `FLOW.C`, `PortalFlow`,
`RecursiveLeafFlow`, `ClipToSeperators`, `CheckStack`.

### Behaviour

- **VIS-4.1** Portals are flowed one at a time. The next is always the one not yet flowed that might
  see the fewest leaves (VIS-3.2), the earlier of equal ones. A portal already flowed passes on its
  exact result, and a later one its might-see set.
- **VIS-4.2** A flow from portal `p` walks leaves depth first from the leaf `p` looks into. Each
  leaf reached is marked visible to `p`. From a leaf, each of its portals is followed only when both
  hold:
  - The leaf it looks into is in every might-see set on the path so far.
  - The path's might-see set, narrowed by this portal's (its exact set when it has been flowed),
    still holds a leaf not yet marked.
- **VIS-4.3** A portal whose plane is the reverse of the previous portal's (normals compared with
  `EQUAL_EPSILON`) is not followed. The portal's winding is clipped to the front of `p`'s plane. For
  the first step past `p` that is all. From the second step on, the winding is also clipped to the
  front of the previous portal's plane, and the source (the windings of `p` so far) is clipped to
  the back of this portal's plane. A winding clipped away ends that path.
- **VIS-4.4** Each test level adds a clip to those below it:
  - 1 and up: the target is clipped by the separating planes from the source to the pass (the
    previous portal).
  - 2 and up: the target is also clipped by those from the pass to the source, flipped.
  - 3 and up: the source is clipped by the planes from the target to the pass.
  - 4: the source is also clipped by those from the pass to the target, flipped.

  A separating plane goes through an edge of the first winding and a point of the second. It has
  every other point of the first on one side (more than `ON_EPSILON`). It has every other point of
  the second on the other side or on it, with at least one off it. A plane whose normal's squared
  length is below `ON_EPSILON` is skipped.
- **VIS-4.5** A leaf already on the path stops the run with `CheckStack: leaf recursion`.
- **VIS-4.6** A leaf sees every leaf one of its portals sees, and itself. A leaf whose portals
  see it already stops the run with `Leaf portals saw into leaf`.
- **VIS-4.7** vis flows portals on one thread unless built for the Alpha's threads, so each portal
  sees every earlier one as flowed. Our `qs-map-vis` gives that single-thread result on as many
  threads as the machine has. It flows the portals of a batch of 32, in VIS-4.1's order, at once,
  each seeing the others of its batch as not yet flowed. Then it looks at them in order. One thread
  would have flowed some portals of the batch before others. A portal whose flow read the might-see
  set of such an earlier one is flowed again with that portal's exact set. A flow that read none of
  them is the one a single thread makes.
- **VIS-4.8** vis counts its flow in `FLOW.C`, `RecursiveLeafFlow`, and prints the counts at its
  end (`c_chains`) and with `-v` (the others). `c_chains` counts each walk into a leaf, before
  the recursion check. Of the portals past the might-see check, `c_vistest` counts those tested
  against a flowed portal's set and `c_mighttest` those tested against a might-see set.
  `c_portalcheck` counts those past the coplanar check, `c_portaltest` those whose source
  survives the clip to the back plane (none on the walk's first step), and `c_portalpass` those
  past every separating clip. The fast mode flows nothing and counts nothing. Our `qs-map-vis`
  sums the counts of the flow it keeps for each portal, so they are the single-thread ones.

## VIS-5 The visibility lump

**Source:** vis `VIS.C`, `LeafFlow`, `CompressRow`.

### Behaviour

- **VIS-5.1** Each vis leaf's row is compressed as BSP-6.3 reads it: a non-zero byte is copied;
  a zero byte is written followed by the count of zero bytes in its run, at most 255, a longer
  run starting a new run.
- **VIS-5.2** Rows are written in leaf order, one after the other with no sharing, and vis leaf
  `n`'s `visofs` is its row's offset; the BSP's leaf is `n + 1`, leaf 0 being the shared solid
  leaf (QBSP-13.1). A lump past `MAX_MAP_VISIBILITY` stops the run with
  `Vismap expansion overflow`.
- **VIS-5.4** **Withdrawn** 2026-11-13: the padding after the visibility lump is the input's
  bytes, not zeros; replaced by VIS-5.5 and VIS-5.6.
- **VIS-5.5** vis writes its rows into `dvisdata` from its start, where `LoadBSPFile` put the
  input's visibility lump, and `AddLump` writes `(len+3)&~3` bytes of it. So the padding after
  the new lump is the bytes the input's lump held at those offsets, and zero past its end;
  every other lump's padding is zero.
- **VIS-5.6** vis writes the file as `COMMON/BSPFILE.C`, `WriteBSPFile`, does: the header, then the
  lumps. Their order is planes, leafs, vertexes, nodes, texinfo, faces, clipnodes, marksurfaces,
  surfedges, edges, models, lighting, visibility, entities and textures. Each is padded to a
  multiple of four bytes (`(len+3)&~3`) as VIS-5.5 states, and its directory entry gives its
  unpadded length. Every lump but the leaves and the visibility is the one read.
- **VIS-5.3** The average printed, `average leafs visible`, counts a leaf's visible leaves with
  bit `i & 3` of byte `i >> 3` instead of bit `i & 7`, so it is not the true average; nothing
  else reads the count.

### Test vectors

| Row bytes | Compressed | Statements |
| --- | --- | --- |
| `ff 00 00 01` | `ff 00 02 01` | VIS-5.1 |
| `00` | `00 01` | VIS-5.1 |
| 300 bytes of `00` | `00 ff 00 2d` | VIS-5.1 |

## VIS-6 Ambient sounds

**Source:** vis `SOUNDPVS.C`, `CalcAmbientSounds`, `SurfaceBBox`; `COMMON/BSPFILE.H`,
`AMBIENT_WATER`, `AMBIENT_SKY`, `AMBIENT_SLIME`, `AMBIENT_LAVA`.

Each leaf's four `ambient_level` bytes (BSP-12) are the engine's automatic water, sky, slime and
lava sounds.

### Behaviour

- **VIS-6.1** A face marked by a leaf that a leaf sees is an emitter by its texture name, compared
  ignoring case over the bytes given: `*water` (6 bytes) water, `sky` (3) sky, `*slime` (6) water,
  `*lava` with its NUL (6 bytes, so only the name `*lava` itself) lava, `*04water` (8) water. Any
  other face is not.
- **VIS-6.2** The distance `vis` computes from a face to the leaf is replaced by 0.25 before it
  is used (`maxd = 0.25;`), so each kind has distance 0.25 when the leaf sees any emitter of it,
  and 1020 otherwise.
- **VIS-6.3** A kind at distance below 100 has level 255. Any other has level
  `(1 - dists[2] * 0.002) * 255`, clamped at 0, where `dists[2]` is the slime distance whatever
  the kind; slime faces count as water (VIS-6.1), so `dists[2]` is always 1020 and the level 0.
  So each of water, sky and lava is 255 when the leaf sees one, else 0, and slime is always 0.
- **VIS-6.4** A face whose texture's slot is a missing texture (offset -1, BSP-4.2) is read from
  before the textures lump, which is undefined in C; this spec fixes the answer: such a face is
  not an emitter.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `VIS_AMBIENT_FAR` | 1020 | `SOUNDPVS.C`, the initial distance |
| `VIS_AMBIENT_NEAR` | 100 | `SOUNDPVS.C`, `dists[j] < 100` |

## VIS-7 Clusters of leaves

**Source:** ericw-tools `common/prtfile.cc`, `LoadPrtFile`; `vis/vis.cc`, `LoadPortals`,
`ClusterFlow`, `CalcVis`, `GetNextPortal`, `PortalCompleted`, `UpdateMightsee`; `vis/flow.cc`,
`RecursiveLeafFlow`, `VisTests`, `TargetChecks`, `IterativeTargetChecks`, `ClipToSeparators`;
`include/vis/vis.hh`, `targetratio`.

A map with detail has its leaves grouped into clusters: the leaves below a detail separator are
one cluster, and each other leaf is one of its own (QBSP-15.52). Vis flows the clusters, which
are far fewer, and each leaf sees what its cluster sees.

### Behaviour

- **VIS-7.1** A `PRT2` file's header is `PRT2`, the BSP's vis leaves, the clusters and the
  portals. Its portals are read as VIS-2.2 and VIS-2.3, numbered by cluster, and VIS-3 and VIS-4
  run over the clusters as over leaves. VIS-2.4's limit does not apply: ericw-tools keeps a
  cluster's portals in a vector.
- **VIS-7.2** The portals are followed by the cluster map: for each cluster in turn, the numbers
  of its leaves and then a negative number. A leaf number at or past the vis leaves stops the run
  with `Invalid leaf number in cluster map (<leaf> >= <leaves>)`, and a file that ends before
  every cluster's list does with `Couldn't read cluster map (<cluster> / <clusters>)`. A leaf no
  cluster lists is in cluster 0; a file of vis leaves and no cluster, which has no cluster 0, is
  refused as one that ends before cluster 0's list (ericw-tools does not check it).
- **VIS-7.3** Each cluster's row is VIS-4.6's, except that a cluster whose portals see it is
  only warned of (`Leaf portals saw into cluster`). A vis leaf sees each vis leaf whose cluster
  its cluster's row holds; the leaves of a cluster share the cluster's compressed row and its
  `visofs`, and each leaf's ambient levels (VIS-6) are found from that row.
- **VIS-7.4** **Withdrawn** 2026-11-17: a `PRT2` file is no longer flowed in batches; replaced
  by VIS-7.7.
- **VIS-7.5** A `PRT2` file's flow makes ericw-tools' target checks (`vis/flow.cc`,
  `RecursiveLeafFlow`, `IterativeTargetChecks`, `TargetChecks`), which `-targetchecks` sets and
  which are on unless it is 0: `setting_scalar targetratio{this, "targetchecks", 0.5, 0.0, 9999.0,
  ...}`. Each step of a flow's path but the base portal's is expected to take as many target checks
  as the leaves its might-see set holds, added to those the step before it expects. On walking into
  a leaf, the checks are made when both hold:
  - The step expects any.
  - The portals the flow has checked so far (`c_portalcheck`) are at least twice the target checks
    made so far and those the step expects.

  They are made for each step of the path that has not had them, the base portal's first. A step's
  checks go over every portal of the file. One is clipped as a flow through it would clip it
  (VIS-4.3, VIS-7.6) when all of these hold:
  - It looks into a leaf the step might see.
  - The step checked before it in this pass could see it (every portal, when none was).
  - Its plane is not the reverse of the step's.

  A portal that is not clipped away is one the step can see, and so is each later portal into the
  same leaf that the step before could see. Its leaf stays in the step's might-see set, which loses
  every other leaf. The base portal's step has no pass and keeps its set. Each step's set then
  narrows the next step's, and the step expects no more.
- **VIS-7.6** A `PRT2` file's flow finds its separating planes as ericw-tools' `ClipToSeparators`
  does (`vis/flow.cc`), not as VIS-4.4. For each edge of the source, it takes the first point of the
  pass that meets both conditions:
  - The point is more than `ON_EPSILON` off the source's plane.
  - The plane through the edge and the point has no point of the pass behind it and one in front.

  The side of the source's plane the point is on says which side of the separating plane the source
  is on. For the first two tests the planes are those of the step's source before this portal cuts
  it (`/* Using prevstack source for separator cache correctness */`), found once for all the
  portals of a leaf. ericw-tools reverses the winding of a portal looking back, so a winding goes
  round its plane one way; ours share their points (VIS-2.2), and which way a winding goes round its
  plane is found from the points.
- **VIS-7.7** ericw-tools' vis gives its threads the next portal as each comes free
  (`GetNextPortal`) and a flow sees whatever has finished, so its result depends on their
  timing: two runs on LibreQuake's `lq-e1m1` wrote 132321 and 132325 bytes of visibility. Ours
  is the same on any number of threads. Each thread takes the next portal in VIS-4.1's order as
  it comes free; its flow sees as flowed the portals 64 places and more before it in the order,
  and waits for them. A flow that walks into 8192 leaves is a long one: the flows after it do
  not wait for it, and see it as flowed only from 1024 places after it. A flow that fails is
  made again once every portal before it is flowed, seeing them all.
- **VIS-7.8** When a portal's flow ends, ericw-tools narrows the might-see sets of portals not yet
  flowed (`vis/vis.cc`, `PortalCompleted`, `UpdateMightsee`). It looks at the leaf the portal looks
  into. Another leaf cannot see that leaf when both hold (`Visibility is symetrical, so the reverse
  must also be true`):
  - A flowed portal of that leaf might have seen the other leaf and did not.
  - No other portal of that leaf sees it, or might see it when not flowed.

  That leaf is then taken out of the might-see set of each portal leaving the other leaf that has
  not started. Ours notes the same leaves at the end of each `PRT2` flow. A portal counts as flowed
  as that flow saw it, and a might-see set is VIS-3's. A flow takes the leaves out of its own
  portal's might-see set when it sees the flow that noted them as flowed (VIS-7.7). So the result
  does not depend on timing. The might-see set a flow reads of a portal not yet flowed is VIS-3's.
- **VIS-7.9** ericw-tools' vis flows a `PRT1` file as it flows a `PRT2` one. `qs-map-vis` flows
  a `PRT1` file as id's vis does (VIS-4), with no target check, unless it is asked for
  ericw-tools' flow, as the extended dialect's compile asks; VIS-7.5 to VIS-7.8 then hold for
  it too. A `PRT2` file's flow is always ericw-tools'.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIS_STEPS_PER_TARGET_CHECK` | 2 | `vis/vis.hh`, `targetratio`, 0.5 target checks to a regular check |
| `VIS_FLOW_WINDOW` | 64 | ours (VIS-7.7) |
| `VIS_LONG_FLOW_CHAINS` | 8192 | ours (VIS-7.7) |
| `VIS_LONG_FLOW_WINDOW` | 1024 | ours (VIS-7.7) |
