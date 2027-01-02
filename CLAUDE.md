# CLAUDE.md

Guidance for Claude Code and other agents working in this repository. [`AGENTS.md`](AGENTS.md)
covers environment setup; [`.claude/rules/`](.claude/rules/) holds the detailed rules this file
summarises.

## Project overview

QuakeC Studio: a Rust IDE for QuakeC with its own compiler, live in-game preview, a built-in
agent and a map editor, on macOS, Windows and Linux. The core principle: **the foundations
model what the Quake engine actually executes**, ported from id's GPL source and proven
against it, so every feature above agrees with the game.

Read [`docs/roadmap.md`](docs/roadmap.md) first: it is the overall plan and says where we
are. Then [`docs/design/design-doc.md`](docs/design/design-doc.md) for the why,
[`docs/scope.md`](docs/scope.md) for what the MVP includes, and
[`docs/risks.md`](docs/risks.md) for what could go wrong.

## Architecture quick reference

```
editor/
├── crates/        qs-* library crates, one per layer component; qs-tests: the one cross-crate test binary (tests/it)
├── apps/          desktop app, CLI, LSP server binaries (names from ADR-0006)
├── xtask/         build automation: cargo xtask <command>, called from make
├── docs/          roadmap, design and mockups, ADRs (adr/), engine behaviour specs (spec/), conventions, testing bar
├── specs/         cached public specifications (LSP, MCP, ACP), verbatim; grep before fetching
├── plan/          requirements and backlog as data; GitHub issues are generated from it
├── scripts/       refresh-specs.sh; ci-changes.sh (light or full CI path, docs/ci.md)
└── .claude/       rules/, skills/, agents/, hooks/
```

**Layers.** A crate may depend only on crates in its own layer or a lower one;
`layers.toml` maps every crate and `cargo xtask layers` enforces it.
[`docs/layers.md`](docs/layers.md) explains the model and lists every crate by layer (a
generated table); [`.claude/rules/layering.md`](.claude/rules/layering.md) has the rules.

| Layer | Holds |
| --- | --- |
| L0 formats | progs.dat, .lno, PAK and WAD2, .map, BSP29/BSP2, MDL; the paths module (`qs-paths`) |
| L1 VM | qc-vm, qc-edict, qc-builtins: what the engine executes |
| L2 syntax | Preprocessor, lossless CST, progs.src project graph |
| L3 semantics | Resolution, types, dialects, engine-target database, LSP, map entity definitions |
| L4 bridges | Our QuakeC and map compilers; the engine bridge, game client, simulation and sound |
| L5 commands | Command engine, session, undo: one registry for UI, CLI, agent and MCP |
| L6 agent | Agent loop, model providers, checkpoints, MCP and ACP |
| L7 UI | The app on the chosen framework |
| apps | Desktop app, CLI, LSP server, preview host |

**Separate processes.** The oracles (id's VM and qcc, a pinned FTEQCC, later id's map tools
and ericw-tools, and id's engine as the engine oracle) are C programs in
`oracles/`, run only in CI to prove our ports match. The preview host is our own Rust app in
`apps/quakec-engine` ([ADR-0004](docs/adr/0004-preview-host-base.md)), built on our QuakeC VM,
`qs-sim`, `qs-sound` and the wgpu renderer, and runs as its own process, talking to the IDE over
a local socket. Its game is the library `crates/qs-game`: the game runs in its own docked window,
or in the IDE's Game tab, in the IDE's process, when the layout puts it there (ADR-0028).

**Two kinds of spec.** Engine and format behaviour is written up in
[`docs/spec/`](docs/spec/README.md) from id's source, with stable statement IDs that code and
tests cite. Public protocols we implement are cached verbatim in [`specs/`](specs/README.md).

## How work is organised

- Every piece of work is a GitHub issue generated from [`plan/`](plan/README.md). Each issue
  states its deliverable, acceptance criteria, verification, requirements and dependencies,
  and carries the shared definition of done from `plan/backlog/_meta.yaml`.
- Phases run in order (P0 to P10, then LATER). An issue depends on the previous phase's gate
  (unless a person closes it, as the MVP gate P4-25), and on the readiness review of any lower
  layer it builds on (`docs/testing.md`). Do not start an issue whose dependencies are open.
- To change the plan, edit `plan/requirements.yaml` or `plan/backlog/*.yaml`, run the checks
  below, open a PR, and sync GitHub with `plan/apply.py` after it merges. Do not edit issue
  bodies by hand; the sync overwrites them.
- Decisions go in `docs/adr/`, from `docs/adr/0000-template.md`;
  [ADR-0001](docs/adr/0001-record-decisions.md) is the process and `cargo xtask adr` checks it.
- `python3 plan/status.py --phase P0` shows what is closed, ready and waiting in a phase.

## Working autonomously

Use the project skills; [`docs/agents/README.md`](docs/agents/README.md) explains them and
how to run a whole phase under `/goal`. **No subagents but for the code review**
(Justin, 2026-10-29 and 2026-12-31): the session works every issue and fix itself, one at a time,
never through the Agent tool, a fork or a teammate. The one exception is the `code-review` skill
on a PR, which starts agents of its own.

- `/work-issue <n>` for one issue, `/run-phase <phase>` to work a phase issue by issue. A
  readiness review or gate needs a reviewer who did not write the code: ask Justin how.
- `needs:human` issues (decisions, hardware, credentials, legal, the MVP release) are
  prepared, never closed, by agents: `/prepare-decision`. When an agent stops on something
  only a person can resolve, it labels the issue `escalated` and comments.
- `/readiness-review` for `type:readiness` issues, `/gate-review` to close a phase gate once
  nothing in the phase straggles, `/plan-change` to change the plan.

## Commands

```bash
make ci                                   # exactly what CI runs (cargo xtask ci); must pass before any merge

make help                                 # every Makefile target: fmt, lint, test, test-coverage, test-mutants, audit, ...

cargo build --locked
cargo test --locked                       # every unit test, plus the qs-tests binary
cargo test -p qs-tests                    # cross-crate tests, including the spec-citation ratchet
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo deny check advisories bans licenses sources

cargo xtask conventions                   # config files match docs/conventions.md; no CONV-17 violation beyond docs/audits/conv-17-baseline.tsv
cargo xtask conv17-baseline               # remove fixed entries from that baseline; it never adds one
cargo xtask adr                           # ADRs follow the template and are indexed
cargo xtask layers [--write]              # no crate depends on a higher layer (layers.toml); check (or write) the crate table of docs/layers.md
cargo xtask licenses                      # SPDX lines and ported-file headers; skips cached specs
cargo xtask citations                     # every upstream file, function and line of C cited is in the pinned source, which it fetches and prints the folder of (network the first time)
cargo xtask attribution                   # every asset is listed in ATTRIBUTION.md
cargo xtask notices --out <file>          # the third-party notices a release package carries (ADR-0029); --check: every linked crate states a license
cargo xtask oracles                       # build the oracles from id's sources, run the VM vectors and the builtin and grammar differentials (network, C compiler)
cargo xtask oracles maps                  # build id's qbsp, vis and light and ericw-tools (CMake, TBB, Embree 4) and compile a room with each (network)
cargo xtask oracles models [--rounds n]   # build id's modelgen and compare the models it and qs-mdl write from the same generated scripts (L-47, MDL-8; network)
cargo xtask oracles fte [--record]         # FTE's opcodes in our VM against FTEQW's own virtual machine: the vectors of docs/spec/vectors/fte-vm/ and random programs (FTEVM; network)
cargo xtask oracles fte-server [--record]  # small programs in our server against FTEQW's own dedicated server: docs/spec/vectors/fte-server/ (network)
cargo xtask oracles build                 # build the oracles (id's VM and qcc, the pinned FTEQCC) and print where they are, for the jobs that only need their programs
cargo xtask oracles id101|rerelease <codebase dir>  # id 1.01 through qcc, or the rerelease's codebases through FTEQCC, and each through our compiler
cargo xtask oracles fuzz all --time 600   # fuzz the VM oracle's own targets (scenario, init, progs) with libFuzzer (clang)
cargo run --release -p xtask -- map-diff [--map <name>]...  # qs-map-bsp against id's qbsp and ericw-tools' qbsp on every corpus map: leaks, entities, faces, traces (P6-07; release, the brush BSP is slow unoptimized)
cargo run --release -p xtask -- light-diff [--map <name>]...  # qs-map-light's lightmaps against id's light on every corpus map, both modes, and the extended dialect's against ericw-tools' light (P7-01, L-22, L-23)
cargo xtask fuzz qc-progs --time 10m      # one fuzz target (nightly, cargo-fuzz); no target runs all
cargo xtask engines [--check]             # regenerate (or check) the engine-target tables from their pinned sources (network)
cargo xtask compiler-diff [--fast]       # the compiler differential's CI subset: qcc against qc-codegen on id 1.01, 32 rounds
cargo xtask format-corpus [--vanilla] <codebase>...  # formatting twice is formatting once, and each module compiles to the same progs.dat (P4-34)
cargo xtask entity-corpus [--write] [--maps <game dir>] [--logic] <codebase>...  # entity definitions against docs/spec/vectors/entities/, every map classname defined (P5-03), and with --logic each map's triggers fired (L-76)
cargo xtask next-edit-corpus <codebase>...  # a field retyped where it is declared is suggested at every use, and each suggestion taken (P4-11)
cargo xtask compiler-diff --full <codebase>  # 128 rounds over one codebase (id-1.01, a rerelease codebase or a corpus mod); up to an hour each, so run them one at a time or in parallel
cargo xtask compiler-diff --functions <codebase>...  # each function of an FTEQCC codebase cut into a program of its own and called alone (DIFF-15)
cargo xtask compiler-diff --functions <codebase> --shard k/n  # every n-th group from the k-th; --merge <executed.tsv>... holds the shards together to the bar (DIFF-15.10)
cargo xtask bridge-client <game root>      # qs-engine's client against the real preview host, headless (LibreQuake in CI)
cargo xtask hexen2-play <install> [--progs <progs.dat>]  # Hexen II in the preview host, headless: a new game with each class, demo1's exit, then ravdm1 in deathmatch with two players and two bots and demo1 in coop with a bot (L-91, L-126; game data, local)
cargo run --release -p xtask -- level-study [--quake <dir>]... [--hexen2 <dir>]... [--packs <id>,...] [--seeds <n>] [--write]  # measure real levels and the generator's into docs/level-study.md (L-241; game data, local)
cargo xtask smoke [--journey <j>,...] [--game quake|hexen2=<dir>]... [--on-screen] [--live-agent]  # the pre-tag smoke test: generated and real levels played, every id level to its exit, a mod, a map, an ACP agent, every command (docs/releasing.md; game data, local)
cargo xtask scenario <file> [--game <game>] [--on fteqw] [--map <file.map>] [--repeat n] [-- <engine words>]  # a scenario in qs-sim, n times, each result the same (SCN-2.5)
cargo xtask bot-match <file> [--repeat n] [-- <engine words>]  # bots in deathmatch until each has moved, one has killed another and one that died has brought itself back; each match the same (L-87)
cargo xtask offline <id 1.01 codebase> [--game <dir>]  # the app makes no network request with no provider (Linux: unshare, strace; P4-16)
cargo xtask hexen2 <data dir>             # each Hexen II progs*.dat loads, is refused as Quake's, and lays out its system definitions (L-91)
cargo xtask sim-diff [--game quakeworld|hexen2] <route> [--map <name>]... [-- <engine words>]  # qs-sim against id's server, qwsv or uHexen2's, frame by frame (DIFF-16, QW-8.5)
cargo xtask view-diff [--game hexen2] [--map <name>]... [-- <engine words>]  # the preview host's frames and sound against id's whole engine, or uHexen2's, every map's start (VIEWDIFF)
cargo xtask commands [--check]            # regenerate (or check) docs/commands.md from the command registry
cargo xtask keymap [--check]              # regenerate (or check) docs/keymap.md from the registry and qs-layout's default keys
cargo xtask compatibility [--out <file>]  # write docs/compatibility.md from the fetched conformance corpus (P4-21; every release)
cargo xtask corpus verify|fetch|build     # the conformance corpus: check the manifest, fetch codebases into the cache, build them with the oracles
cargo xtask assets fetch|precache         # the test assets (LibreQuake, the corpus maps) the CI corpus steps read
cargo xtask lex-corpus <dir>              # every corpus file under dir lexes
cargo xtask parse-corpus|project-corpus|fteqcc-profile <codebase>...  # every file parses; each file graph matches FTEQCC's; every module resolves under the FTEQCC profile
cargo xtask sema-corpus <codebase>=<progs.dat>...  # each module's index against its golden file and the oracle's progs
cargo xtask lsp-corpus <codebase>         # the language server over a codebase, against its golden file
cargo xtask codegen-corpus [--game quakeworld] <codebase>...  # every module of each codebase compiles with our compiler; with --game, each progs loads only under that game
cargo xtask engine-signs <codebase or .dat>...  # what in each program tells which engine it was made for, a table row each (docs/spikes/engine-signs.md)
cargo xtask codegen-corpus --lowering <codebase>...  # how far the typed tree's lowering covers each module's bodies: lowered, copied by gap, diverged (L-109)
cargo xtask map-corpus <dir>...           # every .map round-trips
cargo xtask pack-corpus [--write] [<pack>...]  # every map, model and picture of the map packs reads; what stops each engine (L-96; network, GBs)
cargo xtask differential [--fast|--full]  # the VM differential suite against the oracle: the CI subset, or every scenario
cargo xtask evals --check|--run           # the agent's evals: each task's scenario checked (CI), or the tasks run on a model
cargo xtask bench [--accept]              # the time and memory budgets (docs/perf-budgets.md) against their history
cargo xtask bench soak [--rounds n]       # the memory table's soaks alone, each also leaking on purpose, which must fail (TEST-13)
cargo xtask contrast                      # the theme's colours meet their contrast ratios

scripts/refresh-specs.sh --verify         # cached specs match specs/manifest.tsv (offline)
scripts/refresh-specs.sh                  # refresh specs/ from the origins
git diff --name-only main | scripts/ci-changes.sh classify   # would CI take the light path?
prek run                                  # the pre-commit hooks
```

`make ci` runs every `cargo` and `cargo xtask` step above and `refresh-specs.sh --verify`,
but never a refresh; the individual commands are for narrowing down a failure.

The plan:

```bash
python3 plan/check.py --write-coverage            # every requirement covered, dependencies valid, templates complete
(cd plan && python3 -m unittest discover -p 'test_*.py')  # every plan test, as cargo xtask ci runs them
python3 plan/gen_readiness.py                     # after adding or relabelling feature or test issues
python3 plan/apply.py --repo quakecstudio/editor  # sync labels, milestones and issues (idempotent)
python3 plan/status.py                            # the current phase's progress; the last line is the verdict
python3 plan/status.py --readme                   # refresh the README's Next run block (current phase and /goal command)
```

**Toolchain:** Rust 1.101.0, edition 2024, pinned in `rust-toolchain.toml`; max line width 100.
Python 3 with PyYAML for `plan/`.

## Code conventions

[`docs/conventions.md`](docs/conventions.md) is the full set, adopted from vouch with this
project's own type design rules (CONV-17), and
`cargo xtask conventions` checks the configuration against it.

### No panics

Shipped crates never panic. Clippy denies, among others: `unwrap_used`, `expect_used`,
`panic`, `unreachable`, `todo`, `unimplemented`, `exit`; `indexing_slicing` and
`string_slice` (use `.get()`); `arithmetic_side_effects`, `integer_division`,
`modulo_arithmetic` (use `checked_*`, `wrapping_*` or `saturating_*`, whichever the spec
says); the `cast_*` lints (use `try_from` or a spelled-out conversion); `float_cmp`. `unsafe`
is denied everywhere.

An exception is `#[expect(lint, reason = "...")]` at the narrowest scope, never `#[allow]`
and never crate-wide in a shipped crate. In the VM and compiler the reason cites the spec
statement: `#[expect(clippy::float_cmp, reason = "spec VM-12.3: exact IEEE comparison")]`.
Test modules opt out locally with a module-level `#![expect(..., reason = "test code: ...")]`.

### Porting from id's source

The whole project is GPL-3.0-or-later ([ADR-0002](docs/adr/0002-license-model.md)), so
id's source may be ported directly. Keep id's copyright line, cite the file, function and
commit in the `Ported from` header line, document the behaviour in `docs/spec/`, and prove
it with a differential test against the oracle. [`docs/porting.md`](docs/porting.md) is the
process, with a worked example; [`.claude/rules/porting.md`](.claude/rules/porting.md) is the
checklist.

### Everything else

- **Files:** every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- **Dependencies:** declared once in `[workspace.dependencies]` with an exact version and
  `default-features = false`; licenses compatible with GPL-3.0-or-later (`deny.toml`). Add
  sparingly, and justify each one.
- **Type design (CONV-17):** enums, not booleans or strings, for a closed set of choices;
  newtypes with private fields and constructors for IDs and units; behaviour that reads one
  type is a method on it; no single-use one-line helper unless its name adds meaning;
  generics and traits over duplicated code; error enums, not strings, in library crates;
  named constants, not magic numbers. `cargo xtask conventions` fails on a new `bool`
  argument, library `String` error, free function on a crate type, type split over several
  `impl` blocks in one module, raw-integer ID or magic number; the rest is the pre-land code review's, which `land.sh` requires in the PR body.
- **Diagnostics:** `tracing`, never `println!`. Paths come only from `qs-paths`.
- **Writing:** one idea to a sentence, conditions as a list, every "it" with one meaning:
  [`.claude/rules/plain-writing.md`](.claude/rules/plain-writing.md).
- **Docs:** public items have rustdoc; every crate README states its purpose, layer and the
  spec sections it implements.
- **UI:** match the approved mockups in [`docs/design/`](docs/design/README.md).

## Testing

[`.claude/rules/testing.md`](.claude/rules/testing.md) has the detail;
[`docs/testing.md`](docs/testing.md) is the bar.

- A test of one crate lives in that crate. Cross-crate tests are modules in
  `crates/qs-tests/tests/it/`, never new files under `tests/`.
- **Cite the statement a test pins:** `// spec VM-12.3: <paraphrase>` on the line above. The
  spec-citation ratchet (`crates/qs-tests/tests/it/spec_coverage.rs`) fails when a statement
  in `docs/spec/` loses its last citing test, and `docs/spec/requirements.tsv` must list every
  statement.
- Fixtures come from factories taking a spec struct whose `Default` is the ordinary case.
- Tests never wait on the wall clock.
- **Tests before climbing:** a layer's dependants wait until its suite passes readiness.

## Git

`main` only accepts changes through a pull request (the merge queue is off): work on a branch
named `<type>/<issue>-<slug>` and open a PR with `Closes #<issue>`. Conventional Commits, at most 72
characters, imperative. **No Co-Authored-By trailers, and no "Generated with" footer or any
other attribution in a PR body or commit**: PRs are squash-merged, so the body becomes the
commit. An agent squash-merges its own PR once CI passes
(`.claude/skills/work-issue/scripts/land.sh`), only after its `code-review` self-review is
recorded in the PR body (`work-issue`), except for `needs:human` issues, which wait for
Justin, and merges `main` into any other open branch afterwards. Separate pieces of work use
separate worktrees. See
[`.claude/rules/branching.md`](.claude/rules/branching.md) and
[`.claude/rules/commits-and-issues.md`](.claude/rules/commits-and-issues.md).

## What not to do

1. **Don't panic in shipped code**: no `unwrap`, `expect`, `panic!`, `[]` indexing, unchecked
   arithmetic or `as` casts. Write out what C does instead.
2. **Don't state what a spec, or id's code, requires from memory**, nor the name of a function or
   file of an upstream's. Open the source `cargo xtask citations` fetches and copy it. Quote it: the section and
   the verbatim text, from `specs/`, `docs/spec/`, id's source at the pinned commit, or a URL
   fetched this session. Report MUST, SHOULD and MAY as written, and say so when the source is
   silent. See [`.claude/rules/specs-are-source-of-truth.md`](.claude/rules/specs-are-source-of-truth.md).
3. **Don't port without the four parts**: header with id's copyright and citation, spec
   section, citing tests, differential result.
4. **Don't depend upward** across layers, and don't put logic in the UI that belongs in a
   command.
5. **Never bundle Quake game data** (pak0/pak1) or QuakeC 1.06, which has no license. Never
   commit id's C; fetch third-party sources by commit and checksum.
6. **Don't edit issue bodies on GitHub** or leave follow-up work in a comment: change `plan/`.
7. **Don't weaken a check to get green**: no skipped tests, loosened lints, lowered ratchets or
   new baseline entries for code you wrote.
8. **Don't decide for Justin.** `needs:human` work is prepared, not merged.
9. **Don't diagnose with commands that write**, and after three identical failures stop and
   re-diagnose ([`.claude/rules/development-discipline.md`](.claude/rules/development-discipline.md)).
10. **Don't use em or en dashes** in docs, commits or messages; use plain hyphens.
11. **Don't propose on unchecked premises.** Before an ADR, a plan change or a refactor, prove
    each fact it rests on with a command, list every site it touches, and try the hardest step
    first; when one premise fails, re-check them all and report everything at once, in plain
    words ([`.claude/rules/development-discipline.md`](.claude/rules/development-discipline.md),
    rules 15 to 19).

## File locations

| Need | Location |
| --- | --- |
| The plan: requirements and issues | `plan/requirements.yaml`, `plan/backlog/*.yaml` |
| Overall plan and current phase | `docs/roadmap.md` |
| Design and approved mockups | `docs/design/` |
| Decisions | `docs/adr/` (template `0000-template.md`) |
| Engine behaviour specs | `docs/spec/` (index `requirements.tsv`, baseline `coverage-baseline.tsv`) |
| Command reference (generated) | `docs/commands.md`, from `crates/qs-commands` |
| Cached public specs | `specs/` (roster `specs/manifest.tsv`) |
| Porting process | `docs/porting.md`; worked example `crates/qc-edict/src/new_string.rs` |
| Rust conventions | `docs/conventions.md` |
| Testing bar and readiness reports | `docs/testing.md`, `docs/readiness/` |
| Gate reports | `docs/gates/` |
| Code audits (CONV-17, the public API boundary) | `docs/audits/` |
| Cross-crate tests | `crates/qs-tests/tests/it/` (one module per area) |
| App directories | `crates/qs-paths/` |
| Agent rules, skills, subagents, hooks | `.claude/rules/`, `.claude/skills/`, `.claude/agents/`, `.claude/hooks/` |
| Issue and PR templates | `.github/ISSUE_TEMPLATE/`, `.github/pull_request_template.md` |

## Knowledge base

`../quakecstudio-kb` (the `quakecstudio/kb` repository) holds decisions, dead ends, gotchas,
runbooks and conventions distilled from past sessions across the project's repositories. Read
it before designing or debugging, starting at its `index.md` and the directory indexes, with
`rg` over its markdown for a term; [`docs/agents/README.md`](docs/agents/README.md#the-knowledge-base)
has the queries. It is read-only from this repository (`.claude/settings.json` denies Edit and
Write there); it is refreshed by its own skill and pull requests.

## Specifications

Cached in `specs/`, byte-identical to their origins (`specs/README.md`); grep there before
fetching:

- [Language Server Protocol 3.18](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/): `specs/lsp/3.18/`
- [Model Context Protocol 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28): `specs/mcp/2026-07-28/`
- [Agent Client Protocol v1](https://agentclientprotocol.com/protocol/overview): `specs/acp/v1/`
- [Inter-Quake Export](https://github.com/lsalzman/iqm/blob/master/iqe.txt), the mesh format `model.import` reads: `specs/iqe/`

id's source, the specification for everything in L0 and L1, is pinned in
[`docs/porting.md`](docs/porting.md#upstreams): `id-Software/Quake` and the `qcc/` directory of
`id-Software/Quake-Tools`.
