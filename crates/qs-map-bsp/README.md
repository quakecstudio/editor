# qs-map-bsp

The first of the three map compilers. It turns a `.map`, which an editor saves, into a `.bsp`, which the game loads.
Then [`qs-map-vis`](../qs-map-vis/README.md) works out what can be seen from where, and
[`qs-map-light`](../qs-map-light/README.md) adds the light.

- **Layer:** L4 bridges.
- **Spec sections:** [`qbsp.md`](../../docs/spec/qbsp.md), and BSP-23 of [`bsp.md`](../../docs/spec/bsp.md).
- **Design:** [`extended-qbsp.md`](../../docs/design/extended-qbsp.md).

## Two compilers in one

`Compiler::compile` works in one of two ways, and they share almost no code:

| `Dialect` | What it does | Place |
| --- | --- | --- |
| `Extended`, the default | What ericw-tools' `qbsp` does, which most mappers use today. It reads Valve 220 maps and writes the larger `BSP2` when a map needs it. It is ported ([ADR-0023](../../docs/adr/0023-ericw-tools-porting-upstream.md)) | `extended/` |
| `Id` | Exactly what id's `qbsp` does, with its limits and its errors. It is written from the spec | The other files |

The result is a `Compiled`: the `.bsp`, the portal file that the next compiler reads, and the warnings. If the map
has a **leak**, there is no portal file. A leak is a gap in the walls between the inside and the empty space around the
map. `Compiled` then has a trail of points that leads out through the gap, for the map editor to draw.

## How a map is compiled

Both ways take the same steps, for the world and for each moving part such as a door:

1. **Read the brushes.** They are read once more for each size of thing that moves, each time a little bigger. The
   game then moves a point through the bigger ones, which is quicker than moving a box.
2. **Cut away what overlaps.**
3. **Build the tree.** The space is cut in two by a wall, and each half again, until every piece is solid or empty.
4. **Find the portals.** A portal is the opening between two empty pieces that touch.
5. **Fill the outside.** Whatever no entity can reach becomes solid. If an entity can reach the outside, that is a
   leak.
6. **Join the faces** into bigger ones, and mend the corners where three meet, so that no cracks show.
7. **Write the file.**

| Step | `Id` | `Extended`, under `extended/` |
| --- | --- | --- |
| The run as a whole | `compile.rs` | `process.rs` |
| Brushes | `brush.rs` | `map.rs`, `brush.rs` |
| Overlaps | `csg.rs` | `chop.rs` |
| The tree | `tree.rs` | `tree.rs` |
| Portals | `portals.rs`, `prt.rs` | `portals.rs`, `prt.rs` |
| The outside | `outside.rs` | `outside.rs` |
| Faces and corners | `merge.rs`, `tjunc.rs` | `faces.rs`, `tjunc.rs` |
| The file | `output.rs` | `output.rs` |

`light_flags.rs` has what `qs-map-light` needs to know and the `.bsp` cannot hold.

## Things to keep in mind

- `Id` works in `f32` and `Extended` in `f64`, as the tools do. The order of the sums matters.
- `Extended` uses every processor. The result is the same with any number of them.

## Tests

`cargo run --release -p xtask -- map-diff` compiles whole maps with the real tools and with this crate, and compares
them. `Id` gives the same files as id's `qbsp`, byte for byte. `Extended` agrees with ericw-tools on the leaks, the
entities and where things bump into walls. The number of faces differs by a few in a hundred.
