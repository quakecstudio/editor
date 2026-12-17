# ADR-0033: Derive each crate's game types from one qc_progs::Game

- **Status:** Accepted
- **Date:** 2026-12-12
- **Decided by:** Justin Plock, 2026-12-12, choosing option A with exhaustive branches (2)
- **Issue:** [#1275](https://github.com/quakecstudio/editor/issues/1275) (L-128); carried out by [#1278](https://github.com/quakecstudio/editor/issues/1278) to [#1281](https://github.com/quakecstudio/editor/issues/1281) (L-129 to L-132)
- **Requirements:** ARCH-1, ENG-2

## Question

Where does each crate learn which game it runs (Quake, QuakeWorld or Hexen II), and must every
place that branches on the game be one the compiler lists when a game is added?

## Context

Hexen II and QuakeWorld were added to the preview host one difference at a time, each branch
written where the difference was found. [`docs/audits/game-seam.md`](../audits/game-seam.md)
(L-127, PR 1276) lists every one: 551 places in 16 crates, 243 deciding a game rule (the
server, the VM, the compiler, the formats), 231 the look (the client and the renderer) and 77
which game is running. It ranks four ways to draw the seam. This ADR picks one, and answers the
question the report leaves open: whether the branches a new game would pass without a compile
error are rewritten so that it cannot.

Two facts shape the options. First, the game is known in two places that copy each other:
`qc_progs::Game` (L0) and qs-game's `GameDefinition` (L7, `crates/qs-game/src/args.rs`), which
turns itself into each lower crate's type (`bsp_format`, `glowing_colours`, `liquids`, `look`,
and `MdlRules` and `EntSearch` in `load.rs`). Second, the client keeps each game's own state in
an `Option` of its own, `quake_world` and `hexen2` side by side
(`crates/qs-client/src/client.rs`), so nothing says they are exclusive, and a fourth game would
add a third.

A branch "a new game passes silently" is one whose `else` a new game takes without the
compiler saying so: `game == Game::Hexen2`, `matches!`, `if let`, a `match` with a `_` arm, or
a read of a per-game `Option` that is `None` for any other game. A `match` that names every
variant is the opposite: adding a variant makes it fail to compile until it is answered.

How established engines do it, quoted from their source at the commits
[`docs/porting.md`](../porting.md#upstreams) pins (quotes re-fetched for this ADR where marked):

- **FTEQW** runs every game in one program. Which game is installed is a row of a table
  (`engine/common/fs.c`, `gamemode_info[]`), and the server branches on the program it loaded,
  `engine/server/progs.h`: "`typedef enum {PROG_NONE, PROG_QW, PROG_NQ, PROG_H2, PROG_PREREL,
  PROG_TENEBRAE, PROG_UNKNOWN} progstype_t;	//unknown obtains NQ behaviour`" (re-fetched).
  `engine/server/pr_cmds.c` compares `progstype` on 62 lines (re-fetched). A game it does not
  know gets Quake's behaviour, by design.
- **QuakeSpasm** and **Ironwail** read globals everywhere, `Quake/common.c`: "`qboolean
  standard_quake = true, rogue, hipnotic;`" (QuakeSpasm, re-fetched).
- **uHexen2** fixes the game when the program is built, with `#if !defined(H2W)` in shared files
  and a whole copy of 46 files per game.

None has a type per layer or a trait per game; each answers "which game" once and branches on
the answer. FTEQW is the model option A follows; Rust's exhaustive `match` is what it adds.

## Verified premises

Run on main at `d881c3ba`.

| Premise | How it was checked | Result |
| --- | --- | --- |
| The report's inventory still holds | `python3 scripts/game-seam.py` | 551 sites in 16 crates: 243 rule, 231 look, 77 choice. Same as the report. |
| 219 sites are `match`es, 153 comparisons, 179 per-game `Option` reads or accessor calls | `python3 scripts/game-seam.py --rows`, counted by the Branch column | `match` 219; `==`/`!=` 133, `matches!` 14, `if let` / `let else` 6 (153); field 123, accessor 56 (179). |
| Option A rewrites 158 sites: 24 `GameDefinition` and 134 client-state reads | `--rows`, filtered on `GameDefinition` in qs-game and on `Client.hexen2`, `Client.quake_world`, `hexen2_state*`, `quake_world_state` | 24 and 134. |
| Every `match` the report counts names every game | A brace-balanced scan of each of the 219 `match` sites for a `_ =>` arm at the top level | **Not quite.** 11 have a `_` arm: `qs-bsp/src/lib.rs:364` (hull sizes), `qc-vm/src/exec.rs:351`, `qc-codegen/src/report.rs:125`, `qs-sim/src/collision/area.rs:535`, `qs-sim/src/host_commands.rs:302`, `qs-game/src/demos.rs:508`, `qs-render/src/play.rs:1173`, `1354`, `1905`, and two where the game is a guard (`qs-sim/src/console.rs:759`, `qs-game/src/seats.rs:183`). Some pair the game with a number, where `_` is needed for the number. These join the silent branches below: up to 209, not 198. |
| `qc_progs::Game` has the same three variants as `GameDefinition` | `crates/qc-progs/src/game.rs:108`, `crates/qs-game/src/args.rs` (`fn game`) | `Quake`, `QuakeWorld`, `Hexen2` in both; `GameDefinition::game` maps each to its namesake. |
| qc-progs can be depended on by any crate without an upward edge or a cycle | `layers.toml`; `cargo tree -p qc-progs -e normal --depth 1` | qc-progs is L0; it depends only on qc-types and qs-bytes (L0). |
| qs-bsp, qs-mdl, qs-client and qs-render do not depend on qc-progs directly; the last two already link it | `rg '^qc-progs' crates/<c>/Cargo.toml`; `cargo tree -p qs-client -i qc-progs`, same for qs-render | No direct dependency in any of the four. qs-client links it through qc-builtins and qs-sim; qs-render through qs-client and qc-builtins. qs-bsp and qs-mdl do not link it. |
| The client's game is fixed when the client is made | `rg` for assignments to `self.hexen2` and `self.quake_world` and `Some(Box::new(` in `crates/qs-client/src` | `Client::new`, `Client::quake_world` and `Client::hexen2` set it. Elsewhere `hexen2` is only put back after `take()` (4 sites, to borrow it beside `self`). **But** `qw_mut()` (`client/quakeworld.rs:1123`, 89 calls) creates QuakeWorld state on first use, so a Quake client could turn into a QuakeWorld one. |
| Nothing relies on `qw_mut()` creating the state | Spike: the creating closure replaced by a panic, qs-client and qs-game tests run | No test relies on it. With the closure a panic, `cargo nextest run -p qs-client -p qs-game` ran 676 tests and `-p qs-tests -p quakec-engine` 163, all passing. A live session was not run, so a path no test takes is unverified; L-130 makes the state fixed at construction and the compiler then lists every caller. |
| qs-sim's comparisons are mostly one question | `rg -o` of `== Game::` and `!= Game::` in qs-sim, outside tests, counted by variant | Of the 63 `==` and `!=` against `Game`, 40 ask "is it Hexen II", 20 "is it QuakeWorld", 3 "is it Quake". |

## Options

| Option | Consequences |
| --- | --- |
| A. Derive each crate's types from one `Game` | `GameDefinition` goes and `--definition` reads a `qc_progs::Game` (24 sites, qs-game). Each crate's own game type (`BspFormat`, `MdlRules`, `GlowingColours`, `Liquids`, `ModelGame` and the client's) gets `From<Game>` beside it, so each crate says what a new game means for it. qs-bsp, qs-mdl, qs-client and qs-render gain a direct dependency on qc-progs, all L0 or lower, no new layer edge. `Look` keeps `--look`: a game gives its default look (`Look::default_for(Game)`), since `QuakeSpasm` and `GlQuake` are both Quake. The client's two `Option`s become one enum (`Quake`, `QuakeWorld(Box<QuakeWorld>)`, `Hexen2(Box<Hexen2>)`), 134 sites. The other branches stay as they are. Size: one S issue for qs-game and the `From`s, one M for the client. |
| B. Keep the branches | Nothing changes. A new game adds a variant to each of 41 types and answers each `match` the compiler lists, then is found by hand at the up to 343 silent branches. `GameDefinition` and `Game` stay two lists. Not recommended: the two copies have no check that they agree. |
| C. One game type through every layer | The 40 per-crate types are deleted and every branch reads `Game` (414 sites in 16 crates). QuakeSpasm's model. `Look` still has to stay (it is not a function of the game), and the behaviour now on the types moves back into branches, against CONV-17 ("behaviour that reads one type is a method on it"). Not recommended. |
| D. A trait per layer, one struct per game | All 551 sites change. No engine of the four does it. It also pulls each difference out of the ported function it sits in, and `docs/porting.md` depends on that function to compare the port with its source. 158 of qs-sim's 165 sites are in files whose header names the id or uHexen2 function they port. Not recommended. |

The second question, for options A and B: what to do with the silent branches A leaves (153
comparisons, 45 per-game reads in qs-sim, qs-bots and the menu, and the 11 `match`es with a `_`
arm).

| Option | Consequences |
| --- | --- |
| 1. Leave them | FTEQW's behaviour: an unknown game takes Quake's path. No work now; a fourth game is audited by hand with `scripts/game-seam.py`. |
| 2. Make them exhaustive, and keep them so | Each repeated question becomes a method on its type with an exhaustive `match` inside (`Game::has_eight_hulls`, say), so a new game answers it once, there. One-off branches become `match`es. qs-sim's `Lifecycle` accessors and qs-bots' `Body.hexen2` become enums as the client's state does. `cargo xtask conventions` gains a check, from `scripts/game-seam.py`, that fails on a new comparison, `matches!`, `if let` or `_` arm against a game type outside that type's own `impl`. Up to 209 sites, mostly in qs-sim (86 comparisons), one M issue per crate group. |

## Decision

Option A with 2. `qc_progs::Game` is the one list of games: `--definition` reads it and qs-game's
`GameDefinition` goes. Each crate keeps its own game types, with their behaviour as methods, and
turns `Game` into them itself with `From<Game>` beside each type; `Look` takes its default from the
game and `--look` still overrides it. The client holds one game's state, as one enum, not an
`Option` per game. Every branch on a game outside that type's own `impl` is a `match` naming every
game, or a method whose `match` does. So adding a game is a list of compile errors. `cargo xtask
conventions` fails on a new comparison, `matches!`, `if let` or `_` arm over a game.

Why: A removes the one duplicated list and the one state two games could hold at once, and keeps the
per-crate types CONV-17 asks for. It is FTEQW's model, which the server already follows: one answer
to "which game", read where the games differ. Without 2, the next game is an audit of up to 209
silent branches, most of them in qs-sim, where a wrong rule is a wrong game. With 2, it is a list
the compiler gives, and the check keeps it so. B, C and D were not chosen for the reasons in
Options: B keeps two lists with no check that they agree, C undoes the behaviour on the per-crate
types, and D pulls each difference out of the function it ports.

## Consequences

Four issues in `plan/backlog/p5-p7.yaml` (LATER, `area:preview`), each naming its sites from the
report's inventory:

- **L-129** ([#1278](https://github.com/quakecstudio/editor/issues/1278), S): `GameDefinition`
  replaced by `qc_progs::Game` in qs-game (24 sites); `From<Game>` for `BspFormat`, `MdlRules`,
  `GlowingColours`, `Liquids`, `ModelGame` and `EntSearch` beside each type, and
  `Look::default_for`; qs-bsp, qs-mdl, qs-client and qs-render depend on qc-progs, with no new
  layer edge; `docs/layers.md` regenerated.
- **L-130** ([#1279](https://github.com/quakecstudio/editor/issues/1279), M): the client's
  `quake_world` and `hexen2` become one enum fixed when the client is made (115 field reads in
  qs-client, 19 accessor calls in qs-game); `qw_mut()` stops creating state.
- **L-131** ([#1280](https://github.com/quakecstudio/editor/issues/1280), M): qs-sim's 86
  comparisons, its per-game accessors and its `_` arms become methods on `Game` or `match`es.
- **L-132** ([#1281](https://github.com/quakecstudio/editor/issues/1281), M): the rest the same
  way, qs-bots' `Body.hexen2` as an enum, and the `cargo xtask conventions` check;
  `docs/conventions.md` states the rule.

The crate READMEs of qs-bsp, qs-mdl, qs-client and qs-render say they read `qc_progs::Game`.
A new game is then one variant of `Game` and the answers the compiler asks for.

## Links

- [#1275](https://github.com/quakecstudio/editor/issues/1275), the decision issue; the PR that
  merges this ADR.
- [`docs/audits/game-seam.md`](../audits/game-seam.md) (L-127, PR 1276), the inventory and the
  options.
- Related: ADR-0004 (the preview host), ADR-0017 and ADR-0018 (clean ports of FTEQW and
  QuakeSpasm), ADR-0031 (bots and local players).
- Sources: fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e `engine/server/progs.h`,
  `engine/server/pr_cmds.c`, `engine/common/fs.c`; sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5
  `Quake/common.c`; andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd
  `Quake/common.c`; sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03 `engine/`.
