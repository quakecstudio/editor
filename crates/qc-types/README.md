# qc-types

The eight types that a QuakeC value can have in id's engine, and how each one is stored: void, string, float, vector,
entity, field, function and pointer.

QuakeC source can use more types, such as FTEQCC's integers and structs. The compiler handles those, in
[`qc-sema`](../qc-sema/README.md). Some of them reach the compiled program with a type number above 7, which id's
engine does not know. This crate keeps such a number as `DefType::Unknown`.

The engine keeps values in **slots** of 4 bytes. A vector takes three slots and every other type takes one. A slot
does not say what type it holds, so the same 4 bytes can be read as a number or as a whole number that names a
string or an entity.

- **Layer:** L0 formats. It depends on no other crate.
- **Spec sections:** PROGS-16 to PROGS-18 of [`progs.md`](../../docs/spec/progs.md), and LIMIT-1.4 of
  [`limits.md`](../../docs/spec/limits.md).
- **Ported from:** id's `pr_comp.h`, `pr_edict.c` and `progs.h`, at the commit in
  [`porting.md`](../../docs/porting.md).

## Where things are

| Place | What is there |
| --- | --- |
| `etype.rs` | The types, and how many slots each one takes |
| `slot.rs` | A slot, and reading it as a float or a whole number |
| `reference.rs` | What a slot holds that names a string, an entity, a field, a function or a place in memory |
| `value.rs` | A value with its type, read from slots and written to them |
| `lib.rs` | The slots that every program keeps for a call's parameters and its return value |

## Tests

These hold for random values, and are tested so:

- Reading a slot and storing it again keeps every bit, even for a float that is not a number.
- Reading slots as any type, and writing the value back, gives the same slots.
- A definition's type number is kept, and only 0 to 7 are known types.
- An entity's number turns into its place in memory and back.
