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

After `preview.play` the game runs in real time, as it does for a person who has not touched the
keys yet, until the agent's first `game.act`, `game.goto` or `preview.pause`; `game.state` reads the
game without stopping it. A round sends `preview.pause` before its first `game.state`. From then on
the clock stops while the agent thinks. The game runs only the frames a call asks for, at 1/72 s
each. So a round is as fast as the agent and the same calls give the same game.

## The calls

| Call | What it does | What to read in the answer |
| --- | --- | --- |
| `game.state` with a `radius` | The state digest: the player, what the status bar shows, the entities the client was sent, and the `view` | `player` (alive, dead, intermission, loading), `bar` (with your own `weapons`), `scores`, `entities`, `view.places`, `view.surfaces`, `view.foes` |
| `game.goto` with a `point` or an `edict` | Walks the player there along the bots' routes, holding its own buttons | `end`: one of these, and the digest after it:<br>- `arrived`;<br>- `foe` (one no digest has listed yet);<br>- `sound` (a foe heard that the player does not see, whose sound no digest has told yet or that is now near);<br>- `damage`;<br>- `stuck`;<br>- `level_change`;<br>- `done`;<br>- `no_route`;<br>- `death` or `level_end` |
| `game.act` with `buttons`, `turn`, `impulse`, `frames` and `until` | Holds buttons, turns, fires, for some frames or until a condition holds | `end` (`done`, `death`, `level_end`, or the condition) and `met`; the digest |
| `game.checkpoint`, `game.restore` | Keeps a copy of the game and puts it back | Used to retry a fight or a jump without dying for good |

`game.act` holds the buttons it is given and lets go the rest. But a call with no `buttons` keeps
those held before. So after an act that held `attack`, one that only sends an `impulse` goes on
firing. Then the weapon changes once the gun stops. Send `"buttons": []` to let go.

Besides the player, the digest says:

- what the player read on the screen since the last digest (`heard`): centre prints, such as a
  locked door's message or a level's hint, and console prints;
- the hits taken since then and where each came from (`hurt`, null when the game no longer knew);
- the sounds the player heard start since then (`sounds`): the edict each came from, where, and how
  loud it was on the `left` and the `right`. So a monster that wakes or walks behind the player is
  turned to before it strikes;
- each entity's `frame`, which a pressed button sets to 1.

An entity that takes damage, as a foe, has `shot` and `aim` too.

The `view` (AGPLAY-5) is what the player sees from its eye: `places` on the level's routes, one to
each cube of 128 units, each `visited` or not; `surfaces` of teleport, lava, slime and water; and
`foes` in sight, each with its place, `shot` and `aim`. `shot` is `blocked` when a ledge or a body
is in the way of the gun. The gun fires from 16 units above the player's origin, below the eye at
22. So a foe seen over a ledge is not hit until the player moves. `aim` is the `turn` `to` that
points the gun at its middle: the move carries angles in steps (1.4 degrees in Quake), so aiming
along the line from the eye lands low; turn to `aim` instead. A turn holds its pitch until the
player walks forward again. It is `null` while the routes are made, which takes a while on a large
level the first time; `game.state` waits for them.

## How an agent plays

The agent decides every move itself, as a player would:

- fights;
- takes weapons, health, armour and ammunition;
- changes weapon;
- backs off or hides when hurt;
- presses buttons;
- shoots what looks shootable;
- opens doors;
- finds keys and the doors they open;
- rides lifts and finds the exit.

Nothing plays the game for it; `game.goto` only walks a route, as a player's legs do. A round does
not use `game.find_exit`, which has a bot play the level.

What it may know is what the player knows:

- `game.state` lists the entities the player could see by looking round (AGPLAY-2.9), not
  everything the server sends: a monster behind a closed door is not there until the door
  opens. Its `view` lists the places and the slime, lava, water and teleport surfaces in sight
  (AGPLAY-5), and `bar` what the status bar shows.
- `engine.screenshot` shows the frame the player sees, for what the digest does not say: a
  button's face, a sign, a crack in a wall, a ledge.
- A `game.goto` goes only to a place or an edict the agent has seen; an edict no
  `game.state` has listed on the level is refused (AGPLAY-4.13). With `"wading": "dry"`
  it keeps out of slime and lava (AGPLAY-4.29); a walk through them is the agent's choice.
  With `"foes": "pass"` it runs on past foes and through damage (AGPLAY-4.24), for leaving a
  crowd; ask for few `frames`, since nothing but death then stops it.
- Never the `.map`, the BSP's entity lump, `map.playability` or the level's source on disk, and
  never a cheat (`god`, `notarget`, `noclip`, `give`, `impulse 9`).

`game.checkpoint` and `game.restore` let the agent go back after a mistake; each run records how
many times it went back, and after what.

## What a round records

Each run goes in [`docs/play-tests/`](../play-tests/), one file a round, named by its date. For each
level:

- the game and engine settings;
- the project and the commit;
- the map;
- how it ended (exit reached alive, died, gave up);
- the calls and frames it took;
- the times it went back to a checkpoint and why;
- the kills, items and secrets the intermission showed;
- what went wrong on the way.

Rounds are run by an agent in a session, not in CI. A bug found is filed through `plan/`
(`/plan-change`), and the run names it.

The smoke test's discovery player (`xtask/src/smoke/player.rs`) plays by these rules, as code. It
does the first of these that applies, in order:

1. It shoots the nearest foe it has a clear shot at, with the best weapon it holds.
2. It walks to the nearest item, key, button, door, lift or train it has seen and not reached.
3. It walks to the nearest slipgate it has seen.
4. It walks to the nearest place it has seen and not visited.

It gives up on a target after two walks to it fail.

A round can start from it: `cargo xtask smoke --journey generated,real` plays the same levels the
same way each time, and keeps each walk of a level that failed in `walks.txt`
([`docs/releasing.md`](../releasing.md#the-smoke-test)).
