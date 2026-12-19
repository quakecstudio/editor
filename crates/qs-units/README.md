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
- `DVec3`: three `double`s, as ericw-tools' `qvec3d` and a `.map` file's coordinates are. It
  is `Vec3`'s twin in the map tools' precision. Its maths is ericw-tools' `qvec.hh`: `dot`,
  `cross`, `length`, `distance`, `normalize` (which also gives the length) and `scaled_add`.
  Each computes in double, in the order its rustdoc gives. `to_f32` rounds it to a `Vec3`,
  and `DVec3::from` widens a `Vec3`.
- `Axis`: X, Y or Z. It indexes a `Vec3` or a `DVec3`, gives its `index` into three
  coordinates and its `next` axis, and is written to JSON as `"x"`, `"y"` or `"z"`.
- `Bounds`: a box with its faces along the axes, held as its least and greatest corner, id's
  `mins` and `maxs`. It is in floats on `Vec3`, and `DBounds` is the same box in doubles on
  `DVec3`. Its methods are the box sums the crates repeat: `between` and `around` (the box
  of two or more points), `with` and `joined` (a box widened), `moved`, `grown`, `size`,
  `centre`, `holds` (a point, faces counted), `overlaps` (a shared volume) and `touches` (a
  shared point). It is written to JSON as its two corners, `[mins, maxs]`.

`Degrees`, `Seconds`, `Vec3` and `DVec3` each have a private field, `new` and `get`. Every type
here is written to JSON as the bare number or array, so a command's parameters and results
keep their shape. A `Vec3` or a `DVec3` prints with `{:?}` as its bare array too, so a message
that names a point reads as it did before the point had a type. Clippy's
`arithmetic_side_effects` skips `Vec3`'s and `DVec3`'s operators as it skips `f32`'s
(`.clippy.toml`): they are float operations, which cannot overflow or panic.

- **Layer:** L0 formats. It depends on no other workspace crate.
- **Spec sections:** none. The types carry values; the crates that use them cite the
  statements the values come from.
