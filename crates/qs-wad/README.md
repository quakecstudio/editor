# qs-wad

Reads and writes WAD files, which hold pictures. Quake has two uses for them. `gfx.wad` holds the pictures that the
game draws flat on the screen, such as the status bar and the letters. A texture WAD holds the pictures for walls, and
the map tools read it.

- **Layer:** L0 formats.
- **Spec sections:** [`wad2.md`](../../docs/spec/wad2.md), and WAD3-1 to WAD3-3 of
  [`wad3.md`](../../docs/spec/wad3.md).
- **Ported from:** id's `wad.c` and `draw.c`.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Wad` reads `gfx.wad` as id's engine does. `QPic` is a picture and `Conchars` is the letters |
| `map_wad.rs` | `MapWad` reads the WADs that a map names, as QuakeSpasm does. It also reads Half-Life's WAD3 |
| `write.rs` | `WadBuilder` writes a WAD |
| `texture.rs` | Making a texture from an image |

## Making a texture

Quake has 256 colours, and a texture is kept in four sizes. `RgbaImage::encode` picks the nearest colour for each
pixel and makes the four sizes. Some colours glow in the dark, and they are used only where you ask for them.

A texture's name means something to the engine: `*` starts a liquid, `sky` a sky, `+0` a moving picture and `{` a
fence. `TextureName` checks a name and says which it is. A mistake is reported and never corrected for you.

## Tests

Any bytes give an answer or an error, and each picture is found by its own name. `cargo xtask fuzz qs-wad` feeds it
random bytes.
