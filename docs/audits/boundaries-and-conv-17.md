# Audit: CONV-17 and the crate boundaries

- **Date:** 2026-11-28, `main` at `3e9274d9`
- **Rules:** [`docs/conventions.md`, "Type design (CONV-17)"](../conventions.md#type-design-conv-17),
  ARCH-1 ([`docs/layers.md`](../layers.md)) and the public-boundary policy of
  [`api-surface.md`](api-surface.md)
- **Scope:** every shipped crate and app in `layers.toml` (55 library crates, 4 apps); the
  `tests` and `tooling` layers are left out. Test code is left out as `xtask/src/conv17.rs`
  leaves it out.
- **Kind:** findings only. Nothing was changed. The cut list at the end is ranked for a person
  to pick from.

It follows [`conv-17-since-653.md`](conv-17-since-653.md) (P5-19, 2026-11-14) and
[`api-surface.md`](api-surface.md) (P2-154, 2026-11-02). Since those, about 102,000 and 219,000
lines of shipped Rust were added, and 23 crates.

## How it was read

- **The checks.** `cargo xtask conventions` on `main`; the baseline tabled by crate and rule.
- **The checker against the rule text.** `xtask/src/conv17.rs` read whole against the seven
  rule sections, and each thing the text asks that the parser does not read counted with `rg`
  over shipped source.
- **Dependencies.** Cargo's `unused_dependencies` lint, and the edges between workspace crates
  read from every `Cargo.toml`, grouped by layer.
- **Public surface.** Every `pub` item (not `pub(crate)`) of each library crate, by a regular
  expression over its source: functions, methods, structs, enums, traits, type aliases,
  constants and statics. An item is a candidate when no other workspace crate (`crates/*`,
  `apps/*`, `xtask`, `fuzz`, their tests included) contains its name as a word, and, for a
  type, no other public signature of its own crate names it. This is a lower bound: an item
  whose name is a common word is counted as used. Fields, variants and trait implementations
  are not read. `cargo xtask api` was not recovered; the name search is what P2-154 did with
  its lists.
- **Duplicated types and code.** Struct and enum names defined in more than one shipped crate were
  listed, and the definitions of the likely ones read. Function bodies of six or more lines were
  compared after stripping comments and indentation. Private one-line functions named twice in their
  crate were listed.
- **Design decisions.** `docs/layers.md`, `docs/adr/` and the crate READMEs were read before any
  line below that concerns where code lives.

## Summary

| Area | Result |
| --- | --- |
| The five mechanical CONV-17 rules | pass: no violation beyond the 1,009 baseline entries |
| Baseline debt | 1,009 entries in 31 crates; 768 are magic numbers |
| Lint exceptions | 328 `#[expect]` in shipped code, every one with a reason; no `#[allow]`; no panic-family exception outside test-gated modules |
| Unused dependencies | none; cargo's `unused_dependencies = "deny"` already enforces it |
| Upward dependencies | none (`cargo xtask layers`) |
| Third-party types in L0 to L6 public signatures | none found (`egui`, `wgpu`, `serde_json::Value`, `winit`, `rowan`, `tokio`) |
| Public items no other crate names | 801 candidates: 5 used nowhere, 60 only by their crate's tests, 736 only inside their crate |
| Crates whose README contradicts the code | 1 (`qs-porting-example`); 2 READMEs lack a required line |
| Utility code in the wrong crate | 2 (`qc-progs` bytes and CRC; `qs-porting-example`) |
| One concept defined in several crates | 9 groups read and confirmed |

## Part A: CONV-17

### A1. The baseline

| Crate | bool argument | String error | free function | bare ID | magic number | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `qc-sema` | 25 | 0 | 22 | 2 | 86 | 135 |
| `qc-preproc` | 19 | 0 | 3 | 0 | 97 | 119 |
| `qs-bsp` | 0 | 0 | 1 | 1 | 79 | 81 |
| `qs-sim` | 5 | 0 | 3 | 7 | 60 | 75 |
| `qc-lexer` | 4 | 0 | 0 | 0 | 68 | 72 |
| `qc-vm` | 4 | 0 | 43 | 9 | 13 | 69 |
| `qs-mdl` | 0 | 0 | 7 | 5 | 44 | 56 |
| `qc-syntax` | 10 | 0 | 14 | 0 | 32 | 56 |
| `qs-render` | 0 | 0 | 3 | 1 | 37 | 41 |
| `qs-editor-view` | 1 | 0 | 1 | 2 | 37 | 41 |
| `qc-progs` | 0 | 0 | 2 | 1 | 35 | 38 |
| `qc-builtins` | 0 | 0 | 0 | 0 | 29 | 29 |
| `qc-trace` | 0 | 0 | 6 | 2 | 19 | 27 |
| `apps/desktop` | 3 | 0 | 4 | 0 | 16 | 23 |
| `qs-map` | 0 | 0 | 0 | 1 | 20 | 21 |
| `qs-log` | 0 | 0 | 2 | 1 | 18 | 21 |
| `qc-codegen` | 0 | 0 | 6 | 0 | 12 | 18 |
| `apps/lsp` | 0 | 0 | 1 | 0 | 14 | 15 |
| `qs-install` | 0 | 0 | 0 | 0 | 11 | 11 |
| `qs-wad` | 0 | 0 | 0 | 1 | 9 | 10 |
| 11 more crates, under 10 each | 5 | 1 | 9 | 4 | 32 | 51 |
| **Total** | 76 | 1 | 127 | 37 | 768 | 1,009 |

The file has no hand-added entry: its only comments are the four header lines. The crates added
since the check came (`qs-client`, `qs-game`, the map compilers, `qs-agent` and the rest) have
no entries, so the check has held for new code.

### A2. What the rule text asks and the checker does not read

| Rule text | The checker reads | Not read | Count in shipped code | Verdict |
| --- | --- | --- | ---: | --- |
| "A closed set of choices is an enum, not a `bool`" | a parameter typed exactly `bool` | visible `bool` fields | 200 (65 in `qc-sema`) | finding F6: 33 structs hold three or more |
| | | `Option<bool>` and tuple parameters | 1 (`qs-editor-view/src/fold.rs:85`) | finding, low |
| | | a `bool` payload on an enum variant | 4 | 2 accepted (`Bool(bool)` is a value type); `Pause(bool)` and `Translate(bool)` are findings, low |
| "...not a `bool` or a string" | nothing | `match` on string literals | 420 arms | accepted on a sample: the six largest files are each the one function that reads a word from text (console words, keywords, LSP methods, model formats). One finding: `qs-workbench/src/preview/entities.rs:337` `parse_value(kind: &str, ..)` |
| "not a `String` or a `Box<dyn Error>` made from text" | `Result<_, String>` in a library | `Result<_, &'static str>` | 3, all `qc-preproc/src/fte_directive.rs` | finding F8 |
| | | `Box<dyn Error>` | 1: `qs_commands::BoxError`, the error of `UndoStep::undo` and `redo` | finding F7 |
| | | an error variant holding a `String` | 167 | not judged one by one; the largest are `qs-sim` (25) and `qs-workbench` (12). Many carry another program's message (the bridge, a provider, the VM), which the rule allows |
| | | apps | 23 `Result<_, String>` in `apps/desktop`, 2 in `apps/cli` | accepted by the rule ("A binary may turn errors into text at the top"), but 9 are in `apps/desktop/src/agent/feature.rs`, below the top: finding, low |
| "An ID or a unit is a newtype with a private field" | names `id`, `index`, `entity`, `edict`, `slot`, `revision` and four suffixes | names `frame`, `model`, `texture`, `face`, `leaf`, `plane`, `number`, `channel` as raw integers | 35 | finding F9: `qs-render` (9), `qs-client` (6), `qs-map-light` (6) |
| | | a newtype with a `pub` field | 4 | `qc_sema::ty::ParamLabels(pub Rc<..>)` and three wrappers in `qs-render/src/gpu.rs`: finding, low |
| | nothing | visible `f32`/`f64` named as a time, angle, speed, distance or volume | 58 | 33 in `qs-client` and `qs-sim` are id's `float` fields, accepted as P5-19 accepted them. Finding F10 for the editor-side ones: `qs-layout/src/map_look.rs:122,124,418,420` (`yaw`, `pitch`), `qs-workbench/src/map_profile.rs:524,538` and `map_logic.rs:271` (`seconds`), `qs-map-edit/src/brush_tools.rs:339` (`distance`), `qs-render/src/pick.rs:23` |
| "A one-line function with one caller is inlined" | nothing | private one-line functions named twice | 65 | about a third are trait methods and serde defaults, which the rule does not cover. Finding F11 for the rest |
| "Code that differs only in a type is written once" | nothing | copied bodies | 4 groups | finding F5, with the duplicated types of B5 |
| "A number other than 0, 1 and 2 is a named `const`" | function bodies | macro arguments | not counted | stated in the rule text; no finding |

### A3. Lint exceptions

328 `#[expect]` attributes in shipped code, each with a `reason`. By lint:
`cast_possible_truncation` 153, `float_cmp` 64, `cast_precision_loss` 45, `cast_sign_loss` 31,
`too_many_lines` 28, `arithmetic_side_effects` 10. The six module-wide exceptions for
`unwrap_used` and its family are all on modules under `#[cfg(test)]`, or, for
`qs_map_edit::testing`, under `#[cfg(any(test, feature = "testing"))]`. No finding.

## Part B: the crate boundaries

A crate passes when six things hold:

- Its README states its purpose, layer and spec sections, and agrees with the code.
- Every dependency is used, points down, and suits the crate's purpose.
- Every public item has a dependent in another crate, or a public signature or the crate's policy
  keeps it.
- No third-party type leaks through a public signature of an L0 to L6 crate.
- Logic sits at the right height, and no type is defined twice.
- The crate is one thing.

Every crate not named in B1 to B6 passes criteria 1, 2, 4 and 5 as far as this audit read.

### B1. Purpose

| Crate | Finding |
| --- | --- |
| `qs-porting-example` | The README says "**Shipped:** no. Nothing depends on it; it exists to be read and copied." `crates/qs-sim/src/spawn.rs:346` and `:553` call `qs_porting_example::ed_new_string` in shipped code |
| `qs-map-gen` | The README has no layer line and no spec sections line |
| `quakec-engine` | The README says "Layer: apps" in prose and has no spec sections line |

### B2. Dependencies

No dependency is unused and none points up. Edges that do not suit the crate that owns the
code:

| Edge | What is used | Finding |
| --- | --- | --- |
| `qs-pak`, `qs-wad`, `qs-wav`, `qs-mdl`, `qs-bsp`, `qs-vfs` to `qc-progs` | `qc_progs::bytes::read_array` in all six; `qc_progs::crc` in `qs-pak`, `qs-bsp` and `qs-vfs`; no progs.dat type | Six format crates depend on the progs.dat crate for a byte reader and a CRC. `docs/conventions.md` calls where the shared reader lives "a layering decision"; no ADR or design document records one |
| `qs-sim` to `qs-porting-example` | `ed_new_string`, the port of id's `ED_NewString` (`pr_edict.c`) | A function the simulation needs lives in the worked example |

Crates with one dependent, for information: `qc-trace` (`qc-vm`), `qs-wav` (`qs-sound`),
`qs-git` (`qs-workbench`), `qc-codegen`, `qc-entities` and `qs-map-vis` (`qs-workbench`),
`qs-sound` (`qs-game`), `qs-layout`, `qs-update`, `qs-acp` and `qs-editor-view` (the desktop
app). `qs-workbench` depends on 33 workspace crates.

### B3. Public surface

P2-154's policy keeps the whole model of the format and engine-model crates public and narrows
the language crates and the L5 crates. The 23 crates added since have no stated policy.

| Crate | Layer | Policy | Public items | Candidates |
| --- | --- | --- | ---: | ---: |
| `qs-client` | L4 | none stated | 333 | 126 |
| `qs-workbench` | L5 | narrow | 637 | 121 |
| `qs-mdl` | L0 | keep the model | 186 | 62 |
| `qs-bsp` | L0 | keep the model | 178 | 57 |
| `qs-sim` | L4 | keep the model | 486 | 57 |
| `qc-progs` | L0 | keep the model | 155 | 44 |
| `qs-map-edit` | L5 | none stated | 344 | 37 |
| `qc-builtins` | L1 | keep the model | 164 | 33 |
| `qs-map` | L0 | keep the model | 259 | 32 |
| `qs-sound` | L4 | none stated | 107 | 25 |
| `qs-render` | L7 | none stated | 179 | 24 |
| `qs-wad` | L0 | keep the model | 88 | 20 |
| `qs-agent` | L6 | none stated | 80 | 16 |
| `qs-editor-view` | L7 | none stated | 137 | 15 |
| `qs-map-gen` | L4 | none stated | 95 | 12 |
| `qs-map-light` | L4 | none stated | 42 | 12 |
| `qc-trace` | L1 | keep the model | 45 | 12 |
| `qs-layout` | L5 | narrow | 154 | 11 |
| `qs-bots` | L4 | none stated | 49 | 10 |
| 36 more crates | | | 1,514 | 75 |
| **Total** | | | 5,232 | 801 |

Of the 801: 5 are named nowhere but their own definition, 60 only by their own crate's tests
(the appendix lists both), and 736 only by their own crate's shipped code.

Three things follow:

- **The narrowing policy has slipped where it is stated.** `qs-workbench` (121) and
  `qs-layout` (11) are crates P2-154 narrowed; their candidates are functions and constants
  added since with `pub` and no dependent. In `qs-workbench` they sit in `models.rs` (29),
  `tools.rs` (18), `preview.rs` and `preview/engine.rs` (24), `map_check.rs` (10) and
  `map_profile.rs` (9). The language crates held: `qc-lexer` 0, `qc-preproc` 3, `qc-syntax` 3,
  `qc-sema` 6, `qc-ide` 0, `qc-codegen` 0.
- **The reason for "keep the model" has passed for some crates.** The policy kept items
  public for "dependents that do not exist yet (the preview host, ADR-0004; the map editor)".
  Both exist now. What they still do not name in `qs-bsp`, `qs-mdl`, `qs-wad`, `qs-map` and
  `qs-sim` is a decision to make again, not a defect.
- **New crates need a policy.** `qs-client` exposes 126 items no other crate names, the
  most of any crate.

### B4. Leaks

No L0 to L6 crate has `egui`, `wgpu`, `winit`, `rowan`, `tokio` or `serde_json::Value` in a
public signature. `qs-game` (5, `egui`) and `qs-render` (3, `wgpu`) do, and are L7.

38 `pub use` lines re-export another workspace crate's items, so one item has several paths:
`qc_diag::Code` is also `qc_lexer::Code`, `qc_syntax::Code`, `qc_project::Code` and
`qc_ide::Code`; `qc_edict::SoundEntity` is also in `qs_client` and `qs_sound`. This is an
observation: a re-export can be the deliberate way a crate spares its dependents a second
dependency.

### B5. One concept, several definitions

The rule ("a type shared by two layers lives in the lower one", `.claude/rules/layering.md`)
against the definitions read:

| Type | Defined in | Note |
| --- | --- | --- |
| `Plane` | `qs-bsp/src/lib.rs:678`, `qs-sim/src/collision/hull.rs:37`, `qs-map/src/geometry.rs:98`, `qs-map-bsp/src/planes.rs:84` and `extended/vec.rs:81`, `qs-map-light/src/extended/math.rs:16`, `qs-map-vis/src/winding.rs:44` | seven definitions of a normal and a distance. `qs-bsp` and `qs-sim` are field for field the same; the others differ in `f32` or `f64` |
| `Winding`, `Vec3`, `Bounds` | `qs-map-bsp`, `qs-map-light`, `qs-map-vis` (and `qs-map`, `qs-map-gen` for `Bounds`) | each map compiler has its own vector, winding and bounds |
| `Degrees` | `qs-sim/src/scenario.rs:43`, `qs-render/src/camera.rs:13` | two `Degrees(f32)` newtypes, L4 and L7; `qs-layout` (L5) uses bare `f32` for yaw and pitch |
| `BreakpointId` | `qs-engine/src/client.rs:817` (public), `qs-game/src/game/debug.rs:22` | two `BreakpointId(u64)`, L4 and L7, for the two ends of one bridge message |
| `KeyMode` | `qs-settings/src/lib.rs:86`, `qs-editor-view/src/view.rs:194` | two public enums, L5 and L7 |
| `FaceId` | `qs-map-bsp/src/extended/faces.rs:42`, `qs-map-light/src/face.rs:156` | two `FaceId(usize)` |
| `ClipNode` | `qs-bsp/src/lib.rs:832`, `qs-sim/src/collision/hull.rs:65` | the file record and the simulation's own; different fields, so two types are right. Listed so it is not found again |
| C `isspace` | `qc-preproc/src/cond.rs:160`, `qs-map/src/cnum.rs:8`, `qc-builtins/src/localization.rs:55`, `qs-sim/src/spawn.rs:140` | four copies, two byte for byte |
| Search options | `qs-workbench/src/search.rs:197` and `:214`, `tools.rs:39`, `apps/desktop/src/multibuffer.rs:72` | `case_sensitive`, `whole_word`, `regex` as three bools in four structs |

Function bodies copied whole: `BspLump::name` (`qs-bsp/src/lib.rs:158`) and
`qs-map-edit/src/report.rs:104`, 17 lines; `Skill::level` in `qs-map-gen/src/playable.rs:87`
and `qs-sim/src/world/bots.rs:83`; `set` in `qc-preproc/src/fte_keywords.rs:523` and
`compiler_flags.rs:208`; `tidied` in `qs-map/src/uv.rs:166` and `brush_edit/tools.rs:305`.

The map compilers port three upstream programs that each have their own vector types, and the
extended dialect uses `f64` where id's uses `f32`. Whether they share one is a design question;
no ADR settles it.

**Height.** `apps/desktop` is 36,057 shipped lines. It names `qs_workbench` 105 times and
`qs_map_edit` 82 times; the `qs_map_edit` names read are command IDs, parameter structs and
read-only queries of `MapDocument`, and it dispatches commands at 87 sites. No map mutation
outside a command was found. `qs-game` (L7) holds about 5,000 lines with no drawing (`game.rs`,
`load.rs`, `demos.rs`, `audio.rs`, `game/debug.rs`); `docs/layers.md` places it in L7 as "the
preview host's game: its loop ..., its window and its bridge server, as a library the host
and the IDE both run", so this is as designed.

### B6. Cohesion

Observations only. `qs-workbench` has 637 public items, 21,247 shipped lines and 33 workspace
dependencies, and is the only L5 crate the apps reach most features through. `qs-sim` has 486
public items. Neither is proposed for a split here: no design document was found that says
where a line would go, and one would be needed first.

## The cut list

Severity is the cost of leaving it; confidence is how sure the finding is.

| # | Finding | Where | Severity | Confidence |
| --- | --- | --- | --- | --- |
| F1 | `ed_new_string` is shipped code living in the worked example, whose README says nothing depends on it | `crates/qs-sim/src/spawn.rs:346`, `:553`; `crates/qs-porting-example/README.md` | high | high |
| F2 | Six format crates depend on `qc-progs` for `bytes::read_array` and `crc` | B2 | medium | high |
| F3 | The narrowing policy has slipped in `qs-workbench` (121 candidates) and `qs-layout` (11) | B3 | medium | medium: the count is a name search |
| F4 | No public-surface policy for the 23 crates added since P2-154; `qs-client` has 126 candidates | B3 | medium | medium |
| F5 | One concept in several crates: `Degrees`, `BreakpointId`, `KeyMode`, `FaceId`, `Plane` in `qs-bsp` and `qs-sim`, C `isspace`, the search options; four copied function bodies | B5 | medium | high for the pairs named; the map compilers' vectors are a design question |
| F6 | 33 structs hold three or more visible `bool` fields; the checker reads only parameters | `qc-syntax/src/parser/mod.rs:385` (12), `qc-sema/src/check/expr.rs:32` (9), `qc-sema/src/resolve/mod.rs:794` (8), `qc-sema/src/lower/decl.rs:27` (7) | medium | medium: several are parser state or id's own flags (`Trace.allsolid`), which may stay |
| F7 | `qs_commands::BoxError` is a `Box<dyn Error>` in a library trait | `crates/qs-commands/src/command.rs:13`, `:149`, `:157` | medium | high |
| F8 | `Result<_, &'static str>` in a library | `crates/qc-preproc/src/fte_directive.rs:389`, `:638`, `:1138` | low | high |
| F9 | 35 raw-integer IDs under names the checker's list misses | A2; `qs-render/src/mesh.rs:248`, `:256`, `:352`, `pick.rs:17`, `:19` | low | medium: `frame: i32` in `qs-client` is id's field |
| F10 | Editor-side angles, times and distances as bare floats while `Degrees` exists | A2 | low | high |
| F11 | Single-use one-line helpers | `qs-client/src/hud.rs:318` `itoa`, `qs-editor-view/src/view.rs:1468` `digit_count`, `qc-sema/src/check/member.rs:1137` `token_after`, `qs-map-light/src/extended/lights.rs:127` `trimmed`, about 40 more | low | medium |
| F12 | 65 public items used nowhere or only by their crate's tests | appendix | low | high for the 5; medium for the 60 |
| F13 | README gaps | B1 | low | high |
| F14 | The "keep the model" policy's stated reason has passed for `qs-bsp`, `qs-mdl`, `qs-wad`, `qs-map`, `qs-sim` | B3 | low | medium |
| F15 | The baseline's 1,009 entries | A1 | known debt | high |

What the audit did not do:

- It did not read one by one each of the 167 error variants that hold a `String`, each of the 200
  `bool` fields or each of the 736 internally used public items.
- It did not compare near-duplicate code that differs in more than whitespace and comments.

## What was done (L-89, #1166)

The findings above are as the audit found them on `3e9274d9`. What the fix did with each:

| # | Outcome |
| --- | --- |
| F1 | Fixed. `ed_new_string` is `qc_edict::ed_new_string` (`crates/qc-edict/src/new_string.rs`), which `docs/porting.md` now walks through; `qs-porting-example` is removed. The EXAMPLE-1 statements keep their IDs: their meaning did not change |
| F2 | Fixed. `qs-bytes`, a new L0 crate, holds `read_array` and id's CRC. The six format crates depend on it and no longer on `qc-progs` |
| F3, F4 | Fixed for the crates whose policy is to narrow and the crates added since P2-154. Of their 293 candidates, 255 are `pub(crate)`, 12 of them under `#[cfg(test)]` because only tests read them (accessors such as `EditorView::vim_mode` and `Server::tool_names`); 6 were deleted (F12). 32 are left. Of these, 26 are the parameter, result and error types of commands, which a public signature names. The other 6 are entry points a spec statement or an upstream option gives. They stay public though only tests call them yet: `Bots::with_weapons` (BOT-6.1) and `with_seed` (BOT-8.1), `Light::with_scale`, `MapMesh::relight` (REND-5.5), `Md5Model::frame_count` (REND-12.2) and `Compiler::with_subdivide` (QBSP-1.1). The policy for the new crates is the default one: a public item has a dependent in another crate. `qs-client` and `qs-sound` are the exception: they keep their whole model public, as `qs-sim` does, because narrowing them put 27 ported engine functions under `#[cfg(test)]` |
| F5 | Fixed: one `BreakpointId` (`qs-bridge`), one `KeyMode` (`qs-settings`), one BSP `Plane` (`qs-bsp`, with `distance` as its method), one `Degrees` and `Seconds` (`qs-units`, a new L0 crate), one C `isspace` (`qs_bytes::is_c_space`, which replaced seven copies, not four), one `tidied` in `qs-map`. Accepted: `FaceId` and `ClipNode` name different index spaces and records. The search options repeat because serde cannot flatten into a `deny_unknown_fields` struct. `set` in `qc-preproc` is a `const fn` on two widths, which a generic cannot be. The map compilers' `Plane`, `Winding`, `Vec3` and `Bounds` stay separate: three upstream programs, and `f64` where id's has `f32`. Two copies first accepted here are gone since #1500 (Justin, 2026-12-26): a map's skill and a bot's are one `qs_sim::Skill`, and the commands answer `qs_bsp::LumpId` itself |
| F6 | One fixed: `Vim`'s `awaiting_register` and `awaiting_g`, which could not both hold, are one `Pending` enum. The rest are accepted, because each field is a fact that holds or not on its own, not one choice among several. They are id's `trace_t` and `client_t`, ericw-tools' `surfflags_t` and `triinfo`, FTEQCC's parser and definition flags, `printf` flags, command-line flags and command parameters |
| F7 | Accepted. `BoxError` erases the typed error of each undo step (`SettingsError`, `io::Error`, `MapEditError`); no site makes one from text, which is what the rule forbids |
| F8 | Fixed. `qc_preproc::fte_directive::Fault` names each of FTEQCC's eight directive errors and gives its text |
| F9 | Fixed for the renderer: `qs_render::ModelIndex` and `TextureIndex` are the places in `MapMesh::models` and `MapMesh::textures`, in `Batch`, `Hit`, `FlatFace`, `Animation::next` and `frame`. The other 26 are fields of ported records (`frame: i32` in `qs-client`, ericw-tools' `triinfo`) or numbers of another space (`Placement::model` is the model's number in its BSP, `SkinKey::model` a precache index), accepted as P5-19 accepted id's `float` fields |
| F10 | Fixed for angles and times: `qs-layout`'s camera pose and standard views use `Degrees`; `qs-workbench`'s task and trace timings use `Seconds`. The JSON is the bare number as before, and `docs/commands.md` did not change. Distances stay `f32`/`f64` in map units, which every coordinate is |
| F11 | Four inlined (`floor_of`, `pair_names_equal`, `read_field_int`, `float_field`). The rest are accepted under the rule's own exception: the name states a spec rule or a C idiom (`is_space`, `unzigzag`, `itoa`, `fused_dot`, `letter_value`), or the function is a trait method, a serde default or a builtin's entry |
| F12 | The items only tests read are `pub(crate)` under `#[cfg(test)]` in the narrowed crates. Seven had no caller anywhere. Six are deleted, by Justin's decision of 2026-11-28, with what only they used: see the table below. `Compiler::with_subdivide` stays: it is qbsp's `-subdivide`, which a compile profile may yet set |
| F13 | Fixed |
| F14 | Not changed, by Justin's decision of 2026-11-28: the format and engine-model crates keep their policy; 508 candidates remain in them |
| F15 | Out of scope. The baseline went from 1,009 to 1,004 entries: the CRC's two moved with it and were named, the model matrix offset lost its literal, and two were for the deleted `fold_builtin_call` and `bob_rotate` |

### Decided, and left as it is

- **Seven public items had no caller in any crate or test.** Where each came from:

  | Item | Added | Why it has no caller |
  | --- | --- | --- |
  | `qc_sema::fold_builtin_call`, `fold_floats` | PR 648, 2026-10-30, for `qc-codegen` | PR 701 (2026-11-04) made every body come from the intermediate layer and removed both calls. The checker folds through `builtin_call` and `both` in the same file, which these two wrap; FTEF-26.2 and FTEF-32.32 stay cited by other tests |
  | `qs_render::bob_rotate` | PR 624, 2026-10-29 | PR 679 (2026-11-03) took its one call out when the game client came: `qs-client` works `bobjrotate` out itself (CLIENT-5.3, `client.rs:2139`). REND-4.9 stays: its test still pins that a model is told by `EF_ROTATE` in its header, and the yaw is CLIENT-5.3's |
  | `qs_map_bsp::Compiler::with_subdivide` | PR 896, 2026-11-12 | Never called. It sets qbsp's `-subdivide` (QBSP-1.1); no command, profile or test asks for anything but the default |
  | `qs_map_gen::KIT_DOORWAY_WIDTH`, `KIT_DOORWAY_HEIGHT` | PR 1085, 2026-11-21 | Never read, by the kit either. `docs/agent-reference/maps.md` gives the same 112 and 128 in prose |
  | `qs_mcp::Server::serve_on` | PR 800, 2026-11-10 | Never called. `quakec-ide mcp` uses `serve_stdio` and the tests `serve_bytes`; the two others' docs point at it for their errors |

  All but `with_subdivide` are deleted.
- **The checker**, by Justin's decision of 2026-11-28, is not extended: `xtask/src/conv17.rs`
  reads none of A2's gaps, and review covers them.
- **`make docs-build` passes.** It failed on `main` with about 20 errors that predated this
  work (unclosed HTML tags in `xtask/src/oracles.rs`, ambiguous links in `qc-ide`,
  `qs-settings` and `qs-differential`, bracketed text read as links in `qc-diag`); they are
  fixed here. It is not a step of `cargo xtask ci`. The 61 links this work broke by narrowing
  are plain code text.

## Appendix: public items with no use outside their own definition or tests

| Crate | Item | Where | Used by |
| --- | --- | --- | --- |
| `qc-progs` | `fn ed_global_at_ofs` | `crates/qc-progs/src/read.rs:564` | its crate's tests only |
| `qc-types` | `fn is_declarable` | `crates/qc-types/src/lib.rs:188` | its crate's tests only |
| `qs-bots` | `fn with_weapons` | `crates/qs-bots/src/lib.rs:94` | its crate's tests only |
| `qs-bots` | `fn with_seed` | `crates/qs-bots/src/lib.rs:107` | its crate's tests only |
| `qs-bots` | `fn has_graph` | `crates/qs-bots/src/lib.rs:119` | its crate's tests only |
| `qs-bsp` | `const BSP_HULL1_MINS` | `crates/qs-bsp/src/lib.rs:235` | its crate's tests only |
| `qs-bsp` | `const BSP_HULL1_MAXS` | `crates/qs-bsp/src/lib.rs:237` | its crate's tests only |
| `qs-bsp` | `const BSP_HULL2_MINS` | `crates/qs-bsp/src/lib.rs:239` | its crate's tests only |
| `qs-bsp` | `const BSP_HULL2_MAXS` | `crates/qs-bsp/src/lib.rs:241` | its crate's tests only |
| `qs-bsp` | `const BSP_MAX_MAP_BRUSHES` | `crates/qs-bsp/src/lib.rs:323` | its crate's tests only |
| `qs-bsp` | `const BSP_MAX_MAP_MIPTEX` | `crates/qs-bsp/src/lib.rs:349` | its crate's tests only |
| `qs-bsp` | `const BSP_MAX_KEY` | `crates/qs-bsp/src/lib.rs:355` | its crate's tests only |
| `qs-bsp` | `const BSP_MAX_VALUE` | `crates/qs-bsp/src/lib.rs:357` | its crate's tests only |
| `qs-bsp` | `fn model_precache_index` | `crates/qs-bsp/src/lib.rs:2041` | its crate's tests only |
| `qs-bsp` | `fn hull_for_size` | `crates/qs-bsp/src/lib.rs:2048` | its crate's tests only |
| `qs-checkpoint` | `fn git_dir` | `crates/qs-checkpoint/src/lib.rs:165` | its crate's tests only |
| `qs-client` | `const FRAGS` | `crates/qs-client/src/client.rs:253` | nothing |
| `qs-client` | `fn set_gravity` | `crates/qs-client/src/client.rs:846` | nothing |
| `qs-client` | `const WINQUAKE` | `crates/qs-client/src/client.rs:105` | its crate's tests only |
| `qs-client` | `fn set_lerp` | `crates/qs-client/src/client.rs:830` | its crate's tests only |
| `qs-client` | `fn set_forwardmove` | `crates/qs-client/src/client.rs:857` | its crate's tests only |
| `qs-client` | `fn set_showscores` | `crates/qs-client/src/client.rs:867` | its crate's tests only |
| `qs-client` | `fn set_bar_lines` | `crates/qs-client/src/client.rs:872` | its crate's tests only |
| `qs-client` | `fn message_time` | `crates/qs-client/src/client.rs:939` | its crate's tests only |
| `qs-client` | `fn line_width` | `crates/qs-client/src/console.rs:207` | its crate's tests only |
| `qs-client` | `fn bonus_flash` | `crates/qs-client/src/view.rs:469` | its crate's tests only |
| `qs-editor-view` | `fn vim_mode` | `crates/qs-editor-view/src/view.rs:388` | its crate's tests only |
| `qs-editor-view` | `fn scrolled_across` | `crates/qs-editor-view/src/view.rs:528` | its crate's tests only |
| `qs-git` | `fn is_conflicted` | `crates/qs-git/src/lib.rs:152` | its crate's tests only |
| `qs-map` | `const MAP_MAX_BRUSHES` | `crates/qs-map/src/qbsp.rs:37` | nothing |
| `qs-map` | `fn linked_group_of` | `crates/qs-map/src/linked.rs:778` | its crate's tests only |
| `qs-map-bsp` | `fn with_subdivide` | `crates/qs-map-bsp/src/compile.rs:254` | nothing |
| `qs-map-edit` | `fn in_project` | `crates/qs-map-edit/src/testing.rs:47` | its crate's tests only |
| `qs-map-light` | `fn with_scale` | `crates/qs-map-light/src/lib.rs:430` | its crate's tests only |
| `qs-mcp` | `fn tool_names` | `crates/qs-mcp/src/lib.rs:369` | its crate's tests only |
| `qs-mdl` | `const SPR_ST_SYNC` | `crates/qs-mdl/src/spr.rs:42` | its crate's tests only |
| `qs-mdl` | `const SPR_ST_RAND` | `crates/qs-mdl/src/spr.rs:44` | its crate's tests only |
| `qs-mdl` | `const MD5_MAX_SKIN_FRAMES` | `crates/qs-mdl/src/md5.rs:30` | its crate's tests only |
| `qs-mdl` | `const MD5_FRAME_INTERVAL` | `crates/qs-mdl/src/md5.rs:36` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_ROCKET` | `crates/qs-mdl/src/mdl.rs:47` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_GRENADE` | `crates/qs-mdl/src/mdl.rs:49` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_GIB` | `crates/qs-mdl/src/mdl.rs:51` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_TRACER` | `crates/qs-mdl/src/mdl.rs:55` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_ZOMGIB` | `crates/qs-mdl/src/mdl.rs:57` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_TRACER2` | `crates/qs-mdl/src/mdl.rs:59` | its crate's tests only |
| `qs-mdl` | `const MDL_EF_TRACER3` | `crates/qs-mdl/src/mdl.rs:61` | its crate's tests only |
| `qs-mdl` | `const MDL_STVERT_SIZE` | `crates/qs-mdl/src/mdl.rs:67` | its crate's tests only |
| `qs-mdl` | `const MDL_TRIANGLE_SIZE` | `crates/qs-mdl/src/mdl.rs:71` | its crate's tests only |
| `qs-pak` | `const PAK_CRC_INIT` | `crates/qs-pak/src/lib.rs:55` | its crate's tests only |
| `qs-pak` | `const PAK_CRC_POLY` | `crates/qs-pak/src/lib.rs:58` | its crate's tests only |
| `qs-render` | `fn frame_count` | `crates/qs-render/src/md5.rs:174` | its crate's tests only |
| `qs-sim` | `const EDICT_SCALE` | `crates/qs-sim/src/protocol.rs:259` | nothing |
| `qs-sim` | `fn take_set_angle` | `crates/qs-sim/src/world.rs:645` | its crate's tests only |
| `qs-sim` | `fn take_sounds` | `crates/qs-sim/src/world.rs:1308` | its crate's tests only |
| `qs-sim` | `fn insert_at` | `crates/qs-sim/src/collision/area.rs:135` | its crate's tests only |
| `qs-sim` | `fn link_of` | `crates/qs-sim/src/collision/area.rs:147` | its crate's tests only |
| `qs-vfs` | `fn bytes_with_nul` | `crates/qs-vfs/src/lib.rs:269` | its crate's tests only |
| `qs-vfs` | `fn load_wad` | `crates/qs-vfs/src/lib.rs:680` | its crate's tests only |
| `qs-wad` | `const WAD_TYP_NONE` | `crates/qs-wad/src/lib.rs:53` | its crate's tests only |
| `qs-wad` | `const WAD_TYP_LABEL` | `crates/qs-wad/src/lib.rs:55` | its crate's tests only |
| `qs-wad` | `const WAD_TYP_PALETTE` | `crates/qs-wad/src/lib.rs:57` | its crate's tests only |
| `qs-wad` | `const WAD_TYP_QTEX` | `crates/qs-wad/src/lib.rs:59` | its crate's tests only |
| `qs-wad` | `const WAD_TYP_SOUND` | `crates/qs-wad/src/lib.rs:63` | its crate's tests only |
| `qs-wad` | `const WAD_CMP_LZSS` | `crates/qs-wad/src/lib.rs:70` | its crate's tests only |
| `qs-workbench` | `fn wait_checked` | `crates/qs-workbench/src/lib.rs:482` | its crate's tests only |
