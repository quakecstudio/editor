# qs-units

Units as types (CONV-17, "Newtypes for IDs and units"), so an angle is not passed where a time
is wanted and every crate means the same thing by each:

- `Degrees`: an angle in degrees, as id's view angles, a camera's and a scenario's are.
- `Seconds`: a length of time in seconds.
- `Vec3`: id's `vec3_t`, three `float`s for a position, a velocity, a normal, a size or a
  colour. Its operators and methods are `mathlib.h`'s macros: `dot` (`DotProduct`), `dot_f64`
  (`DoublePrecisionDotProduct`), `cross` (`CrossProduct`), `length` (`Length`), `normalize`
  (`VectorNormalize`) and `scaled_add` (`VectorMA`). Each computes in C's order of
  operations, so a result agrees bit for bit with id's.
- `Vec3`'s other methods are the sums the crates repeat: `with_z` (a point at another
  height), `midpoint`, `min` and `max` (a box's corners, as `f32::min` and `f32::max` take
  each component), `mul_each` (a colour tinted by another), `along` (a vector on one axis)
  and `largest_axis` (the axis of the largest magnitude).
- `Axis`: X, Y or Z. It indexes a `Vec3`, gives its `index` into three coordinates and its
  `next` axis, and is written to JSON as `"x"`, `"y"` or `"z"`.

Each has a private field, `new` and `get`, and is written to JSON as the bare number or array,
so a command's parameters and results keep their shape. Clippy's `arithmetic_side_effects`
skips `Vec3`'s operators as it skips `f32`'s (`.clippy.toml`): they are float operations,
which cannot overflow or panic.

- **Layer:** L0 formats. It depends on no other workspace crate.
- **Spec sections:** none. The types carry values; the crates that use them cite the
  statements the values come from.
