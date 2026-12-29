# BSP29, BSP2 and .lit

Prefix: `BSP` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the compiled map: the `.bsp` file of version 29 as id's engine loads it, the two
BSP2 variants later engines added, and the `.lit` file that gives a map coloured light.
BSP29 is described from `WinQuake/bspfile.h` and `WinQuake/model.c` in
[id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`, with the server's use of the result from
`WinQuake/sv_main.c` and `WinQuake/world.c`. GLQuake's loader in `WinQuake/gl_model.c` makes
the same checks with the same messages, except that it accepts larger face extents
(BSP-9.17) and flags the faces of leaves that are not empty (BSP-12.6). Implemented by `crates/qs-bsp`
([#143](https://github.com/quakecstudio/editor/issues/143), P5-02), whose tests cite
every statement.

The editor's default loader follows the engines modders play on, the FitzQuake lineage, with
QS's loader as the reference ([ADR-0012](../adr/0012-bsp-loader-default.md)); BSP-20 lists
every way it differs from GLQuake's, and WinQuake's and GLQuake's rules stay selectable as
compatibility modes.

id never defined BSP2 or `.lit`. They and the FitzQuake lineage's rules are described from the
programs that read and write them, cited for description only; neither is a registered
upstream for porting ([`../porting.md`](../porting.md#upstreams)) and no code is ported from
them:

| Short name | Repository and commit | Files read |
| --- | --- | --- |
| QS | [sezero/quakespasm](https://github.com/sezero/quakespasm)@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` (QuakeSpasm, GPL-2.0-or-later) | `Quake/bspfile.h`; `Quake/quakedef.h`; `Quake/gl_model.h`; `Quake/gl_model.c`, `Mod_Init`, `Mod_LoadBrushModel`, `Mod_DecompressVis`, `Mod_LoadLighting`, `CalcSurfaceExtents`, `Mod_SetParent`, `Mod_MakeHull0` and the `Mod_Load*` and `Mod_ProcessLeafs_*` lump readers; `Quake/common.c`, `q_strncasecmp` |
| ericw-tools | [ericwa/ericw-tools](https://github.com/ericwa/ericw-tools)@`36eec1da2a194467e6baac2f444c2dd04b57d266` (GPL-2.0-or-later) | `include/common/bspfile_q1.hh`; `common/bspfile.cc`, `bspver_bsp2`, `bspver_bsp2rmq`; `include/common/litfile.hh`, `common/litfile.cc` (the writer) |

All integers are two's-complement little-endian values read through `LittleLong` (32-bit) or
`LittleShort` (16-bit), and all floats are 32-bit IEEE 754 little-endian values read through
`LittleFloat`. An offset is a byte offset from the start of the file unless a statement says
otherwise.

## BSP-1 Header and lumps

**Source:** `WinQuake/bspfile.h`, `dheader_t`, `lump_t`, `BSPVERSION`, `LUMP_*`,
`HEADER_LUMPS`; `WinQuake/model.c`, `Mod_LoadModel`, `Mod_LoadBrushModel`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

A BSP is a header, a directory of 15 lumps, and the lumps. `Mod_LoadModel` picks the loader
from the first four bytes (SPR-1): a file that is neither `IDPO` nor `IDSP` goes to
`Mod_LoadBrushModel`, which checks the version and then loads each lump into the model.

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 4 | `int` | `version` |
| 4 + 8 * n | 4 | `int` | `lumps[n].fileofs` |
| 8 + 8 * n | 4 | `int` | `lumps[n].filelen` |

| n | Lump | Element | Size | Section |
| --- | --- | --- | --- | --- |
| 0 | `LUMP_ENTITIES` | text | 1 | BSP-2 |
| 1 | `LUMP_PLANES` | `dplane_t` | 20 | BSP-3 |
| 2 | `LUMP_TEXTURES` | `dmiptexlump_t` | variable | BSP-4 |
| 3 | `LUMP_VERTEXES` | `dvertex_t` | 12 | BSP-5 |
| 4 | `LUMP_VISIBILITY` | bytes | 1 | BSP-6 |
| 5 | `LUMP_NODES` | `dnode_t` | 24 | BSP-7 |
| 6 | `LUMP_TEXINFO` | `texinfo_t` | 40 | BSP-8 |
| 7 | `LUMP_FACES` | `dface_t` | 20 | BSP-9 |
| 8 | `LUMP_LIGHTING` | bytes | 1 | BSP-10 |
| 9 | `LUMP_CLIPNODES` | `dclipnode_t` | 8 | BSP-11 |
| 10 | `LUMP_LEAFS` | `dleaf_t` | 28 | BSP-12 |
| 11 | `LUMP_MARKSURFACES` | `unsigned short` | 2 | BSP-13 |
| 12 | `LUMP_EDGES` | `dedge_t` | 4 | BSP-14 |
| 13 | `LUMP_SURFEDGES` | `int` | 4 | BSP-14 |
| 14 | `LUMP_MODELS` | `dmodel_t` | 64 | BSP-15 |

### Behaviour

- **BSP-1.1** A BSP starts with a 124-byte header: a signed 32-bit `version`, then 15
  directory entries of a signed 32-bit `fileofs` and a signed 32-bit `filelen`, in the order
  of the lump table above.
- **BSP-1.2** `version` must be 29; any other value fails with the error
  `Mod_LoadBrushModel: <name> has wrong version number (<version> should be 29)` (fatal in
  id's engine). Because the loader is chosen by the magic of SPR-1.2 and MDL-1.2, any file
  that is not a sprite or an alias model is checked as a BSP.
- **BSP-1.3** Lump `n` is the `filelen` bytes at `fileofs`. Lumps may appear in the file in
  any order and need not be adjacent; the bytes between and after them are ignored.
- **BSP-1.4** Each lump of fixed-size elements must have a `filelen` that is a whole multiple of its
  element size. Otherwise loading fails with the error `MOD_LoadBmodel: funny lump size in <name>`
  (fatal in id's engine). Those lumps are the planes, vertexes, nodes, texinfo, faces, clipnodes,
  leafs, marksurfaces, edges, surfedges and models. The element count is `filelen` divided by the
  element size, and an empty lump has none. The entities, textures, visibility and lighting lumps
  have no such check.
- **BSP-1.5** id's loader reads the lumps in this order, so of two faults the one in the
  earlier lump is reported: vertexes, edges, surfedges, textures, lighting, planes, texinfo,
  faces, marksurfaces, visibility, leafs, nodes, clipnodes, entities, models.
- **BSP-1.6** A file shorter than the header, or a lump whose `fileofs` or `filelen` is
  negative or whose bytes run past the end of the file, fails to load. id's code reads the
  header and lumps from the loaded buffer without checking them, which is undefined; this
  spec fixes the answer as an error.
- **BSP-1.7** **Withdrawn** 2026-10-16: it made every visibility offset name a byte of the
  lump, but `qbsp` gives leaf 0 the offset 0 even when the visibility lump is empty, which
  id's loader never reads; replaced by BSP-1.8 and BSP-6.6.
- **BSP-1.8** An index stored in one lump that refers to another must name an element that exists.
  It is a plane, texinfo, edge, surfedge, face, node, leaf, clipnode or vertex number, or an offset
  into the visibility or lighting lump. One that does not fails to load, except for the visibility
  offsets of BSP-6.6. An index is checked where the loader uses it: an edge's vertices and a
  surfedge's edge when a face uses them, and a model's first node or clipnode for hulls 0 to 2,
  since hull 3 is not used (BSP-11.3). id's code checks only the cases BSP-8.3 and BSP-13.2 name and
  uses every other index unchecked, which is undefined; this spec fixes the answer as an error.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_VERSION` | 29 | `WinQuake/bspfile.h`, `BSPVERSION` |
| `BSP_HEADER_LUMPS` | 15 | `WinQuake/bspfile.h`, `HEADER_LUMPS` |
| `BSP_HEADER_SIZE` | 124 | `WinQuake/bspfile.h`, `sizeof(dheader_t)` |
| `LumpId::Entities` to `LumpId::Models` | 0 to 14 | `WinQuake/bspfile.h`, `LUMP_ENTITIES` to `LUMP_MODELS`, in the order of the table |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `base` loads (BSP-1.1, BSP-1.3); variant
`version-30` gives the version error and `funny-vertexes` the lump-size error (BSP-1.2,
BSP-1.4).

## BSP-2 Entities

**Source:** `WinQuake/model.c`, `Mod_LoadEntities`; `WinQuake/sv_main.c`, `SV_SpawnServer`;
`WinQuake/pr_edict.c`, `ED_LoadFromFile` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The entity lump is the map's entities as text, in the syntax of MAP-2 without brushes. The
server spawns them as EDICT-8 describes.

### Behaviour

- **BSP-2.1** The entities lump is text: a sequence of entities, each `{`, then `"key"
  "value"` pairs, then `}`, tokenised by `COM_Parse` and applied by EDICT-8.
- **BSP-2.2** The text ends at its first NUL byte or at the end of the lump, whichever comes
  first. id's engine copies exactly `filelen` bytes and parses until a NUL; id's `qbsp`
  writes a NUL after the text and counts it in `filelen` (`qutils/QBSP/MAP.C`,
  `WriteEntitiesToString`: `entdatasize = end - buf + 1`), so a lump without one is read
  past its end, which is undefined; this spec fixes the answer as the end of the lump.
- **BSP-2.3** An empty entities lump loads; the map then has no entities.
- **BSP-2.4** The first entity is the world (EDICT-4); a brush entity names its model with a
  `model` key of the form `*<n>` (BSP-15.3).

## BSP-3 Planes

**Source:** `WinQuake/bspfile.h`, `dplane_t`, `PLANE_*`; `WinQuake/model.c`,
`Mod_LoadPlanes` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 12 | `float[3]` | `normal` |
| 12 | 4 | `float` | `dist` |
| 16 | 4 | `int` | `type` |

### Behaviour

- **BSP-3.1** A plane is the 20-byte `dplane_t`: the set of points `p` with
  `dot(normal, p) = dist`. Its front is the side `normal` points to.
- **BSP-3.2** `type` is 0, 1 or 2 (`PLANE_X`, `PLANE_Y`, `PLANE_Z`) for a plane whose normal
  is along that axis, and 3, 4 or 5 (`PLANE_ANYX` to `PLANE_ANYZ`) for one whose normal is
  closest to that axis. The loader copies `type` without checking it or the normal, so any
  value loads.
- **BSP-3.3** On load each plane gets `signbits`: bit `j` is set when `normal[j] < 0`.
  `-0.0` is not less than 0, so it sets no bit.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_PLANE_SIZE` | 20 | `WinQuake/bspfile.h`, `sizeof(dplane_t)` |
| `BSP_PLANE_X`, `BSP_PLANE_Y`, `BSP_PLANE_Z` | 0, 1, 2 | `WinQuake/bspfile.h`, `PLANE_X`, `PLANE_Y`, `PLANE_Z` |
| `BSP_PLANE_ANYX`, `BSP_PLANE_ANYY`, `BSP_PLANE_ANYZ` | 3, 4, 5 | `WinQuake/bspfile.h`, `PLANE_ANYX`, `PLANE_ANYY`, `PLANE_ANYZ` |

## BSP-4 Textures

**Source:** `WinQuake/bspfile.h`, `dmiptexlump_t`, `miptex_t`, `MIPLEVELS`; `WinQuake/model.c`,
`Mod_LoadTextures` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The textures lump holds the map's textures, copied by `qbsp` from the WAD2 files the map
names (MAP-6.3). Each texture is the same `miptex_t` a WAD2 texture lump holds (WAD-4.3).

| Structure | Offset | Size | Type | Field |
| --- | --- | --- | --- | --- |
| `dmiptexlump_t` | 0 | 4 | `int` | `nummiptex` |
| `dmiptexlump_t` | 4 + 4 * i | 4 | `int` | `dataofs[i]`, from the start of the lump |
| `miptex_t` | 0 | 16 | `char[16]` | `name` |
| `miptex_t` | 16 | 4 | `unsigned` | `width` |
| `miptex_t` | 20 | 4 | `unsigned` | `height` |
| `miptex_t` | 24 | 16 | `unsigned[4]` | `offsets`, from the start of the `miptex_t` |

### Behaviour

- **BSP-4.1** An empty textures lump loads with no textures; every texinfo then uses the
  engine's checkerboard texture with flags 0 (BSP-8.4).
- **BSP-4.2** Otherwise the lump starts with a signed 32-bit `nummiptex` and `nummiptex`
  signed 32-bit offsets, each from the start of the lump. An offset of -1 is a missing
  texture: that slot is empty and a texinfo naming it uses the checkerboard (BSP-8.4).
- **BSP-4.3** At each other offset is a 40-byte `miptex_t`: a 16-byte name, a 32-bit
  `width` and `height`, and four 32-bit offsets from the start of the `miptex_t`. The name is
  the bytes before the first NUL, or all 16.
- **BSP-4.4** `width` and `height` must each be a multiple of 16; otherwise loading fails
  with the error `Texture <name> is not 16 aligned` (fatal in id's engine).
- **BSP-4.5** The engine copies `width * height / 64 * 85` bytes from right after the
  40-byte header, the four mip levels of `width * height`, a quarter, a sixteenth and a
  sixty-fourth of that, and finds each level at its `offsets[j]`. A texture whose levels do
  not lie in those bytes, or whose bytes run past the lump, fails to load: id's code copies
  them unchecked, which is undefined, and this spec fixes the answer as an error. `qbsp`
  writes the levels in order right after the header (offsets 40, `40 + w*h`, and so on).
- **BSP-4.6** A negative `nummiptex`, or one whose offset table runs past the lump, fails to
  load, as does an offset other than -1 that points outside the lump (BSP-1.8).
- **BSP-4.7** A texture whose name starts with `sky` (compared exactly, case included) is a
  sky: the loader hands it to the renderer's `R_InitSky`.
- **BSP-4.8** A texture whose name starts with `+` is a frame of an animation. The second character,
  upper-cased if it is a letter, is one of:
  - `0` to `9` for frame 0 to 9 of the primary animation;
  - `A` to `J` for frame 0 to 9 of the alternate animation.

  Anything else fails with the error `Bad animating texture <name>` (fatal in id's engine). Frames
  belong to the same animation when their names match from the third character on, case included.
- **BSP-4.9** An animation of `n` primary frames needs every frame from 0 to `n - 1`, where `n` is
  one more than the highest frame present. The same holds for the alternate frames. A gap fails with
  the error `Missing frame <i> of <name>`, where `<name>` is the first texture of that animation in
  lump order (fatal in id's engine). Each frame's next frame is the following one, wrapping to frame
  0; each frame lasts `ANIM_CYCLE` (2) units of the animation's total of `2 * n`. When an animation
  has both kinds, every primary frame's alternate is alternate frame 0 and every alternate frame's
  alternate is primary frame 0.
- **BSP-4.10** When two textures claim the same frame of one animation, the later one in
  lump order takes the frame and the earlier one is not part of the cycle.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_MIPTEX_HEADER_SIZE` | 40 | `WinQuake/bspfile.h`, `sizeof(miptex_t)` |
| `BSP_MIPLEVELS` | 4 | `WinQuake/bspfile.h`, `MIPLEVELS` |
| `BSP_ANIM_CYCLE` | 2 | `WinQuake/model.c`, `ANIM_CYCLE` in `Mod_LoadTextures` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `not-aligned` (BSP-4.4), `missing-texture`
(BSP-4.2), `no-textures` (BSP-4.1), `anim`, `anim-missing` and `anim-bad` (BSP-4.8,
BSP-4.9), `sky` (BSP-4.7).

## BSP-5 Vertexes

**Source:** `WinQuake/bspfile.h`, `dvertex_t`; `WinQuake/model.c`, `Mod_LoadVertexes`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-5.1** A vertex is 12 bytes: three floats, x, y and z, in map units.

## BSP-6 Visibility

**Source:** `WinQuake/model.c`, `Mod_LoadVisibility`, `Mod_DecompressVis`, `Mod_LeafPVS`,
`Mod_LoadBrushModel`; `WinQuake/world.c`, `SV_FindTouchedLeafs`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The visibility lump holds, for each leaf, the set of leaves that can be seen from it (its
potentially visible set), run-length compressed. The server sends an entity to a client only
when one of the entity's leaves is in the set of the client's leaf.

### Behaviour

- **BSP-6.1** The visibility lump is raw bytes. A leaf's `visofs` (BSP-12.1) is the offset of
  its set in the lump, or -1 for none.
- **BSP-6.2** A set decompresses to a row of `(visleafs + 7) >> 3` bytes, where `visleafs` is
  model 0's `visleafs` (BSP-15.1). Bit `k` of the row (byte `k >> 3`, bit `k & 7`) is leaf
  `k + 1`: leaf 0 has no bit.
- **BSP-6.3** Decompression reads a byte: if it is not 0 it is copied to the row; if it is 0
  the next byte is a count and that many 0 bytes are written. It stops as soon as the row is
  full, checked after each copied byte or run, so a run may end past the row; only the row's
  bytes count. A run of count 0 writes nothing.
- **BSP-6.4** Leaf 0, and any leaf whose `visofs` is -1, sees every leaf: its row is all
  `0xFF`.
- **BSP-6.5** A set whose compressed bytes run past the end of the lump before the row is
  full fails to decompress. id's code reads past the lump, which is undefined; this spec
  fixes the answer as an error for that leaf's set.
- **BSP-6.6** Leaf 0's `visofs` is never read (BSP-6.4), so any value loads. When the
  visibility lump is empty, `Mod_LoadVisibility` keeps no data (`loadmodel->visdata = NULL`)
  and `Mod_LoadLeafs` sets a leaf's set to `loadmodel->visdata + p`, so a `visofs` of 0 gives
  no set, which `Mod_DecompressVis` reads as every leaf visible, as -1 does. Any other
  `visofs` but -1 into an empty lump fails to load (BSP-1.8). `qbsp`'s `BeginBSPFile` sets
  only leaf 0's `contents` in its zeroed leaf array, so leaf 0's `visofs` is 0, also in a
  BSP that `vis` has not processed.
- **BSP-6.7** A row's width follows model 0's `visleafs` alone, not the number of leaves the file
  holds: id's `Mod_DecompressVis` has `row = (model->numleafs+7)>>3;` and `Mod_LoadBrushModel` sets
  `mod->numleafs = bm->visleafs;`, and QS does the same, growing its buffer to the row
  (`mod_decompressed = (byte *) realloc (mod_decompressed, mod_decompressed_capacity);`). So a file
  of a few hundred bytes can make every row, and the all-visible row of BSP-6.4 that reads no input,
  as wide as `visleafs` says. `visleafs` is a signed 32-bit count, so a row is at most
  `BSP_MAX_VIS_ROW` bytes, the bound on what one leaf's set costs. id's `numleafs+7` overflows `int`
  for the seven largest counts, which is undefined in C. This spec fixes the answer as
  `BSP_MAX_VIS_ROW`. A `visleafs` of -7 to -1 gives a row of 0 bytes. One of -8 or less makes `row`
  negative, for which id's all-visible loop `while (row)` does not end. This spec fixes the answer
  as a row of 0 bytes too. id's buffer holds `MAX_MAP_LEAFS/8` bytes, so in id's code a row wider
  than that is undefined (BSP-20.18); this spec follows QS for every loader.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_MAX_MAP_LEAFS` | 8192 | `WinQuake/bspfile.h`, `MAX_MAP_LEAFS`; the size of `Mod_DecompressVis`'s row buffer is `MAX_MAP_LEAFS/8` |
| `BSP_MAX_VIS_ROW` | 268435455 | `(2147483647 + 7) >> 3` with the sum held at `INT_MAX`: the row of the largest `visleafs` (BSP-6.7) |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `base` (leaf 1's row is `01`) and `vis`
(BSP-6.2 to BSP-6.4).

## BSP-7 Nodes

**Source:** `WinQuake/bspfile.h`, `dnode_t`; `WinQuake/model.c`, `Mod_LoadNodes`,
`Mod_SetParent`, `Mod_MakeHull0` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 4 | `int` | `planenum` |
| 4 | 4 | `short[2]` | `children` |
| 8 | 6 | `short[3]` | `mins` |
| 14 | 6 | `short[3]` | `maxs` |
| 20 | 2 | `unsigned short` | `firstface` |
| 22 | 2 | `unsigned short` | `numfaces` |

### Behaviour

- **BSP-7.1** A node is the 24-byte `dnode_t`. It splits space by plane `planenum`:
  `children[0]` is the front and `children[1]` the back.
- **BSP-7.2** A child `c` of 0 or more is node `c`; a negative child is leaf `-1 - c`, so
  -1 is leaf 0.
- **BSP-7.3** `mins` and `maxs` are the node's bounding box in whole map units, for culling.
- **BSP-7.4** `firstface` and `numfaces` are the faces (BSP-9) that lie on the node's plane,
  read as unsigned 16-bit values.
- **BSP-7.5** The nodes of the drawing hull are also collision hull 0: each node becomes a
  clipnode with the same plane, a child node keeping its number and a child leaf replaced by
  that leaf's `contents` (BSP-12.2).
- **BSP-7.6** A BSP with no nodes fails to load. id's code reads node 0 regardless
  (`Mod_SetParent`), which is undefined; this spec fixes the answer as an error.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_NODE_SIZE` | 24 | `WinQuake/bspfile.h`, `sizeof(dnode_t)` |

## BSP-8 Texinfo

**Source:** `WinQuake/bspfile.h`, `texinfo_t`, `TEX_SPECIAL`; `WinQuake/model.c`,
`Mod_LoadTexinfo` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 16 | `float[4]` | `vecs[0]`: s axis x, y, z and offset |
| 16 | 16 | `float[4]` | `vecs[1]`: t axis x, y, z and offset |
| 32 | 4 | `int` | `miptex` |
| 36 | 4 | `int` | `flags` |

### Behaviour

- **BSP-8.1** A texinfo is the 40-byte `texinfo_t`. A point `p` on a face using it has the
  texture coordinates `s = dot(vecs[0].xyz, p) + vecs[0][3]` and
  `t = dot(vecs[1].xyz, p) + vecs[1][3]`, in texels.
- **BSP-8.2** `miptex` is an index into the textures lump's slots (BSP-4.2).
- **BSP-8.3** When the textures lump is not empty, a `miptex` of `nummiptex` or more fails
  with the error `miptex >= loadmodel->numtextures` (fatal in id's engine). A negative
  `miptex` is not checked and indexes before the array, which is undefined; this spec fixes
  the answer as an error.
- **BSP-8.4** When the textures lump is empty, or the slot is a missing texture, the
  texinfo uses the engine's checkerboard texture and its flags become 0, whatever the file
  says.
- **BSP-8.5** `flags` bit 0 (`TEX_SPECIAL`, 1) marks a texture with no lightmap and no size
  limit: sky and liquids. `qbsp` sets it for textures whose names start with `*` or with
  `sky` in any case (MAP-4.5). Other bits are kept and not interpreted.
- **BSP-8.6** On load each texinfo gets a mip bias from the mean length `m` of its two axes:
  4 when `m < 0.32`, 3 when `m < 0.49`, 2 when `m < 0.99`, otherwise 1. The lengths and their
  mean are single-precision floats, compared with the constants as doubles.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_TEXINFO_SIZE` | 40 | `WinQuake/bspfile.h`, `sizeof(texinfo_t)` |
| `BSP_TEX_SPECIAL` | 1 | `WinQuake/bspfile.h`, `TEX_SPECIAL` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `bad-miptex` (BSP-8.3), `missing-texture` and
`no-textures` (BSP-8.4), `mipadjust` (BSP-8.6).

## BSP-9 Faces

**Source:** `WinQuake/bspfile.h`, `dface_t`, `MAXLIGHTMAPS`; `WinQuake/model.h` and
`WinQuake/gl_model.h`, `msurface_t`; `WinQuake/model.c`, `Mod_LoadFaces`,
`CalcSurfaceExtents`; `WinQuake/gl_model.c`, `CalcSurfaceExtents`; `WinQuake/gl_rsurf.c`,
`R_BuildLightMap`, `AllocBlock`, `GL_CreateSurfaceLightmap`, `GL_BuildLightmaps`;
`WinQuake/d_surf.c`, `D_SCAlloc`, `D_CacheSurface`; `WinQuake/r_surf.c`, `R_BuildLightMap`;
`WinQuake/r_light.c` and `WinQuake/gl_rlight.c`, `RecursiveLightPoint`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 2 | `short` | `planenum` |
| 2 | 2 | `short` | `side` |
| 4 | 4 | `int` | `firstedge` |
| 8 | 2 | `short` | `numedges` |
| 10 | 2 | `short` | `texinfo` |
| 12 | 4 | `byte[4]` | `styles` |
| 16 | 4 | `int` | `lightofs` |

### Behaviour

- **BSP-9.1** A face is the 20-byte `dface_t`: a convex polygon on plane `planenum`, facing
  the plane's front when `side` is 0 and its back for any other value.
- **BSP-9.2** The face's vertices are the `numedges` surfedges from `firstedge` (BSP-14.2),
  in order.
- **BSP-9.3** **Withdrawn** 2026-10-16: it said the texture coordinates are computed in single
  precision. id's original x86 builds compute them on the x87 with exact products and one rounding
  to single precision, which gives 247 faces of LibreQuake's maps another `texturemins` or extent.
  Replaced by BSP-9.10, BSP-9.11 and BSP-9.12.
- **BSP-9.4** When the texinfo's flags (after BSP-8.4) do not have `TEX_SPECIAL`, an extent
  over 256 fails with the error `Bad surface extents` (fatal in id's engine); 256 loads.
- **BSP-9.5** A face whose texture name starts with `sky` is drawn as sky; one whose name
  starts with `*` is a liquid, drawn warped, and its extents become 16384 and its
  `texturemins` -8192 after the check of BSP-9.4.
- **BSP-9.6** `styles` are up to four light styles; the first 255 ends the list. `lightofs`
  is -1 for a face with no light samples, otherwise the offset of its samples in the
  lighting lump.
- **BSP-9.7** A face's lightmap is `smax = (extents[0] >> 4) + 1` samples wide and
  `tmax = (extents[1] >> 4) + 1` high, one sample per 16 texels, stored row by row; there is
  one lightmap of `smax * tmax` samples for each style before the first 255, one after
  another from `lightofs`.
- **BSP-9.8** `planenum`, `numedges` and `texinfo` are signed 16-bit and `firstedge` signed
  32-bit; a negative value, or one that names no element, fails to load (BSP-1.8).
- **BSP-9.9** **Withdrawn** 2026-10-16: it said the products and the difference that follow the
  conversion wrap as 32-bit x86 integers and that such a face fails BSP-9.4 unless its texinfo has
  `TEX_SPECIAL`. id's loader stores `texturemins` and `extents` in 16-bit fields and checks the
  stored value. So an extent of 65536 + 16 loads, and a face whose bounds both convert to the
  indefinite value has extent 0 and loads. Replaced by BSP-9.13 and BSP-9.14.
- **BSP-9.10** The face's texture extents are computed from its vertices' texture
  coordinates (BSP-8.1, BSP-9.11). For each axis the running minimum starts at 999999 and the
  maximum at -99999, and each vertex's coordinate in turn may replace them (BSP-9.12); then
  `bmin = floor(min / 16)` and `bmax = ceil(max / 16)`, `texturemins = bmin * 16` and
  `extents = (bmax - bmin) * 16`.
- **BSP-9.11** A vertex `(x, y, z)`'s texture coordinate on an axis `(s0, s1, s2, offset)` is
  computed as id's x86 builds of WinQuake and GLQuake compute it. The three products, each exact,
  are added in the order `((x * s0 + z * s2) + y * s1) + offset`. Each sum is rounded to 53 bits
  (double precision, round to nearest even), and the result is rounded once to single precision. It
  is not single-precision arithmetic, and the order is not C's. Once WinQuake has drawn a frame it
  adds at 64 bits instead, and id's DOS and Linux builds add in C's order (see the evidence below).
  These answers differ only when a sum lies so close to a midpoint of two singles that the order or
  the precision of the additions decides how it rounds (vectors `x87-order` and `x87-pc64`). No face
  of LibreQuake's maps does. This spec takes 53 bits, the precision GLQuake always uses.
- **BSP-9.12** A coordinate replaces the running minimum unless it is greater than or equal to it.
  It replaces the running maximum unless the maximum is greater than or equal to it. WinQuake's and
  GLQuake's x86 code compares so. A NaN coordinate replaces both, and the next coordinate replaces a
  NaN minimum or maximum. A bound that is still NaN after the last vertex gives the integer
  indefinite value of BSP-9.13.
- **BSP-9.13** `CalcSurfaceExtents` stores `floor(min / 16)` and `ceil(max / 16)` in `int`
  variables, which is undefined in C when the value is NaN or outside the `int` range. This
  spec takes the answer of the original x86 build, whose conversion gives the integer
  indefinite value 0x80000000 (-2147483648) there; BSP-9.14 then keeps the low 16 bits of
  what BSP-9.10 computes from it.
- **BSP-9.14** `texturemins` and `extents` are `short` fields of `msurface_t` (`WinQuake/model.h`
  and `WinQuake/gl_model.h`: `short texturemins[2];` and `short extents[2];`). So
  `CalcSurfaceExtents` stores the low 16 bits of each value BSP-9.10 computes, read as a signed
  two's-complement value. A value from -32768 to 32767 is kept. An extent of 65552 is stored as 16
  and one of 32784 as -32752, and a `texturemins` of 32768 as -32768. The check of BSP-9.4 and the
  lightmap size of BSP-9.7 use the stored value, so a stored extent of 256 or less, negative ones
  included, passes BSP-9.4. The conversion to `short` is implementation-defined in C; this spec
  takes the answer of id's x86 builds, which compute, store and compare the 16-bit value (see the
  evidence below).
- **BSP-9.15** **Withdrawn** 2026-10-16: it said `crates/qs-bsp` has no default loader, but
  ADR-0012 made the FitzQuake lineage's the default; replaced by BSP-9.17.
- **BSP-9.16** A face whose stored extent (BSP-9.14) is negative on either axis has no lightmap.
  This spec gives it 0 by 0 samples. So it has no samples, and BSP-10.2 requires only that its
  `lightofs` is -1 or at most the size of the lighting lump. BSP-9.7 would give that axis `(extent
  >> 4) + 1` samples, 0 or fewer (id's x86 builds shift the `short` arithmetically), and neither of
  id's renderers draws light from the face's samples: WinQuake stops with `D_SCAlloc: bad cache
  width` or `D_SCAlloc: bad cache size` the first time it caches the face to draw it, before it
  reads a sample. GLQuake stops with `AllocBlock: full` when a map starts if `smax` is below 0 and
  `tmax` above 0. Otherwise it stores none of the face's samples in its lightmap texture. Neither
  lights a model from the face. id's loaders load the face (BSP-9.14); what each renderer does is in
  the evidence below.
- **BSP-9.17** GLQuake's `CalcSurfaceExtents` (`WinQuake/gl_model.c`) checks `s->extents[i] > 512 /*
  256 */` where WinQuake's checks `s->extents[i] > 256` (BSP-9.4). So when the texinfo's flags do
  not have `TEX_SPECIAL`, a stored extent (BSP-9.14) over 512 fails with `Bad surface extents` and
  512 loads. A face with an extent from 272 to 512 loads in GLQuake and fails in WinQuake.
  `crates/qs-bsp` applies the limit of the loader its caller names: 256 for `BspLoader::WinQuake`,
  512 for `BspLoader::GlQuake`, and 2000 for `BspLoader::FitzQuake`, the default (BSP-20.10).

### Evidence for BSP-9.11 and BSP-9.12

`CalcSurfaceExtents` declares `val` a `float` and writes the sum as one C expression, which
leaves the precision of the evaluation to the compiler. The answer is taken from id's own x86
executables, disassembled with `llvm-objdump` from the archives id released (fetched
2026-10-16 from `https://ftp.idtech.space/idstuff/`; not committed):

| Build | Archive, file and SHA-256 | Compiler |
| --- | --- | --- |
| WinQuake 1.00 | `quake/wq100.zip`, `WINQUAKE.EXE` `e0f12ec4dc4026d7aaa949f96b237fdc773e1546fb99d44be707f01c1f28b3b9` | Microsoft Visual C++ |
| GLQuake, March 1997 | `unsup/glq3_28.zip`, `GLQUAKE.EXE` `1d0ef75e8ee8de9a760dfbbd5862fbaa7b4d1e2740c726e29dd37bd5208adb3e` | Microsoft Visual C++ |
| Quake 1.08 for DOS | `quake/quake108.zip`, `quake.exe` `e0a1936400ca56e94d44d585097bd9e490035fcfb6e7d806d7e879f423928642` | DJGPP (gcc) |
| Quake for Linux 1.0 | `unsup/unix/quake.x11-1.0-i386-unknown-linux2.0.tar.gz`, `quake.x11` `b89c9b5fbdedc86e719429b02fb363cbc2785f8e984e79ab6493375c2985cfee` | gcc (symbols kept) |

`CalcSurfaceExtents` is found by its reference to `Bad surface extents`, and in `quake.x11`
by its symbol. WinQuake and GLQuake compute `val` with the same instructions (WinQuake from
`0x417b22`, GLQuake from `0x42c372`; `edi` points at `vecs[j][1]` and `ebx` at the vertex):

```
flds   -0x4(%edi)      ; s0
fmuls  (%ebx)          ; * x
flds   0x4(%edi)       ; s2
fmuls  0x8(%ebx)       ; * z
flds   (%edi)          ; s1
fmuls  0x4(%ebx)       ; * y
fxch   %st(1)
faddp  %st, %st(2)     ; x*s0 + z*s2
faddp  %st, %st(1)     ; + y*s1
fadds  0x8(%edi)       ; + offset
fcoms  0x20(%esp,%ebp) ; compare with mins[j]
fstps  0x10(%esp)      ; store val, rounded to single
fnstsw %ax
testb  $0x1, %ah       ; C0: less than, or unordered
je     ...             ; if set, mins[j] = val
flds   0x28(%esp,%ebp) ; maxs[j]
fcomps 0x10(%esp)      ; compare with val
fnstsw %ax
testb  $0x1, %ah       ; C0: maxs[j] less than val, or unordered
```

- **Exact products, one rounding to single.** The products and sums stay in x87 registers,
  at the precision the control word sets, and `val` is rounded to single precision only when
  `fstps` stores it. A product of two singles has at most 48 significant bits, so it is exact
  at 53 or 64 bits. `floor` and `ceil` are given `mins` and `maxs` reloaded from memory,
  already single.
- **53 bits.** Both executables' C run-time start-up calls `_controlfp(0x10000, 0x30000)`
  (`WINQUAKE.EXE` from `0x458bef`, reached through the floating-point initialisation pointer that
  `0x459260` calls; `GLQUAKE.EXE` from `0x43a6af`). That is `_PC_53` under the mask `_MCW_PC` in the
  table of Microsoft's [`_control87`,
  `_controlfp`](https://learn.microsoft.com/en-us/cpp/c-runtime-library/reference/control87-controlfp-control87-2)
  ("`_PC_53` (53 bits)" 0x00010000, "`_MCW_PC` (Precision control)" 0x00030000). In the Windows
  builds' source, `fldcw` appears only in `WinQuake/sys_wina.s` and in the software renderer's
  `r_drawa.s` and `d_polysa.s` (`sys_dosa.s` is DOS's). `Sys_SetFPCW` computes `full_cw` ("round
  mode, 64-bit precision") and `single_cw` ("chop mode, single precision") without loading either.
  `Sys_PushFPCW_SetHigh` and `Sys_PopFPCW` put back what they found. The only callers of
  `Sys_LowFPPrecision` and `Sys_HighFPPrecision` are in the software renderer's `R_RenderView`
  (`WinQuake/r_main.c`), which loads `single_cw` before it draws and `full_cw` after. GLQuake's
  renderer (`WinQuake/gl_rmain.c`) calls neither. So GLQuake loads every map at 53 bits (unless an
  OpenGL driver changes the control word, which is outside id's code). WinQuake loads at 53 bits
  until it has drawn its first frame and at 64 bits after. The start-up precision of the DOS and
  Linux builds was not checked.
- **The order.** Visual C++ adds `x * s0 + z * s2` first; the gcc builds add in C's order
  (`quake.x11` from `0x8066a71`, `quake.exe` from `0x1be78`).
- **The comparisons.** `fcom` sets C0 when the first operand is less than the second or the
  two are unordered, and Visual C++ tests C0 alone, so a NaN replaces the bound (BSP-9.12).
  The gcc builds test C3, C2 and C0 together and follow C, where a NaN replaces nothing.

**Checked:** on 2026-10-16 id's `Mod_LoadBrushModel` was built with gcc 14.4 for x86-64 and run in
an emulated `linux/amd64` container on Apple silicon. The source is `WinQuake/model.c` from the
pinned commit, in the harness the vectors' README describes. `val` was computed by the instruction
sequences above in inline x87 assembly under control word 0x027F (53 bits) or 0x037F (64 bits), and
with C's or Visual C++'s comparisons. A probe first showed that the emulated x87 honours the
precision field: `(1 + 2^-60) - 1` gives 2^-60 at 64 bits and 0 at 53 and 24 bits, and `1 / 3` at 24
bits differs from the double. Over the 23 BSPs of LibreQuake's `lite` release, WinQuake's and the
gcc builds' sequences at 53 and at 64 bits give every coordinate the same value. Single precision
gives 8,585 coordinate evaluations another value, and 247 faces of ten maps another `texturemins` or
extent. `crates/qs-bsp` printed every face as the WinQuake sequence at 53 bits with its comparisons
did, on all 23 maps and the three vectors `x87-order`, `x87-pc64` and `nan-vertex`.

### Evidence for BSP-9.14

`CalcSurfaceExtents` ends:

```c
		s->texturemins[i] = bmins[i] * 16;
		s->extents[i] = (bmaxs[i] - bmins[i]) * 16;
		if ( !(tex->flags & TEX_SPECIAL) && s->extents[i] > 256)
			Sys_Error ("Bad surface extents");
```

`WINQUAKE.EXE` (the executable in the table above) does this in 16-bit registers, from
`0x417bc9`, after the calls to `floor` and `ceil` and the conversions to `int`, with `%esi`
pointing at `extents[i]`:

```
movw   0x30(%esp,%edi), %cx  ; low 16 bits of bmins[i]
movl   0x14(%esp), %ebx      ; tex
movl   %eax, 0x18(%esp,%edi) ; bmaxs[i], from ceil
movw   %cx, %ax
movl   0x28(%ebx), %edx      ; tex->flags
shlw   $0x4, %ax             ; * 16
movw   %ax, -0x4(%esi)       ; texturemins[i]
movl   0x18(%esp,%edi), %eax
subw   %cx, %ax              ; bmaxs[i] - bmins[i], 16 bits
shlw   $0x4, %ax             ; * 16
testb  $0x1, %dl             ; TEX_SPECIAL
movw   %ax, (%esi)           ; extents[i]
jne    ...
cmpw   $0x100, %ax           ; the 16-bit extent against 256
jle    ...                   ; signed: not greater, no error
```

`GLQUAKE.EXE` has the same sequence from `0x42c419`, comparing with `cmpw $0x200`: GLQuake's
`WinQuake/gl_model.c` checks `s->extents[i] > 512 /* 256 */`. The low 16 bits of a product or
difference do not depend on the bits above them, so computing in 32 bits and keeping the low
16 bits, as BSP-9.10 and BSP-9.14 state it, gives the same values.

**Checked:** on 2026-10-16 the vectors `extents-65552`, `extents-32784` and `texturemins-32768` were
loaded by id's `Mod_LoadBrushModel`. `WinQuake/model.c` was copied unchanged from the pinned commit,
in the harness the vectors' README describes. It was built for arm64 with Apple clang and for x86-64
with gcc 14.4 (in an emulated `linux/amd64` container). Both builds gave the results the README
records. The same x86-64 build was given the base with the s axis offset -1e30 and `lightofs` -1. It
failed with `Bad surface extents`. With texinfo flags 1 it loaded with `texturemins` 0 0 and extents
31088 64 (BSP-9.13: the minimum's indefinite value, and a maximum still -99999).

### Evidence for BSP-9.17

`WinQuake/model.c` and `WinQuake/gl_model.c` at the pinned commit differ in
`CalcSurfaceExtents` only in the check:

```c
		if ( !(tex->flags & TEX_SPECIAL) && s->extents[i] > 256)          /* model.c */
		if ( !(tex->flags & TEX_SPECIAL) && s->extents[i] > 512 /* 256 */ ) /* gl_model.c */
```

The released executables agree: `WINQUAKE.EXE` compares the stored 16-bit extent with
`cmpw $0x100, %ax` and `GLQUAKE.EXE` with `cmpw $0x200, %ax` at `0x42c447`, each followed by
a signed `jle` past the call to `Sys_Error` (the sequences under "Evidence for BSP-9.14").
Which limit a map must keep to is a property of the engine that loads it, so `qs-bsp` takes
it from its caller, and by default follows the engines modders play on (ADR-0012, BSP-20).

GLQuake loads such a face, but its renderer then builds the face's lightmap in
`WinQuake/gl_rsurf.c`'s `unsigned blocklights[18*18];`, and `R_BuildLightMap` writes
`smax * tmax` entries there (`size = smax*tmax;` ... `blocklights[i] = 255*256;`), more
than its 324 for a face of more than 324 samples, such as one of 512 by 512 texels (33 by 33
samples): the load succeeds and the drawing runs past the array. This section describes the
load only.

**Checked:** on 2026-10-16 id's `Mod_LoadBrushModel` in `WinQuake/gl_model.c` was built in the
harness the vectors' README describes, beside the WinQuake build of `WinQuake/model.c`. It was
copied unchanged from the pinned commit with `gl_model.h`, `bspfile.h`, `modelgen.h` and
`spritegn.h`. The GL calls it makes (`GL_LoadTexture`, `GL_SubdivideSurface`,
`Cvar_RegisterVariable`) were stubbed. It was built for arm64 with Apple clang and for x86-64 with
gcc 14.4 in an emulated `linux/amd64` container. Both builds of each loader gave the results the
README records for `extents-256`, `extents-272`, `extents-272-special`, `extents-512`, `extents-528`
and `extents-528-special`.

### Evidence for BSP-9.16

The functions that build a face's lightmap compute its size from the stored extents as
`CalcSurfaceExtents` leaves them, without a check: `smax = (surf->extents[0]>>4)+1;` and `tmax =
(surf->extents[1]>>4)+1;` in `R_BuildLightMap` (`WinQuake/r_surf.c` and `WinQuake/gl_rsurf.c`) and
`GL_CreateSurfaceLightmap`. Shifting a negative value right is implementation-defined in C.
`GLQUAKE.EXE` (the executable in the table under "Evidence for BSP-9.11 and BSP-9.12") shifts
arithmetically, `sarw $0x4, %ax` then `movswl` and `incl`. It does so in `GL_CreateSurfaceLightmap`
from `0x418c1e` and in `R_BuildLightMap` from `0x417539`. So an extent of -32752 gives `smax` -2046,
-16 gives 0 and -32 gives -1.

**WinQuake.** The software renderer reads a face's samples only to draw it, through
`D_CacheSurface` (`WinQuake/d_surf.c`), which first allocates the face's surface cache:

```c
	r_drawsurf.surfwidth = surface->extents[0] >> miplevel;
	r_drawsurf.rowbytes = r_drawsurf.surfwidth;
	r_drawsurf.surfheight = surface->extents[1] >> miplevel;
	...
		cache = D_SCAlloc (r_drawsurf.surfwidth,
						   r_drawsurf.surfwidth * r_drawsurf.surfheight);
```

and `D_SCAlloc` begins:

```c
	if ((width < 0) || (width > 256))
		Sys_Error ("D_SCAlloc: bad cache width %d\n", width);

	if ((size <= 0) || (size > 0x10000))
		Sys_Error ("D_SCAlloc: bad cache size %d\n", size);
```

A negative `extents[0]` gives a negative width at every mip level. A negative `extents[1]` with
`extents[0]` of 0 or more gives a size of 0 or less. So the first time WinQuake draws the face it
stops with one of these errors, before `R_DrawSurface` and `R_BuildLightMap` run. `WINQUAKE.EXE`
does the same: `D_CacheSurface` shifts with `sarw %cl, %dx` and `movswl` from `0x4328a9` and calls
`D_SCAlloc` at `0x4328dc`, which tests `testl %ebx, %ebx; jl` and `cmpl $0x100, %ebx; jle` for the
width and `testl %ebp, %ebp; jle` and `cmpl $0x10000, %ebp; jle` for the size before calling
`Sys_Error` (from `0x43258b`). A face drawn as sky (BSP-9.5) is drawn without a surface cache, and
so is every face when the `r_drawflat` cvar (0 by default, `WinQuake/r_main.c`) is set; a liquid's
extents are 16384.

**GLQuake.** When a map starts, `GL_BuildLightmaps` calls `GL_CreateSurfaceLightmap` for every
face of the world and the other models it has loaded, which skips sky and liquids
(`if (surf->flags & (SURF_DRAWSKY|SURF_DRAWTURB)) return;`) and otherwise calls
`AllocBlock (smax, tmax, &surf->light_s, &surf->light_t)` and then `R_BuildLightMap`.
`AllocBlock` looks for a place `w` texels wide in each of the 64 lightmap textures:

```c
		best = BLOCK_HEIGHT;

		for (i=0 ; i<BLOCK_WIDTH-w ; i++)
		{
			best2 = 0;

			for (j=0 ; j<w ; j++)
			{
				...
			}
			if (j == w)
			{	// this is a valid spot
				*x = i;
				*y = best = best2;
			}
		}

		if (best + h > BLOCK_HEIGHT)
			continue;
```

With `w` below 0 the inner loop never runs and `j == w` never holds, so `best` stays `BLOCK_HEIGHT`
(128). When `h` is above 0 every texture is skipped and it ends in `Sys_Error ("AllocBlock: full")`.
When `h` is 0 or less it returns texture 0 without setting the position. With `w` of 0 every column
is a valid spot and it returns the last, column 127. With `w` above 0 and `h` below 0 it finds a
place and sets the columns' height to `best + h`, lower than before. `R_BuildLightMap` then stores
the lightmap row by row, `for (i=0 ; i<tmax ; i++, dest += stride)` and `for (j=0 ; j<smax ; j++)`,
so with either count 0 or less it stores nothing. When both are below 0 it first adds `size =
smax*tmax` samples into `unsigned blocklights[18*18];`, a positive count that passes the array's 324
entries for a product over 324, but stores none of them.

**Lighting a model.** `RecursiveLightPoint` (`WinQuake/r_light.c` and `WinQuake/gl_rlight.c`) takes
the light under a model from the first face below it whose texture position lies in the face. After
`if (s < surf->texturemins[0] || t < surf->texturemins[1]) continue;` it computes `ds = s -
surf->texturemins[0];` and `dt` alike, both 0 or more. Then `if ( ds > surf->extents[0] || dt >
surf->extents[1] ) continue;` skips a face with a negative extent.

**Checked:** on 2026-10-16 these were built unchanged from the pinned commit with id's own headers:

- id's `D_CacheSurface` with `D_SCAlloc` (`WinQuake/d_surf.c`) and `R_DrawSurface`
  (`WinQuake/r_surf.c`);
- id's `GL_BuildLightmaps` with `AllocBlock`, `GL_CreateSurfaceLightmap` and `R_BuildLightMap`
  (`WinQuake/gl_rsurf.c`).

Each had its loader (`WinQuake/model.c` or `WinQuake/gl_model.c`) and stubs for the engine around
them. They were built for arm64 with Apple clang and for x86-64 with gcc 14.4 in an emulated
`linux/amd64` container. The WinQuake harness caches the face at mip levels 0 to 3; the GLQuake
harness builds the lightmaps and prints each face's block and texels. Both builds of both gave the
results the vectors' README records for `base`, `extents-32784`, `extents-65520`, `extents-32784-t`
and `extents-65504-st`. `extents-32784-st` was run through WinQuake's harness only: GLQuake would
add 4,186,116 samples into `blocklights`, which C leaves undefined.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_FACE_SIZE` | 20 | `WinQuake/bspfile.h`, `sizeof(dface_t)` |
| `BSP_MAXLIGHTMAPS` | 4 | `WinQuake/bspfile.h`, `MAXLIGHTMAPS` |
| `BSP_MAX_SURFACE_EXTENT` | 256 | `WinQuake/model.c`, `CalcSurfaceExtents`: `s->extents[i] > 256` |
| `BSP_GL_MAX_SURFACE_EXTENT` | 512 | `WinQuake/gl_model.c`, `CalcSurfaceExtents`: `s->extents[i] > 512 /* 256 */` |
| `BSP_LIGHTMAP_SCALE` | 16 | `WinQuake/model.c`, `CalcSurfaceExtents`; `WinQuake/gl_rsurf.c`, `R_BuildLightMap`: `(surf->extents[0]>>4)+1` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md):

- BSP-9.4 and BSP-9.10: `base`, `texture-offset`, `extents-256`, `extents-272`,
  `extents-272-special`;
- BSP-9.5: `sky` and `turb`;
- BSP-9.1 and BSP-9.6: `nolight-back`;
- BSP-9.11: `x87-order` and `x87-pc64`;
- BSP-9.12: `nan-vertex`;
- BSP-9.14: `extents-65552`, `extents-32784` and `texturemins-32768`;
- BSP-9.17: `extents-512`, `extents-528` and `extents-528-special`, with `extents-256`,
  `extents-272` and `extents-272-special` as GLQuake loads them;
- BSP-9.16: `extents-32784`, `extents-65520`, `extents-32784-t`, `extents-65504-st` and
  `extents-32784-st`.

## BSP-10 Lighting

**Source:** `WinQuake/model.c`, `Mod_LoadLighting`; `WinQuake/gl_rsurf.c`, `R_BuildLightMap`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-10.1** The lighting lump is one unsigned byte per lightmap sample, 0 darkest; faces
  index it by `lightofs` (BSP-9.6, BSP-9.7). An empty lump means the map has no light data
  and is drawn fully bright.
- **BSP-10.2** A face's samples (`smax * tmax` times its number of styles from `lightofs`)
  must lie in the lump; otherwise it fails to load (BSP-1.8).

## BSP-11 Clipnodes and hulls

**Source:** `WinQuake/bspfile.h`, `dclipnode_t`, `MAX_MAP_HULLS`, `CONTENTS_*`;
`WinQuake/model.c`, `Mod_LoadClipnodes`, `Mod_LoadBrushModel`; `WinQuake/world.c`,
`SV_HullForEntity` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 4 | `int` | `planenum` |
| 4 | 4 | `short[2]` | `children` |

### Behaviour

- **BSP-11.1** A clipnode is the 8-byte `dclipnode_t`: plane `planenum` and a front and back
  child. A child of 0 or more is that clipnode; a negative child is a contents value
  (BSP-12.2) ending the walk.
- **BSP-11.2** The clipnodes lump holds collision hulls 1 and 2 of every model; a model's
  `headnode[1]` and `headnode[2]` (BSP-15.1) are their first clipnodes. Hull 0 is the nodes
  (BSP-7.5).
- **BSP-11.3** Hull 1 is the hull for an entity of size (-16, -16, -24) to (16, 16, 32), the
  player, and hull 2 for (-32, -32, -24) to (32, 32, 64). A `SOLID_BSP` entity is collided
  with hull 0 when the other entity's x size is under 3, hull 1 when it is at most 32, and
  hull 2 otherwise. Hull 3 is not used.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_CLIPNODE_SIZE` | 8 | `WinQuake/bspfile.h`, `sizeof(dclipnode_t)` |
| `BSP_MAX_MAP_HULLS` | 4 | `WinQuake/bspfile.h`, `MAX_MAP_HULLS` |
| `BSP_HULL1_MINS`, `BSP_HULL1_MAXS` | (-16, -16, -24), (16, 16, 32) | `WinQuake/model.c`, `Mod_LoadClipnodes` |
| `BSP_HULL2_MINS`, `BSP_HULL2_MAXS` | (-32, -32, -24), (32, 32, 64) | `WinQuake/model.c`, `Mod_LoadClipnodes` |

## BSP-12 Leaves

**Source:** `WinQuake/bspfile.h`, `dleaf_t`, `CONTENTS_*`, `AMBIENT_*`, `NUM_AMBIENTS`;
`WinQuake/model.c`, `Mod_LoadLeafs`; `WinQuake/common.c`, `ShortNoSwap`;
`WinQuake/gl_model.h`, `SURF_UNDERWATER`; `WinQuake/gl_model.c`, `Mod_LoadLeafs`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 4 | `int` | `contents` |
| 4 | 4 | `int` | `visofs` |
| 8 | 6 | `short[3]` | `mins` |
| 14 | 6 | `short[3]` | `maxs` |
| 20 | 2 | `unsigned short` | `firstmarksurface` |
| 22 | 2 | `unsigned short` | `nummarksurfaces` |
| 24 | 4 | `byte[4]` | `ambient_level` |

### Behaviour

- **BSP-12.1** A leaf is the 28-byte `dleaf_t`, a convex region of space with one contents value. It
  holds that value, its visibility offset (BSP-6.1), its bounding box in whole map units, the range
  of marksurfaces (BSP-13) listing the faces that can be seen in it, and four ambient sound levels.
- **BSP-12.2** `contents` is one of the `CONTENTS_` values: -1 empty, -2 solid, -3 water, -4
  slime, -5 lava, -6 sky. The loader copies it without checking.
- **BSP-12.3** Leaf 0 is the shared solid leaf that every solid region points to; `qbsp`
  gives it `CONTENTS_SOLID` and no faces (`qutils/QBSP/WRITEBSP.C`, `BeginBSPFile`: "leaf 0
  is common solid with no faces"), and it has no visibility bit (BSP-6.2).
- **BSP-12.4** `ambient_level` is the volume, 0 to 255, of the water, sky, slime and lava
  ambient sounds, in that order.
- **BSP-12.5** `firstmarksurface` and `nummarksurfaces` are read as unsigned 16-bit values.
  id's loader reads them through `LittleShort`, which returns a signed `short`, so a value
  of 32768 or more indexes before the array, which is undefined; this spec reads them as the
  file declares them, as QS does.
- **BSP-12.6** GLQuake's `Mod_LoadLeafs` (`WinQuake/gl_model.c`) sets `SURF_UNDERWATER` (0x80,
  `WinQuake/gl_model.h`) in the flags of every face that a leaf whose `contents` is not -1
  (`CONTENTS_EMPTY`) lists among its marksurfaces (BSP-13.1). It does so whatever the face's texture
  and other flags. So a face listed by a water, slime, lava, sky or solid leaf, or by a leaf whose
  value is no `CONTENTS_` value, has it. It keeps it when an empty leaf lists it too. WinQuake's
  `Mod_LoadLeafs` (`WinQuake/model.c`) has no such code and `WinQuake/model.h` defines no such flag,
  so no face WinQuake loads has 0x80. `crates/qs-bsp` sets the flag when its caller names GLQuake's
  loader (BSP-9.17), over the marksurfaces BSP-12.5 reads and for BSP2 as for BSP29, and never when
  it names WinQuake's.
- **BSP-12.7** id's loaders tell a leaf from a node by its `contents` alone: `Mod_SetParent`
  has `if (node->contents < 0)` `return;` and `Mod_MakeHull0` has
  `if (child->contents < 0)` `out->children[j] = child->contents;` `else`
  `out->children[j] = child - loadmodel->nodes;`, in `WinQuake/model.c` and
  `WinQuake/gl_model.c` alike. A leaf whose `contents` is 0 or more is copied without a check
  (BSP-12.2), and a node that names it hands it to those functions as a node. When node 0's
  tree reaches it, `Mod_SetParent` (called from `Mod_LoadNodes` with
  `Mod_SetParent (loadmodel->nodes, NULL);`) reads the leaf's `efrags`, which `Mod_LoadLeafs`
  sets to `NULL`, as the node's first child and writes through it: both loaders crash. When
  only another model's nodes name it, the load completes and `Mod_MakeHull0` gives that hull 0
  child the distance between the leaf and the node array, a subtraction of pointers into two
  arrays that C leaves undefined. A leaf no node names loads with its contents. `crates/qs-bsp`
  fails a BSP in which any node names a leaf whose contents is 0 or more, with every loader
  (`BspError::LeafContents`), and loads one whose only such leaves no node names.

### Evidence for BSP-12.7

The layouts of `mnode_t` and `mleaf_t` (`WinQuake/model.h` and `WinQuake/gl_model.h`) share
`contents`, `visframe`, `minmaxs` and `parent`. After them `mnode_t` has `mplane_t  *plane;` and
`struct mnode_s    *children[2];` where `mleaf_t` has `byte                *compressed_vis;`,
`efrag_t             *efrags;` and `msurface_t       **firstmarksurface;`. So a leaf read as a node
has `efrags` as its first child, and `Mod_LoadLeafs` sets `out->efrags = NULL;`. `Mod_SetParent`'s
first statement, `node->parent = parent;`, then writes through the null pointer.

**Checked:** on 2026-10-16 id's `Mod_LoadBrushModel` in `WinQuake/model.c` and in
`WinQuake/gl_model.c`, built unchanged from the pinned commit in the harness of the vectors'
README for arm64 with Apple clang and for x86-64 with gcc 14.4, loaded `contents-0`,
`contents-0-submodel` and `contents-0-unnamed`. All four builds stopped on `contents-0` with a
segmentation fault; `lldb` puts it in `Mod_SetParent`, at address 0x18 (WinQuake, whose
`minmaxs` are `short`) and 0x20 (GLQuake, `float`), the offset of `parent`. All four loaded
`contents-0-submodel` with node 1's front child in hull 0 a different value in each build (-1,
-1, -2 and 29126), and loaded `contents-0-unnamed` with leaf 2's contents 0.

### Evidence for BSP-12.6

GLQuake's `Mod_LoadLeafs` ends the loop over the leaves with:

```c
		// gl underwater warp
		if (out->contents != CONTENTS_EMPTY)
		{
			for (j=0 ; j<out->nummarksurfaces ; j++)
				out->firstmarksurface[j]->flags |= SURF_UNDERWATER;
		}
```

with `#define SURF_UNDERWATER		0x80` in `WinQuake/gl_model.h`, whose `msurface_t` notes
`int		flags;			// for SURF_UNDERWATER`. `Mod_LoadBrushModel` calls
`Mod_LoadFaces` and `Mod_LoadMarksurfaces` before `Mod_LoadLeafs`, so the flag is ORed into the
flags `Mod_LoadFaces` gave (BSP-9.1, BSP-9.5) and nothing later clears it. WinQuake's
`Mod_LoadLeafs` is the same function without those lines, and `WinQuake/model.h` defines the
`SURF_` flags up to `SURF_DRAWBACKGROUND` 0x40 only. QS, which reads BSP2, removed the code
(`//johnfitz -- removed code to mark surfaces as SURF_UNDERWATER` in each of its
`Mod_ProcessLeafs_*` functions); GLQuake reads no BSP2, and `qs-bsp` applies GLQuake's rule to
BSP2 as it applies GLQuake's extent limit.

The flag changes only how GLQuake draws the face (`WinQuake/gl_rsurf.c`): The renderer treats it so:

- `R_RenderBrushPoly` draws it with `DrawGLWaterPoly`, warped, instead of `DrawGLPoly`.
- `R_DrawSequentialPoly` does not draw it as a normal lightmapped polygon.
- `R_BlendLightmaps` blends its lightmap with `DrawGLWaterPolyLightmap`.
- `R_RecursiveWorldNode` does not cull it when it faces away ("don't backface underwater surfaces,
  because they warp").
- `BuildSurfaceDisplayList` keeps its colinear vertices when `gl_keeptjunctions` is 0.

WinQuake warps the whole view instead, from the viewer's leaf, not a face's flag: `R_SetupFrame`
(`WinQuake/r_misc.c`) sets `r_dowarp = r_waterwarp.value && (r_viewleaf->contents <=
CONTENTS_WATER);`. Neither changes what the server or the editor reads from the map.

**Checked:** on 2026-10-16 id's `Mod_LoadBrushModel` in `WinQuake/model.c` and in
`WinQuake/gl_model.c` loaded `base`, `water-leaf`, `water-leaf-turb`, `solid-leaf-face` and
`contents-unknown`. Each was built unchanged from the pinned commit in the harness of the vectors'
README, for arm64 with Apple clang and for x86-64 with gcc 14.4. All four builds gave the face flags
the README records.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_LEAF_SIZE` | 28 | `WinQuake/bspfile.h`, `sizeof(dleaf_t)` |
| `BSP_CONTENTS_EMPTY` | -1 | `WinQuake/bspfile.h`, `CONTENTS_EMPTY` |
| `BSP_CONTENTS_SOLID` | -2 | `WinQuake/bspfile.h`, `CONTENTS_SOLID` |
| `BSP_CONTENTS_WATER` | -3 | `WinQuake/bspfile.h`, `CONTENTS_WATER` |
| `BSP_CONTENTS_SLIME` | -4 | `WinQuake/bspfile.h`, `CONTENTS_SLIME` |
| `BSP_CONTENTS_LAVA` | -5 | `WinQuake/bspfile.h`, `CONTENTS_LAVA` |
| `BSP_CONTENTS_SKY` | -6 | `WinQuake/bspfile.h`, `CONTENTS_SKY` |
| `BSP_NUM_AMBIENTS` | 4 | `WinQuake/bspfile.h`, `NUM_AMBIENTS`, `AMBIENT_WATER` 0 to `AMBIENT_LAVA` 3 |
| `SURF_UNDERWATER` | 0x80 | `WinQuake/gl_model.h`, `SURF_UNDERWATER` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `water-leaf`, `water-leaf-turb`,
`solid-leaf-face` and `contents-unknown` (BSP-12.6), with `base`, whose face only an empty
leaf lists; `contents-0`, `contents-0-submodel` and `contents-0-unnamed` (BSP-12.7).

## BSP-13 Marksurfaces

**Source:** `WinQuake/model.c`, `Mod_LoadMarksurfaces`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-13.1** The marksurfaces lump is a list of 16-bit face numbers, read as unsigned
  (as BSP-12.5); a leaf's faces are its `nummarksurfaces` entries from `firstmarksurface`.
- **BSP-13.2** A face number that is not below the number of faces fails with the error
  `Mod_ParseMarksurfaces: bad surface number` (fatal in id's engine).

## BSP-14 Edges and surfedges

**Source:** `WinQuake/bspfile.h`, `dedge_t`; `WinQuake/model.c`, `Mod_LoadEdges`,
`Mod_LoadSurfedges`, `CalcSurfaceExtents` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-14.1** An edge is 4 bytes: two unsigned 16-bit vertex numbers, `v[0]` and `v[1]`.
  Edge 0 is never used, because its number cannot be negated; `qbsp` writes it as a
  placeholder.
- **BSP-14.2** A surfedge is a signed 32-bit edge number. A value `e` of 0 or more uses edge
  `e` from `v[0]` to `v[1]`, so the face's vertex is `v[0]`; a negative value uses edge `-e`
  backwards, so the vertex is its `v[1]`.
- **BSP-14.3** A surfedge of -2147483648 has no positive counterpart and fails to load. id's
  code negates it, which is undefined; this spec fixes the answer as an error.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_EDGE_SIZE` | 4 | `WinQuake/bspfile.h`, `sizeof(dedge_t)` |
| `BSP_SURFEDGE_SIZE` | 4 | `WinQuake/model.c`, `Mod_LoadSurfedges`: `int` elements |

## BSP-15 Models

**Source:** `WinQuake/bspfile.h`, `dmodel_t`; `WinQuake/model.c`, `Mod_LoadSubmodels`,
`Mod_LoadBrushModel`, `RadiusFromBounds`; `WinQuake/sv_main.c`, `SV_SpawnServer`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 12 | `float[3]` | `mins` |
| 12 | 12 | `float[3]` | `maxs` |
| 24 | 12 | `float[3]` | `origin` |
| 36 | 16 | `int[4]` | `headnode` |
| 52 | 4 | `int` | `visleafs` |
| 56 | 4 | `int` | `firstface` |
| 60 | 4 | `int` | `numfaces` |

### Behaviour

- **BSP-15.1** A model is the 64-byte `dmodel_t`:
  - its bounds;
  - an origin;
  - the first node of hull 0 and first clipnode of hulls 1 to 3 in `headnode`;
  - the number of leaves with visibility (not counting leaf 0);
  - the range of faces drawn for it.
- **BSP-15.2** Model 0 is the world. Its `visleafs` sets the width of every visibility row
  (BSP-6.2).
- **BSP-15.3** Model `n` above 0 is the brush model named `*<n>`, which a brush entity
  uses through its `model` key. The server precaches the world as model 1 and `*<n>` as
  model `n + 1`.
- **BSP-15.4** On load each model's `mins` are lowered and `maxs` raised by 1 on every axis,
  and its radius is the length of the vector whose components are the larger absolute value
  of `mins[j]` and `maxs[j]`, after that change.
- **BSP-15.5** `origin` is read and not used by id's engine.
- **BSP-15.6** A BSP with no models fails to load. id's loader then leaves the world without
  bounds or hull heads; this spec fixes the answer as an error.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_MODEL_SIZE` | 64 | `WinQuake/bspfile.h`, `sizeof(dmodel_t)` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md): `base` has two models (BSP-15.1 to BSP-15.4).

## BSP-16 Compiler limits

**Source:** `WinQuake/bspfile.h`, `MAX_MAP_*`, `MAX_KEY`, `MAX_VALUE`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-16.1** The `MAX_MAP_` limits below are the sizes of `qbsp`'s and the other tools'
  arrays; id's engine checks none of them when it loads a BSP.
- **BSP-16.2** A BSP29 file cannot refer past what its fields hold:
  - a node child names node 0 to 32767 or leaf 0 to 32767 (BSP-7.2);
  - a clipnode child names clipnode 0 to 32767 (BSP-11.1);
  - an edge names vertex 0 to 65535 (BSP-14.1);
  - a face names plane and texinfo 0 to 32767 (BSP-9.8);
  - a node's faces and a marksurface name face 0 to 65535 (BSP-7.4, BSP-13.1).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_MAX_MAP_MODELS` | 256 | `WinQuake/bspfile.h`, `MAX_MAP_MODELS` |
| `BSP_MAX_MAP_BRUSHES` | 4096 | `WinQuake/bspfile.h`, `MAX_MAP_BRUSHES` |
| `BSP_MAX_MAP_ENTITIES` | 1024 | `WinQuake/bspfile.h`, `MAX_MAP_ENTITIES` |
| `BSP_MAX_MAP_ENTSTRING` | 65536 | `WinQuake/bspfile.h`, `MAX_MAP_ENTSTRING` |
| `BSP_MAX_MAP_PLANES` | 32767 | `WinQuake/bspfile.h`, `MAX_MAP_PLANES` |
| `BSP_MAX_MAP_NODES` | 32767 | `WinQuake/bspfile.h`, `MAX_MAP_NODES` |
| `BSP_MAX_MAP_CLIPNODES` | 32767 | `WinQuake/bspfile.h`, `MAX_MAP_CLIPNODES` |
| `BSP_MAX_MAP_VERTS` | 65535 | `WinQuake/bspfile.h`, `MAX_MAP_VERTS` |
| `BSP_MAX_MAP_FACES` | 65535 | `WinQuake/bspfile.h`, `MAX_MAP_FACES` |
| `BSP_MAX_MAP_MARKSURFACES` | 65535 | `WinQuake/bspfile.h`, `MAX_MAP_MARKSURFACES` |
| `BSP_MAX_MAP_TEXINFO` | 4096 | `WinQuake/bspfile.h`, `MAX_MAP_TEXINFO` |
| `BSP_MAX_MAP_EDGES` | 256000 | `WinQuake/bspfile.h`, `MAX_MAP_EDGES` |
| `BSP_MAX_MAP_SURFEDGES` | 512000 | `WinQuake/bspfile.h`, `MAX_MAP_SURFEDGES` |
| `BSP_MAX_MAP_TEXTURES` | 512 | `WinQuake/bspfile.h`, `MAX_MAP_TEXTURES` |
| `BSP_MAX_MAP_MIPTEX` | 0x200000 | `WinQuake/bspfile.h`, `MAX_MAP_MIPTEX` |
| `BSP_MAX_MAP_LIGHTING` | 0x100000 | `WinQuake/bspfile.h`, `MAX_MAP_LIGHTING` |
| `BSP_MAX_MAP_VISIBILITY` | 0x100000 | `WinQuake/bspfile.h`, `MAX_MAP_VISIBILITY` |
| `BSP_MAX_KEY` | 32 | `WinQuake/bspfile.h`, `MAX_KEY` |
| `BSP_MAX_VALUE` | 1024 | `WinQuake/bspfile.h`, `MAX_VALUE` |

## BSP-17 BSP2

**Source:** QS `Quake/bspfile.h`, `BSP2VERSION_2PSB`, `BSP2VERSION_BSP2`, `dl1node_t`,
`dl2node_t`, `dlclipnode_t`, `dledge_t`, `dlface_t`, `dl1leaf_t`, `dl2leaf_t`; QS
`Quake/gl_model.c`, `Mod_LoadBrushModel`, `Mod_LoadEdges`, `Mod_LoadFaces`,
`Mod_LoadMarksurfaces`, `Mod_LoadLeafs`, `Mod_LoadNodes`, `Mod_LoadClipnodes`;
ericw-tools `include/common/bspfile_q1.hh`, `BSP2VERSION`, `BSP2RMQVERSION`.

BSP2 widens the 16-bit fields of BSP29 to 32 bits so a map can exceed BSP-16's limits. It
has two variants, both read by QS and written by ericw-tools: `2PSB`, the first, from the
RMQ project, which QS calls "first iteration", and `BSP2`, which QS calls "sanitised
revision" and which also makes node and leaf bounds floats. id's engine rejects both by
BSP-1.2.

| Lump | BSP29 | `2PSB` | `BSP2` |
| --- | --- | --- | --- |
| Nodes | `dnode_t`, 24 | `dl1node_t`, 32: `int` children, `short` bounds, `unsigned int` faces | `dl2node_t`, 44: `int` children, `float` bounds, `unsigned int` faces |
| Clipnodes | `dclipnode_t`, 8 | `dlclipnode_t`, 12: `int planenum`, `int children[2]` | as `2PSB` |
| Edges | `dedge_t`, 4 | `dledge_t`, 8: `unsigned int v[2]` | as `2PSB` |
| Faces | `dface_t`, 20 | `dlface_t`, 28: `int` `planenum`, `side`, `firstedge`, `numedges`, `texinfo`, then `byte styles[4]`, `int lightofs` | as `2PSB` |
| Leaves | `dleaf_t`, 28 | `dl1leaf_t`, 32: `short` bounds, `unsigned int` marksurfaces | `dl2leaf_t`, 44: `float` bounds, `unsigned int` marksurfaces |
| Marksurfaces | `unsigned short`, 2 | `unsigned int`, 4 | as `2PSB` |

### Behaviour

- **BSP-17.1** A `2PSB` file's version field is the bytes `2PSB` (0x32 0x50 0x53 0x42, the
  32-bit value 0x42535032) and a `BSP2` file's is the bytes `BSP2` (0x42 0x53 0x50 0x32, the
  value 0x32505342). The header and directory are otherwise those of BSP-1.1.
- **BSP-17.2** The entities, planes, textures, vertexes, visibility, texinfo, lighting,
  surfedges and models lumps are those of BSP29; the other six use the structures in the
  table above, with the same fields in the same order, widened.
- **BSP-17.3** In both variants a node child or clipnode child is a signed 32-bit value read
  as BSP-7.2 and BSP-11.1, and edge vertex numbers, marksurface entries and a leaf's
  marksurface range are unsigned 32-bit.
- **BSP-17.4** A `2PSB` node or leaf keeps 16-bit integer bounds; a `BSP2` node or leaf has
  float bounds, `mins[3]` then `maxs[3]`.
- **BSP-17.5** **Withdrawn** 2026-10-16: it applied BSP-1 to BSP-15 to BSP2 whatever the
  loader, but the FitzQuake lineage's loader, the default, reads BSP2 by BSP-20; replaced by
  BSP-17.6.
- **BSP-17.6** id's WinQuake and GLQuake read no BSP2 (BSP-1.2); `crates/qs-bsp` reads it
  with every loader. With `BspLoader::WinQuake` or `BspLoader::GlQuake`, every rule of BSP-1
  to BSP-15 that does not concern a field's width applies to BSP2 unchanged. With
  `BspLoader::FitzQuake`, the default, BSP2 is read as QS reads it: those rules as BSP-20
  changes them, BSP-20.16 for node children and no limit on leaves (BSP-20.13).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_2PSB_VERSION` | 0x42535032 (`2PSB`) | QS `Quake/bspfile.h`, `BSP2VERSION_2PSB`; ericw-tools `BSP2RMQVERSION` |
| `BSP_BSP2_VERSION` | 0x32505342 (`BSP2`) | QS `Quake/bspfile.h`, `BSP2VERSION_BSP2`; ericw-tools `BSP2VERSION` |
| `BSP_2PSB_NODE_SIZE` | 32 | QS `sizeof(dl1node_t)` |
| `BSP_BSP2_NODE_SIZE` | 44 | QS `sizeof(dl2node_t)` |
| `BSP_2PSB_LEAF_SIZE` | 32 | QS `sizeof(dl1leaf_t)` |
| `BSP_BSP2_LEAF_SIZE` | 44 | QS `sizeof(dl2leaf_t)` |
| `BSP_BSP2_CLIPNODE_SIZE` | 12 | QS `sizeof(dlclipnode_t)` |
| `BSP_BSP2_EDGE_SIZE` | 8 | QS `sizeof(dledge_t)` |
| `BSP_BSP2_FACE_SIZE` | 28 | QS `sizeof(dlface_t)` |
| `BSP_BSP2_MARKSURFACE_SIZE` | 4 | QS `Mod_LoadMarksurfaces`: `unsigned int` elements |

## BSP-18 .lit files

**Source:** QS `Quake/gl_model.c`, `Mod_LoadLighting`; ericw-tools
`include/common/litfile.hh`, `litheader_t`, `LIT_VERSION`; `common/litfile.cc`.

A `.lit` file gives a map coloured light without changing the BSP: it sits beside the BSP
with the same name (`maps/e1m1.lit` for `maps/e1m1.bsp`) and holds an RGB triple for every
byte of the lighting lump. The format comes from LordHavoc's engines (QS's comment reads
"LordHavoc: check for a .lit file").

| Offset | Size | Type | Field |
| --- | --- | --- | --- |
| 0 | 4 | `char[4]` | `ident`: `QLIT` |
| 4 | 4 | `int` | `version`: 1 |
| 8 | 3 * `filelen` | `byte[3]` | red, green and blue for each lighting byte |

### Behaviour

- **BSP-18.1** A `.lit` file is the 4 bytes `QLIT`, a signed 32-bit version 1, and then 3 bytes,
  red, green and blue, for each byte of the BSP's lighting lump. They are in the same order, so
  `lightofs` (BSP-9.6) indexes it after multiplying by 3.
- **BSP-18.2** QS uses a `.lit` only when its size is exactly `8 + 3 * filelen` of the
  BSP's lighting lump; otherwise it prints `Outdated .lit file (<name> should be <n> bytes,
  not <m>)` and uses the BSP's own light.
- **BSP-18.3** A file that does not start with `QLIT` is ignored (`Corrupt .lit file (old
  version?), ignoring`), and one with another version is ignored (`Unknown .lit file version
  (<version>)`). ericw-tools also writes a version 0x00010001 holding one packed 32-bit
  `E5BGR9` HDR sample per lighting byte; QS does not read it, and this spec does not describe
  it further.
- **BSP-18.4** QS ignores a `.lit` found in a game directory of lower priority than the BSP
  (`ignored <name> from a gamedir with lower priority`), so a mod's BSP never takes the
  base game's `.lit`.
- **BSP-18.5** Without a usable `.lit`, each lighting byte stands for the grey triple of
  that value.
- **BSP-18.6** Only the FitzQuake lineage's loader reads a `.lit` (QS's `Mod_LoadLighting`,
  called from `Mod_LoadBrushModel`); id's WinQuake and GLQuake `Mod_LoadLighting` copy the
  lighting lump alone, so a map loaded by their rules is lit grey. `crates/qs-bsp` reads a
  `.lit` with `Lit::read`, apart from `Bsp::read`, whichever loader read the BSP; the caller
  decides whether it applies, as it does for a map the default loader read.
- **BSP-18.7** QS checks a `.lit` it finds in this order and stops at the first check that fails:
  the game directory's priority (BSP-18.4), the magic, the version (BSP-18.3), then the size
  (BSP-18.2). `Mod_LoadLighting` reads `if (path_id < loadmodel->path_id)` first, then `else if
  (data[0] == 'Q' && data[1] == 'L' && data[2] == 'I' && data[3] == 'T')`, `if (i == 1)` and `if
  (8+l->filelen*3 == com_filesize)`. So a `.lit` from a game directory of lower priority is ignored
  whatever it holds. Its message is printed with `Con_DPrintf`, which prints nothing unless the
  `developer` cvar is set (`if (!developer.value) return;`). The messages of BSP-18.2 and BSP-18.3
  are printed with `Con_Printf`, always.
- **BSP-18.8** A `.lit` QS ignores never stops the map loading. Each branch of BSP-18.7 that
  ignores the file frees it (`Hunk_FreeToLowMark(mark);`), prints its message and falls
  through to `// LordHavoc: no .lit found, expand the white lighting data to color`, the
  grey light of BSP-18.5; only the size check that passes returns early, after
  `loadmodel->lightdata = data + 8;`. `crates/qs-bsp`'s `mod_load_lighting` makes this
  choice for a map: the `.lit` used, or why it is ignored with QS's message, and never an
  error. For `BspLoader::WinQuake` and `BspLoader::GlQuake` it reads no `.lit` (BSP-18.6).
- **BSP-18.9** A `.lit` QS uses prints `<name> loaded` with `Con_DPrintf2`, which prints only
  when `developer` is 2 or more (`Con_DPrintf2("%s loaded\n", litfilename);`, and in
  `Quake/console.c` `if (developer.value >= 2)`). The game prints each line of BSP-18.7 and this
  one on its console through the print it names: `Con_Printf` always, `Con_DPrintf` when
  `developer` is not 0 and `Con_DPrintf2` when it is 2 or more, with the `developer` the game
  has as the map's light is read.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_LIT_MAGIC` | `QLIT` | QS `Mod_LoadLighting`; ericw-tools `litheader_t::v1_t::ident` |
| `BSP_LIT_VERSION` | 1 | ericw-tools `LIT_VERSION` |
| `BSP_LIT_HEADER_SIZE` | 8 | QS `Mod_LoadLighting`: `data + 8` |

### Test vectors

The lighting lump of these vectors is 4 bytes, `00 40 80 ff`, so a usable `.lit` is 20
bytes. "Priority" is the `.lit`'s game directory against the map's, as QS's `path_id`
compares them.

**Checked:** on 2026-10-16 QS's `Mod_LoadLighting`, copied unchanged from
sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` (the tarball of BSP-20's evidence,
SHA-256 `139d85c096ebec6b62425584be570daa5830323ff6eac6cd7ed94400bec3deba`), was built with the
system C compiler (Apple clang, arm64) with stubs for the engine around it: `COM_LoadHunkFile`
returning the vector's `.lit` and its path id, the hunk as `malloc`, `Con_Printf` printing,
`Con_DPrintf` printing with `developer` set, and `loadmodel` a `qmodel_t` of BSP29 named
`maps/a.bsp`. `Con_DPrintf2` was not stubbed, so the line BSP-18.9 adds for a used `.lit` is not in
the table. It printed each message and the light it kept; `mod_load_lighting` with
`BspLoader::FitzQuake` gave the same for every vector.

| Name | `.lit` | Priority | QS prints | Light |
| --- | --- | --- | --- | --- |
| `lit-used` | `QLIT`, version 1, 12 bytes of samples | Same | Nothing | The `.lit`'s samples |
| `lit-higher` | As `lit-used` | Higher | Nothing | The `.lit`'s samples |
| `lit-short` | As `lit-used` less its last byte (19 bytes) | Same | `Outdated .lit file (maps/a.lit should be 20 bytes, not 19)` | Grey |
| `lit-long` | As `lit-used` and one more byte (21 bytes) | Same | `Outdated .lit file (maps/a.lit should be 20 bytes, not 21)` | Grey |
| `lit-version-2` | As `lit-used` with version 2 | Same | `Unknown .lit file version (2)` | Grey |
| `lit-corrupt` | As `lit-used` starting `QLIX` | Same | `Corrupt .lit file (old version?), ignoring` | Grey |
| `lit-lower` | As `lit-corrupt` | Lower | `ignored maps/a.lit from a gamedir with lower priority` (developer only) | Grey |

## BSP-19 .ent files

**Source:** QS `Quake/gl_model.c`, `Mod_LoadEntities`, `external_ents`; QS `Quake/common.c`,
`COM_StripExtension`; QS `Quake/crc.c`, `CRC_Block`.

A shipped map has no `.map` source, so its entities are edited in the BSP's entity lump or in
a `.ent` file beside it, which engines descended from QS read in place of the lump. id's
engine reads only the lump.

### Behaviour

- **BSP-19.1** When its `external_ents` cvar is set (its default is `"1"`), QS looks for the entity
  text in `<map>@<crc>.ent` and then in `<map>.ent`. It uses the first it finds instead of the
  entity lump. `<map>` is the BSP's name with its extension removed by `COM_StripExtension` (the
  last `.` after the last `/` or `\`, and not the name's first byte). `<crc>` is `CRC_Block` (the
  CRC of PROGS-4) of the lump's first `filelen - 1` bytes, which leaves out the NUL `qbsp` writes
  (BSP-2.2), formatted with `%04x`; it is 0 for an empty lump.
- **BSP-19.2** QS ignores a `.ent` file found in a game directory of lower priority than the
  BSP's (`ignored <name> from a gamedir with lower priority`), as it does a `.lit`
  (BSP-18.4).
- **BSP-19.4** While it looks for a `.ent` (BSP-19.1), QS prints each name it tries with
  `Con_DPrintf2` (`Con_DPrintf2("trying to load %s\n", entfilename);`), then for the file it
  finds `Con_DPrintf("ignored %s from a gamedir with lower priority\n", entfilename);` or
  `Con_DPrintf("Loaded external entity file %s\n", entfilename);`. The game prints them on its
  console as BSP-18.9 does, after the startup configuration's output, and none while
  `external_ents` is 0.
- **BSP-19.3** This project writes edited entities in either place. A BSP is rewritten with the new
  text and a NUL as its entity lump and every other lump's bytes unchanged. The lumps are in the
  order of their offsets in the original file, each at an offset that is a multiple of 4. A `.ent`
  file is the text alone.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_ENT_EXTENSION` | `.ent` | QS `Mod_LoadEntities` |

## BSP-20 The FitzQuake lineage's loader

**Source:** QS `Quake/gl_model.c`, `Mod_Init`, `Mod_LoadBrushModel`, `Mod_LoadTextures`,
`Mod_LoadTexinfo`, `CalcSurfaceExtents`, `Mod_LoadFaces`, `Mod_LoadNodes_S`, `Mod_LoadNodes_L1`,
`Mod_LoadNodes_L2`, `Mod_ProcessLeafs_S`, `Mod_ProcessLeafs_L1`, `Mod_ProcessLeafs_L2`,
`Mod_LoadClipnodes`, `Mod_LoadMarksurfaces`, `Mod_LoadEntities`, `Mod_DecompressVis`;
`Quake/gl_model.h`, `SURF_*`, `msurface_t`, `mtexinfo_t`; `Quake/bspfile.h`, `TEX_MISSING`,
`BSPVERSION_VALVE`, `BSPVERSION_QUAKE64`; `Quake/quakedef.h`, `BSP29_VALVE`; `Quake/common.c`,
`q_strncasecmp` (sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). Compared with
`WinQuake/gl_model.c` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

FitzQuake, QuakeSpasm, Ironwail and vkQuake load maps by rules that depart from id's on
purpose, and modders test on them, so they are the editor's default
([ADR-0012](../adr/0012-bsp-loader-default.md)). `crates/qs-bsp` implements them as
`BspLoader::FitzQuake`, which `BspLoader::default()` returns, from this description; QS's code
is read, not ported. Each statement quotes QS and the GLQuake code it differs from, and says
what `qs-bsp` does. QS prints many messages without failing (`Con_Warning`, `Con_DWarning`,
`Con_Printf`, `Con_DPrintf`); only `Sys_Error` and `Host_Error` stop a load.

### Behaviour

- **BSP-20.1** **Withdrawn** 2026-11-11: it named BSP-20.2 to BSP-20.17 as the default
  loader's differences; BSP-20.2 is withdrawn and P5-11 adds version 30 (BSP-20.20, BSP-22);
  replaced by BSP-20.21.
- **BSP-20.2** **Withdrawn** 2026-11-11: it said `qs-bsp` reads Half-Life's version 30 with
  no loader; P5-11 (MAP-24) reads it with the FitzQuake lineage's; replaced by BSP-20.20.
- **BSP-20.3** A texture whose width or height is 0 leaves its slot empty:
  `if (mt->width == 0 || mt->height == 0)` then
  `Con_Warning ("Zero sized texture %s in %s!\n", mt->name, loadmodel->name);` and
  `continue;`, so a texinfo naming it has a missing texture (BSP-20.7). GLQuake loads it, with
  no pixels. `qs-bsp` leaves the slot `None`.
- **BSP-20.4** A texture whose width or height is not a multiple of 16 loads:
  `Con_Warning ("Texture %s (%d x %d) is not 16 aligned\n", mt->name, mt->width, mt->height);`
  where GLQuake has `Sys_Error ("Texture %s is not 16 aligned", mt->name);` (BSP-4.4).
- **BSP-20.5** QS copies only mip level 0, `pixels = mt->width*mt->height; // only copy the first
  mip, the rest are auto-generated`, from right after the 40-byte header. It never reads `offsets`
  except to see whether `offsets[0]` is 0 (`// an offset of zero indicates an external texture`). QS
  looks such a texture up in the WADs the world's `wad` key names when its `external_textures` cvar
  is set, and reads it from the BSP when none has it. Bytes past the end of the lump are not copied
  (`if (((byte*)(mt+1) + lump_bytes) > (mod_base + l->fileofs + l->filelen))`, then
  `Con_DPrintf("Texture %s extends past end of lump\n", mt->name);` and the count cut to what is
  left), so level 0 may be short or empty. GLQuake copies `mt->width*mt->height/64*85` bytes
  unchecked (BSP-4.5). `qs-bsp` keeps level 0's `width * height` bytes, cut at the end of the lump,
  as `Texture::pixels`, and reads only the BSP. `width * height` is a C `unsigned` product stored in
  an `int`; one over 2^31 - 1 would make QS copy a negative count, and this spec fixes the answer as
  an error.
- **BSP-20.6** A texture is a sky when its name starts with `sky` in any case:
  `if (!q_strncasecmp(tx->name,"sky",3)) //sky texture //also note -- was Q_strncmp, changed to match qbsp`
  in `Mod_LoadTextures` and the same test in `Mod_LoadFaces`, where GLQuake has
  `if (!Q_strncmp(mt->name,"sky",3))` (BSP-4.7, BSP-9.5). `q_strncasecmp` folds only ASCII
  `A` to `Z`. `qs-bsp` sets `Texture::sky` and the face flags of BSP-20.11 by this test.
- **BSP-20.7** `Mod_LoadTexinfo` never fails on `miptex`. QS allocates
  `loadmodel->numtextures = nummiptex + 2` slots, the last two the checkerboard textures
  `r_notexture_mip` and `r_notexture_mip2`, and has
  `if (miptex >= loadmodel->numtextures-1 || !loadmodel->textures[miptex])` then the
  checkerboard (`r_notexture_mip2` with `TEX_SPECIAL`, otherwise `r_notexture_mip`) and
  `out->flags |= TEX_MISSING;`
  (`#define TEX_MISSING		2		// johnfitz -- this texinfo does not have a texture`),
  keeping the file's flags. So a `miptex` greater than `nummiptex`, or naming an empty slot,
  is missing; a `miptex` equal to `nummiptex` names `r_notexture_mip` itself and is not; with
  an empty textures lump `nummiptex` is 0. GLQuake fails a `miptex` of `nummiptex` or more
  (BSP-8.3) and zeroes the flags of a missing texture (BSP-8.4). A negative `miptex` indexes
  before the array, which is undefined; this spec fixes the answer as BSP-8.3's error. QS's
  `mtexinfo_t` has no mip bias; `qs-bsp` still gives BSP-8.6's.
- **BSP-20.8** `CalcSurfaceExtents` starts the bounds at `mins[0] = mins[1] = FLT_MAX;` and `maxs[0]
  = maxs[1] = -FLT_MAX;` where GLQuake starts them at 999999 and -99999 (BSP-9.10), and compares in
  C, `if (val < mins[j])` and `if (val > maxs[j])`, so a NaN coordinate replaces neither (against
  BSP-9.12). A bound no coordinate replaced, as in a face with no edges, stays `FLT_MAX` or
  `-FLT_MAX`. `floor` or `ceil` of it divided by 16 is out of the `int` range. This spec takes the
  answer of the x86-64 build, whose conversion gives 0x80000000 as in BSP-9.13 (an arm64 build
  saturates instead and gives another answer). BSP-9.14 holds: QS's `msurface_t` has `short
  texturemins[2];` and `short             extents[2];`.
- **BSP-20.9** Each texture coordinate is computed in double precision in C's order,
  `val = ((double)v->position[0] * (double)tex->vecs[j][0]) + ((double)v->position[1] * (double)tex->vecs[j][1]) + ((double)v->position[2] * (double)tex->vecs[j][2]) + (double)tex->vecs[j][3];`,
  and rounded once to single precision when stored in `float val`; QS's comment above it says
  the calculation "needs to produce the same result that the light compiler does". GLQuake
  writes the same sum in `float`, which id's x86 build evaluates as BSP-9.11 says. The
  products are exact in both; the answers differ only when the order of the additions
  decides a rounding (vector `x87-order`). `qs-bsp` computes the double sum in C's order.
- **BSP-20.10** The limit on extents is 2000:
  `if ( !(tex->flags & TEX_SPECIAL) && s->extents[i] > 2000) //johnfitz -- was 512 in glquake, 256 in winquake`,
  where GLQuake has `s->extents[i] > 512 /* 256 */` (BSP-9.17). Extents are multiples of 16,
  so 1984 is the largest that loads without `TEX_SPECIAL` and 2016 the smallest that fails.
- **BSP-20.11** `Mod_LoadFaces` sets these flags by the texture's name, the first that applies,
  where GLQuake sets only the sky and liquid flags of BSP-9.5:
  - A name starting with `sky` in any case (BSP-20.6) gets `SURF_DRAWSKY | SURF_DRAWTILED`.
  - One starting with `*` or `!` (`else if (out->texinfo->texture->name[0] == '*' ||
    out->texinfo->texture->name[0] == '!') // warp surface`) gets `SURF_DRAWTURB`. It gets
    `SURF_DRAWTILED` only when the texinfo has `TEX_SPECIAL` (`if (out->texinfo->flags &
    TEX_SPECIAL)`). It gets `SURF_DRAWLAVA`, `SURF_DRAWSLIME` or `SURF_DRAWTELE` when the name
    starts, case included (`strncmp`), with `*lava` or `!lava`, `*slime` or `!slime`, `*tele` or
    `!tele`, otherwise `SURF_DRAWWATER`.
  - A name starting with `{` (`// ericw -- fence textures`) gets `SURF_DRAWFENCE`.
  - Otherwise a face whose texinfo's flags have `TEX_MISSING` (set by BSP-20.7 or stored in the
    file) gets `SURF_NOTEXTURE`, and `SURF_DRAWTILED` too when its `lightofs` is -1.

  A liquid's extents and `texturemins` stay as BSP-20.8 computes them, where GLQuake sets 16384 and
  -8192. So a liquid without `TEX_SPECIAL` keeps its lightmap (`Con_DPrintf ("Map has lit
  water\n")`) and BSP-10.2 applies to it. The values are QS's `Quake/gl_model.h`: `SURF_NOTEXTURE`
  0x100, `SURF_DRAWFENCE` 0x200, `SURF_DRAWLAVA` 0x400, `SURF_DRAWSLIME` 0x800, `SURF_DRAWTELE`
  0x1000, `SURF_DRAWWATER` 0x2000; `SURF_PLANEBACK` (BSP-9.1) is set as before.
- **BSP-20.12** No face gets `SURF_UNDERWATER`: each of QS's `Mod_ProcessLeafs_S`, `_L1` and
  `_L2` ends with `//johnfitz -- removed code to mark surfaces as SURF_UNDERWATER`, where
  GLQuake's `Mod_LoadLeafs` sets it (BSP-12.6).
- **BSP-20.13** A BSP29 file with more than 32767 leaves fails: `if (count > 32767)` then
  `Host_Error ("Mod_LoadLeafs: %i leafs exceeds limit of 32767.", count);` in
  `Mod_ProcessLeafs_S`, after the lump-size check. GLQuake has no limit, and neither have QS's
  BSP2 readers. `qs-bsp` gives `BspError::TooManyLeafs` with that message.
- **BSP-20.14** A BSP29 leaf's marksurface range and the marksurfaces lump are read as
  unsigned 16-bit values
  (`out->firstmarksurface = loadmodel->marksurfaces + (unsigned short)LittleShort(in->firstmarksurface); //johnfitz -- unsigned short`,
  and `j = (unsigned short)LittleShort(in[i]); //johnfitz -- explicit cast as unsigned short`
  in `Mod_LoadMarksurfaces`), where GLQuake's `LittleShort` gives a signed value. BSP-12.5 and
  BSP-13.1 already read them unsigned for every loader, so the loaders agree.
- **BSP-20.15** A BSP29 node child is read unsigned and is a node when it is below the node
  count, otherwise leaf 65535 minus it, and leaf 0 when that leaf does not exist:
  `p = (unsigned short)LittleShort(in->children[j]);`, `if (p < count)` a node, else
  `p = 65535 - p; //note this uses 65535 intentionally, -1 is leaf 0` and
  `if (p < loadmodel->numleafs)` that leaf, else
  `Con_Printf("Mod_LoadNodes: invalid leaf index %i (file has only %i leafs)\n", p, loadmodel->numleafs);`
  and `out->children[j] = (mnode_t *)(loadmodel->leafs); //map it to the solid leaf`. So a map
  of more than 32768 nodes can name nodes above 32767, which GLQuake reads as leaves (BSP-7.2,
  BSP-16.2). GLQuake uses a leaf that does not exist unchecked, and this spec fails it
  (BSP-1.8). `qs-bsp` writes the child it reads as BSP-7.2 does, node `n` as `n` and leaf `l`
  as `-1 - l`, so `Bsp::hull0` follows it.
- **BSP-20.16** A BSP2 node child is a node when it is below the node count and at least 0 (`2PSB`,
  `if (p >= 0 && p < count)`) or at least 1 (`BSP2`, `if (p > 0 && p < count)`). Otherwise it is
  leaf `-1 - child`, computed as `p = 0xffffffff - p;`. It is leaf 0 when that leaf does not exist,
  with the message of BSP-20.15. So a `BSP2` child of 0 is leaf 0, where BSP-17.3 reads node 0.
  `qs-bsp` writes the result as BSP-20.15 does.
- **BSP-20.17** A BSP29 clipnode child is read unsigned and is a clipnode when it is below the
  clipnode count, otherwise it less 65536, a negative contents value:
  `out->children[0] = (unsigned short)LittleShort(ins->children[0]);` then
  `if (out->children[0] >= count)` `out->children[0] -= 65536;`
  (`//johnfitz -- support clipnodes > 32k`). No BSP29 child fails, and a map of more than
  32768 clipnodes can name those above 32767. GLQuake reads the child signed and uses one past
  the clipnodes unchecked, which this spec fails (BSP-1.8). BSP2 clipnode children are read as
  BSP-17.3 says (QS: `//Spike: FIXME: bounds check`).
- **BSP-20.18** These differences change no result `qs-bsp` gives: QS also differs in these ways:
  - It loads the entities before the textures, and no entity text fails to load. It appends a NUL to
    the entity text, which BSP-2.2 already ends at the lump.
  - `Mod_DecompressVis` stops a run at the end of the row (`Mod_DecompressVis: output overrun on
    model`) and grows its row buffer, where id's writes past the row into a buffer of
    `MAX_MAP_LEAFS/8` bytes. BSP-6.3 keeps the row's bytes only, for every loader.
  - It warns about more than 32767 faces, nodes, clipnodes or marksurfaces, more than 8192
    `visleafs`, and a face of fewer than 3 edges.
  - Its messages for some lumps of the wrong size, and for a bad marksurface, name other functions
    (`Mod_ProcessLeafs: funny lump size in %s`, `Mod_LoadClipnodes: funny lump size in %s`,
    `Mod_LoadMarksurfaces: bad surface number`). `qs-bsp` gives id's message for every loader.
  - It reads the files beside the map that BSP-18 (`.lit`) and BSP-19 (`.ent`) describe, and a
    `.vis` file when its `external_vis` cvar is set. `Bsp::read` does not open these.
- **BSP-20.19** QS tells a leaf from a node as id does (BSP-12.7): its `Mod_SetParent` has `if
  (node->contents < 0)` `return;`, its `Mod_MakeHull0` `if (child->contents < 0)`, and its `mnode_t`
  and `mleaf_t` (`Quake/gl_model.h`) share the layout BSP-12.7 describes, with `out->efrags = NULL;`
  in each `Mod_ProcessLeafs_*` function. So a leaf whose `contents` is 0 or more crashes QS when node
  0's tree reaches it. It gives an undefined hull 0 child when only another model's nodes name it.
  That includes leaf 0 when BSP-20.15 or BSP-20.16 puts it in place of a leaf that does not exist.
  `qs-bsp` fails such a BSP with the default loader as with id's, after reading the children by
  BSP-20.15 and BSP-20.16.
- **BSP-20.20** **Withdrawn** 2026-12-04: it said every loader fails Quake 64's version; the default
  loader reads it as QS does; replaced by BSP-20.22. It read: QS's `Mod_LoadBrushModel` also accepts
  version 30 (`case BSPVERSION_VALVE:`, Half-Life's format) and `Q64 ` (`case BSPVERSION_QUAKE64:`,
  Quake 64's), and fails any other. `BspLoader::FitzQuake` reads version 30 as QS does (BSP-22).
  `BspLoader::WinQuake` and `BspLoader::GlQuake` fail it with BSP-1.2's error. Every loader fails
  `Q64 ` with BSP-1.2's error.
- **BSP-20.21** **Withdrawn** 2026-12-04: it listed the default loader's differences as BSP-20.3 to
  BSP-20.20 and BSP-22, before Quake 64's (BSP-25); replaced by BSP-20.23. It read:
  `BspLoader::FitzQuake` is the default loader. It loads a BSP by BSP-1 to BSP-17 except where
  BSP-20.3 to BSP-20.20 and BSP-22 say otherwise. Where QS, like id, uses an index or offset from
  the file without checking it, the answer this spec fixes for id's loaders holds.
- **BSP-20.22** QS's `Mod_LoadBrushModel` also accepts version 30 (`case BSPVERSION_VALVE:`,
  Half-Life's format, compiled in because `Quake/quakedef.h` has
  `#define BSP29_VALVE			// enable Half-Life map support`) and `Q64 `
  (`case BSPVERSION_QUAKE64:`, Quake 64's), and fails any other with
  `Mod_LoadBrushModel: %s has unsupported version number (%i)`. `BspLoader::FitzQuake`
  reads version 30 as QS does (BSP-22), and Quake 64's (BSP-25); `BspLoader::WinQuake` and
  `BspLoader::GlQuake` fail both with BSP-1.2's error, as id's loaders do.
- **BSP-20.23** `BspLoader::FitzQuake` is the default loader. It loads a BSP by BSP-1 to BSP-17
  except where BSP-20.3 to BSP-20.19, BSP-20.22, BSP-22 and BSP-25 say otherwise. QS, like id, uses
  some indexes and offsets from the file without checking them: a plane, texinfo, edge, vertex, face
  or marksurface range, a visibility or lighting offset, a texture's header. The answer this spec
  fixes for id's loaders then holds (BSP-1.6, BSP-1.8, BSP-4.6, BSP-6.5, BSP-10.2, BSP-14.3).
  `BspLoader::WinQuake` and `BspLoader::GlQuake` are unchanged.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_FITZ_MAX_SURFACE_EXTENT` | 2000 | QS `CalcSurfaceExtents`: `s->extents[i] > 2000` |
| `BSP_FITZ_MAX_LEAFS` | 32767 | QS `Mod_ProcessLeafs_S`: `if (count > 32767)` |
| `BSP_TEX_MISSING` | 2 | QS `Quake/bspfile.h`, `TEX_MISSING` |
| `SURF_NOTEXTURE`, `SURF_DRAWFENCE`, `SURF_DRAWLAVA`, `SURF_DRAWSLIME`, `SURF_DRAWTELE`, `SURF_DRAWWATER` | 0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000 | QS `Quake/gl_model.h` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md), the FitzQuake column:

- BSP-20.22: `version-30`;
- BSP-20.3: `texture-zero`;
- BSP-20.4: `not-aligned` and `texture-8x8`;
- BSP-20.6: `sky-upper`;
- BSP-20.7: `bad-miptex`, `miptex-past`, `missing-texture` and `no-textures`;
- BSP-20.8: `far-offset`, `no-edges` and `nan-vertex`;
- BSP-20.9: `double-sum` and `x87-order`;
- BSP-20.10: `extents-1984` and `extents-2016`;
- BSP-20.11: `turb`, `turb-lit`, `turb-lava`, `turb-slime`, `turb-tele`, `fence`, `texinfo-flag-2`
  and `missing-unlit`;
- BSP-20.12: `water-leaf` and its neighbours;
- BSP-20.13: `leafs-32768`;
- BSP-20.15: `nodes-32769` and `node-bad-leaf`;
- BSP-20.16: `bsp2-child-0` and `bsp2-bad-leaf`;
- BSP-20.17: `clipnode-past`;
- BSP-20.19: `contents-0`, `contents-0-submodel` and `contents-0-unnamed`.

### Evidence for BSP-20

**Checked:** on 2026-10-16 QS's `Quake/gl_model.c` and every header of its `Quake/` directory were
built with stubs for the rest of the engine, for x86-64 and for arm64 with gcc 14.4. They were
copied unchanged from the pinned commit (the tarball
`https://codeload.github.com/sezero/quakespasm/tar.gz/c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`,
SHA-256 `139d85c096ebec6b62425584be570daa5830323ff6eac6cd7ed94400bec3deba`; not committed). They
loaded every vector of the vectors' README and the 23 BSPs of LibreQuake's `lite` release. The
README records the harness and the results. `qs-bsp` with `BspLoader::default()` printed the same as
the x86-64 build for every input but `version-30` (then BSP-20.2; since P5-11 an agreement, BSP-22)
and the message of `bad-marksurface` (BSP-20.18); the arm64 build differed from the x86-64 build
only on `no-edges` (BSP-20.8).

The same two builds loaded the vectors of BSP-12.7 (2026-10-16): both stopped on `contents-0`
with a segmentation fault, loaded `contents-0-submodel` with node 1's front child in hull 0
-954437178, and loaded `contents-0-unnamed` with leaf 2's contents 0 (BSP-20.19).

## BSP-21 The leaf a point is in

**Source:** `WinQuake/model.c`, `Mod_PointInLeaf`; `WinQuake/snd_dma.c`,
`S_UpdateAmbientSounds`, which calls it for the listener's ambient levels (BSP-12.4)
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **BSP-21.1** `Mod_PointInLeaf (p, model)` finds the leaf holding the point `p`. It walks from the
  model's first node, while the node is not a leaf (`node->contents < 0` names a leaf). With `d =
  DotProduct (p,plane->normal) - plane->dist` in `float`, the walk goes to `children[0]` when `d >
  0`, else to `children[1]`. A point on a plane goes to the back. `crates/qs-bsp`'s
  `Bsp::point_in_leaf` walks node 0's tree, the world's, with each child read as BSP-7.2 writes it,
  and returns the leaf's index.
- **BSP-21.2** id's `Mod_PointInLeaf` stops the engine with `Sys_Error ("Mod_PointInLeaf: bad
  model")` for a model with no nodes. `Bsp::point_in_leaf` returns no leaf in two cases:
  - a BSP with no nodes;
  - a tree that does not reach a leaf within as many steps as it has nodes, a cycle id's loader does
    not reject and its walk would never leave.

## BSP-22 Half-Life's version 30

**Source:** QS `Quake/gl_model.c`, `Mod_LoadBrushModel`, `Mod_LoadTextures`,
`Mod_LoadLighting`, `Mod_LoadFaces`, under `#ifdef BSP29_VALVE`; `Quake/bspfile.h`,
`BSPVERSION_VALVE`; `Quake/quakedef.h`, `BSP29_VALVE`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). Requirement: MAP-24.

Half-Life's BSP is Quake's BSP29 with three changes: each texture carries its own palette,
the lighting is RGB, and a `sky` texture is no sky. QuakeSpasm, Ironwail and vkQuake load it
for QuakeC mods on Half-Life maps such as FreeHL and FreeCS. GoldSrc's own source is not a
porting upstream (`docs/porting.md`), so this section describes QS's loader, not Valve's:
`qs-bsp` reads what QS reads, with `BspLoader::FitzQuake` (BSP-20.22), from this description.
Each statement quotes QS and says what `qs-bsp` does. Writing version 30 is not planned.

### Behaviour

- **BSP-22.1** Version 30 is read with BSP29's layout: `case BSPVERSION_VALVE:` sets
  `bsp2 = false;` as `case BSPVERSION:` does, so every lump is read as BSP-1 to BSP-16 and
  BSP-20 read a BSP29 file's, the limit of 32767 leaves included (BSP-20.13).
  `Bsp::version` is `BspVersion::Valve`.
- **BSP-22.2** A texture in the BSP has a palette right after its four mip levels:
  `// valve textures have a color palette immediately following the pixels`,
  `palette_p = (byte *)(mt + 1) + pixels / 64 * 85;`. When the lump holds its first two bytes
  (`if ((palette_p + 2) <= (mod_base + l->fileofs + l->filelen))`) they are a little-endian
  count of colours, `colors = LittleShort (colors);`, and the palette is
  `palette += colors * 3;` bytes after the count's 2 (`palette = 2;`); otherwise it is the
  count's 2 bytes alone. A palette that runs past the lump is cut to what is left after the
  four mip levels: `palette = q_min(palette, q_max(0, lump_bytes - pixels / 64 * 85));`, with
  `lump_bytes` the bytes from the pixels to the end of the lump. QS copies those bytes beside
  the pixels (`memcpy ((byte *)(tx + 1) + pixels, palette_p, palette);`). `qs-bsp` gives them
  as `Texture::palette`: the count, then the RGB triples, cut at the end of the lump, with no
  conversion to the Quake palette; `Texture::pixels` is as BSP-20.5 says. Every other version's
  textures have no palette (`None`).
- **BSP-22.3** The lighting is already RGB: `// lightmap samples are already stored as rgb`,
  `memcpy (loadmodel->lightdata, mod_base + l->fileofs, l->filelen);`, and a face's
  `lightofs` is a byte offset into it, `out->samples = loadmodel->lightdata + lofs; // accounts
  for RGB light data`, where for BSP29 it is `lofs * 3` into the lighting QS expands to RGB.
  `qs-bsp` keeps `Bsp::lighting` as the lump's raw bytes; `Bsp::face_samples` gives three
  bytes, red, green and blue, for each sample from `lightofs`, and the bounds check of BSP-10.2
  counts three bytes a sample.
- **BSP-22.4** A texture named `sky` is no sky: QS loads it as a sky only
  `if (loadmodel->bspversion != BSPVERSION_VALVE && !q_strncasecmp(tx->name,"sky",3))`, so
  `Texture::sky` is false in a version 30 BSP. A face's flags still come from the name, as
  for every version: `Mod_LoadFaces` tests `!q_strncasecmp(out->texinfo->texture->name,"sky",3)`
  with no version check, so a face whose texture starts with `sky` gets `SURF_DRAWSKY` and
  `SURF_DRAWTILED` (BSP-20.11).
- **BSP-22.5** A texture whose first offset is 0 is external, `// an offset of zero indicates an
  external texture`. QS looks for it in the WADs the world's `wad` key names (`Mod_LoadWadTexture`).
  When none has it, QS reads it from the BSP as any other. Its pixels come from right after the
  40-byte header and its palette after them by BSP-22.2, each cut at the end of the lump. `qs-bsp`
  reads only the BSP (BSP-20.5), so it gives what QS gives when no WAD has the texture; reading WAD3
  files is P5-12's.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `BSP_VALVE_VERSION` | 30 | QS `Quake/bspfile.h`, `#define BSPVERSION_VALVE 30` |

### Test vectors

See [`vectors/bsp/`](vectors/bsp/README.md), "Half-Life's version 30": `version-30` (BSP-22.1),
`valve-palette`, `valve-palette-past` and `valve-palette-half` (BSP-22.2), `valve-rgb` (BSP-22.3), `valve-sky`
(BSP-22.4), `valve-external` (BSP-22.5).

## BSP-23 Writing BSP29 and BSP2

**Source:** `qutils/COMMON/BSPFILE.C`, `WriteBSPFile`, `AddLump` (id-Software/Quake-Tools@
`c0d1b91c74eb654365ac7755bc837e497caaca73`, read for description only, P4-22); the records'
layouts are BSP-1 to BSP-15's.

### Behaviour

- **BSP-23.1** A written BSP29 is the 124-byte header, version 29 and fifteen lump entries
  (BSP-1.1), then the lumps in the order `WriteBSPFile` adds them: planes, leafs, vertexes,
  nodes, texinfo, faces, clipnodes, marksurfaces, surfedges, edges, models, lighting,
  visibility, entities and textures. Each record is little-endian, as BSP-1 to BSP-15 read it.
- **BSP-23.2** Each lump's entry gives its offset and its length, and its bytes are followed by
  NUL bytes to a multiple of four, as `AddLump` writes `(len+3)&~3` bytes; the next lump starts
  after them.
- **BSP-23.3** A file whose size, an offset or a length would not fit a signed 32-bit integer is
  refused.
- **BSP-23.4** A written `BSP2` is BSP-23.1 to BSP-23.3 with the version field `BSP2`
  (BSP-17.1) and the nodes, clipnodes, edges, faces, leaves and marksurfaces in BSP-17's
  `dl2node_t`, `dlclipnode_t`, `dledge_t`, `dlface_t`, `dl2leaf_t` and `unsigned int` layouts;
  the lump order is BSP-23.1's. id wrote no BSP2, so the order is ours; BSP-1.1's directory
  makes it immaterial to a reader.
- **BSP-23.5** In a written BSP29, a node or leaf bound is the float converted to a 16-bit integer
  toward zero, as qbsp assigns a float to a `short` (QBSP-13.5). Two kinds of value refuse the file,
  naming its lump, where `BSP2` holds them in 32 bits:
  - a bound whose truncated value no 16-bit integer holds, NaN included;
  - a value a 16-bit field cannot hold (a signed node or clipnode child, plane number, side, edge
    count or texinfo; an unsigned face range, marksurface range, marksurface or edge vertex).

## BSP-24 BSPX lumps

**Source:** ericwa/ericw-tools@`36eec1da2a194467e6baac2f444c2dd04b57d266`, `common/bspfile.cc`,
`LoadBSPFile`, `write_bspx`; `include/common/bspxfile.hh`, `bspx_header_t`, `bspx_lump_t`. id's
tools and engine know nothing of it: a BSP with BSPX lumps is one id's loader reads as it is. Nor do
the preview host's reference engines at their pinned commits (`docs/porting.md`): QuakeSpasm
(`c9c8ee98`), Ironwail (`08d57813`) and vkQuake (`27789d73`) have no `BSPX` in their source. They
read light only from the BSP's lighting lump and a `.lit` beside it (BSP-18.4). So the game reads no
BSPX lighting lump (`LMSHIFT`, `DECOUPLED_LM`, `RGBLIGHTING`, `LIGHTINGDIR`, `LIGHTGRID_OCTREE`,
`LIGHTGRIDS`) either. Checked 2026-12-05.

### Behaviour

- **BSP-24.1** A BSP may carry named lumps after its own, a BSPX directory. It is looked for
  after the end of the last of the BSP's lumps, whatever their order, at the next multiple of
  four ("bspx header is positioned exactly+4align at the end of the last lump position
  (regardless of order)", `bspxofs = (bspxofs + 3) & ~3`). It starts with the four bytes
  `BSPX` and a 32-bit count of lumps (`bspx_header_t`).
- **BSP-24.2** Each entry after the header is 32 bytes: a name of 24 bytes ending in NUL, a
  32-bit offset from the start of the file and a 32-bit length (`bspx_lump_t`). A lump read
  again under a name takes the place of the first (`transfer`).
- **BSP-24.3** A file too short for the header, or whose bytes there are not `BSPX`, has no
  BSPX lumps (`WARNING: invalid BSPX header`). An entry past the end of the file, or whose
  offset or offset and length reach past it, ends the reading, the lumps before it kept
  (`WARNING: invalid BSPX lump at index N`).
- **BSP-24.4** Written, the directory follows the BSP's lumps at a multiple of four. It is the
  header, an entry for each lump, then each lump's bytes followed by NUL bytes to a multiple of four
  (`if (x.second.size() % 4) stream <= padding_n(4 - (x.second.size() % 4))`). Each entry is given
  its lump's offset and length. A name is cut to 23 bytes (`std::min(x.first.size(),
  lump.lumpname.size() - 1)`). With no lump nothing is written. ericw-tools writes the lumps in its
  map's order; here they are written in the order they were read or set.

## BSP-25 Quake 64's version

**Source:** QS `Quake/gl_model.c`, `Mod_LoadBrushModel`, `Mod_LoadTextures`,
`Mod_CheckAnimTextureArrayQ64`, `Mod_LoadWadTexture`, `Mod_LoadLighting`, `Mod_LoadFaces`;
`Quake/bspfile.h`, `BSPVERSION_QUAKE64`, `miptex64_t`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

The rerelease's Quake 64 maps are BSP29 with three changes: the version, a `shift` in each
texture's header, and light samples of 16 bits packing red, green and blue. QS loads them
with the FitzQuake lineage's loader; `qs-bsp` reads them with `BspLoader::FitzQuake`
(BSP-20.22), and each statement quotes QS and says what `qs-bsp` does.

### Behaviour

- **BSP-25.1** The version is `#define BSPVERSION_QUAKE64 (('Q' << 24) | ('6' << 16) | ('4'
  << 8) | ' ')`, read with `LittleLong`, so the file's first four bytes are ` 46Q`. It is read with
  BSP29's layout: `case BSPVERSION_QUAKE64:` sets `bsp2 = false;`. `Bsp::version` is
  `BspVersion::Quake64`.
- **BSP-25.2** A texture's header is `miptex64_t`: `char name[16]; unsigned width, height;
  unsigned shift; unsigned offsets[MIPLEVELS];`, 44 bytes. QS reads it first as a `miptex_t`,
  so "`from_wad = mt->offsets[0] == 0;`" tests the `shift`: a texture whose shift is 0 is
  looked for in the WADs (BSP-22.5, WAD3-4.3), and one a WAD gives has "`tx->shift = 0;`".
  Otherwise "`tx->shift = LittleLong (mt64->shift); memcpy ( tx+1, mt64+1, pixels);`": the
  pixels start 44 bytes into the header, while BSP-20.5's cut at the end of the lump measures
  from 40 (`((byte*)(mt+1) + lump_bytes) > (mod_base + l->fileofs + l->filelen)`), so up to 4
  bytes after the lump, the file's next, are copied. `qs-bsp` gives `Texture::shift`, the
  offsets of the 44-byte header as `Texture::offsets`, and as `Texture::pixels` the bytes QS
  copies, cut at the end of the file.
- **BSP-25.3** A texture whose width or height is not a multiple of 16 loads with no warning
  (`if (loadmodel->bspversion != BSPVERSION_QUAKE64) Con_Warning (...)`), and a WAD's such
  texture is passed over with none, the BSP's used (`Mod_LoadWadTexture` returns `NULL`).
- **BSP-25.4** A primary animation with a gap is no animation:
  "`if (loadmodel->bspversion == BSPVERSION_QUAKE64 && !Mod_CheckAnimTextureArrayQ64(anims,
  maxanim)) continue; // Just pretend this is a normal texture`", where BSP-4.9 fails it. Only
  the primary frames are checked, so a gap in the alternate frames still fails with
  `Missing frame <i> of <name>`.
- **BSP-25.5** The lighting is 16 bits a sample, "`// RGB lightmap samples are packed in
  16bits.`": for each of the `l->filelen / 2` samples, bytes `q64_b0` and `q64_b1`, red is
  `q64_b0 & 0xf8`, green `((q64_b0 & 0x07) << 5) + ((q64_b1 & 0xc0) >> 5)` and blue
  `(q64_b1 & 0x3f) << 2`, each stored in a byte; an odd last byte is left out. A `.lit` is
  looked for first and, when used, gives the light as for any version (BSP-18).
  `BspVersion::lightdata` unpacks them, and `Bsp::light_data` gives QS's `lightdata`.
- **BSP-25.6** A face's `lightofs` is halved before it is tested,
  "`lofs /= 2; // Q64 samples are 16bits instead 8 in normal Quake`", then
  "`if (lofs == -1) out->samples = NULL;`" and "`out->samples = loadmodel->lightdata + (lofs *
  3);`". C's division goes toward zero, so a `lightofs` of -1 becomes 0, a face with samples
  from the first; -2 and -3 become -1, no samples. The flags of BSP-20.11 that ask whether a
  face has samples see the halved value. `BspVersion::lofs` gives it, the samples start
  `2 * lofs` bytes into the lump, and the bounds check of BSP-10.2 counts two bytes a sample.

## BSP-26 External `.vis` files

**Source:** QS `Quake/gl_model.c`, `Mod_FindVisibilityExternal`, `Mod_LoadVisibilityExternal`,
`Mod_LoadLeafsExternal`, `Mod_ProcessLeafs_S`, `Mod_LoadBrushModel`, `external_vis`; QS
`Quake/common.c`, `COM_FileBase`, `COM_SkipPath`; at
sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`.

A `.vis` file holds visibility and leaves made for a map apart from its BSP (the "vispatch"
format), so a map compiled without vis can be given it. id's engine has none of it.

### Behaviour

- **BSP-26.1** QS reads a `.vis` file only for a BSP29 map (`mod->bspversion == BSPVERSION`) that is
  the running server's map (`sv.modelname[0] && !q_strcasecmp(loadname, sv.name)`), while its
  `external_vis` cvar is set (`{"external_vis", "1", CVAR_ARCHIVE}`). It opens
  `maps/<loadname>.vis`, `loadname` the map's `COM_FileBase` (the name between its last `/` or `\`
  and its last `.`, cut to 31 bytes, and `?model?` when that is shorter than 2 bytes). When that is
  not on the search path it opens `<gamedir>.vis`, the last component of `com_gamedir`
  (`COM_SkipPath`) in a buffer of `MAX_QPATH` (64) bytes. The game reads it for Quake's maps, not
  QuakeWorld's, whose server is qwsv's and reads none. A map put in place by a swap (BRIDGE-4.17) is
  a new build with its own visibility, and is not given the `.vis`.
- **BSP-26.2** A `.vis` file is a run of entries. An entry is a 36-byte header (`vispatch_t`,
  `VISPATCH_HEADER_LEN`): the map's name in 32 bytes (`char mapname[32]`), then a signed
  32-bit little-endian length of the data that follows. The name is a C string; one with no
  NUL in its 32 bytes runs on into the length's bytes, and this project ends it at the header's
  end.
- **BSP-26.3** `Mod_FindVisibilityExternal` prints `trying to open external vis file`, and `<maps
  file> not found, trying <gamedir file>` before the second name, then `external vis not found` when
  neither is found. A file from a game directory of lower priority than the map's is ignored
  (`ignored <name> from a gamedir with lower priority`), as a `.lit` is (BSP-18.4); otherwise it
  prints `Found external VIS <name>`. It reads headers from the file's start:
  - A length of 0 or less ends the search with nothing more printed (`/* bad entry -- don't trust
    the rest. */`).
  - A name equal to `COM_SkipPath` of the map's name, ASCII case aside (`q_strcasecmp`), is the
    entry.
  - Otherwise the next header is the length past this one's end.

  A header that cannot be read whole ends it with `<map>.bsp not found in <name>`. A found entry
  prints `found valid external .vis file for map`. Every line goes through `Con_DPrintf`, and the
  game prints them on its console as BSP-18.9 says, after the `.lit`'s line.
- **BSP-26.4** An entry's data is the visibility, then the leaves, each a signed 32-bit length
  and that many bytes. `Mod_LoadVisibilityExternal` returns none for a length it cannot read,
  a length of 0 or less, or a short read; it prints `...<n> bytes visibility data` before
  reading the bytes. Only after visibility does `Mod_LoadLeafsExternal` read the leaves the
  same way, printing `...<n> bytes leaf data`.
- **BSP-26.5** With both read, the entry's visibility and leaves take the place of the map's lumps.
  The leaves are read by `Mod_ProcessLeafs_S`, BSP29's 28-byte leaves. Its `Sys_Error` for a size
  not a multiple of 28 and `Host_Error` for more than 32767 leaves stop the load. Then the nodes are
  read against them (BSP-20.15), as `goto visdone;` goes on to `Mod_LoadNodes`. `Mod_ProcessLeafs_S`
  checks no visibility offset or marksurface range; this project checks them as it does the map's
  own (BSP-6.5), and fails the load on one out of range where QS reads out of bounds.
  `Bsp::with_external_vis` does this, and the game's server collision, PVS and leaf contents use the
  result before the map's entities spawn.
- **BSP-26.6** When either is not read, QS prints `External VIS data failed, using standard
  vis.` and loads the map's own visibility and leaves.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `VISPATCH_HEADER_LEN` | 36 | QS `#define VISPATCH_HEADER_LEN 36` |
| `VIS_EXTENSION` | `.vis` | QS `Mod_FindVisibilityExternal` |
