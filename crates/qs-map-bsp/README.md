# qs-map-bsp

Compiles a `.map` to a BSP, the portal file `vis` reads and the leak file, as id's `qbsp`
does: brushes loaded and grown for the clipping hulls, CSG, the BSP tree, portals, the outside
fill, face merging, T-junctions and the BSP written. `qbsp` is in `qutils/`, not a portable
upstream until the license review rules on it (P4-22), so it is described from its source in
[`qbsp.md`](../../docs/spec/qbsp.md) and run as an oracle; no code is ported from it.

- **`Compiler::compile`** takes the map's bytes and an optional WAD2 for the textures lump and
  gives a `Compiled`: the BSP, the portal file when the outside was filled, the leak file once
  an entity stands in empty space, and the warnings qbsp would have printed.
- **`Dialect::Id`** is qbsp exactly: its parser, its fixed-size tables and its errors. On the
  corpus it gives BSP and portal files byte-identical to qbsp's. Single-precision `vec_t`,
  double-precision epsilons, `Q_rint`, `VectorMA` and qbsp's linked-list orders are kept as the
  spec states them.
- **`Dialect::Extended`**, the default, is ericw-tools' qbsp for Quake, ported cleanly from
  `ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266` under
  [ADR-0023](../../docs/adr/0023-ericw-tools-porting-upstream.md) into `src/extended/`
  ([design](../../docs/design/extended-qbsp.md)): Valve 220 maps and external map instances,
  double precision, a brush BSP built from the brushes as Quake II's qbsp builds it, the fill
  from the void, faces from the visible brush sides, T-junctions fixed by minimum-weight
  triangulation, and BSP29 when every value fits it, else `BSP2` (QBSP-14, QBSP-15). It shares
  none of the id dialect's pipeline.

- **Layer:** L4 bridges. It depends on `qs-map` to read the map, `qs-bsp` to write the BSP,
  `qs-wad` for the textures and `qs-units` (L0) for `Vec3`, the points and normals of the id
  dialect, and `Bounds`, the box a tree and its portals are built in. qbsp's double-precision
  `VectorLength`, `VectorNormalize` and `VectorMA` stay in `math.rs` beside it. The extended
  dialect works in `f64`, as ericw-tools' qbsp does: its points are `DVec3` and its boxes
  `DBounds`.
- **Threads:** the extended dialect builds its trees, their portals and its T-junction fix on
  a `rayon` pool of the machine's threads, as ericw-tools builds them on TBB's: a brush BSP
  forks at every node, which only a work-stealing pool keeps every thread busy with. The
  output is the same on any number of threads. On LibreQuake's `lq-e1m1` the compile takes
  2.05 s on the reference Mac, ericw-tools' qbsp 2.25 s (`docs/perf-budgets.md`).
- **Spec sections:** QBSP-1 to QBSP-15 in [`qbsp.md`](../../docs/spec/qbsp.md); BSP-23 in
  [`bsp.md`](../../docs/spec/bsp.md) for the file it writes; MAP-1 to MAP-7 in
  [`map.md`](../../docs/spec/map.md) for what it reads.
- **Shipped:** yes.

## Differential result

A recorded local run on 2026-11-12: id's qbsp, built from `qutils/` at the commit
`qbsp.md` pins, and the id dialect each compiled 133 `.map` files, the LibreQuake maps
(`lq_*`, `lqdm*`, `b_*`, `prefab_*` and the rest) and the progs_dump test maps (`pd_*`), and
the outputs were compared with `cmp`. The 9 maps qbsp compiles gave byte-identical BSPs and
portal files, and the other 124 stopped with the error qbsp stopped with (qbsp leaves the
files it wrote before stopping, a portal file for one of them; the id dialect gives only the
error). The extended
dialect compiled all 133, 11 of them as `BSP2`. The map differential (P6-07) runs the same
comparison in CI.

`cargo run --release -p xtask -- map-diff` on 2026-11-13 compared the extended dialect with
ericw-tools' qbsp on the 26 maps of the map corpus and the two fixtures: 0 of 2000 sampled
traces differ in any hull, leaks and entities agree on every map, and face counts are within a
few percent (lq-e2m5 46409 against 46450). The nightly Differential workflow runs it.
