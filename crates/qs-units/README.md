# qs-units

Types for the numbers that the crates pass to each other. An angle has a type and a time has another, so the compiler
stops you from giving one where the other is wanted.

- **Layer:** L0 formats. It depends on no other crate here.
- **Spec sections:** none. The rule that asks for such types is CONV-17 of
  [`conventions.md`](../../docs/conventions.md).

| Type | What it is | File |
| --- | --- | --- |
| `Degrees` | An angle | `lib.rs` |
| `Seconds` | A length of time | `lib.rs` |
| `Vec3` | Three `f32`: a position, a speed, a direction or a colour. id's `vec3_t` | `vec3.rs` |
| `DVec3` | Three `f64`. The map tools and `.map` files use it | `dvec3.rs` |
| `Axis` | X, Y or Z | `vec3.rs` |
| `Bounds` | A box with its sides along the axes. `DBounds` is the same in `f64` | `bounds.rs` |

## Two things to know

- **The order of the sums matters.** `Vec3` adds and multiplies in the order that id's C does, and `DVec3` in the
  order that ericw-tools does. Another order can give another last bit, and then the game no longer agrees with id's.
- **In JSON, each is a bare number or list.** A command's parameter is written as `[0, 0, 24]`, with no name around it.

Before you write a sum over three coordinates, look here. `midpoint`, `scaled_add`, `largest_axis`, `Bounds::overlaps`
and many like them exist already.
