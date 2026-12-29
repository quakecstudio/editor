# qs-tests

The tests that need more than one crate. A test of one crate belongs in that crate.

- **Layer:** `tests`. It may use every crate, and none may use it.
- **Spec sections:** the ones that its tests cite.

```bash
cargo test -p qs-tests
```

All of it is one program, because linking a program for each file would take long. So a new file goes in `tests/it/`, with
a line in `tests/it/main.rs`. Never put one straight into `tests/`.

## What is there

| About | Files |
| --- | --- |
| The specs: each statement has a test, and the test data is well formed | `spec_coverage`, `spec_vectors`, `scenario_numbers`, `inventory` |
| Compiling QuakeC and running it | `builtins`, `classes`, `gmqcc_intrinsics`, `quakeworld` |
| The compiler's errors, and very deep nesting | `diagnostics_unified`, `deep_nesting` |
| Compiling maps, and editing them | `map_tools`, `map_entities`, `hexen2_maps`, `compile_profile`, `shape_stairs` |
| Levels that we generate | `random_levels`, `room_kit` |
| Bots that find their way and finish levels | `bots`, `navigation`, `playthrough`, `water_escape` |
| Playing from the IDE | `play_from_here`, `play_skill` |
| Files that we write and the game reads | `pak_written`, `sprites` |
| How our crates fit together | `command_surfaces`, `bridge_schema`, `navigation_parts`, `paths` |

The first lines of each file say what it checks.

## When `spec_coverage` fails

Each statement in `docs/spec/` must have a test with its number in a comment, such as `// spec VM-12.3: ...`. Write that
test, or add the number to the test that already checks it. [`docs/spec/README.md`](../../docs/spec/README.md) has the
rules.
