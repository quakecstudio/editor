# qs-units

Units as types (CONV-17, "Newtypes for IDs and units"), so an angle is not passed where a time
is wanted and every crate means the same thing by each:

- `Degrees`: an angle in degrees, as id's view angles, a camera's and a scenario's are.
- `Seconds`: a length of time in seconds.

Each has a private field, `new` and `get`, and is written to JSON as the bare number, so a
command's parameters and results keep their shape.

- **Layer:** L0 formats. It depends on no other workspace crate.
- **Spec sections:** none. The types carry values; the crates that use them cite the
  statements the values come from.
