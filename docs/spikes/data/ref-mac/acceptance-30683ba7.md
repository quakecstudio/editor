# MVP acceptance on macOS, 2026-11-18

The checks of P4-24 ([#135](https://github.com/quakecstudio/editor/issues/135)) run on the
reference Mac from release builds of `main` at `30683ba7` (`cargo build --release` of
`quakec-studio`, `quakec-ide`, `quakec-engine` and `quakec-lsp`), with GOG's Quake Enhanced
extracted by innoextract at `~/Games/quake-enhanced-gog`. The benchmark rows are in
[`bench-8ca2572e.md`](bench-8ca2572e.md); the original game through the run roots was recorded
on the issue on 2026-11-17.

| Check | Result |
| --- | --- |
| The rerelease through the run roots | Passed. `quakec-ide new rerelease remod`, then `preview.play` of `e1m1` through `quakec-ide mcp --game ~/Games/quake-enhanced-gog`: the run root is `build/run/rerelease`, holding links `id1` and `QuakeEX.kpf` to the install's and `remod` to the project's build; the console's `status` answers `map: e1m1` and the frame shows the level. |
| The install unchanged | Passed. `find ~/Games -newer <marker>` printed nothing after every run below. |
| An agent adds a weapon, its diff is reviewed, it is played and fired | Passed, with the agent an MCP client (Claude Code through `quakec-ide mcp --connect`, in the running app's session), not the built-in agent panel with a model provider. `file.read` of `weapons.qc`; `edit.apply` staged four hunks (a new `W_FireSpreader`, its branch in `W_SetCurrentAmmo` and in `W_Attack`, and impulse 20 in `ImpulseCommands`); `edit.staged` listed them, `edit.accept` accepted them, `file.save` wrote the file, `compile` was clean with no errors. `preview.play` of `e1m1`; `impulse 20` in the game's console set the player's `weapon` to 128 with `weaponmodel` `progs/v_nail2.mdl` and 50 nails; `+attack` put spikes in flight and left 30 nails. |
| The first-run guide's folder | Passed at the command the guide runs. With no game at the folder the app was started on, `preview.play` answered "no Quake game here" and `preview.game` `state: missing` with `id1/pak0.pak` and `id1/pak1.pak`; `preview.choose_game` of the innoextract folder answered `state: found`, and the next `preview.play` played, with the app not restarted. The guide's window was not looked at. |
| The game docked beside the editor | Passed. The game's window sat 8 points right of the IDE's, their tops level; after the IDE was moved to (120, 80) it was at (1568, 80), and after the IDE was resized to 1200 by 800 at (1328, 80). With the IDE focused the game's window was in front of it, at window layer 3 over the IDE's 0. |
| A click on an entity in the paused game | Passed, in a later run of the same build. On a map built for the run, with the game paused, a mouse click on a grunt in the game's window selected it in the IDE (Properties showed `monster_army #7` with its fields). The editor opened `monsters/grunt.qc` at `void() monster_army =`, line 286. From the start of `e1m1` no entity had been in sight to click, which is why the first run showed nothing. |

The frames read were the engine's own, written by `engine.screenshot`. The checks of the app's
windows read each window's bounds and layer from the window server; no window was looked at
by a person.

## A map built through the MCP tools

The same day, in the same app session and project, the MCP client agent built a map: The agent made
these calls:

- `map.open` of an empty `maps/arena.map`;
- nine `map.brush_create`: a floor, a ceiling, four walls, a crate, a pillar and a ceiling light
  panel, each with its own texture;
- eight `map.place`: a player start, three lights, two `monster_army`, a `monster_dog` and
  `item_shells`.

`map.leaks` and `map.compile` answered `sealed` with no missing texture and no warning. The hunk was
accepted and the map saved with the app's own `map.accept` and `map.save`, and `map.play_from_here`
played it: the console's `status` answered `map: arena` and the frame showed the textured, lit room
with a monster in front of the player. With the game paused, `preview.pick` at the middle of the
window answered `monster_dog`, edict 8.

The textures were e1m1's, copied out of the install's `pak0.pak` into a WAD in the project by
hand, since the game ships none. What the run could not do through the tools, or showed
missing, is filed:

- [#1039](https://github.com/quakecstudio/editor/issues/1039): texture a new map from the
  game's own levels.
- [#1040](https://github.com/quakecstudio/editor/issues/1040): an MCP agent can make, save and
  play a map.
- [#1043](https://github.com/quakecstudio/editor/issues/1043): show that an agent's edits are
  waiting for review.
- [#1041](https://github.com/quakecstudio/editor/issues/1041) and
  [#1042](https://github.com/quakecstudio/editor/issues/1042), reported by Justin during the
  run: a scroll bar in the code editor, and a full macOS menu bar and About window.
