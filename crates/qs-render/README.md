# qs-render

Draws the game with the graphics card: the map, the monsters, the sparks and the status bar. The map editor and the
game window both draw with it, so a map looks the same in each.

It draws what [`qs-client`](../qs-client/README.md) says there is to see. It knows nothing of the server or of the
game's rules.

- **Layer:** L7 UI.
- **Spec sections:** [`render.md`](../../docs/spec/render.md), PART-3 of
  [`particles.md`](../../docs/spec/engine/particles.md), HUD-1 to HUD-3 of [`hud.md`](../../docs/spec/engine/hud.md), and
  H2-19, H2-22, H2-23 and H2-25 of [`hexen2.md`](../../docs/spec/hexen2.md), FTEMDL-16 of
  [`fte-models.md`](../../docs/spec/fte-models.md), and [`fte-materials.md`](../../docs/spec/fte-materials.md).
- **Ported from:** id's GLQuake, QuakeSpasm and uHexen2. Each file's header names the C functions.

## Three words to know

- A **`MapMesh`** is a map made ready for the graphics card: its triangles, its textures, and all its lightmaps in one
  picture.
- The **`MapRenderer`** holds everything that is on the card, and draws a frame.
- **`Play`** stands between the client and the renderer. It turns the client's `Scene` and `Hud` into a frame.

## One frame of the game

1. The client gives a `Scene`, which says what is where, and a `Hud`.
2. `Play` works out each model's triangles for this moment, the sparks, the fog and the flat pictures.
3. It gives a `MapCallback` to egui, our window library. The renderer draws inside egui's own drawing
   ([ADR-0003](../../docs/adr/0003-ui-framework.md)).
4. `MapRenderer` draws the solid things first: the walls, the sky and the models. Then come the sparks, the gun in
   your hand, and what you can see through, such as water. The status bar goes over it all.

The map editor skips the first two steps, and gives its own camera and models.

## Whose look

GLQuake and today's engines do not look the same. `Look` chooses. It is QuakeSpasm's look unless you ask for GLQuake's,
and Hexen II's is that of uHexen2.

## Where things are

| Place | What is there |
| --- | --- |
| `mesh.rs`, `styles.rs` | `MapMesh`, and lights that flicker |
| `flat.rs` | A map drawn from its brushes, before it is compiled |
| `gpu.rs` | `MapRenderer` and `MapCallback` |
| `play.rs` | `Play` |
| `alias.rs`, `md5.rs`, `sprite.rs`, `particles.rs` | Models, the rerelease's models, flat pictures in the world, and sparks |
| `look.rs`, `surfaces.rs` | The looks, and the settings that change them |
| `animated.rs` | IQM and Half-Life models, which FTE draws |
| `material.rs`, `material/` | FTE's materials: reading the scripts, and what each pass does to what it is drawn on |
| `images.rs` | The images that materials name, and where they are looked for |
| `gpu/materials.rs` | The passes of materials on the graphics card |
| `skybox.rs`, `replace.rs`, `picture.rs` | Pictures from files: skies, and better textures |
| `hexen2.rs`, `hexen2/` | What Hexen II adds |
| `camera.rs`, `pick.rs` | The map editor's camera, and what is under the mouse |
| `offscreen.rs` | Drawing with no window, for tests and screenshots |

## What it does not do

`gl_flashblend`, which draws a light as a glowing ball, is not there. QuakeSpasm and its relatives have it off.

## Tests

`cargo xtask view-diff` draws the start of every map and compares it with id's own engine.
