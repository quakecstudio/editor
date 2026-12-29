# qs-bsp

Reads and writes `.bsp` files, the compiled maps that the game loads. A `.bsp` holds the map's walls, its textures,
its light, and which parts of the map can be seen from where.

- **Layer:** L0 formats.
- **Spec sections:** [`bsp.md`](../../docs/spec/bsp.md), and WAD3-4 of [`wad3.md`](../../docs/spec/wad3.md).
- **Ported from:** id's `model.c` and `world.c`. The parts that follow QuakeSpasm are written from its behaviour.

## Reading

`Bsp::read` does what the engine's loader does: it checks the file, and works out what the engine works out, such as
the size of each face's light. A bad file gives a `BspError` with id's own message.

Engines do not agree on which maps are good, so you say whose rules to use with a `BspLoader`:

| Loader | Rules |
| --- | --- |
| `FitzQuake` | QuakeSpasm, Ironwail and vkQuake. This is the default, because people play with these ([ADR-0012](../../docs/adr/0012-bsp-loader-default.md)) |
| `WinQuake`, `GlQuake` | id's own two engines, to answer whether a map runs there |

`BspVersion` lists the formats: Quake's own, the two larger ones for big maps (`2PSB` and `BSP2`), Half-Life's and
Quake 64's.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Bsp`, `BspLoader`, and each part of a map |
| `write.rs` | `BspFile`, which writes a map. The compiler [`qs-map-bsp`](../qs-map-bsp/README.md) uses it |
| `lit.rs` | `.lit` files, which add coloured light |
| `ent.rs` | `.ent` files, which replace a map's entities |
| `vis_file.rs` | `.vis` files, which add what can be seen from where |
| `wads.rs` | Textures that are in a WAD and not in the map |
| `bspx.rs` | Extra data that tools add after the end |
| `md4.rs` | The checksum that QuakeWorld compares maps with |

`replace_entities` writes a map with new entities and leaves the rest as it was. That is how a map with no `.map` file
is edited.

## Tests

Any bytes give an answer or an error, with every loader. `cargo xtask fuzz qs-bsp` feeds it random bytes.

The reader was compared with id's `model.c` and QuakeSpasm's `gl_model.c`, each built from its own source, on the
examples in [`vectors/bsp/`](../../docs/spec/vectors/bsp/README.md) and on the 23 maps of LibreQuake's `lite` release.
It agreed with them, but for the differences that BSP-20 of [`bsp.md`](../../docs/spec/bsp.md) lists.
