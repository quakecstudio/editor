# qc-edict

The memory that holds the game's entities. An entity is anything in a level that is not the plain world: a player, a
door, a rocket. id's code calls one an **edict**.

The engine keeps all the edicts in one array. Each has a part that belongs to the engine, then the fields that the
QuakeC program declares. QuakeC names an entity by its place in that array.

This crate has the memory and its rules. How entities move and think is in [`qs-sim`](../qs-sim/README.md).

- **Layer:** L1 VM.
- **Spec sections:** EDICT-1 to EDICT-3, EDICT-6 and EDICT-7 of [`edicts.md`](../../docs/spec/edicts.md), QW-1 and
  QW-2 of [`quakeworld.md`](../../docs/spec/quakeworld.md), H2-1 and H2-2 of
  [`hexen2.md`](../../docs/spec/hexen2.md), and FTEVM-2 of [`fte-vm.md`](../../docs/spec/fte-vm.md).
- **Ported from:** id's `pr_edict.c` and the files that each header names, with uHexen2's `progdefs.h`.

## Where things are

| Place | What is there |
| --- | --- |
| `store.rs` | `EdictStore`, the array: making it for a map, and reading and writing an entity's fields |
| `store/allocate.rs` | Taking a place for a new entity, and freeing the place of one that is removed |
| `store/edict.rs` | One entity's place in the array |
| `store/error.rs` | What can go wrong |
| `layout.rs` | `EdictLayout`: how big an edict is for one program, and how QuakeC's number for it is worked out |
| `fte_memory.rs` | `FteMemory`: where a program's globals, strings and entities are in FTEQW's memory, for a pointer to reach |
| `system.rs` | `SystemDefs`: the globals and fields that the engine itself uses, such as `self` and `origin`, for each game |
| `system/quake.rs`, `system/quakeworld.rs`, `system/hexen2.rs` | Those globals and fields, one list for each game |
| `system/name_index.rs`, `system/slots.rs` | Finding one by its name, and where Quake's are in another game |
| `number.rs` | `EdictNumber` |
| `new_string.rs` | Reading the escapes in a map's text values |

## Two rules that surprise people

- **A removed entity's place is not used again at once.** id's engine waits a moment, so that a player's screen does
  not slide the new entity over from the old one's place.
- **There is a fixed number of places.** In Quake and Hexen II there are 600, and making one more is an error. In
  QuakeWorld there are 768, and the last one is used again.

## Tests

The tests here check the results recorded in the spec. `cargo xtask oracles` runs the same cases in id's own code.

`new_string.rs` is the example that [`porting.md`](../../docs/porting.md) uses to explain how a port is done.
