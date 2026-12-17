# Scope

What QuakeC Studio v1 is, what it is not, where the MVP line falls and where everything past it
is tracked. It restates the [design document](design/design-doc.md) (Summary and goals, MVP
scope, Map editor) against the plan; if the two disagree, the design document wins and this page
is fixed. Requirement IDs (`GOAL-n`, `MVP-n`) are in
[`plan/requirements.yaml`](../plan/requirements.yaml).

`python3 plan/check.py` fails if an issue in the Post-MVP backlog (the plan's `LATER` milestone)
is not linked from this page, so moving an item out of the MVP means updating this page in the
same PR.

## Goals

From the design document's Summary and goals (`GOAL-1` to `GOAL-6`):

- A dialect-aware semantic engine (vanilla, FTEQCC, GMQCC; SSQC, CSQC, MenuQC) with fault-tolerant
  parsing, go-to-definition, references, rename and diagnostics, and our own compiler built on the
  same model, with no outside toolchain.
- Live preview: save, compile and see the change in a running engine, with breakpoints and entity
  inspection.
- A built-in agent harness whose tools are the same commands the UI uses, also exposed over MCP
  and a CLI.
- A built-in map editor and map compiler that share the QuakeC project, its entity definitions
  and the play loop.
- One Rust codebase, signed native builds for macOS (Apple silicon), Windows and Linux, and no crashes
  in shipped code.

Some goals are reached only after the MVP, in the post-MVP backlog: GMQCC, CSQC and MenuQC
modules are now read, resolved and compiled ([L-02](https://github.com/quakecstudio/editor/issues/186),
[L-09](https://github.com/quakecstudio/editor/issues/193),
[L-90](https://github.com/quakecstudio/editor/issues/1169); [compatibility.md](compatibility.md)
lists Xonotic's server, client and menu programs), and the map editor is Phases 5 to 7.

## Non-goals for v1

From the design document's "Non-goals for v1" (`GOAL-7`). Nothing in the plan builds these for
v1; where a later issue exists it is linked.

| Non-goal | Status | Link |
| --- | --- | --- |
| Quake 2 and Quake 3 map formats, and writing Half-Life's | Not planned. The map editor reads and writes Quake .map (standard and Valve 220) and writes BSP29, BSP2 and .lit only. Reading Half-Life's BSP version 30 and WAD3 is planned for Phase 5, after the MVP (MAP-24) | [Design doc: Non-goals for v1](design/design-doc.md#summary-and-goals), [Map editor](design/design-doc.md#map-editor) |
| GMQCC-only syntax | Read, resolved and compiled: Xonotic's three programs compile, and GMQCC's own test programs print what GMQCC's do but for the differences `oracles/gmqcc/divergences.toml` lists | [L-10](https://github.com/quakecstudio/editor/issues/194) spec, [L-02](https://github.com/quakecstudio/editor/issues/186) language model, [L-90](https://github.com/quakecstudio/editor/issues/1169) compiler |
| A web/WASM build | Planned after the MVP; the UI framework, egui, supports it ([ADR-0003](adr/0003-ui-framework.md)) | [L-07](https://github.com/quakecstudio/editor/issues/191) |
| Japanese and Chinese input through a real input method, recorded | After the MVP; the editor takes IME events and is tested with synthetic ones (UI-4) | [P2-151](https://github.com/quakecstudio/editor/issues/644) |
| Quake 2 or Quake 3 game code | Not planned. QuakeC Studio targets QuakeC (progs.dat, csprogs.dat, menu.dat) only | [Design doc: Non-goals for v1](design/design-doc.md#summary-and-goals) |

## MVP

The MVP is done when a modder can open the rerelease QuakeC, ask the agent for a new weapon,
review the diff and see it fire in a live game on macOS, Windows and Linux (`MVP-1`). It closes
with the Phase 4 gate, [#136](https://github.com/quakecstudio/editor/issues/136). The In list
below is confirmed, item by item, in [#21](https://github.com/quakecstudio/editor/issues/21);
anything that issue answers no to moves to the post-MVP backlog and onto this page.

### In (`MVP-4`)

| Item | Phase |
| --- | --- |
| Semantic core for the vanilla and FTEQCC dialects, SSQC module only | [Phase 2](https://github.com/quakecstudio/editor/milestone/3) |
| Editor with navigation, diagnostics, completion and hover docs | [Phase 2](https://github.com/quakecstudio/editor/milestone/3) |
| Our own compiler for vanilla plus the FTEQCC features the rerelease uses; no outside toolchain | [Phase 2](https://github.com/quakecstudio/editor/milestone/3) |
| Preview host with reload-on-save, breakpoints and an entity inspector | [Phase 3](https://github.com/quakecstudio/editor/milestone/4) |
| Agent panel with diff review, checkpoints and the agent tools; MCP server | [Phase 4](https://github.com/quakecstudio/editor/milestone/5) |
| Signed builds for macOS, Windows and Linux | [Phase 4](https://github.com/quakecstudio/editor/milestone/5) |
| Export a mod as a zip players can install: progs.dat, maps and the project's own assets, optionally in a PAK, with a README and license notices, never id's game data | [Phase 4](https://github.com/quakecstudio/editor/milestone/5) |

### Out

Everything in the design document's "Out (later)" list, each with its issue in the next section:

- GMQCC dialect, CSQC and MenuQC modules.
- Embedded game view, web build, and the map editor (Phases 5 to 7).

## Post-MVP

Every issue in the [Post-MVP backlog](https://github.com/quakecstudio/editor/milestone/9)
milestone (`MVP-3`). All of them wait for the MVP gate.

| Item | Design doc | Issues |
| --- | --- | --- |
| GMQCC dialect | Non-goals for v1; MVP scope, Out | [L-10](https://github.com/quakecstudio/editor/issues/194) Spec: GMQCC dialect; [L-02](https://github.com/quakecstudio/editor/issues/186) GMQCC dialect; [L-90](https://github.com/quakecstudio/editor/issues/1169) Compile the GMQCC dialect |
| CSQC and MenuQC modules | MVP scope, Out | [L-03](https://github.com/quakecstudio/editor/issues/187) Spec: CSQC and MenuQC modules; [L-09](https://github.com/quakecstudio/editor/issues/193) Implement CSQC and MenuQC modules |
| The rest of FTEQCC, beyond the features the rerelease uses | Compiler, Dialects in order | [L-01](https://github.com/quakecstudio/editor/issues/185) Spec: FTEQCC code generation beyond the rerelease subset; [L-08](https://github.com/quakecstudio/editor/issues/192) Generate code for full FTEQCC |
| Embedded game view | MVP scope, Out; Engine bridge, Docking; in the IDE's process by [ADR-0028](adr/0028-embedded-game-view.md), Justin, 2026-11-16 | [L-06](https://github.com/quakecstudio/editor/issues/190) Run the preview host's game loop from a library both apps use; [L-26](https://github.com/quakecstudio/editor/issues/1001) Embedded game view |
| Web build | Non-goals for v1; MVP scope, Out | [L-07](https://github.com/quakecstudio/editor/issues/191) Web build |
| ericw-tools class advanced lighting | Map editor, Our own map compiler | [L-12](https://github.com/quakecstudio/editor/issues/195) Advanced lighting (ericw-tools class) |
| Later engines' improvements in the preview host | Engine bridge; [ADR-0004](adr/0004-preview-host-base.md) | [L-13](https://github.com/quakecstudio/editor/issues/449) Adopt later engines' improvements in the preview host |
| A crmod7 match compared between the compilers in a world with movement and collision | Compiler, Testing; split from [P3-33](https://github.com/quakecstudio/editor/issues/689), narrowed by Justin on 2026-11-28 | [L-15](https://github.com/quakecstudio/editor/issues/737) Play a crmod7 match in qs-sim under both compilers |
| Coop and deathmatch with local players and bots | Engine bridge; asked for by Justin on 2026-11-27, [ADR-0031](adr/0031-bots-and-local-players.md) | [L-84](https://github.com/quakecstudio/editor/issues/1154) Run several clients in the server simulation; [L-85](https://github.com/quakecstudio/editor/issues/1155) Compare several clients with id's server frame by frame; [L-86](https://github.com/quakecstudio/editor/issues/1156) Play coop and deathmatch with several local players; [L-87](https://github.com/quakecstudio/editor/issues/1157) Play against bots that work with any mod; [L-88](https://github.com/quakecstudio/editor/issues/1158) Check and play deathmatch and coop maps from the map editor |
| The nightly Differential's per-function jobs within the runners' six hours | Testing; moved out of Phase 3 by Justin on 2026-11-10, after the gate review | [P3-43](https://github.com/quakecstudio/editor/issues/784) Make the nightly Differential finish within the runners' six hours |
| Next-edit suggestions | Editor and UI; moved out of the MVP by [ADR-0007](adr/0007-mvp-scope.md) | [P4-11](https://github.com/quakecstudio/editor/issues/122) Next-edit suggestions |
| External agents in the panel over ACP | Editor and UI, Product principles; moved out of the MVP by [ADR-0007](adr/0007-mvp-scope.md) | [P4-14](https://github.com/quakecstudio/editor/issues/125) Host external agents over ACP |
| Windows and Linux desktop checks | MVP scope; moved out of P4-24 and P4-23 by Justin on 2026-11-11, who has no Windows or Linux desktop, and the P4 gate's Windows and Linux demo on 2026-11-16 | [L-16](https://github.com/quakecstudio/editor/issues/851) Windows and Linux desktop checks |
| A new user's usability test of the guide | MVP scope (QA-8); moved out of Phase 4 by Justin on 2026-11-16: the guide is written, and no one is recording a test now | [P4-20](https://github.com/quakecstudio/editor/issues/131) User documentation |
| Rust 1.100 and its new APIs | Conventions (CONV-1); asked for by Justin on 2026-11-14 | [L-17](https://github.com/quakecstudio/editor/issues/956) Upgrade the workspace to Rust 1.100 |
| The findings of the 2026-11-28 audit of CONV-17 and the crate boundaries | Architecture, Conventions; asked for by Justin on 2026-11-28, [the audit](audits/boundaries-and-conv-17.md) | [L-89](https://github.com/quakecstudio/editor/issues/1166) Fix the findings of the boundaries and CONV-17 audit |
| Hexen II as a game the preview host runs (`quakec-engine --definition hexen2`). It has the 1.11 `PROGS.DAT` and `PROGS2.DAT` with their system definitions, opcodes and builtins. Its server is matched with uHexen2's frame by frame on `demo1`. It has protocol 19 and its client, its status bar, effects and four player classes. Raven's HexenC is compiled with our compiler for its formats (`-Thexen2`). The mission pack's `portals` is opened when installed, but its game has not been played, as the GOG copy has none. HexenWorld's protocol and game are not ported ([Hexen II](spec/hexen2.md)) | Not in the design doc, which names Quake only; asked for by Justin on 2026-11-29 | [L-91](https://github.com/quakecstudio/editor/issues/1171) Support Hexen II |
| Team Fortress, the QuakeC mod, in the corpus, built with our compiler and played in the preview host | Not in the design doc, which names no mod to play; asked for by Justin on 2026-11-29 | [L-92](https://github.com/quakecstudio/editor/issues/1173) Support Team Fortress |
| QuakeWorld, id's second engine for Quake, as a game the preview host runs (`quakec-engine --definition quakeworld`). It has its progs, builtins and server (matched with id's `qwsv` frame by frame), its protocol and client, and a deathmatch with local players and bots. It does not have its remote-only parts, such as downloads, the gamedir and the net graph ([QuakeWorld](spec/quakeworld.md)) | Not in the design doc, which follows WinQuake; split from L-92 by Justin on 2026-11-29 | [L-93](https://github.com/quakecstudio/editor/issues/1175) Port id's QuakeWorld |
| The rerelease's 2026 update, Dawn of the Machine and mods built on the add-ons, in the preview host | Engine bridge (ENG-16); found reading the engine releases func_arena reports, 2026-11-30 | [L-95](https://github.com/quakecstudio/editor/issues/1179) Play the rerelease's 2026 update and Dawn of the Machine as QuakeSpasm 0.97.0 does |
| The mission packs played with their own status bar and weapons | Engine bridge (ENG-15); found doing L-95, 2026-11-30 | [L-101](https://github.com/quakecstudio/editor/issues/1188) Play the mission packs with their own status bar and weapons |
| The add-ons' starters in the New Project dialog | Templates (QA-12); found doing L-95, 2026-11-30 | [L-102](https://github.com/quakecstudio/editor/issues/1189) Offer the add-ons' starters in the New Project dialog |
| A headless screenshot's centre print, centred | Engine bridge (ENG-12); seen doing L-95, 2026-11-30 | [L-103](https://github.com/quakecstudio/editor/issues/1190) A headless screenshot draws the centre print left of centre |
| The inventory row's ammo counts and frags, drawn | Engine bridge (ENG-12); seen after L-101, 2026-12-01 | [L-104](https://github.com/quakecstudio/editor/issues/1192) The inventory row draws no ammo counts or frags |
| Every free function that reads a crate type a method, and one impl block per type | Conventions (CONV-17); asked for by Justin reviewing PRs 1187 and 1191, 2026-12-01 | [L-105](https://github.com/quakecstudio/editor/issues/1194) Make every free function that reads a crate type a method |
| The map jams engines raise their limits for, in the map corpus | Testing (MAP-19); found reading the engine releases func_arena reports, 2026-11-30 | [L-96](https://github.com/quakecstudio/editor/issues/1180) Add the map jams engines raise their limits for to the map corpus |
| Alias model group intervals the FitzQuake lineage checks none of, read as it reads them when a model is measured past id's limits | Engine bridge (ENG-16); found by L-96's pack corpus, 2026-12-01 | [L-106](https://github.com/quakecstudio/editor/issues/1205) Alias model group intervals read past id's limits as the FitzQuake lineage reads them |
| FTEQCC's per-flag code generation, the reacc dialect, the compiler command line, `#merge` and `#datafile`, and the rest of the upstream inventories' rows not yet modelled | Compiler (COMP-3, LANG-5); Justin, 2026-12-05 | [L-107](https://github.com/quakecstudio/editor/issues/1217) Port the FTEQCC behaviour the upstream inventories list as not modelled |
| A typed tree of every function body, which the code generator reads instead of the checker's statements | Compiler (GOAL-2, ARCH-1); Justin, 2026-12-06, ADR-0032 | [L-108](https://github.com/quakecstudio/editor/issues/1224) Record a typed tree of every function body in qc-sema |
| The code generator lowers the typed tree itself, matched against the checker's statements | Compiler (GOAL-2, ARCH-1); Justin, 2026-12-06, ADR-0032 | [L-109](https://github.com/quakecstudio/editor/issues/1225) Lower the typed tree to the intermediate layer in qc-codegen |
| `qc-sema` generates no code; the diagnostics only code generation raises come from the compile | Compiler (GOAL-2, ARCH-1); Justin, 2026-12-06, ADR-0032 | [L-110](https://github.com/quakecstudio/editor/issues/1226) Stop qc-sema generating code |
| The code generator reads the declarations from the model, not the syntax | Compiler (GOAL-2, ARCH-1); Justin, 2026-12-06, ADR-0032 | [L-111](https://github.com/quakecstudio/editor/issues/1227) Give qc-codegen the declarations in compilation order instead of the syntax |
| The compiler's tests by spec section, the recorded cases as data | Compiler (GOAL-2, ARCH-1); Justin, 2026-12-06, ADR-0032 | [L-112](https://github.com/quakecstudio/editor/issues/1228) Group the compiler's tests by spec section and keep recorded cases as data |
| Every premise of a plan, an ADR or a refactor proved by a command before it is proposed | Process (CONV-13); Justin, 2026-12-07, after ADR-0032 | [L-113](https://github.com/quakecstudio/editor/issues/1233) Require verified premises before a plan, an ADR or a refactor |
| Commands declare what they need; the palette, command line and keybindings grey out what cannot run, with the reason | Editor (UI-25, UI-10, UI-23); Justin, 2026-12-08 | [L-114](https://github.com/quakecstudio/editor/issues/1235) Commands state what they need, and every surface disables them on it |
| Play and the play options disabled with a tooltip until a project is open | Editor (UI-25, UI-3); Justin, 2026-12-08 | [L-115](https://github.com/quakecstudio/editor/issues/1236) The toolbar disables Play and its options until a project is open |
| Panels and tabs that need a project or a game disabled with a tooltip, never hidden | Editor (UI-25, UI-24); Justin, 2026-12-08 | [L-116](https://github.com/quakecstudio/editor/issues/1237) Panels and tabs that need a project show disabled, saying why |
| A PR whose required macOS jobs got no runner lands after the jobs pass on a Mac, with the result on the PR | Process (QA-1, CONV-10); Justin, 2026-12-08 | [L-117](https://github.com/quakecstudio/editor/issues/1241) Land a PR whose macOS jobs got no runner by running them on a Mac |
| The nightly view and generated-program differentials pass again | Process (TEST-6, COMP-10, QA-4); Justin, 2026-12-08 | [L-118](https://github.com/quakecstudio/editor/issues/1243) The nightly view and generated-program differentials pass again |
| The command line shows what each argument takes and completes its values | Editor (UI-23, UI-24, QA-16); Justin, 2026-12-08 | [L-119](https://github.com/quakecstudio/editor/issues/1246) The command line shows what each argument takes and completes its values |
| The play options' lists open and are drawn as lists | Bug (ENG-18, UI-24); Justin, 2026-12-08 | [L-120](https://github.com/quakecstudio/editor/issues/1249) The play options' lists do not open and are drawn without frames |
| FreeCS and FreeHL compile, and GMQCC's checks of a function's end, a return without value and unreachable statements | Bug (COMP-1, COMP-2, COMP-3); Justin, 2026-12-09 | [L-121](https://github.com/quakecstudio/editor/issues/1255) FreeCS and FreeHL compile, and GMQCC reports a function's end reached with no value |
| Portal of Praevus starts and plays: the mission pack's `cl_playerclass`, Raven's `RAPO` models, Hexen II's startup script, configuration and bindings, no stray Quake menu | Bug (ENG-2, FND-1); found 2026-12-11 | [L-122](https://github.com/quakecstudio/editor/issues/1260) Portal of Praevus starts and plays in the preview host |
| Hexen II's menu, its CD music by `bgmtype`, the install's root `music/`, `stuffcmds` in the window and a failed map back to the console | Bug (ENG-2, FND-1); found 2026-12-11 | [L-123](https://github.com/quakecstudio/editor/issues/1263) Hexen II's menu, music and start in the preview host |
| Hexen II's screen and sound compared with uHexen2's client, as Quake's are with id's engine | Engine bridge (ENG-2, FND-1); asked for by Justin on 2026-12-11 | [L-124](https://github.com/quakecstudio/editor/issues/1265) Compare the preview host's Hexen II screen and sound with uHexen2's client |
| Hexen II's MIDI music, played with rustysynth and a bundled free General MIDI SoundFont | Engine bridge (ENG-2, FND-1); Justin, 2026-12-11 | [L-125](https://github.com/quakecstudio/editor/issues/1266) Play Hexen II's MIDI music |
| Hexen II co-op and deathmatch with local players and bots | Engine bridge (ENG-2, ENG-18, ADR-0031); asked for by Justin on 2026-12-11 | [L-126](https://github.com/quakecstudio/editor/issues/1267) Play Hexen II co-op and deathmatch with local players and bots |
| A report on one seam that separates each game's rules and look across the crates, with ranked options for a decision | Architecture (ARCH-1, ENG-2); asked for by Justin on 2026-12-11 | [L-127](https://github.com/quakecstudio/editor/issues/1270) Report how to separate each game's rules and look behind one seam |
| A decision on where each crate learns which game it runs, from the L-127 report's ranked options | Architecture (ARCH-1, ENG-2); L-127's report | [L-128](https://github.com/quakecstudio/editor/issues/1275) Decide where each crate learns which game it runs |
| The game read from one `qc_progs::Game`, each crate's game type derived from it | Architecture (ARCH-1, ENG-2); ADR-0033 | [L-129](https://github.com/quakecstudio/editor/issues/1278) Read the game from qc_progs::Game and derive each crate's game types from it |
| The client's per-game state held as one game's | Architecture (ARCH-1, ENG-2); ADR-0033 | [L-130](https://github.com/quakecstudio/editor/issues/1279) Hold the client's per-game state in one enum |
| The simulation's branches on the game listed by the compiler for a new game | Architecture (ARCH-1, ENG-2); ADR-0033 | [L-131](https://github.com/quakecstudio/editor/issues/1280) Make the simulation's branches on the game exhaustive |
| Every other crate's branches on the game listed by the compiler, and a check that keeps them so | Architecture (ARCH-1, ENG-2); ADR-0033 | [L-132](https://github.com/quakecstudio/editor/issues/1281) Make the other crates' branches on the game exhaustive and keep them so |
| The command line and MCP server ignore the game folder chosen in the app | Play testing before the next release (PLAT-2, QA-10, AGT-7) | [L-133](https://github.com/quakecstudio/editor/issues/1286) The command line and MCP server ignore the game folder chosen in the app |
| Symbol tools over MCP take only a byte offset while other tools answer line and column | Play testing before the next release (AGT-2, AGT-7) | [L-134](https://github.com/quakecstudio/editor/issues/1287) Symbol tools over MCP take only a byte offset while other tools answer line and column |
| The CLI, the MCP server and the app offer different command sets without saying so | Play testing before the next release (GOAL-4, AGT-7) | [L-135](https://github.com/quakecstudio/editor/issues/1288) The CLI, the MCP server and the app offer different command sets without saying so |
| MCP tool answers name the wrong tool, the app's buttons or an unexplained caution | Play testing before the next release (AGT-7) | [L-136](https://github.com/quakecstudio/editor/issues/1289) MCP tool answers name the wrong tool, the app's buttons or an unexplained caution |
| A map with no world brushes is reported sealed and then fails to light with no reason | Play testing before the next release (MAP-7) | [L-137](https://github.com/quakecstudio/editor/issues/1290) A map with no world brushes is reported sealed and then fails to light with no reason |
| A new map names no WAD, so its first check already has a problem | Play testing before the next release (MAP-5, MAP-7) | [L-138](https://github.com/quakecstudio/editor/issues/1291) A new map names no WAD, so its first check already has a problem |
| map.check reads the saved file, not the open map's edits | Play testing before the next release (MAP-2, MAP-7) | [L-139](https://github.com/quakecstudio/editor/issues/1292) map.check reads the saved file, not the open map's edits |
| An entity placed inside a brush is accepted without a warning | Play testing before the next release (MAP-4, MAP-7) | [L-140](https://github.com/quakecstudio/editor/issues/1293) An entity placed inside a brush is accepted without a warning |
| Adding a bot to a single-player game fails without saying how to make room | Play testing before the next release (ENG-18) | [L-141](https://github.com/quakecstudio/editor/issues/1294) Adding a bot to a single-player game fails without saying how to make room |
| The agent panel's controls stay enabled with no project open | Play testing before the next release (UI-25) | [L-142](https://github.com/quakecstudio/editor/issues/1295) The agent panel's controls stay enabled with no project open |
| Recent projects lists folders that no longer exist | Play testing before the next release (QA-10) | [L-143](https://github.com/quakecstudio/editor/issues/1296) Recent projects lists folders that no longer exist |
| With Stage Manager on, Play hides the IDE behind the docked game window | Play testing before the next release (ENG-9, UI-3) | [L-144](https://github.com/quakecstudio/editor/issues/1297) With Stage Manager on, Play hides the IDE behind the docked game window |
| The preview window's title shows debugging statistics | Play testing before the next release (ENG-2) | [L-145](https://github.com/quakecstudio/editor/issues/1298) The preview window's title shows debugging statistics |
| Staged edits show in the editor as if applied, and the review panel's lines go stale | Play testing before the next release (UI-5, AGT-3) | [L-146](https://github.com/quakecstudio/editor/issues/1299) Staged edits show in the editor as if applied, and the review panel's lines go stale |
| The toolbar's reload status sticks through later actions | Play testing before the next release (UI-3) | [L-147](https://github.com/quakecstudio/editor/issues/1300) The toolbar's reload status sticks through later actions |
| The IDE never plays a QuakeWorld program as QuakeWorld | Play testing before the next release (GOAL-3, ENG-2) | [L-148](https://github.com/quakecstudio/editor/issues/1301) The IDE never plays a QuakeWorld program as QuakeWorld |
| Opening another project keeps the last project's open file and checks it as part of the new one | Play testing before the next release (LANG-3, UI-3) | [L-149](https://github.com/quakecstudio/editor/issues/1302) Opening another project keeps the last project's open file and checks it as part of the new one |
| A Play that fails to start shows nothing in the window | Play testing before the next release (UI-3, UI-25) | [L-150](https://github.com/quakecstudio/editor/issues/1303) A Play that fails to start shows nothing in the window |
| A mod whose models or sounds are missing builds clean and fails only at Play | Play testing before the next release (ENG-16, UI-3) | [L-151](https://github.com/quakecstudio/editor/issues/1304) A mod whose models or sounds are missing builds clean and fails only at Play |
| Play and the build cannot choose one module of a project with several | Play testing before the next release (LANG-3, UI-3) | [L-152](https://github.com/quakecstudio/editor/issues/1305) Play and the build cannot choose one module of a project with several |
| project.info reports a PreQCC project's dialect as fteqcc | Play testing before the next release (LANG-3) | [L-153](https://github.com/quakecstudio/editor/issues/1306) project.info reports a PreQCC project's dialect as fteqcc |
| Saving a file writes proposed hunks that were never accepted | Play testing before the next release (AGT-3, PRIN-4) | [L-154](https://github.com/quakecstudio/editor/issues/1307) Saving a file writes proposed hunks that were never accepted |
| A Hexen II install is not accepted as the game folder | Play testing before the next release (PLAT-2) | [L-155](https://github.com/quakecstudio/editor/issues/1308) A Hexen II install is not accepted as the game folder |
| Choosing a game folder over MCP needs write access to it | Play testing before the next release (AGT-7, PLAT-6) | [L-156](https://github.com/quakecstudio/editor/issues/1309) Choosing a game folder over MCP needs write access to it |
| git.commit with nothing staged fails with an empty message | Play testing before the next release (AGT-7) | [L-157](https://github.com/quakecstudio/editor/issues/1310) git.commit with nothing staged fails with an empty message |
| Exporting a mod ships the map's portal file | Play testing before the next release (QA-15) | [L-158](https://github.com/quakecstudio/editor/issues/1311) Exporting a mod ships the map's portal file |
| An agent cannot read what a terminal or task printed | Play testing before the next release (AGT-7, GOAL-4) | [L-159](https://github.com/quakecstudio/editor/issues/1312) An agent cannot read what a terminal or task printed |
| The project's file list holds only the compiled sources | Play testing before the next release (LANG-3, UI-3) | [L-160](https://github.com/quakecstudio/editor/issues/1313) The project's file list holds only the compiled sources |
| project.test over MCP finds no Quake install while Play does | Play testing before the next release (AGT-7, PLAT-2) | [L-161](https://github.com/quakecstudio/editor/issues/1346) project.test over MCP finds no Quake install while Play does |
| Tools that name a place in a file take only a byte offset and misreport a column | Play testing before the next release (AGT-2, AGT-7) | [L-162](https://github.com/quakecstudio/editor/issues/1347) Tools that name a place in a file take only a byte offset and misreport a column |
| map.issues reports a teleport destination on the floor as inside a brush | Play testing before the next release (MAP-4, MAP-7) | [L-163](https://github.com/quakecstudio/editor/issues/1348) map.issues reports a teleport destination on the floor as inside a brush |
| The map editor's backups count as project maps | Play testing before the next release (MAP-2, UI-3) | [L-164](https://github.com/quakecstudio/editor/issues/1349) The map editor's backups count as project maps |
| The review panel's hunk place cannot be clicked | Play testing before the next release (UI-5) | [L-165](https://github.com/quakecstudio/editor/issues/1350) The review panel's hunk place cannot be clicked |
| The breadcrumb names the previous function on a definition's first column | Play testing before the next release (UI-16) | [L-166](https://github.com/quakecstudio/editor/issues/1351) The breadcrumb names the previous function on a definition's first column |
| Pop Out with the game in the Game tab erases the IDE's text, and the app once crashed | Play testing before the next release (PRIN-7, ENG-9) | [L-167](https://github.com/quakecstudio/editor/issues/1352) Pop Out with the game in the Game tab erases the IDE's text, and the app once crashed |
| A failed Play's reason is cut short or hidden | Play testing before the next release (UI-3, UI-25) | [L-168](https://github.com/quakecstudio/editor/issues/1353) A failed Play's reason is cut short or hidden |
| Over --connect, relative paths resolve against the MCP server's folder, not the app's project | Play testing before the next release (AGT-7, GOAL-4) | [L-169](https://github.com/quakecstudio/editor/issues/1354) Over --connect, relative paths resolve against the MCP server's folder, not the app's project |
| A file's unsaved changes cannot be thrown away | Play testing before the next release (UI-3, AGT-7) | [L-170](https://github.com/quakecstudio/editor/issues/1355) A file's unsaved changes cannot be thrown away |
| A QuakeWorld Play answers before the client has signed on | Play testing before the next release (GOAL-3, AGT-7) | [L-171](https://github.com/quakecstudio/editor/issues/1356) A QuakeWorld Play answers before the client has signed on |
| The game a project plays is chosen per project, not per module | Play testing before the next release (LANG-3, ENG-2) | [L-172](https://github.com/quakecstudio/editor/issues/1357) The game a project plays is chosen per project, not per module |
| Play names the game folder after the build folder, not the project's mod | Play testing before the next release (LANG-3, GOAL-3) | [L-173](https://github.com/quakecstudio/editor/issues/1358) Play names the game folder after the build folder, not the project's mod |
| The Project tree sorts names by case | Play testing before the next release (UI-16) | [L-174](https://github.com/quakecstudio/editor/issues/1359) The Project tree sorts names by case |
| The Problems panel cannot filter or group | Play testing before the next release (UI-18, UI-3) | [L-175](https://github.com/quakecstudio/editor/issues/1360) The Problems panel cannot filter or group |
| A Hexen II project counts as Quake until it is first built | Play testing before the next release (LANG-3, PLAT-2) | [L-176](https://github.com/quakecstudio/editor/issues/1361) A Hexen II project counts as Quake until it is first built |
| git tools answer with git's own command line and errors | Play testing before the next release (UI-19, AGT-7) | [L-177](https://github.com/quakecstudio/editor/issues/1362) git tools answer with git's own command line and errors |
| Export asks for attribution of the project's own compiled maps | Play testing before the next release (QA-15) | [L-178](https://github.com/quakecstudio/editor/issues/1363) Export asks for attribution of the project's own compiled maps |
| A Hexen II or QuakeWorld scenario plays over Quake's search path | Play testing before the next release (AGT-10, QA-4) | [L-179](https://github.com/quakecstudio/editor/issues/1366) A Hexen II or QuakeWorld scenario plays over Quake's search path |
| Export fails for a project whose modules build the same file | Play testing before the next release (QA-15, LANG-3) | [L-180](https://github.com/quakecstudio/editor/issues/1367) Export fails for a project whose modules build the same file |
| A QuakeWorld scenario's player never enters the game | Play testing before the next release (AGT-10, QA-4) | [L-181](https://github.com/quakecstudio/editor/issues/1369) A QuakeWorld scenario's player never enters the game |
| One place to say which game, install and module a project plays | Asked for after play testing round 5 (LANG-3, PLAT-2, UI-3, AGT-7) | [L-182](https://github.com/quakecstudio/editor/issues/1371) Say which game, install and module a project plays in one place |
| The game files check passes for a project whose base is missing | Play testing before the next release (PLAT-2, UI-3) | [L-183](https://github.com/quakecstudio/editor/issues/1373) The game files check passes for a project whose base is missing |
| The preview host has no fog console command | Play testing before the next release (ENG-2, ENG-15) | [L-184](https://github.com/quakecstudio/editor/issues/1374) The preview host has no fog console command |
| A map or changelevel to a missing level says nothing | Play testing before the next release (ENG-2, UI-3) | [L-185](https://github.com/quakecstudio/editor/issues/1375) A map or changelevel to a missing level says nothing |
| Play on a new QuakeWorld or Hexen II project fails with the engine's checksum message | Play testing before the next release (QA-12, UI-3) | [L-186](https://github.com/quakecstudio/editor/issues/1376) Play on a new QuakeWorld or Hexen II project fails with the engine's checksum message |
| A search path error reaches the modder as a Rust variant's name | Play testing before the next release (UI-3, ENG-2) | [L-187](https://github.com/quakecstudio/editor/issues/1377) A search path error reaches the modder as a Rust variant's name |
| A mod named like one of the install's folders hides that folder | Play testing before the next release (PLAT-6, LANG-3) | [L-188](https://github.com/quakecstudio/editor/issues/1378) A mod named like one of the install's folders hides that folder |
| Hexen II Play with no map says Playing while no level runs | Play testing before the next release (ENG-12, AGT-7) | [L-189](https://github.com/quakecstudio/editor/issues/1379) Hexen II Play with no map says Playing while no level runs |
| QuakeWorld Play takes ten seconds to start | Play testing before the next release (ENG-13, ENG-17) | [L-190](https://github.com/quakecstudio/editor/issues/1380) QuakeWorld Play takes ten seconds to start |
| A mod folder with no project file is read as id's QuakeC | Play testing before the next release (LANG-5, UI-3) | [L-191](https://github.com/quakecstudio/editor/issues/1381) A mod folder with no project file is read as id's QuakeC |
| Play's missing-file note misses a precache of a string constant | Play testing before the next release (ENG-16, UI-3) | [L-192](https://github.com/quakecstudio/editor/issues/1382) Play's missing-file note misses a precache of a string constant |
| A QuakeWorld Play whose client cannot load the level says Playing | Play testing before the next release (ENG-12, UI-3) | [L-193](https://github.com/quakecstudio/editor/issues/1383) A QuakeWorld Play whose client cannot load the level says Playing |
| The console's answer misses what the game prints in Quake and Hexen II | Play testing before the next release (AGT-7, ENG-1) | [L-194](https://github.com/quakecstudio/editor/issues/1384) The console's answer misses what the game prints in Quake and Hexen II |
| Export refuses a program that Play plays | Play testing before the next release (QA-15, LANG-3) | [L-195](https://github.com/quakecstudio/editor/issues/1385) Export refuses a program that Play plays |
| MCP says a tool may not write where it only reads | Play testing before the next release (AGT-7) | [L-196](https://github.com/quakecstudio/editor/issues/1386) MCP says a tool may not write where it only reads |
| A Hexen II mod built on Portal of Praevus plays the mission pack's program | Play testing before the next release (PLAT-6, ENG-2) | [L-197](https://github.com/quakecstudio/editor/issues/1387) A Hexen II mod built on Portal of Praevus plays the mission pack's program |
| Generating a level in a Hexen II project says the game has no textures | Play testing before the next release (MAP-29, UI-3) | [L-198](https://github.com/quakecstudio/editor/issues/1388) Generating a level in a Hexen II project says the game has no textures |
| Step the running game frame by frame with the player's input, in every game | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-199](https://github.com/quakecstudio/editor/issues/1391) Step the running game frame by frame with the player's input, in every game |
| Answer the player's and the level's state with each step | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-200](https://github.com/quakecstudio/editor/issues/1392) Answer the player's and the level's state with each step |
| Wait for what the agent asks and keep checkpoints of a running game | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-201](https://github.com/quakecstudio/editor/issues/1393) Wait for what the agent asks and keep checkpoints of a running game |
| Walk the player to a place or an entity along the level's routes | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-202](https://github.com/quakecstudio/editor/issues/1394) Walk the player to a place or an entity along the level's routes |
| An agent plays a level by discovery and records what it finds | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-203](https://github.com/quakecstudio/editor/issues/1395) An agent plays a level by discovery and records what it finds |
| An agent finishes a level of six Quake codebases by discovery | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-204](https://github.com/quakecstudio/editor/issues/1402) An agent finishes a level of six Quake codebases by discovery |
| An agent plays Hexen II's first level and keep1 by discovery | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-205](https://github.com/quakecstudio/editor/issues/1403) An agent finishes Hexen II's first level and keep1 by discovery |
| An agent plays QuakeWorld and Team Fortress deathmatch with bots | Agent play over MCP, asked for after play testing round 6 (AGT-11) | [L-206](https://github.com/quakecstudio/editor/issues/1404) An agent plays QuakeWorld and Team Fortress deathmatch to the frag limit |
| An agent builds a level in Quake, QuakeWorld and Hexen II and plays it | Agent play over MCP, asked for after play testing round 6 (AGT-11, MAP-29, MAP-36) | [L-207](https://github.com/quakecstudio/editor/issues/1405) An agent builds a level in Quake, QuakeWorld and Hexen II and plays it |
| The bots' route ignores Rogue's func_new_plat | Play testing round of 2026-12-14 (AGT-11, MAP-36) | [L-208](https://github.com/quakecstudio/editor/issues/1406) The bots' route ignores Rogue's func_new_plat |
| Walks to a nearby item end stuck where steering straight arrives | Play testing round of 2026-12-14 (AGT-11) | [L-209](https://github.com/quakecstudio/editor/issues/1407) Walks to a nearby item end stuck where steering straight arrives |
| The rocket launcher did not fire right after it was picked up in play | Play testing round of 2026-12-14 (AGT-11) | [L-210](https://github.com/quakecstudio/editor/issues/1408) The rocket launcher did not fire right after it was picked up in play |
| The state digest gives the sounds the player hears | Agent play over MCP, asked for on 2026-12-15 (AGT-11) | [L-211](https://github.com/quakecstudio/editor/issues/1409) The state digest gives the sounds the player hears |
| A walk or an act ends on a foe's sound the player hears | Agent play over MCP, asked for on 2026-12-15 (AGT-11) | [L-212](https://github.com/quakecstudio/editor/issues/1410) A walk or an act ends on a foe's sound the player hears |
| Walks step onto a bridge or a boat that is away | Play testing round of 2026-12-15 (AGT-11) | [L-213](https://github.com/quakecstudio/editor/issues/1412) Walks step onto a bridge or a boat that is away |
| The digest places a hit from a removed missile at the world's origin | Play testing round of 2026-12-15 (AGT-11) | [L-214](https://github.com/quakecstudio/editor/issues/1413) The digest places a hit from a removed missile at the world's origin |
| A walk to a button ends beside it without pressing it | Play testing round of 2026-12-15 (AGT-11) | [L-215](https://github.com/quakecstudio/editor/issues/1414) A walk to a button ends beside it without pressing it |
| A jump is made while the walker still drifts sideways | Play testing round of 2026-12-15 (AGT-11) | [L-216](https://github.com/quakecstudio/editor/issues/1415) A jump is made while the walker still drifts sideways |
| A run-up for a leap backs off the floor behind the walker | Play testing round of 2026-12-15 (AGT-11) | [L-217](https://github.com/quakecstudio/editor/issues/1416) A run-up for a leap backs off the floor behind the walker |
| A jump made as the walker leaves the water falls short of its ledge | Play testing round of 2026-12-15 (AGT-11) | [L-218](https://github.com/quakecstudio/editor/issues/1418) A jump made as the walker leaves the water falls short of its ledge |
| The top of a button is no floor in the walkable graph | Play testing round of 2026-12-15 (AGT-11) | [L-219](https://github.com/quakecstudio/editor/issues/1419) The top of a button is no floor in the walkable graph |
| The preview host plays mods past id's counts and mods of loose files | Play testing round of 2026-12-15 (AGT-11) | [L-220](https://github.com/quakecstudio/editor/issues/1421) The preview host plays mods past id's counts and mods of loose files |
| The documentation in plain, short sentences | Asked for by Justin, 2026-12-16 (PM-2, PM-3) | [L-221](https://github.com/quakecstudio/editor/issues/1424) Audit every Markdown file in docs/ for plain, readable sentences |
| Hexen II's doors and puzzle pieces in the walkable graph and `map.build_passage` | Play testing round of 2026-12-16 (AGT-11) | [L-222](https://github.com/quakecstudio/editor/issues/1425) Hexen II's doors are read as Quake's in the walkable graph and map.build_passage |
| The bots plan their jumps by the running game's settings | Asked about by Justin, 2026-12-17 (AGT-11) | [L-223](https://github.com/quakecstudio/editor/issues/1429) The bots plan their jumps with fixed engine numbers, not the running game's settings |
| A model checked against the target engine's limits | Map editor (MAP-38); found reading the engine releases func_arena reports, 2026-11-30 | [L-97](https://github.com/quakecstudio/editor/issues/1181) Check a model against the target engine's limits |
| A mod's `bindlist.lst` and `descript.ion` written from the project | Templates and export (QA-12, QA-15); found reading the engine releases func_arena reports, 2026-11-30 | [L-98](https://github.com/quakecstudio/editor/issues/1182) Write a mod's bindlist.lst and descript.ion from the project |
| A release checklist for a map, as Ironwail prints for map editors | Map editor (MAP-36); found reading the engine releases func_arena reports, 2026-11-30 | [L-99](https://github.com/quakecstudio/editor/issues/1183) Check a map for release as Ironwail's map checklist does |
| qs-sim compared with the physics vkQuake 1.37.0 fixed for mods | Engine bridge (ENG-15); found reading the engine releases func_arena reports, 2026-11-30 | [L-100](https://github.com/quakecstudio/editor/issues/1184) Compare qs-sim with the physics vkQuake 1.37.0 fixed for mods |
| A performance audit of every crate | Performance (PRIN-5, TEST-8); asked for by Justin on 2026-11-15 | [L-18](https://github.com/quakecstudio/editor/issues/966) Audit each crate's performance, one crate at a time |
| The VoiceOver pass | Accessibility (QA-9); moved out of P7-12 by Justin on 2026-11-15 | [L-19](https://github.com/quakecstudio/editor/issues/967) VoiceOver pass over the app |
| A shortcut for every command and an AutoCAD-style command line | Editor and UI (UI-23); asked for by Justin on 2026-11-15 | [L-20](https://github.com/quakecstudio/editor/issues/971) A keyboard shortcut for every command, and a command line to drive them |
| The later engines' client-side improvements | Preview (ENG-2); adopted by [ADR-0026](adr/0026-preview-host-later-engine-improvements.md), Justin, 2026-11-15 | [L-21](https://github.com/quakecstudio/editor/issues/978) Port the later engines' client-side improvements ADR-0026 adopts |
| ericw-tools' sunlight, sky dome, surface lights, minimum light and phong | Map editor (MAP-21); scheduled by [ADR-0027](adr/0027-advanced-lighting.md), Justin, 2026-11-15 | [L-22](https://github.com/quakecstudio/editor/issues/979) Port ericw-tools' sunlight, sky dome, surface lights, minimum light and phong |
| ericw-tools' dirt and bounce | Map editor (MAP-21); scheduled by [ADR-0027](adr/0027-advanced-lighting.md), Justin, 2026-11-15 | [L-23](https://github.com/quakecstudio/editor/issues/980) Port ericw-tools' dirt and bounce lighting |
| Side panels with icons rather than text | Editor and UI (UI-2); asked for by Justin on 2026-11-15 | [L-24](https://github.com/quakecstudio/editor/issues/981) Make the side panels less text heavy |
| A build that reads `#pragma target` as the check does | Compiler (COMP-2); found by #187's work on 2026-11-16 | [L-25](https://github.com/quakecstudio/editor/issues/993) A build ignores #pragma target, which the check reads |
| A Welcome page on first launch and the app's own icon | Editor and UI (PLAT-8, UI-14); asked for by Justin on 2026-11-20 | [L-27](https://github.com/quakecstudio/editor/issues/1053) Show a Welcome page on first launch and the app's own icon |
| One New Project entry that asks which game in plain words | Editor and UI (UI-14, PLAT-8); asked for by Justin on 2026-11-20 | [L-28](https://github.com/quakecstudio/editor/issues/1055) Ask which game a new project is for once, in plain words |
| Demos recorded and played in the preview host, in the server's protocol | Preview (ENG-2); split from L-21 by Justin on 2026-11-20 | [L-29](https://github.com/quakecstudio/editor/issues/1059) Record and play demos in the preview host |
| The later engines' options as console variables | Preview (ENG-2); chosen by Justin on 2026-11-20 | [L-30](https://github.com/quakecstudio/editor/issues/1061) Set the later engines' options from the console, by their upstream names |
| The startup configuration before the first map, and `sv_protocol` as QuakeSpasm's command | Preview (ENG-2); chosen by Justin on 2026-11-20 | [L-31](https://github.com/quakecstudio/editor/issues/1068) Run the startup configuration before the first map, and sv_protocol as QuakeSpasm's command |
| Map tools an agent can build and review a map with | Map editor (MAP-16), PRIN-6; asked for by Justin on 2026-11-20 | [L-40](https://github.com/quakecstudio/editor/issues/1066) An agent builds and reviews a map without guessing |
| What a map review cannot see in one frame: darkness, sleeping monsters, the brushes a tool made | Map editor (MAP-16); found by L-40's trial on 2026-11-20 | [L-41](https://github.com/quakecstudio/editor/issues/1067) Tell an agent what a map review cannot see in one frame |
| Command names an agent's tool search finds | Agent harness (PRIN-3, PRIN-6); asked for by Justin on 2026-11-20 | [L-42](https://github.com/quakecstudio/editor/issues/1069) Name the commands an agent finds by name for what they do |
| An agent's reply drawn as Markdown, and an outside agent's map edits applied at once | Agent harness (UI-11, PRIN-6); found by a trial and decided by Justin on 2026-11-20 | [L-43](https://github.com/quakecstudio/editor/issues/1074) Show the agent's reply as Markdown and apply an outside agent's map edits at once |
| Status bar counts that open Problems, and a command line that lists its commands | Interface (UI-23, UI-14); asked for by Justin on 2026-11-20 | [L-44](https://github.com/quakecstudio/editor/issues/1076) Make the status bar's counts open Problems and the command line list its commands |
| What an outside agent needs to write and debug QuakeC | Agent harness (PRIN-6, AGT-9); asked for by Justin on 2026-11-20 | [L-45](https://github.com/quakecstudio/editor/issues/1077) Give an outside agent what it needs to write and debug QuakeC |
| The rest of the agent's QuakeC reference: the language by dialect, weapons, items and triggers | Agent harness (PRIN-6, AGT-9); what L-45 left of Justin's ask of 2026-11-20 | [L-46](https://github.com/quakecstudio/editor/issues/1080) Write the rest of the agent's QuakeC reference |
| Models imported, written and changed with commands | Agent harness (PRIN-6), MAP-4; asked for by Justin on 2026-11-20 | [L-47](https://github.com/quakecstudio/editor/issues/1081) Import, write and change models with commands |
| A random playable map from one button | Map editor (MAP-3, MAP-16), PRIN-6; asked for by Justin on 2026-11-20 | [L-48](https://github.com/quakecstudio/editor/issues/1082) Generate a random playable map from one button |
| The room shapes of id's maps for an agent to build with | Map editor (MAP-16), PRIN-6; asked for by Justin on 2026-11-20 | [L-49](https://github.com/quakecstudio/editor/issues/1083) Give an agent the room shapes of id's maps to build with |
| Generated levels on several floors, with loops, puzzles and no trap | Map editor (MAP-3, MAP-16), PRIN-6; asked for by Justin on 2026-11-23 | [L-74](https://github.com/quakecstudio/editor/issues/1127) Generate levels on several floors with loops, puzzles and no trap the player cannot leave |
| An entity fired in the editor, with a trace of what the QuakeC did | Map editor (MAP-35, MAP-16), PRIN-1; asked for by Justin on 2026-11-25 | [L-76](https://github.com/quakecstudio/editor/issues/1135) Fire a map's triggers in the editor and trace what the QuakeC does |
| A hand-built map checked for play: the exit, items and secrets reached, and no trap | Map editor (MAP-36, MAP-7); asked for by Justin on 2026-11-25 | [L-77](https://github.com/quakecstudio/editor/issues/1136) Check a hand-built map can be finished, with nothing out of reach and no trap |
| A balance sheet of a map on each skill | Map editor (MAP-37, MAP-4); asked for by Justin on 2026-11-25 | [L-78](https://github.com/quakecstudio/editor/issues/1137) Show a map's monsters, ammo, health and armour on each skill |
| How much of the target engine's limits a map uses | Map editor (MAP-38, MAP-6), PRIN-8; asked for by Justin on 2026-11-25 | [L-79](https://github.com/quakecstudio/editor/issues/1138) Show how much of the target engine's limits a map uses |
| Every control self-evident, as Don't Make Me Think asks | Editor and UI (UI-24, UI-14), Map editor (MAP-27); asked for by Justin on 2026-11-25 | [L-80](https://github.com/quakecstudio/editor/issues/1142) Make every panel self-evident, so that no control makes the modder think |
| The semantic model overflowing its stack on some input | Language (LANG-4), PRIN-7; found by CI on PR 1146 on 2026-11-27 | [L-81](https://github.com/quakecstudio/editor/issues/1147) The semantic model overflows its stack on some random input |
| The project's own tooling and its documentation kept accurate | QA-1, CONV-5; asked for by Justin on 2026-11-27 | [L-82](https://github.com/quakecstudio/editor/issues/1148) Keep the project's own tooling and its documentation accurate |
| Known values offered beyond the map Properties panel: the debugger, the running game, map keys and settings | Editor and UI (UI-24), Map editor (MAP-27); asked for by Justin on 2026-11-27 | [L-83](https://github.com/quakecstudio/editor/issues/1150) Offer known values in the debugger, the running game, map keys and settings |
| Binary fbx models, and fbx facing as obj does | Agent harness (PRIN-6), MAP-4; asked for by Justin on 2026-11-21 | [L-50](https://github.com/quakecstudio/editor/issues/1089) Import binary fbx models, facing the way obj models do |
| Rigged fbx models from Blender posed as Blender poses them | Agent harness (PRIN-6), MAP-4; found by comparing with Blender on 2026-11-21 | [L-51](https://github.com/quakecstudio/editor/issues/1091) A rigged fbx from Blender imports with its animation's poses wrong |
| Play plays the map open in the Map tab | Map editor (MAP-13), UI-14; asked for by Justin on 2026-11-21 | [L-52](https://github.com/quakecstudio/editor/issues/1092) Play plays the map open in the Map tab |
| Properties shows the game's values while paused | UI-13; found by the showcase on 2026-11-21 | [L-53](https://github.com/quakecstudio/editor/issues/1096) Properties shows an entity's spawn-time fields while the game is paused |
| The first shotgun shot always takes health | ENG-2; found by the showcase on 2026-11-21 | [L-54](https://github.com/quakecstudio/editor/issues/1097) The first shotgun shot sometimes draws blood without taking health |
| A local struct given a brace initialiser compiles | COMP-3; found writing the agent reference on 2026-11-21 | [L-55](https://github.com/quakecstudio/editor/issues/1101) A local struct with a brace initialiser stops the compiler |
| The debugging tools hold up over MCP | ENG-2; reported by the agent runs of L-46 on 2026-11-21 | [L-56](https://github.com/quakecstudio/editor/issues/1102) Debugging a played game over MCP closes the host or reads stale values |
| `return = e` and arrays of more than one dimension compile | COMP-3; found reviewing the agent reference on 2026-11-21 | [L-57](https://github.com/quakecstudio/editor/issues/1104) FTEQCC: return = e returns nothing, and a multi-dimensional array's element does not parse |
| A build that stops on the project graph's errors | COMP-2; found playtesting for v2026.11.2 on 2026-11-22 | [L-58](https://github.com/quakecstudio/editor/issues/1108) `build` writes a progs.dat when progs.src names a missing file |
| A manifest module whose source is missing says so | GOAL-4; found playtesting for v2026.11.2 on 2026-11-22 | [L-59](https://github.com/quakecstudio/editor/issues/1109) A quakec.toml module with a missing src reports that there is no quakec.toml |
| A reversed range is told apart from one past the end | PRIN-3; found playtesting for v2026.11.2 on 2026-11-22 | [L-60](https://github.com/quakecstudio/editor/issues/1110) file.replace_range reports a reversed range as past the end of the file |
| A project built from inside its directory is named after it | PLAT-6; found playtesting for v2026.11.2 on 2026-11-22 | [L-61](https://github.com/quakecstudio/editor/issues/1111) quakec-ide build in a project directory writes build/mod, not build/<project> |
| One error for a statement nested past the limit | GOAL-1; found playtesting for v2026.11.2 on 2026-11-22 | [L-62](https://github.com/quakecstudio/editor/issues/1112) Statements nested past the limit report nesting too deep thousands of times |
| A program past a progs.dat limit says which and where | GOAL-2; found playtesting for v2026.11.2 on 2026-11-22 | [L-63](https://github.com/quakecstudio/editor/issues/1113) A program past a progs.dat table limit stops the compiler with an internal error |
| A file a list-form progs.src includes is compiled | GOAL-1; found playtesting for v2026.11.2 on 2026-11-22 | [L-64](https://github.com/quakecstudio/editor/issues/1114) A file included from a list-form progs.src is never compiled |
| A read-only MCP server says it is read only | AGT-7; found playtesting for v2026.11.2 on 2026-11-22 | [L-65](https://github.com/quakecstudio/editor/issues/1115) A read-only MCP server says the project is outside its roots |
| A level that fails to load says why and where | ENG-4; found playtesting for v2026.11.2 on 2026-11-22 | [L-66](https://github.com/quakecstudio/editor/issues/1116) A QuakeC error while a level loads reaches the caller only as exit status 1 |
| A run error's message in preview.poll | ENG-4; found playtesting for v2026.11.2 on 2026-11-22 | [L-67](https://github.com/quakecstudio/editor/issues/1117) preview.poll leaves out a run error's message and stack |
| An empty classname is refused and reported as the game makes it | MAP-7; found playtesting for v2026.11.2 on 2026-11-22 | [L-68](https://github.com/quakecstudio/editor/issues/1118) An entity with an empty classname passes map.issues and stops the level |
| A preview host that stops answering is shown and stopped at once | ENG-1; found playtesting for v2026.11.2 on 2026-11-22 | [L-69](https://github.com/quakecstudio/editor/issues/1119) A preview host that stops answering is still shown as playing |
| A breakpoint the game refuses is not kept | ENG-4; found playtesting for v2026.11.2 on 2026-11-22 | [L-70](https://github.com/quakecstudio/editor/issues/1120) A breakpoint the preview host refuses stays in the list and the next toggle removes it |
| A run error's stack in preview.poll | ENG-4; found in the follow-up playtest of v2026.11.2 on 2026-11-22 | [L-71](https://github.com/quakecstudio/editor/issues/1122) A game stopped at a run error answers no stack |
| The toolbar says a host that does not answer is not answering | ENG-1, PRIN-8; found in the follow-up playtest of v2026.11.2 on 2026-11-22 | [L-72](https://github.com/quakecstudio/editor/issues/1123) The toolbar shows a host that does not answer as playing |
| The game popped out of the Game tab to full screen | Preview (ENG-10, ENG-9); asked for by Justin on 2026-11-22 | [L-73](https://github.com/quakecstudio/editor/issues/1124) Pop the game out of the Game tab into a full-screen window |
| The Windows MSI signed, not only the executables in it | Quality, testing and release (QA-6); asked for by Justin on 2026-11-24 | [L-75](https://github.com/quakecstudio/editor/issues/1132) Sign the Windows MSI as well as the executables in it |
| In-app update check | Quality, testing and release; moved out of the MVP by [ADR-0007](adr/0007-mvp-scope.md) | [P4-19](https://github.com/quakecstudio/editor/issues/130) Update check that names the install's own way to update |
| Editor integrations for VS Code, Zed and Neovim | Language server; moved out of Phase 2 by Justin on 2026-10-29, as it serves other editors and not the IDE or the engine | [P2-16](https://github.com/quakecstudio/editor/issues/72) Package editor integrations for VS Code, Zed and Neovim |

### The map editor, Phases 5 to 7

The map editor is post-MVP but planned as phases of its own rather than backlog items (design
document, "Phasing after the MVP"):

| Phase | Work | Gate |
| --- | --- | --- |
| [Phase 5: map entity editing](https://github.com/quakecstudio/editor/milestone/6) | Entity editing in existing maps, with QuakeC-derived definitions and live entity updates | [#150](https://github.com/quakecstudio/editor/issues/150) |
| [Phase 6: brushes and map compiler](https://github.com/quakecstudio/editor/milestone/7) | Brush editing and the map compiler (bsp, fast light, vis) | [#171](https://github.com/quakecstudio/editor/issues/171) |
| [Phase 7: lighting, region compile and performance](https://github.com/quakecstudio/editor/milestone/8) | Full lighting, region compile and compile performance | [#181](https://github.com/quakecstudio/editor/issues/181) |
