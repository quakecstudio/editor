# qs-play-test

The play test (L-203, AGT-11): a script, not a model, that plays a level by discovery through
the workbench's `game.state`, `game.go_to` and `game.act`, as an agent calls them over MCP. It
never reads the map. Each move it reads `game.state`, then shoots a foe in sight, or takes an
item it was sent, tries a door or a button, steps onto a teleport, or walks to the nearest place
in sight it has not been to, until a level loads or the level ends with the player alive.

- **Layer:** L7 in `layers.toml` ([`docs/layers.md`](../../docs/layers.md)): it drives the
  workbench (L5) and the game (L7) as the app does. It is ranked, not a `tests` crate, because
  the cross-crate tests and `cargo xtask` depend on it, and nothing may depend on a `tests` crate.
  Nothing shipped depends on it.
- **Spec sections:** it plays by `docs/spec/agent-play.md`: the state digest (AGPLAY-2), the
  conditions of `game.act` (AGPLAY-3), the walk (AGPLAY-4) and what the player sees (AGPLAY-5).
- **Shipped:** no.

`Play` opens a project in the workbench and plays it on a game run headless on a thread of the
test's process, over a socket of its own, as the app runs the game in its own window
(ADR-0028). `Explorer` is the script.

Two callers:

- the cross-crate test `crates/qs-tests/tests/it/agent_play.rs`, which plays a generated level
  in Quake, QuakeWorld and Hexen II on QuakeC it compiles, in `cargo xtask ci`;
- the example `agent_play`, which plays a real level on a codebase copied into a project of
  its own; `cargo xtask agent-play <game root> <codebase>` builds it optimised and runs it, and
  the Test Assets job plays LibreQuake's first level, `lq_e0m1`, on LibreQuake's QuakeC with it.

[`docs/agents/play-testing.md`](../../docs/agents/play-testing.md) describes the play test
rounds an agent runs by hand over MCP, by the same rules.
