# qs-mdl

Reads, writes and makes the models that move in the game: monsters, weapons, items. It also turns a model from a tool
such as Blender into one that Quake can load.

- **Layer:** L0 formats.
- **Spec sections:** [`mdl.md`](../../docs/spec/mdl.md), [`spr.md`](../../docs/spec/spr.md),
  [`md5.md`](../../docs/spec/md5.md), [`fte-models.md`](../../docs/spec/fte-models.md), and H2-10 of [`hexen2.md`](../../docs/spec/hexen2.md).
- **Ported from:** id's `model.c` and its tool `modelgen`, FTEQW's `com_mesh.c` and `gl_hlmdl.c`, and FTEQW's model converter
  ([ADR-0030](../../docs/adr/0030-fteqw-iqm-porting-upstream.md)). The converter's MIT notice is in
  [`LICENSE-iqm.txt`](LICENSE-iqm.txt).

## The formats

| Format | What it is | Place |
| --- | --- | --- |
| `.mdl` | Quake's models. A model is a list of frames, and each frame has a place for every corner | `mdl.rs` |
| `.spr` | A flat picture, such as an explosion | `spr.rs` |
| `.md5mesh`, `.md5anim` | The better models of the 2021 rerelease, which move with a skeleton | `md5.rs` |
| `.obj`, `.iqe`, `.smd`, `.fbx` and MD5 | What other tools write. They can be read here and made into a `.mdl` | `mesh/` |
| Every format that FTEQW plays | Quake to Half-Life, with their bones, tags, animations and events | `animated.rs` |

## From a tool's file to a model

1. A reader in `mesh/` gives a `Mesh`: its triangles, and where each corner is in every pose. A format with a skeleton
   goes through `mesh/rig.rs`, which works out the poses.
2. `Mesh::model` makes a `Model`. `mdl/make.rs` and `mdl/grab.rs` do the sums that id's `modelgen` does, such as
   packing each place into three bytes.
3. `Model::to_bytes`, in `mdl/write.rs`, writes the file. It refuses a model that the engine could not load.

A model that is read and written with no change is the same file, byte for byte.

## A model that FTEQW plays

`AnimatedModel::read` in `animated.rs` tells the format from the first bytes and gives one type for all of them. The
exception is a Half-Life model, whose bones are worked out as they are asked for. Each format has a file in `animated/`.
`blend.rs` there blends the poses, and `side_files.rs` reads the `.framegroups` and `.events` files beside a model.

## Tests

- Any bytes give an answer or an error. `cargo xtask fuzz qs-mdl` feeds it random bytes.
- id's own loaders gave the same answers for the spec's examples and for LibreQuake's 81 models and 3 sprites.
- `cargo xtask oracles models` builds id's `modelgen` and compares what the two make.
- The MD5, `.smd` and `.fbx` readers in `mesh/` are compared with what FTEQW's converter made of the same files.
- FTEQW's own server and ours find the same bones and events in a model of each format that FTEQW plays
  (`qs-differential`'s `fte-server-differential`).
- The rerelease's engine is not public. So nothing checks the reader in `md5.rs` but the spec's own examples.
