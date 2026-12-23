# qs-nav

How a player gets round a level, for bots, agents and the player alike (ADR-0036). The design is
Quake III's: a level is cut into areas, and moves lead from one area to another.

- **Layer:** L4 bridges (`layers.toml`). It depends on `qs-bsp` and `qs-units` (L0). Its tests compile
  rooms with `qs-map` and `qs-map-bsp`.
- **Spec:** [`docs/spec/navigation.md`](../../docs/spec/navigation.md), NAV-1.
- **Shipped:** no crate that ships uses it yet.

## Public shape

- `Areas::of(bsp)`: the areas of a level, cut from the hull its player moves in.
- `Areas::at(point)`: the area that a player whose origin is at `point` is in, `None` in solid.
- `Areas::floors()`: the floors that a player stands on, each with its area and its corners.
- `Areas::floor_under(point, most)`: the height at which a player falling from `point` stops.
