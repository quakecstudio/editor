# qs-map-vis

The second of the three map compilers. For each part of a map, it works out which other parts can be seen from there.
The game draws only those, and that is what made Quake quick enough. It also sets how loud water and sky sound in each
part.

It reads the `.bsp` and the portal file from [`qs-map-bsp`](../qs-map-bsp/README.md). A **portal** is the opening
between two parts of the map that touch.

- **Layer:** L4 bridges.
- **Spec sections:** [`vis.md`](../../docs/spec/vis.md).
- **Ported from:** ericw-tools ([ADR-0025](../../docs/adr/0025-ericw-tools-vis-and-light.md)), for what the extended
  compiler does. What id's `vis` does is written from the spec.

## Using it

`Vis::run` takes the two files and gives the new `.bsp`. There are two `Mode`s:

- **Fast** counts a part as seen if there is any way to it through portals that face the right way. The result is too
  generous, but it is quick. Use it while you build.
- **Full** follows the view through each portal, and narrows it by the edges of the ones before. It can take long. Use
  it for a map that you give to players.

`Vis::flowing_as` chooses whether id's rules are followed or ericw-tools'. The result is the same on any number of
processors.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Vis`, `Mode` and `Level` |
| `portals.rs` | Reading the portal file: id's `PRT1`, or ericw-tools' `PRT2` |
| `flow.rs` | Following the view from portal to portal |
| `lump.rs` | Packing the answer into the `.bsp`, and the sound levels |
| `winding.rs` | The shapes of the portals, and cutting them |
