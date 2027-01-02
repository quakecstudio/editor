# Behaviour specs

`docs/spec/` describes what the Quake engine and id's tools actually do: file formats, VM
semantics, builtins, limits. Each spec is written with id's source open and cites the file and
function it describes. Code that implements a spec section names it, and tests that pin a
behaviour cite it, so a reader can go from a test to the rule to id's C and back.

How a spec fits into porting a piece of id's code is in [`../porting.md`](../porting.md).
Start a new spec from [`_template.md`](_template.md).

## Stable IDs

Every spec file has a short upper-case **prefix**, registered in the table below. Every
section and every behaviour statement has an ID built from it:

| Thing | Form | Example |
| --- | --- | --- |
| Section | `<PREFIX>-<n>` | `VM-12` |
| Behaviour statement | `<PREFIX>-<n>.<m>` | `VM-12.3` |
| Named constant | `<PREFIX>_<NAME>` in upper snake case | `VM_MAX_STACK_DEPTH` |

Rules:

- A section's number is its ID, not its position. New sections take the next free number in
  the file, wherever they appear on the page. Statements likewise take the next free `m` in
  their section.
- An ID is never renumbered and never reused. A section or statement that no longer applies
  stays in place, marked **Withdrawn** with the reason and the replacing ID, so old citations
  still resolve.
- Changing what a statement means is a new statement; the old one is withdrawn. Fixing its
  wording is not.
- Section headings are `## <ID> <Title>` (for example `## VM-12 Integer division`), so the
  ID is greppable and the heading anchor is stable.
- Statements are list items that begin with the bold ID: `- **VM-12.3** ...`. Only these are
  normative; prose around them explains but does not bind.

## Citing a spec

| Where | How |
| --- | --- |
| Test | A comment on the line above the test: `// spec VM-12.3: <short paraphrase>`; several IDs are separated by commas |
| Code | The rustdoc of the item that implements a section says `Implements VM-12` and names the statements it relies on |
| `#[expect]` reason | `reason = "spec VM-12.3: exact IEEE comparison"` |
| Issue or PR | `Spec: VM-12, VM-13` in the body |

A test cites the statements it pins, not just the section. Readiness requires every active
statement to be cited (TEST-3 in [`../testing.md`](../testing.md)).

## The spec-citation ratchet

`crates/qs-tests/tests/it/spec_coverage.rs` checks, on every `cargo test`:

- Every active statement in `docs/spec/*.md` and its subdirectories, such as `docs/spec/engine/`, is
  cited in test code or is listed in [`coverage-baseline.tsv`](coverage-baseline.tsv). `README.md`
  and `_`-prefixed templates hold no statements. A citation is a line starting `// spec <ID>` in the
  test code of a Rust file under `crates/`, `apps/` or `xtask/`. `xtask`'s oracle module tests the
  oracles' C through the built oracle, and its `fixtures/` cite statements of their own.
- Only a citation in test code counts, since TEST-3 asks for a test citing each statement. Test code
  is any of these:
  - a file under a `tests` directory or named `tests.rs`;
  - an item marked `#[test]` or `#[cfg(test)]`, such as an inline `mod tests`;
  - the file of a module declared `#[cfg(test)] mod name;` (a test vector module such as
    `crates/qc-lno/src/vectors.rs`) and the files under its directory;
  - xtask's oracle scenarios in `xtask/src/oracles/scenarios/`, which are differential tests.

  A `// spec` line anywhere else cites nothing and is an error, so it cannot pass for coverage:
  shipped code names the statement it follows in a plain comment (`// VM-12.3: ...`) or its rustdoc.
  `crates/qs-tests/tests/it/spec_coverage/test_code.rs` decides, and skips xtask's fixture
  repositories in `xtask/fixtures/`.
- Every citation names a statement that exists and is not withdrawn. A citation names
  statements (`PREFIX-n.m`), never just a section.
- No statement in the baseline is cited: once a test cites it, it leaves the baseline in the
  same PR. The baseline only shrinks, and a crate passing readiness has none.
- [`requirements.tsv`](requirements.tsv) matches the spec files. On a mismatch the test
  prints the file's expected contents.

`requirements.tsv` is the index of every statement, one row each in file order,
tab-separated:

| Column | Meaning |
| --- | --- |
| `id` | The statement ID, `PREFIX-n.m` |
| `spec` | The spec file it is in, such as `vm.md` |
| `section` | Its section ID, `PREFIX-n` |
| `status` | `active`, or `withdrawn` when the text starts with `**Withdrawn**` |
| `statement` | The statement's text, continuation lines joined and whitespace collapsed |

`coverage-baseline.tsv` has the header `id` and one statement ID per line. A statement
written ahead of the code that implements it goes there, and the PR that adds the code
and its tests removes it.

Statements inside HTML comments are not read, which is how `_template.md` shows a withdrawn
statement without defining one.

## Writing a section

Each section holds, in this order:

1. **Source:** the id file and function it describes, with the repository and pinned commit.
2. **Behaviour:** numbered statements. Each states one observable fact, in terms a test can
   check, including the edge cases: empty input, limits, malformed data, and anything id's C
   leaves undefined. Where the C relies on undefined or platform-specific behaviour, the
   statement fixes one answer and says why (normally what the original x86 build did).
3. **Constants:** every limit or magic number as a named constant, with its value and the
   file, function and identifier it comes from. Code uses the constant's name, never a bare
   number.
4. **Test vectors:** inputs and expected outputs, each checked against id's code (through the
   oracles, [`oracles/README.md`](../../oracles/README.md)). Short vectors go in a table in the
   section; larger ones go in `docs/spec/vectors/<spec>/` and the section links them.

## Registry

| Prefix | File | What it covers | Issue |
| --- | --- | --- | --- |
| `AGPLAY` | [`agent-play.md`](agent-play.md) | An agent playing the running game as a player does: `input` holding the player's buttons as their keys do and turning the view, `advance` running whole host frames on a stopped clock, `game.act`, the state digest `state` and `game.state` answer, the conditions an `advance` waits on, `checkpoint` and `restore`, `goto`, the player walked to a place, and the view of what the player sees | [#1391](https://github.com/quakecstudio/editor/issues/1391), [#1393](https://github.com/quakecstudio/editor/issues/1393), [#1394](https://github.com/quakecstudio/editor/issues/1394), [#1395](https://github.com/quakecstudio/editor/issues/1395) |
| `BALANCE` | [`balance.md`](balance.md) | A map's balance sheet on each skill and in each kind of game: what the load records of each spawn function, the sheets and their tallies, what a pickup gives a player, and the damage of id's ammunition, for `map.balance` | [#1137](https://github.com/quakecstudio/editor/issues/1137) |
| `BUDGET` | [`budget.md`](budget.md) | How much of the target engine's limits a map uses: what is measured in a compile and in a spawn, the share and standing of each limit, and the issues it gives, for `map.budget` | [#1138](https://github.com/quakecstudio/editor/issues/1138) |
| `BOT` | [`bots.md`](bots.md) | The bots the preview host plays coop and deathmatch with: their client slots and the console's `addbot` and `removebot`, the ground as a graph, what a bot sees, where it goes, its aim, weapons and moves, its random numbers, and the host that drives it | [#1157](https://github.com/quakecstudio/editor/issues/1157) |
| `NAV` | [`navigation.md`](navigation.md) | How a player gets round a level, for bots, agents and the player alike: the areas it is cut into | [#1479](https://github.com/quakecstudio/editor/issues/1479) |
| `BRIDGE` | [`bridge-protocol.md`](bridge-protocol.md) | The preview bridge protocol: the socket and LSP-style framing, JSON-RPC 2.0 envelope, initialize and capabilities, events, commands, typed values, versioning and error codes, with the JSON Schemas under `bridge-schema/` | [#89](https://github.com/quakecstudio/editor/issues/89) |
| `BSP` | [`bsp.md`](bsp.md) | BSP29 maps: the header and every lump and field, what id's loader checks, visibility, lightmaps and hulls; the two BSP2 variants; `.lit` and `.ent` files; the FitzQuake lineage's loader, the default | [#142](https://github.com/quakecstudio/editor/issues/142) |
| `BUILTIN` | [`builtins.md`](builtins.md) | Every vanilla builtin, numbers 1 to 78: prototype, arguments, result, effects on edicts, globals and the engine, failures, and how faithfully each can be mocked | [#28](https://github.com/quakecstudio/editor/issues/28) |
| `CSM` | [`csqc-menuqc.md`](csqc-menuqc.md) | The functions DarkPlaces and FTE call in a CSQC or MenuQC module, their signatures, and the corpus's entry points mapped to them | [#187](https://github.com/quakecstudio/editor/issues/187) |
| `CON` | [`engine/console.md`](engine/console.md) | The console: its text and line wrapping, the notify lines, the console sliding over the view, and the line typed into it, as `console.c` and `keys.c` do | [#P3-34](../../plan/backlog/p3.yaml) |
| `CLIENT` | [`engine/client.md`](engine/client.md) | The client's side of the world: the entity slots and their two latest states, baselines and delta updates, the client data, server messages, interpolation between server frames, dynamic lights, temporary entities and beams, and the FitzQuake lineage's animation and movement interpolation | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `DIFF` | [`differential.md`](differential.md) | The differential harness: scenarios, the deterministic mock engine both VMs run in (map setup, clients, server frames, mock builtins), errors and the end of a run, comparing two traces, expected divergences, statement coverage | [#51](https://github.com/quakecstudio/editor/issues/51) |
| `EDICT` | [`edicts.md`](edicts.md) | Edict memory and numbering, the world and client edicts, spawn and remove with reuse timing, map entity spawning, QuakeC entry points and think timing, and the system globals and fields with who writes each | [#27](https://github.com/quakecstudio/editor/issues/27) |
| `ENGT` | [`engine-targets.md`](engine-targets.md) | The engine-target database: its pinned fact sources, the facts-only extraction from them, the builtin and extension tables of the seven target engines for each module kind, and the warning for a call of a builtin the target lacks | [#60](https://github.com/quakecstudio/editor/issues/60) |
| `EXAMPLE` | [`example.md`](example.md) | The worked porting example: entity-string escapes | [#9](https://github.com/quakecstudio/editor/issues/9) |
| `FIRE` | [`fire.md`](fire.md) | Firing an entity of the open map in `qs-sim`: the firing, the trace of what the program did, how a trace ends, the issues only running shows, and `map.fire` and `map.logic_issues` | [#1135](https://github.com/quakecstudio/editor/issues/1135) |
| `FTE` | [`dialect-fteqcc-rerelease.md`](dialect-fteqcc-rerelease.md) | The FTEQCC features the 2021 rerelease QuakeC uses, each a construct vanilla `qcc` rejects: `for`, `switch`, `break`/`continue`, `++`/`--`, compound assignment, `%`, `?:`, vector members, `const`, `var`, `nosave`, arrays, `typedef struct`, `enum`, `#pragma`; and that the rerelease fits version 6 | [#57](https://github.com/quakecstudio/editor/issues/57) |
| `FTEF` | [`dialect-fteqcc.md`](dialect-fteqcc.md) | The full FTEQCC dialect beyond the rerelease subset: integer and the other C scalar types, typed numeric literals, pointers, sized and multidimensional arrays, `struct`/`union`, `typedef`, `enumflags`, classes, accessors, `__variant`, and the remaining `#pragma` directives. They parse and resolve only, and codegen is marked later | [#81](https://github.com/quakecstudio/editor/issues/81) |
| `FTEBI` | [`fte-builtins.md`](fte-builtins.md) | What FTEQW does around a program: how it starts a game, and in Phase 9 its engine functions | [#1556](https://github.com/quakecstudio/editor/issues/1556) |
| `FTEMDL` | [`fte-models.md`](fte-models.md) | The models that FTEQW reads, IQM and Half-Life's among them: their animations, events and bones, and how they are drawn | [#1567](https://github.com/quakecstudio/editor/issues/1567) |
| `FTEMAT` | [`fte-materials.md`](fte-materials.md) | The materials of FTEQW, which say how the surfaces of a model are drawn: their scripts, passes and images | [#1573](https://github.com/quakecstudio/editor/issues/1573) |
| `FTENET` | [`fte-network.md`](fte-network.md) | What FTEQW's server and client tell each other past the protocols of id's games: the effects, the pictures and the names | [#1565](https://github.com/quakecstudio/editor/issues/1565) |
| `FTEVM` | [`fte-vm.md`](fte-vm.md) | FTEQW's virtual machine: its opcodes 66 to 281, the memory a pointer can reach, its bounds checks and messages, and where our port differs | [#1536](https://github.com/quakecstudio/editor/issues/1536) |
| `GMQ` | [`dialect-gmqcc.md`](dialect-gmqcc.md) | The GMQCC dialect Xonotic compiles with: `-std=gmqcc` and the flags Xonotic adds, each behaviour quoted from GMQCC's manual; parse and resolve, no code ported | [#194](https://github.com/quakecstudio/editor/issues/194) |
| `FS` | [`filesystem.md`](filesystem.md) | The game filesystem: search path order, `-basedir`, `-game`, `-path`, finding a file, the rerelease layout, recognising an install and its files by checksum, and FTE's own search path | [#29](https://github.com/quakecstudio/editor/issues/29) |
| `H2` | [`hexen2.md`](hexen2.md) | What Hexen II's engine does that id's WinQuake does not, as uHexen2 implements it: its program file, header CRCs and system globals and fields per version, and its server's limits and settings so far | [#1171](https://github.com/quakecstudio/editor/issues/1171) |
| `HUD` | [`engine/hud.md`](engine/hud.md) | The status bar, the inventory bar, the frag list, the scoreboards, the intermission and finale overlays, and the centre print, as `sbar.c` and `screen.c` draw them | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `INPUT` | [`engine/input.md`](engine/input.md) | The keys' bindings and the client's buttons: `bind`, the `+` and `-` commands, the move they make with the mouse and the settings, and the configuration the host keeps, as `keys.c`, `cl_input.c`, `in_win.c` and `host.c` do | [#P3-34](../../plan/backlog/p3.yaml) |
| `LIMIT` | [`limits.md`](limits.md) | Format, VM, server and qcc limits as named constants | [#25](https://github.com/quakecstudio/editor/issues/25) |
| `LIGHT` | [`light.md`](light.md) | id's `light`: the run and its fast and full modes, light entities and switchable styles, sample points, lighting a sample, writing lightmaps; and ericw-tools' coloured light and `.lit` | [#159](https://github.com/quakecstudio/editor/issues/159) |
| `LNO` | [`lno.md`](lno.md) | `.lno` line maps: which compilers write them, the header, the line and GMQCC column tables, matching a progs.dat, reading and writing | [#41](https://github.com/quakecstudio/editor/issues/41) |
| `MAP` | [`map.md`](map.md) | `.map` files: tokens, entities and key-value pairs, brushes, standard and Valve 220 texture definitions, the world and brush entities, the text both compilers read | [#142](https://github.com/quakecstudio/editor/issues/142) |
| `MD5` | [`md5.md`](md5.md) | The rerelease's MD5 models: tokens, the `.md5mesh` joints and meshes, the `.md5anim` hierarchy and frames, as QuakeSpasm-Spiked reads them | [#235](https://github.com/quakecstudio/editor/issues/235) |
| `MDL` | [`mdl.md`](mdl.md) | MDL alias models: header and the checks on it, skins and skin groups, texture coordinates, triangles, frames and frame groups, GLQuake's limits | [#142](https://github.com/quakecstudio/editor/issues/142) |
| `MENU` | [`engine/menu.md`](engine/menu.md) | The menus a local player uses: main, single player, load, save, options, help and the quit prompt, as `menu.c` draws and drives them | [#P3-34](../../plan/backlog/p3.yaml) |
| `MODF` | [`mod-files.md`](mod-files.md) | A mod's `descript.ion` and `bindlist.lst`: how Ironwail and QSS read them, what is written from the project file, where, and the warning of an impulse no QuakeC tests | [#1182](https://github.com/quakecstudio/editor/issues/1182) |
| `MOVE` | [`engine/move.md`](engine/move.md) | Monster movement: whether the ground is under a box, one step with stairs and edges, a step in a direction, choosing a new direction, moving toward a goal, as `sv_move.c` does | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `NET` | [`engine/net.md`](engine/net.md) | Server messages: the writers and buffers, the signon sequence and baselines, each frame's datagram with its time, client data and entity updates, the reliable messages | [#240](https://github.com/quakecstudio/editor/issues/240) |
| `PAK` | [`pak.md`](pak.md) | PAK archives: header, directory, reading entries, the modified-game CRC | [#29](https://github.com/quakecstudio/editor/issues/29) |
| `PART` | [`engine/particles.md`](engine/particles.md) | Particles: the pool, every effect's particles (explosions, impacts, splashes, trails, the entity field), their movement and colour ramps each frame, and how one is drawn, as `r_part.c` does | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `PHYS` | [`engine/physics.md`](engine/physics.md) | Server physics: the frame, thinking, pushers and what they carry, toss, bounce and fly, stepping monsters' falls, contact and forces, sliding, client slots, as `sv_phys.c` does | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `PRJ` | [`project-file.md`](project-file.md) | Projects: `quakec.toml` and its modules, bare projects, output paths, the two forms of `progs.src`, the directives that decide which files are read, and each module's ordered file graph | [#47](https://github.com/quakecstudio/editor/issues/47) |
| `PROGS` | [`progs.md`](progs.md) | progs.dat version 6 and FTE version 7, and the QC type layout | [#25](https://github.com/quakecstudio/editor/issues/25) |
| `PRULE` | [`engine/physics-rules.md`](engine/physics-rules.md) | The rules in which the physics of Quake's, QuakeWorld's and Hexen II's servers and FTEQW differ, and the variant that each engine takes | [#1552](https://github.com/quakecstudio/editor/issues/1552) |
| `QBSP` | [`qbsp.md`](qbsp.md) | id's map compiler from loaded `.map` to BSP29: planes and windings, brush contents, clipping hull expansion, CSG, the BSP tree and its split choice, portals, the outside fill and leak file, face merging, T-junctions, the portal file, and writing the BSP and its clipping hulls | [#158](https://github.com/quakecstudio/editor/issues/158) |
| `QC` | [`language.md`](language.md) | Vanilla QuakeC as id's `qcc` compiles it: lexing, `$frame`, the preprocessor, declarations, statements, expressions, types, `progs.src` and the progs each construct emits | [#30](https://github.com/quakecstudio/editor/issues/30) |
| `QCT` | [`qc-tests.md`](qc-tests.md) | QuakeC tests: unit tests (`test_` functions called in the VM) and scenario tests (`tests/*.scenario`), how each is found, run and judged, and `project.test` with its result | [#137](https://github.com/quakecstudio/editor/issues/137) |
| `QCD` | [`language-diagnostics.md`](language-diagnostics.md) | The error and warning catalogue with codes | [#30](https://github.com/quakecstudio/editor/issues/30) |
| `QW` | [`quakeworld.md`](quakeworld.md) | What id's QuakeWorld server does that WinQuake does not: its program file, header CRC and system globals and fields so far | [#1175](https://github.com/quakecstudio/editor/issues/1175) |
| `REND` | [`render.md`](render.md) | How the world's surfaces are drawn: polygons, texture and lightmap coordinates, lightmap texels, the palette; alias models, light styles and coloured light; dynamic lights, the sky, liquids, fog and sprites | [#146](https://github.com/quakecstudio/editor/issues/146), [#236](https://github.com/quakecstudio/editor/issues/236) |
| `RELEASE` | [`map-release.md`](map-release.md) | A map's release checklist as Ironwail prints it: the released BSP's lightmap and vis data, the intermission camera, the skill levels, the music track, the title and the sky textures, for `map.issues` | [#1183](https://github.com/quakecstudio/editor/issues/1183) |
| `RRE` | [`engine/rerelease.md`](engine/rerelease.md) | The 2021 rerelease's engine behaviour as QuakeSpasm implements it: the localization of game text, `localsound` and its message, the achievement message, and music as files | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `SCN` | [`scenario.md`](scenario.md) | Deterministic scenarios: the file (a route with a seed, a player start, assertions on globals and fields, and screenshots), the run in `qs-sim`, its result and its determinism, and `scenario.run` | [#107](https://github.com/quakecstudio/editor/issues/107) |
| `SND` | [`engine/sound.md`](engine/sound.md) | Sound: the channels, loading and resampling, starting, stopping and placing a sound in stereo, static and ambient sounds, and the mixer, as `snd_dma.c`, `snd_mix.c` and `snd_mem.c` do | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `SPR` | [`spr.md`](spr.md) | SPR sprites: header, frames and frame groups, and writing them | [#235](https://github.com/quakecstudio/editor/issues/235) |
| `START` | [`starts.md`](starts.md) | Where id1's QuakeC spawns a player in coop and deathmatch and when a spawn telefrags, and the checks of a map's player starts for `map.issues` | [#1158](https://github.com/quakecstudio/editor/issues/1158) |
| `TRACE` | [`trace.md`](trace.md) | The shared VM trace format: per-statement records, binary and JSON forms, reading engine-specific values | [#36](https://github.com/quakecstudio/editor/issues/36) |
| `VIEW` | [`engine/view.md`](engine/view.md) | The view: roll and bob, pitch drift, the eye and the weapon with damage kicks, idle sway and step smoothing, the intermission view, and the colour shifts for contents, damage, bonus items and powerups, as `view.c` does | [#236](https://github.com/quakecstudio/editor/issues/236) |
| `VIEWDIFF` | [`engine/view-diff.md`](engine/view-diff.md) | The view differential: the script both engines play, how the view is drawn, how frames and sound are compared, and the tolerances per map | [#242](https://github.com/quakecstudio/editor/issues/242) |
| `VIS` | [`vis.md`](vis.md) | id's `vis`: the run and its fast and full modes, reading the portal file, what a portal might see, the portal flow, the compressed visibility lump, ambient sounds | [#159](https://github.com/quakecstudio/editor/issues/159) |
| `VM` | [`vm.md`](vm.md) | QC virtual machine execution: opcodes, calls, the local stack, errors | [#26](https://github.com/quakecstudio/editor/issues/26) |
| `WAD` | [`wad2.md`](wad2.md) | WAD2 archives: header, directory, lump lookup, the lumps the engine reads | [#29](https://github.com/quakecstudio/editor/issues/29) |
| `WAD3` | [`wad3.md`](wad3.md) | The texture WADs a map names, WAD2 and Half-Life's WAD3, as QuakeSpasm reads them for a BSP's external textures | [#331](https://github.com/quakecstudio/editor/issues/331) |
| `WAV` | [`wav.md`](wav.md) | WAV sounds: chunks, the header and loop points `GetWavinfo` reads, what `S_LoadSound` plays | [#235](https://github.com/quakecstudio/editor/issues/235) |
| `WORLD` | [`engine/world.md`](engine/world.md) | World collision: the hulls of brush models and boxes, point contents, a line through a hull, clipping a move to an entity, area nodes, linking entities and touching triggers, and moving a box through the world, as `world.c` does | [#236](https://github.com/quakecstudio/editor/issues/236) |

A new spec registers its prefix here in the PR that adds it.
