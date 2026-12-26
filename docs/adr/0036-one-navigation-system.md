# ADR-0036: Give bots and the player one navigation system, built as Quake III's

- **Status:** Accepted
- **Date:** 2026-12-23
- **Decided by:** Justin
- **Issue:** [#1479](https://github.com/quakecstudio/editor/issues/1479)
- **Requirements:** ENG-18, AGT-11, QA-18

## Question

How do bots, agents and the smoke test's player find their way through a level, in one system and
without knowing what they have not seen?

## Context

Justin, 2026-12-23:

- "if there are larger more macros ways to do path finding like this or we can reuse how other games
  or tools work, we should explore every option. otherwise we are playing whak-a-mole again."
- "the Quake III approach seems best but i don't want to layer on more cruft. if we commit to that
  route, then can we remove the rules to actually have a single approach for this?"
- "i don't understand why bots playing deathmatch/coop and what we are trying to do with a player
  navigating to an exit are any different. it should be teh same logic"
- "Quake III obviously learned from experience from Quake and Quake II i think we should adopt it's
  approach but have a single system for bots and player navigation"
- "A bot can't know the whole map, that's cheating"

Today a graph of places is made by rules written for each kind of move, and a walker with rules of
its own makes the moves. When the two disagree, the walker is stuck, and the fix is one more rule.

## Verified premises

Quake III is read at `id-Software/Quake-III-Arena@dbe4ddb10315479fc00086f08e25d968b4b43c49`.

| Premise | How it was checked | Result |
| --- | --- | --- |
| Its bot library may be ported | The header of each `be_a*` and `aas*` file of `code/botlib/` and `code/bspc/` | Each says "either version 2 of the License, or (at your option) any later version", `Copyright (C) 1999-2005 Id Software, Inc.` |
| It cuts a level into areas, linked by moves of a few kinds | `aas_reachability_t` and `TRAVEL_*` in `aasfile.h` | A move has a start, an end, a kind and a time; walking, a barrier jump, a jump, a ledge, swimming, a water jump, a teleporter, an elevator, a jump pad and a bobbing platform are those Quake needs |
| It tries jumps by running the player's movement before it keeps them | `AAS_PredictClientMovement` in `be_aas_reach.c` | Five calls: jumps and falls, a teleporter's far side, and jump pads. Elevators are worked out from the map, and not run |
| Each kind of move has one routine that makes it | `BotTravel_*` in `be_ai_move.c` | One for each kind, and a `BotFinishTravel_*` for those that end in the air |
| Its bots know the whole map | `BotInitLevelItems` in `be_ai_goal.c` | It reads every item's place from the map's entities. Nothing in `be_aas_route.c` names what a bot has seen |
| Our bots know the whole map too | `Mind::choose` in `crates/qs-bots/src/mind.rs` | It weighs every item of the level, seen or not |
| Bots, agents and the smoke player share the graph and the walker already | `crates/qs-bots/src/mind.rs`, `crates/qs-game/src/game/agent/goto.rs` | They do. Choosing where to go and opening what is in the way are written twice, and bots cannot open anything |
| Failures gather in the moves that have rules | A walk of each exit route of id's 32 levels, 3,828 legs | Walking fails 1.5% of its legs, leaps 6.7%, rides 11%, falls 25% and standing jumps 50% |
| The engine is fast enough to try moves in a running game | A copy of the world and a frame of it, timed on three levels | A copy takes 0.09 to 0.15 ms and a frame 0.05 to 0.33 ms |
| It is fast enough for the level generator, which tries many levels | `map.playability` on a generated medium level, timed once built | About 20 seconds for one level, too slow to try many. So `map.generate` no longer checks what it makes, and CI plays generated levels to their exits instead |
| Areas made from a Quake map's hulls serve as Quake III's do | All 32 levels of id's Quake played to their exits, each three times with other random numbers, once built | On easy, as the smoke test plays, all 96 plays reached the exit, the longest in 31 minutes of play (2026-12-25). On normal 95 of 96 did, with an earlier build and the rerelease's maps. In the other, on e3m2, an ogre stood under the one lift down and the lift turned back each time |
| A few routines make every move a level needs | A first try with 48 fixed inputs a move, on e1m8 and e1m6 | It made one of the four moves the walker fails, and missed three the walker gets past. Fixed inputs are not enough |

## Options

| Option | Consequences |
| --- | --- |
| A. One system, areas and tried moves as in Quake III, and a memory of what was seen | The rules go. Each kind of move has one routine, which both tries the move in a copy of the game and makes it. |
| B. One system on today's graph and walker, and a memory of what was seen | Less work. The rules stay, and with them the disagreements. |
| C. Quake III's as it is, whole map known | A bot goes to what it has never seen, which Justin ruled out. |

## Decision

Option A, in these parts:

- **What can be moved through** is the level's areas and the moves between them. A move that is not
  plain walking is kept only once it was made in a copy of the running game.
- **How a move is made** is one routine for each kind of move. The same routine tries it and makes it.
- **What is known** is each player's own: the areas it has seen, and the items, doors and buttons it
  has seen there. It routes over nothing else. It starts a level knowing what is in sight, keeps what
  it learns when it dies, and forgets it when a level loads.
- **What is wanted** is all that differs. A deathmatch bot weighs items and foes, a coop bot its
  friends too, and a player alone the exit. With nothing worth going to, each explores the nearest
  area it has seen and not been to.

## Consequences

- No old rule stays beside the new system: the statements BOT-2 and BOT-4 of `docs/spec/bots.md` that
  describe a kind of move, their code and the smoke player's own choosing are deleted in the change
  that replaces them.
- The editor's playability check runs the project's compiled game. With none it says that the level
  was not checked.
- The smoke test starts a bot whose goal is the exit. It proves that the level can be finished by
  exploring, as before.
- Bots play a deathmatch map worse until they have seen it.
- `id-Software/Quake-III-Arena` becomes a porting upstream (`docs/porting.md`).

Since 2026-12-25 ([#1497](https://github.com/quakecstudio/editor/issues/1497)) the player of
`map.playability` goes straight for the exit. A generated medium level then takes one to two seconds,
not about 20. `map.generate` still does not check what it makes.

The two premises that a proposal could not answer, the generator's speed and the areas, were checked
on the system as built, and their rows above say how.

## Links

- The issue: [#1479](https://github.com/quakecstudio/editor/issues/1479).
- [ADR-0031](0031-bots-and-local-players.md), bots and local players.
- [Quake III Arena's bot library](https://github.com/id-Software/Quake-III-Arena/tree/dbe4ddb10315479fc00086f08e25d968b4b43c49/code/botlib)
  and [its area compiler](https://github.com/id-Software/Quake-III-Arena/tree/dbe4ddb10315479fc00086f08e25d968b4b43c49/code/bspc).
- J.M.P. van Waveren, [The Quake III Arena Bot](http://www.kbs.twi.tudelft.nl/docs/MSc/2001/Waveren_Jean-Paul_van/thesis.pdf), 2001.
