# qc-builtins

The builtins are the engine's functions that a QuakeC program calls, such as `spawn` and
`traceline`. A program calls one by its number. This crate has the builtins of Quake, QuakeWorld and
Hexen II, and vkQuake's extensions.

## The three types

| Type | What it is | Who uses it |
| --- | --- | --- |
| `EngineState` | What the engine keeps that a builtin reads or writes: the settings, the clock, the precache lists, the random source | The two types below |
| `BaseBuiltins` | Every builtin that needs no map, over an `EngineState` | The game's server, `Server` in `qs-sim` |
| `MockBuiltins` | `BaseBuiltins`, and mocks of the builtins that need a map | Tests, the comparison with id's VM, the fuzz target, and the IDE's `vm.run` |

Some builtins need the map, such as `traceline` and `walkmove` (BUILTIN-4.4). They are answered in one
of two places:

- **In the game**, `Server` answers them from the real map.
- **With no map**, `MockBuiltins` answers as if the map were empty space with a floor under each
  entity (DIFF-7). A trace hits nothing and a step always succeeds. vkQuake's `strftime` is mocked
  too: it is always 1970 (BUILTIN-18.7).

`BaseBuiltins` has none of them. A call fails as an unimplemented builtin, so the game never gets a
mocked answer. vkQuake's `tracebox` and `strftime` have only a mock so far. A server under vkQuake's
rules refuses them, and the game does not use those rules.

`EngineState` counts the bytes of each message buffer, because a full buffer is an error that the
program sees. The bytes themselves are in `qs-sim`.

## The rest of the crate

- `table`: the number, name, prototype and class of builtins 1 to 78 (BUILTIN-1, BUILTIN-4,
  BUILTIN-5). The numbers with no builtin (5, 33, 39, 42, 50, 60 to 66, 71) are absent.
- `math`: the builtins that only compute, such as `normalize` and `ftos` (BUILTIN-6, BUILTIN-7).
- `BuiltinError`, `RuntimeError` and `FatalError`: the errors a builtin raises, one variant to a
  message, each shown with id's bytes (BUILTIN-3, DIFF-8.2).
- `localization`: the rerelease's keyed strings of `localization/loc_english.txt`, looked up
  by the text the print builtins and `WriteString` send (RRE-1).
- vkQuake's extension builtins (BUILTIN-18): `tokenize`, the token list `tokenize`,
  `tokenize_console` and `tokenizebyseparator` fill and `argv` reads; `printf`, `sprintf`'s
  directive reader and the C conversions it hands each directive to; `atof`, C's `strtod` of the
  longest numeric prefix; `strconv`, a string's case and Quake's coloured-character offsets;
  `cstring`, the C string comparisons the string builtins call; and `strftime`, C's `strftime`
  of the mocked instant.

## Layer

L1 VM. It depends on `qc-vm`, `qc-edict` (both L1) and `qc-progs`, `qc-types` and `qs-units`
(all L0), and nothing higher. The math builtins compute with `qs_units::Vec3`; their
signatures keep `[f32; 3]`, the VM's vector slots.

## Spec sections

- **Spec sections:** [BUILTIN-1, BUILTIN-2, BUILTIN-3, BUILTIN-4, BUILTIN-5, BUILTIN-6,
  BUILTIN-7, BUILTIN-8, BUILTIN-9, BUILTIN-10, BUILTIN-11, BUILTIN-12, BUILTIN-13, BUILTIN-14,
  BUILTIN-15, BUILTIN-16, BUILTIN-18](../../docs/spec/builtins.md), the rerelease's
  localization [RRE-1](../../docs/spec/engine/rerelease.md) (`localization`), and the mock
  engine of [DIFF-6, DIFF-7](../../docs/spec/differential.md), and QuakeWorld's table and its
  `logfrag` and `stof`, [QW-3](../../docs/spec/quakeworld.md), and Hexen II's table size and
  settings, [H2-2.3, H2-2.5 and H2-4](../../docs/spec/hexen2.md), Hexen II's own table and its math builtins in `hexen2_math`; [H2-7 and H2-15](../../docs/spec/hexen2.md), its effect slots and their saved text in `hexen2_effects`. BUILTIN-17, the rerelease's
  prototypes, is not implemented here: no code or test cites it, and its statements are in the
  coverage baseline.
- **Not this crate's:** RRE-1.10, the localization file's lookup on the search path, which
  `qs-vfs` implements and cites.

## Properties

`src/properties.rs` holds the proptest properties of the readers of outside text, the
invariants the `qc-builtins` fuzz target (`fuzz/fuzz_targets/qc_builtins.rs`) checks on
arbitrary bytes:

- `Localization::loc_load_file` reads a file only up to its first zero, skips a UTF-8 byte
  order mark, and reads `key = "value"` entries back by `$key`, the first of a repeated key
  kept (RRE-1.7, RRE-1.2).
- `pf_var_string` fits its 1024-byte buffer with its terminator, and with no file loaded is
  the parameters joined and cut to 1023 bytes (RRE-1.9).
- `Tokens::tokenize` and `Tokens::split` keep at most 64 tokens, each inside the text after
  the one before, `argv` at most 1023 bytes and the same from a negative index, and -1 or the
  null string outside the list; a split token is the text from its start to its end
  (BUILTIN-18.23, BUILTIN-18.24).
- `sprintf`'s text stops at 1023 bytes for any format and arguments, and a format with no
  directive is itself (BUILTIN-18.8).
- `atof` reads back every finite double Rust writes, after white space and a sign, ignoring
  what follows the number, and every finite double written exactly in hexadecimal, padded with
  zero digits, bit for bit: a hexadecimal number is correctly rounded at any length
  (BUILTIN-18.25).
