# qc-builtins

The engine's functions that a QuakeC program calls, such as `spawn`, `random` and `traceline`. They are called
**builtins**, and a program calls one by its number. The crate has those of Quake, QuakeWorld and Hexen II, and the
ones that vkQuake adds. It also has FTEQW's table, which finds a program's builtins by number and by name.

- **Layer:** L1 VM.
- **Spec sections:** [`builtins.md`](../../docs/spec/builtins.md) but for BUILTIN-17, RRE-1 of
  [`rerelease.md`](../../docs/spec/engine/rerelease.md), DIFF-6 and DIFF-7 of
  [`differential.md`](../../docs/spec/differential.md), QW-3 and QW-9 of
  [`quakeworld.md`](../../docs/spec/quakeworld.md), H2-4, H2-6, H2-7 and H2-15 of
  [`hexen2.md`](../../docs/spec/hexen2.md), FTEBI-1 to FTEBI-12, FTEBI-14 to FTEBI-16, FTEBI-19, FTEBI-36 and FTEBI-51 of
  [`fte-builtins.md`](../../docs/spec/fte-builtins.md), and FTEVM-20 of [`fte-vm.md`](../../docs/spec/fte-vm.md).

## The three types

| Type | What it is | Who uses it |
| --- | --- | --- |
| `EngineState` | What a builtin reads or writes in the engine: the settings, the clock, the lists of models and sounds, the random numbers | The two types below |
| `BaseBuiltins` | Every builtin that needs no map | The game's server, in [`qs-sim`](../qs-sim/README.md) |
| `MockBuiltins` | `BaseBuiltins`, with made-up answers for the builtins that need a map | Tests, the comparison with id's VM, the fuzz target, and the IDE's `vm.run` |

Some builtins need the map, such as `traceline` and `walkmove`. They are answered in one of two places:

- **In the game**, the server answers them from the real map.
- **With no map**, `MockBuiltins` answers as if the map were empty space with a floor under each entity. A trace hits
  nothing and a step always succeeds.

`BaseBuiltins` does not have them, and a call fails. So the game never gets a made-up answer.

vkQuake's `tracebox` and `strftime` have only a made-up answer so far. A server under vkQuake's rules refuses them,
and the game does not use those rules.

## Where things are

| Place | What is there |
| --- | --- |
| `table.rs` | Quake's builtins 1 to 78: the number, name and parameters of each |
| `dispatch.rs` | `BaseBuiltins`: from a number to the function that does the work |
| `dispatch/` | Those functions for Quake: `numbers`, `entity`, `placing`, `precache`, `console`, `effects`, `message` and `debug` |
| `dispatch/parms.rs`, `dispatch/engine_vars.rs` | Reading a builtin's arguments and writing its result, and the variables that the engine itself uses |
| `dispatch/quakeworld.rs`, `dispatch/hexen2.rs`, `dispatch/vkquake.rs` | The table of each of these engines, with a folder for its functions where there are many |
| `fte.rs` | `Numbers`: which of FTEQW's builtins each number of a program is. `fte/table.rs` is FTE's own list, which `cargo xtask engines` writes, so do not edit it |
| `dispatch/fte.rs` | What FTEQW does with a call: one of the game's builtins, one of its own, or an error |
| `dispatch/fte/` | FTEQW's own functions: `text`, `numbers`, `words`, `memory`, `settings`, `stores`, `files`, `search`, `entities`, `entity_text`, `engine`, `programs` and `extensions`. `FteHost` is what the host does for them: it links an entity into the map, and it says whether a client reads messages |
| `fte/` | What those functions work out: `funstring` reads the marks of a text's colours and links, `text` compares and changes texts, `info` changes an info string, `parse` cuts a text into words, `value` turns a value into text and back, `loaded` keeps the settings that a program's globals hold, `translation` reads the files with a program's texts in another language, `extensions` says what each extension needs, and `vectors` turns vectors and angles. `state.rs` is what a program has open: its `buffers`, its tables (`hash`), its `files` and each `search` |
| `system.rs` | `System`: the files that a program reads and writes, and the time zone. The host gives the real one, and `MemorySystem` is one for tests |
| `dispatch/mock.rs` | `MockBuiltins` |
| `engine_state.rs` | `EngineState`. Its folder has the parts: `cvars`, `message`, `precache`, `profile`, `rng`, `strings` and `temp_strings` |
| `math.rs`, `hexen2_math.rs` | The sums behind the builtins that only compute, such as `normalize` |
| `edict_text.rs` | An entity and its fields as text, as `eprint` and the console's `edict` print them |
| `error.rs` | The errors, each with id's message |
| `localization.rs` | The rerelease's texts, which a program names by a key |
| `info.rs`, `userinfo.rs` | The settings that a player sends, such as a name and colours, in QuakeWorld and in vkQuake |
| `hexen2_effects.rs` | Hexen II's effects, such as rain: the ones that are running, what each sends, and saving them |
| `hexen2_frames.rs`, `hexen2_objectives.rs`, `hexen2_strings.rs` | The rest of Hexen II's |
| `printf.rs` | `sprintf`, vkQuake's and FTEQW's: reading the format, then writing each part |
| `tokenize.rs`, `strbuf.rs`, `vkstrings.rs`, `strconv.rs`, `cstring.rs`, `strftime.rs`, `files.rs` | The rest of vkQuake's, mostly for text |

On FTEQW (`GameProfile`) a program can read and write a builtin's text through a pointer. So
`EngineStrings` then numbers its strings as FTE does and keeps room after the text (FTEVM-5.1).

## Adding a builtin

1. Write its statement in [`builtins.md`](../../docs/spec/builtins.md), with the engine's C open.
2. Put the work in the file for its kind, and its number in the engine's table.
3. If it needs the map, the real answer goes in `qs-sim`, and a made-up one in `dispatch/mock.rs`.

## Tests

`src/properties.rs` checks the code that reads text from outside, on random text. `cargo xtask fuzz qc-builtins` runs
the same checks for longer. `cargo xtask differential` compares the results with id's own code.
