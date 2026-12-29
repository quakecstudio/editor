# qs-map

Reads, writes and edits `.map` files. A `.map` is the text that a level editor saves. It is a list of **entities**,
such as a monster or a light. The first is the world, which is made of **brushes**: solid blocks, each the space
inside a few flat **faces**. The map compilers turn it into a `.bsp`, which the game loads.

- **Layer:** L0 formats.
- **Spec sections:** [`map.md`](../../docs/spec/map.md), but for MAP-8, which is in
  [`qc-entities`](../qc-entities/README.md).

Nothing here is a port. It is written from the spec, which was checked by running id's compiler, `qbsp`.

## Reading and changing a map

`MapFile::parse` keeps every byte, with comments and spaces. So `MapFile::to_bytes` gives back the same file, and an
edit changes only the text that it touches. It reads both ways of writing a texture's place on a face: the standard
one, and Valve 220.

A `.bsp` holds its entities in the same kind of text, with no brushes. So `MapFile` reads and edits those too.

## Where things are

| Place | What is there |
| --- | --- |
| `document.rs` | `MapFile`, `Entity`, `Brush` and `Face` |
| `document/change.rs` | What an edit changed, for undo |
| `lexer.rs`, `cnum.rs` | Splitting the text, and reading numbers as C does |
| `geometry.rs` | A face's plane, and a brush's corners |
| `check.rs` | What a compiler or the game would read differently, such as a name that is too long |
| `qbsp.rs` | What id's `qbsp` itself makes of the file, with its errors |
| `brush_edit.rs`, `brush_edit/tools.rs` | Cutting, joining and stretching brushes |
| `shapes.rs` | Making cylinders, arches, stairs and other shapes |
| `align.rs`, `uv.rs` | Placing a texture on a face |
| `rooms.rs`, `linked.rs` | The groups and layers that TrenchBroom writes |
| `region.rs` | Cutting out a part of a map, to compile only that |
| `external.rs` | A map that is placed inside another |

## Tests

Any bytes give an answer or an error, and each file that is read is written back byte for byte.
`cargo xtask map-corpus` does this with whole maps, and `cargo xtask fuzz qs-map` with random bytes.
