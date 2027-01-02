# qs-wav

Reads `.wav` files, the sounds that Quake plays. It finds where a sound's samples are and where the sound loops.
Mixing and playing are in [`qs-sound`](../qs-sound/README.md).

- **Layer:** L0 formats. It depends on no other crate here.
- **Spec sections:** [`wav.md`](../../docs/spec/wav.md).
- **Ported from:** id's `snd_mem.c`, and FTEQW's for its own reader.

id's reader is in `src/lib.rs`:

- `get_wavinfo` reads a file's header, as id's `GetWavinfo` does.
- `s_load_sound` also checks that the engine can play the sound: one channel, and samples of 1 or 2 bytes. It gives a
  `Sound`, which borrows the file's bytes.
- `s_load_sound_path` gives a sound's path. The engine looks only under `sound/`.

FTEQW's reader is in `src/fteqw.rs`. It also takes two channels and samples of other sizes.

## Tests

Any bytes give an answer or an error, and a sound's samples are always inside the file. `cargo xtask fuzz qs-wav`
feeds it random bytes. id's own code gave the same answers for the spec's examples and for LibreQuake's 226 sounds.
