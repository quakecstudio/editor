# qs-units

Units as types (CONV-17, "Newtypes for IDs and units"), so an angle is not passed where a time
is wanted and every crate means the same thing by each:

- `Degrees`: an angle in degrees, as id's view angles, a camera's and a scenario's are.
- `Seconds`: a length of time in seconds.
- `Vec3`: id's `vec3_t`, three `float`s for a position, a velocity, a normal or a size, with
  `Axis` to index it. Its operators and methods are `mathlib.h`'s macros: `dot`
  (`DotProduct`), `dot_f64` (`DoublePrecisionDotProduct`), `cross` (`CrossProduct`),
  `length` (`Length`), `normalize` (`VectorNormalize`) and `scaled_add` (`VectorMA`). Each
  computes in C's order of operations, so a result agrees bit for bit with id's.

Each has a private field, `new` and `get`, and is written to JSON as the bare number or array,
so a command's parameters and results keep their shape. Clippy's `arithmetic_side_effects`
skips `Vec3`'s operators as it skips `f32`'s (`.clippy.toml`): they are float operations,
which cannot overflow or panic.

- **Layer:** L0 formats. It depends on no other workspace crate.
- **Spec sections:** none. The types carry values; the crates that use them cite the
  statements the values come from.
