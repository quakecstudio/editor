# ADR-0037: Carry the game and its engine through every layer as one GameProfile

- **Status:** Accepted
- **Date:** 2026-12-30
- **Decided by:** Justin Plock, 2026-12-30, choosing option A
- **Issue:** [#1542](https://github.com/quakecstudio/editor/issues/1542) (L-288); carried out with [#1545](https://github.com/quakecstudio/editor/issues/1545) to [#1549](https://github.com/quakecstudio/editor/issues/1549) (P8-01 to P8-05)
- **Requirements:** ENG-2, ENG-15

## Question

How does each layer learn which game a program is for and which engine plays it?

## Context

Justin, 2026-12-30, of PR 1540: "there should be a single game selection and profile that is
threaded through all the layers, reusing code whenever possible but still supporting vanilla (id
engine), quakeworld, quakespasm, uHexen (Hexen II) and FTE". Issue #1542 states the design that
this ADR records.

A game and an engine are two different things. The game is Quake, QuakeWorld or Hexen II, and it
decides the program's layout and the rules of play. The engine is the program that a modder's
players run, such as FTEQW. It decides the instructions, the builtins and the limits. FTEQW plays
all three games, so neither one gives the other.

Before this ADR four types held parts of the answer. `Game` was in L0, `OpcodeSet` was in L0,
`EngineProfile` was in L1 and `Engine` was in L3. No layer saw all of them.

ADR-0033 made `Game` the one list of games. It said nothing of engines.

## Verified premises

Run on main at `254c336b0`.

| Premise | How it was checked | Result |
| --- | --- | --- |
| The engine was chosen apart from the project | `git grep -n "EngineProfile::Id" -- crates/qs-game` | `crates/qs-game/src/load/server.rs:213` set `Id` for every project, so one for vkQuake was played with id's limits |
| FTEQW with QuakeWorld or Hexen II could not be written | `Engine::of` in `crates/qc-engines/src/lib.rs`, and ENGT-3.15 | Both games gave their own engine "whatever its target" |
| FTEQW has a table of its own for each game | `PR_ResetBuiltins` in `engine/server/pr_cmds.c` of the pinned `fte-team/fteqw` | It installs the game's numbers first, and then the extensions whose number is still empty (ENGT-3.18) |
| How many places name a value of the two types that go | `git grep -E "EngineProfile::"` and `git grep -E "OpcodeSet::"` over `crates`, `apps`, `xtask` and `fuzz` | 146 lines in 15 files, and 85 lines in 33 files |
| `Engine` can move to L0 | The move, then `cargo xtask layers` | It passes. `Engine` depends on nothing |

### The engines' physics, function by function

For [#1552](https://github.com/quakecstudio/editor/issues/1552). Each function of three files of
FTEQW was read beside the function that id's source has for it, at the commits that
[`docs/spec/engine/physics-rules.md`](../spec/engine/physics-rules.md) names. id's functions are
those of WinQuake. Where only one of the others has the function, it is QuakeWorld's or uHexen2's.
A rule is a statement of that file. "Same in every engine" means that no rule is needed.

FTEQW's `server/sv_phys.c`:

| FTEQW's | id's | Rule |
| --- | --- | --- |
| `WPhys_Init` | none | registers the settings, no rule |
| `SV_CheckAllEnts` | `SV_CheckAllEnts` | commented out in FTEQW |
| `WPhys_CheckVelocity` | `SV_CheckVelocity` | PRULE-1.1, PRULE-2.2 |
| `WPhys_RunThink` | `SV_RunThink` | PRULE-1.2, PRULE-2.3 |
| `WPhys_Impact` | `SV_Impact` | same in every engine |
| `ClipVelocity` | `ClipVelocity` | same in every engine |
| `WPhys_PortalTransform` | none | PRULE-2.19 |
| `WPhys_FlyMove` | `SV_FlyMove` | PRULE-1.19, PRULE-2.11 |
| `WPhys_AddGravity` | `SV_AddGravity` | PRULE-1.3, PRULE-2.4 |
| `WPhys_PushEntity` | `SV_PushEntity` | PRULE-1.11, PRULE-2.17 |
| `WPhys_PushAngles` | `SV_PushRotate` | PRULE-1.8, PRULE-2.10 |
| `WPhys_Push` | `SV_Push` | PRULE-1.6, PRULE-2.8 |
| `WPhys_PushMove` | `SV_PushMove` | PRULE-1.6, PRULE-2.8 |
| `WPhys_Physics_Pusher` | `SV_Physics_Pusher` | PRULE-1.7, PRULE-2.9 |
| `WPhys_Physics_Follow` | none | PRULE-2.16 |
| `WPhys_Physics_Noclip` | `SV_Physics_Noclip` | PRULE-2.19, else the same |
| `WPhys_CheckWaterTransition` | `SV_CheckWaterTransition` | PRULE-1.13, PRULE-2.12 |
| `WPhys_Physics_Toss` | `SV_Physics_Toss` | PRULE-1.4, PRULE-2.5, PRULE-2.6, PRULE-2.7 |
| `WPhys_Physics_Step` | `SV_Physics_Step` | PRULE-1.13, PRULE-2.5, PRULE-2.12 |
| `SV_ProgStartFrame` | `SV_ProgStartFrame` | same in every engine |
| `WPhys_CheckStuck` | `SV_CheckStuck` | same in every engine |
| `WPhys_CheckWater` | `SV_CheckWater` | PRULE-2.14 |
| `WPhys_WallFriction` | `SV_WallFriction` | same in every engine |
| `SV_TryUnstick` | `SV_TryUnstick` | PRULE-2.13, commented out in FTEQW |
| `SV_WalkMove` | `SV_WalkMove` | not compiled in FTEQW |
| `WPhys_SetOnGround` | none | commented out in FTEQW |
| `WPhys_WalkMove` | `SV_WalkMove` | PRULE-2.13 |
| `WPhys_MoveChain` | none | PRULE-1.12, PRULE-2.18 |
| `WPhys_RunEntity` | `SV_RunEntity` | PRULE-1.10, PRULE-2.16 |
| `WPhys_RunNewmis` | `SV_RunNewmis` | PRULE-1.5, PRULE-2.15 |
| `WPhys_Trace_Toss` | `SV_Trace_Toss` | a builtin's, no part of the frame |
| `World_Physics_Frame` | `SV_Physics` | PRULE-2.15 |
| `SV_Physics` | `SV_Physics` | PRULE-1.5, PRULE-2.15 |
| `SV_SetMoveVars` | `SV_SetMoveVars` | PRULE-1.3, PRULE-2.27 |

FTEQW's `server/world.c`, built with its grid of cells:

| FTEQW's | id's | Rule |
| --- | --- | --- |
| `World_InitBoxHull` | `SV_InitBoxHull` | same in every engine |
| `World_HullForBox` | `SV_HullForBox` | same in every engine |
| `World_BoxTrace` | none | only FTEQW has it, for a capsule |
| `World_CapsuleTrace` | none | only FTEQW has it, for a capsule |
| `World_CapsuleForBox` | none | only FTEQW has it, for a capsule |
| `World_CreateAreaNode` | `SV_CreateAreaNode` | PRULE-2.24 |
| `World_ClearWorld_Nodes` | `SV_ClearWorld` | PRULE-2.24 |
| `World_ClearWorld_AreaGrid` | `SV_ClearWorld` | PRULE-2.24 |
| `World_ClearWorld` | `SV_ClearWorld` | PRULE-2.24 |
| `World_UnlinkEdict` | `SV_UnlinkEdict` | PRULE-2.24 |
| `World_TouchLinks` | `SV_TouchLinks` | PRULE-1.20, PRULE-2.25, not compiled with the grid |
| `World_TouchAllLinks` | `SV_TouchLinks` | PRULE-2.25 |
| `World_LinkEdict` | `SV_LinkEdict` | PRULE-1.16, PRULE-2.23, PRULE-2.24 |
| `WorldQ2_UnlinkEdict` | none | Quake II's |
| `WorldQ2_LinkEdict` | none | Quake II's |
| `WorldQ2_AreaEdicts_r` | none | Quake II's |
| `WorldQ2_AreaEdicts` | none | Quake II's |
| `WorldQ2_ModelForEntity` | none | Quake II's |
| `WorldQ2_ClipMoveToEntities` | none | Quake II's |
| `WorldQ2_Move` | none | Quake II's |
| `World_PointContentsWorldOnly` | `SV_PointContents` | PRULE-1.14 |
| `World_PointContentsAllBSPs` | none | PRULE-2.14 |
| `World_TestEntityPosition` | `SV_TestEntityPosition` | PRULE-2.20 |
| `World_TransformedTrace` | `SV_RecursiveHullCheck` | PRULE-1.18, PRULE-2.23 |
| `World_ClipMoveToEntity` | `SV_ClipMoveToEntity` | PRULE-1.15, PRULE-2.20, PRULE-2.22, PRULE-2.23 |
| `World_AreaEdicts_r` | none | only FTEQW has it, lists the edicts in a box |
| `World_AreaEdicts` | none | only FTEQW has it, lists the edicts in a box |
| `World_PortalCSG` | none | PRULE-2.19 |
| `World_ClipToEverything` | none | only FTEQW has it, for `MOVE_EVERYTHING` |
| `World_ClipToLinks` | `SV_ClipToLinks` | PRULE-1.17, PRULE-2.21 |
| `World_ClipToAllLinks` | `SV_ClipToLinks` | PRULE-2.24 |
| `World_ContentsOfLinks` | none | PRULE-2.14 |
| `World_ContentsOfAllLinks` | none | PRULE-2.14 |
| `World_ClipToNetwork` | none | only FTEQW has it, for a client's program |
| `World_MoveBounds` | `SV_MoveBounds` | same in every engine |
| `SV_AntiKnockBack` | none | only FTEQW has it, with `sv_antilag` 3 |
| `World_Move` | `SV_Move` | PRULE-2.20, PRULE-2.22 |

The rest of that file is FTEQW's rigid body engine, for `MOVETYPE_PHYSICS`, which no other engine
has: `World_RegisterPhysicsEngine`, `World_RBE_Shutdown`, `World_UnregisterPhysicsEngine`, `World_RBE_Start`, `World_Destroy`, `GenerateCollisionMesh_BSP`, `GenerateCollisionMesh_Alias`, `CollisionMesh_CleanupMesh`, `World_GenerateCollisionMesh`, `World_ReleaseCollisionMesh`.

FTEQW's `common/pmove.c`, with the functions of QuakeWorld's client:

| FTEQW's | id's | Rule |
| --- | --- | --- |
| `PM_Init` | `Pmove_Init` | same in every engine |
| `PM_AddTouchedEnt` | none | keeps a repeat out of the list, no rule |
| `PM_ClipVelocity` | `PM_ClipVelocity` | same in every engine |
| `PM_PortalTransform` | none | PRULE-2.19 |
| `PM_PlayerTracePortals` | none | PRULE-2.19 |
| `PM_SlideMove` | `PM_FlyMove` | PRULE-2.19, PRULE-2.27 |
| `PM_StepSlideMove` | `PM_GroundMove` | PRULE-2.26, PRULE-2.27 |
| `PM_Friction` | `PM_Friction` | PRULE-2.26, PRULE-2.27 |
| `PM_Accelerate` | `PM_Accelerate` | same in every engine |
| `PM_AirAccelerate` | `PM_AirAccelerate` | PRULE-2.27 |
| `PM_WaterMove` | `PM_WaterMove` | PRULE-2.26, PRULE-2.27 |
| `PM_FlyMove` | none | PRULE-2.26 |
| `PM_LadderMove` | none | PRULE-2.26 |
| `PM_AirMove` | `PM_AirMove` | PRULE-2.26, PRULE-2.27 |
| `PM_CategorizePosition` | `PM_CatagorizePosition` | PRULE-2.26 |
| `PM_CheckJump` | `JumpButton` | PRULE-2.26, PRULE-2.27 |
| `PM_CheckWaterJump` | `CheckWaterJump` | PRULE-2.26 |
| `PM_NudgePosition` | `NudgePosition` | PRULE-2.26 |
| `PM_SpectatorMove` | `SpectatorMove` | PRULE-2.26 |
| `PM_PlayerMove` | `PlayerMove` | PRULE-1.9, PRULE-2.26 |

## Options

| Option | Consequences |
| --- | --- |
| A. One `GameProfile` in L0, made of a `Game` and an `Engine` | `Engine` moves from qc-engines to qc-progs. A pair that no engine plays cannot be made. What a pair decides is a method on it. `EngineProfile`, `OpcodeSet` and `Engine::of` go. |
| B. Keep the four types and make each from the one above it | Each layer still has its own list of engines, and a new engine is added to each. The lists can disagree, as the first premise shows. |
| C. One list of eleven values, such as `FteqwHexen2` | A pair cannot be wrong. But most code asks only for the game, and would name up to seven values for Quake. |

## Decision

Option A.

- `qc_progs::Engine` is the one list of engines, beside `qc_progs::Game`, the one list of games.
- `qc_progs::GameProfile` has one of each. `GameProfile::new` refuses a pair that no engine plays,
  with an error that names both (ENGT-3.16).
- What depends on the pair is a method on `GameProfile`, whose `match` names every engine. These
  are the instructions, the number of builtins, the runaway count, the sizes of an angle, a
  coordinate, a message and a precache list.
- A crate that needs a type of its own makes it `From<GameProfile>`, as `BuiltinSet` in qc-builtins.
- A module's profile is its game on its target's engine. When that engine does not play the game,
  it is the game on the game's own engine (ENGT-3.17). Justin accepted this on the condition that
  the game runs as the user intended. So a project whose target does not play its game has a
  warning that names the engine used instead (ENGT-3.19).
- The host is given `--definition <game>` and `--engine <engine>`. The engine is named by its id
  (ENGT-3.13). A project file's `target` has no name for QuakeWorld's server or uHexen2, so its
  names would not do.
- DarkPlaces and KEX are engines to compile for (ENG-8). Their profiles have Vanilla's values.

## Consequences

- A project for vkQuake is played with vkQuake's limits, and a QuakeWorld or Hexen II project for
  FTEQW is checked against FTEQW's builtins and played with its instructions.
- `scripts/game-seam.py --check` refuses a branch on an engine or a profile that a new engine would
  pass silently, as it does for a game (#1549).
- A running game is not reloaded when the project changes to another engine. The message asks to
  play it again.
- The default protocol and the default look stay the same for each game. `--protocol` and `--look`
  still replace them.
- FTEQW's own builtins and physics are answered in Phases 9 and 10. Until then FTEQW's profile
  answers its game's own builtins. Those phases add the comparison with FTE's own server for the
  three games.
- P8-06 and P8-07 find the engine that an installed mod was made for. P8-08 to P8-10 make one
  physics frame of the three.

## Links

- Issue #1542 and its pull request.
- Related ADRs: ADR-0004, ADR-0017, ADR-0033, ADR-0034.
- Sources: [`docs/spec/engine-targets.md`](../spec/engine-targets.md) (ENGT-3), and
  `engine/server/pr_cmds.c` of `fte-team/fteqw` at the commit that
  [`docs/porting.md`](../porting.md#upstreams) pins.
