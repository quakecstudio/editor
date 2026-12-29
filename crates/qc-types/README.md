# qc-types

The eight types that a QuakeC value can have when the game runs, and how each one is stored. QuakeC has more types
in its source code, but the engine knows only these: void, string, float, vector, entity, field, function and
pointer.

The engine keeps values in **slots** of 4 bytes. A vector takes three slots and every other type takes one. A slot
does not say what type it holds, so the same 4 bytes can be read as a number or as a whole number that names a
string or an entity.

- **Layer:** L0 formats. It depends on no other crate.
- **Spec sections:** PROGS-16 to PROGS-18 of [`progs.md`](../../docs/spec/progs.md), and LIMIT-1.4 of
  [`limits.md`](../../docs/spec/limits.md).
- **Ported from:** id's `pr_comp.h`, `pr_edict.c` and `progs.h`, at the commit in
  [`porting.md`](../../docs/porting.md).

Everything is in `src/lib.rs`:

- the types, and how many slots each one takes;
- a slot, and a typed value, with the conversions between them;
- the slots that every program keeps for a call's parameters and its return value.

## Tests

These hold for random values, and are tested so:

- Reading a slot and storing it again keeps every bit, even for a float that is not a number.
- Reading slots as any type, and writing the value back, gives the same slots.
- A definition's type number is kept, and only 0 to 7 are known types.
- An entity's number turns into its place in memory and back.
