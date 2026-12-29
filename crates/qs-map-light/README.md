# qs-map-light

The last of the three map compilers. It works out how much light falls on each wall and floor, and stores that in the
`.bsp` as small pictures, called **lightmaps**. Coloured light goes in a `.lit` file beside it.

- **Layer:** L4 bridges.
- **Spec sections:** [`light.md`](../../docs/spec/light.md), and BSP-18 of [`bsp.md`](../../docs/spec/bsp.md).

## Two compilers in one

As in [`qs-map-bsp`](../qs-map-bsp/README.md), there are two ways to work:

| Dialect | What it does | Place |
| --- | --- | --- |
| Extended, the default | What ericw-tools' `light` does: sunlight, light from the sky and from glowing walls, light that bounces, soft corners, and shadows from doors and fences. It is ported ([ADR-0025](../../docs/adr/0025-ericw-tools-vis-and-light.md)) | `extended/` |
| id | Exactly what id's `light` does. It is written from the spec | The other files |

## Using it

`Light::run` takes a `.bsp` and gives a `Lighted`. `Sampling` says how many points are measured for each dot of a
lightmap: more gives smoother shadows and takes longer.

`Light::run_with` also takes files that are not in the `.bsp`, as `Extras`: what the first compiler wrote for this
one, the game's colours, and the list of textures that glow. `LightOptions::parse` reads the options of ericw-tools'
command line.

## How the extended one lights a map

1. `scene.rs` reads the walls, and `lights.rs` reads the lights. `keys.rs` and `options.rs` read the settings, which
   come from the map or the command line.
2. `sun.rs`, `surflight.rs` and `bounce.rs` add the lights that are not entities: the sun and sky, glowing walls, and
   light that bounces off other walls.
3. For each face, `points.rs` picks the places to measure and `phong.rs` says which way each one faces.
4. `shade.rs` adds up what each light gives there. `rays.rs` says whether something is in the way, and `dirt.rs`
   darkens corners.
5. `output.rs` turns the sums into bytes, and `save.rs` puts them in the `.bsp` and the `.lit`.

The other files are for one option or one kind of light each. The first line of each says which.

## The id one, and the rest

| Place | What is there |
| --- | --- |
| `lib.rs` | `Light`, its settings and its errors |
| `entities.rs`, `face.rs`, `trace.rs`, `lump.rs` | id's way: reading the lights, lighting a face, looking for walls in between, and writing the file |
| `preview.rs` | How far each light reaches, for the map editor to draw |

Faces are lit on every processor and written in order, so the result is always the same.

## Tests

`cargo run --release -p xtask -- light-diff` lights whole maps with the real tools and with this crate. The id way
must give the same bytes. The extended way must be very close, and not equal, because ericw-tools leaves its rays to
another library. LIGHT-11.9 says how close.
