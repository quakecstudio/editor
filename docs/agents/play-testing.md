# Play testing

How an agent plays the game in a play test round (L-203, AGT-11): over MCP, as a player does,
by discovery. The rules are [`docs/spec/agent-play.md`](../spec/agent-play.md) (AGPLAY); this
page says how a round uses them and what it records.

## The rule: discovery

An agent plays a level from what the player is shown, never from the map (Justin,
2026-12-14). It does not read the `.map` or the BSP's entities, does not ask `map.playability`
where the exit is, and does not walk to a point it learned from anything but `game.state`. A
person playing a level they have never seen goes to the nearest place they have not been, takes
what they see, opens the doors they find and shoots what shoots them; so does the agent. The
one exception is a level the agent built itself in the same round: it knows the map because it
made it, and it still plays it by discovery.

## Setting up

A round drives the IDE's MCP server over stdio:

```bash
quakec-ide mcp <project> --write <scratch> --game <install>
```

- `<project>` is a project folder: a corpus codebase from
  `~/.cache/quakecstudio/test-assets/codebase`, with its `quakec.toml` from `corpus/projects/`
  when it has one, or a project `project.new` made.
- `<install>` is the game's folder. Hexen II needs `--game` pointing at its own install, since
  the settings choose Quake's.
- `preview.play` with `{"map": "<name>"}` builds the project and starts the game on the level.
  QuakeWorld's server plays deathmatch unless told otherwise, so a single player round sends
  `deathmatch 0` and `map <name>` to the console (`console`) after it.
- `console` with `+mlook` holds mouse look, so a pitch the agent turns to stays (VIEW-2.2).

The clock stops while the agent thinks: the game runs only the frames a call asks for, at
1/72 s each, so a round is as fast as the agent and the same calls give the same game.

## The calls

| Call | What it does | What to read in the answer |
| --- | --- | --- |
| `game.state` with a `radius` | The state digest: the player, what the status bar shows, the entities the client was sent, and the `view` | `player` (alive, dead, intermission, loading), `bar`, `entities`, `view.places`, `view.surfaces`, `view.foes` |
| `game.go_to` with a `point` or an `edict` | Walks the player there along the bots' routes, holding its own buttons | `end`: `arrived`, `foe`, `damage`, `stuck`, `level_change`, `done` or `no_route`; and the digest after it |
| `game.act` with `input`, `frames` and `until` | Holds buttons, turns, fires, for some frames or until a condition holds | `end` and `met`; the digest |
| `game.checkpoint`, `game.restore` | Keeps a copy of the game and puts it back | Used to retry a fight or a jump without dying for good |

The `view` (AGPLAY-5) is what the player sees from its eye: `places` on the level's routes, one
to each cube of 128 units, each `visited` or not; `surfaces` of teleport, lava, slime and water;
and `foes` in sight. It is `null` while the routes are made, which takes a while on a large
level the first time; `game.state` waits for them.

## How the script plays

`qs-play-test`'s `Explorer` is the reference: an agent does at least what it does. Each move:

1. Read `game.state`. A level loading after the player was alive, or an intermission, ends the
   level. Out of a fight, out of slime and lava, with half its health and where its last walk
   arrived, the player saves every ten moves (`game.checkpoint`); a dead player puts the game
   back to that save (`game.restore`) and goes another way, up to twenty times a level, and with
   no save the round fails.
2. A foe in `view.foes`, or a monster that hurt the player: turn to it and fire, aiming around
   it after a miss, then close in.
3. An item or weapon sent and not taken: `game.go_to` its edict.
4. A door or button sent and not tried: walk to it. A door that stays shut may want a key; it is
   tried again once something else was taken.
5. A teleport surface in sight: walk onto it.
6. Otherwise the nearest place in `view.places` not visited, keeping out of places that `hurts`:
   walk there. When none is left, as in a pit or under a lift no route leads out of, the game is
   put back to the save as after a death; with no save, the round is lost.

A walk that ends `stuck` leaves the move it was stuck on out of the next routes until a walk to
an edict arrives (AGPLAY-4.8), so a locked door is gone round, not pushed at.

The cross-crate test (`crates/qs-tests/tests/it/agent_play.rs`) plays a generated level in
Quake, QuakeWorld and Hexen II with the script, and
`cargo xtask agent-play <game root> <codebase> [--map <name>] [--game <game>]` plays a real one;
the Test Assets job plays LibreQuake's `lq_e0m1`.

## What a round records

Each run goes in [`docs/play-tests/`](../play-tests/), one file a round, named by its date. For
each level: the game and engine settings, the project and the commit, the map, how it ended
(exit reached alive, died, lost, out of moves), the moves and frames it took, and what went
wrong on the way. A bug found is filed through `plan/` (`/plan-change`), and the run names it.
