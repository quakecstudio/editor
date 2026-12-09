# qc-edict

The server's edict store: the entities the engine and QuakeC share. An edict is a fixed
engine header followed by the progs' field slots, and the engine keeps all of them in one
array that QuakeC addresses by byte offset. This crate lays that array out for a loaded
`progs.dat`, stores and clears field slots, allocates and frees edicts by id's reuse rules,
and names the system globals and fields the engine reads and writes at fixed slots.

- `EdictLayout`: the edict size from the field count (EDICT-1.1) on the 32-bit header size
  (EDICT-1.3), the entity value of an edict (EDICT-1.5), the pointer value of a field slot
  (EDICT-1.6), and the refusal of a progs that cannot hold the system globals or fields
  (EDICT-2.4, EDICT-3.3) or whose field count would overflow an entity value (EDICT-3.5).
- `EdictStore`: the array of 600 edicts, or more for counting a map past them (EDICT-1.10),
  with `num_edicts` (EDICT-1.4, EDICT-1.8), field access by offset, the number an entity value
  names (EDICT-1.9), `EDICT_NUM` and `NUM_FOR_EDICT` (EDICT-1.7), allocation (`spawn`, EDICT-6)
  and freeing (`remove`, EDICT-7) with id's spec-exact reuse rules; QuakeWorld's 768 edicts, 32
  client slots and last edict stepped on when full (QW-2); Hexen II's 600, failing when full as
  Quake's (H2-2.1).
- `system`: each game's fixed tables of system globals and fields, `SystemDefs`: Quake's 64
  globals (EDICT-2.1) and 105 fields (EDICT-3.1), QuakeWorld's 62 and 102 (QW-1.3, QW-1.4),
  Hexen II's 66, 67 or 64 by version and 138 (H2-1.3, H2-1.4), with lookup by name, and each Quake-named variable's slot in the game's own tables, which the
  VM and the builtins read and write through (QW-1.5).
- `ed_new_string`: the escapes of an entity string value (EXAMPLE-1), id's `ED_NewString`;
  `docs/porting.md` walks through it as the worked example of a port.

The physics that moves entities, the map spawn loop, the engine entry points and which engine
code writes each system global and field (EDICT-4, EDICT-5, EDICT-8 to EDICT-13) are the
preview host's simulation (`qs-sim`, P3-24), built on this store; this crate describes only
the memory and the allocation rules.

- **Layer:** L1 VM. It depends on `qc-progs` and `qc-types` (both L0).
- **Ported from:** id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`:
  `WinQuake/pr_edict.c` (`ED_Alloc`, `ED_Free`, `ED_ClearEdict`, `ED_NewString`, `EDICT_NUM`, `NUM_FOR_EDICT`,
  `PR_LoadProgs`), `WinQuake/progs.h` (`EDICT_TO_PROG`, `PROG_TO_EDICT`, `NEXT_EDICT`),
  `WinQuake/progdefs.q1` (`globalvars_t`, `entvars_t`), `WinQuake/sv_main.c`
  (`SV_SpawnServer`), `QW/server/progdefs.h` (`globalvars_t`, `entvars_t`),
  `QW/server/pr_edict.c` (`ED_Alloc`), `QW/server/sv_init.c` (`SV_SpawnServer`); and
  sezero/uhexen2@`cdf6788628638b30fc5be9f739df5e547b381a03`: `engine/hexen2/progdefs.h`
  (`globalvars_v103_t`, `globalvars_v111_t`, `globalvars_v112_t`, `entvars_t`).
- **Spec sections:** [EDICT-1 to EDICT-3, EDICT-6, EDICT-7](../../docs/spec/edicts.md) (entity
  memory and numbering, system globals, system fields, allocation and freeing), and
  [QW-1.3 to QW-1.5 and QW-2](../../docs/spec/quakeworld.md) (QuakeWorld's system globals and
  fields, and its edict array), and [H2-1.3, H2-1.4 and H2-2.1](../../docs/spec/hexen2.md)
  (Hexen II's).
- **Not this crate's:** the statements about the running server, EDICT-4, EDICT-5 and EDICT-8 to
  EDICT-13, which the preview host implements; they stay in the coverage baseline until it cites
  them.
- **Shipped:** yes. No panics: every index, conversion and arithmetic is checked, and id's
  behaviour on an out-of-range value is written out as the spec fixes it.

## Differential result

The spawn, remove and reuse rules are checked against id's `ED_Alloc`, `ED_Free`,
`ED_ClearEdict`, `EDICT_NUM` and `NUM_FOR_EDICT` through the VM oracle, which runs the
17 vectors of [`docs/spec/vectors/vm/edicts.txt`](../../docs/spec/vectors/vm/edicts.txt)
whenever `cargo xtask oracles` runs in CI, checking its trace against each vector's
expectations. `qc-vm`'s vector runner does not run that file, so on this side the unit tests
here pin each statement to the same recorded rows of `edicts.md` "Allocation and freeing" and
"Layout".
