# quakec-engine

The program that plays Quake, QuakeWorld and Hexen II. The IDE starts it when a game is to run in a window
of its own. You can also start it yourself.

The program itself is small: it reads the command line, starts the log and runs the game. The game is the
library [`qs-game`](../../crates/qs-game/README.md). Start there to understand or change how the game
works. The documents call this program the *preview host*.

- **Layer:** apps.

## Playing a game

You need your own copy of the game. Give the folder it is installed in, which holds `id1`, or `data1` for
Hexen II:

```bash
cargo run --release -p quakec-engine -- -basedir ~/Games/quake e1m1
cargo run --release -p quakec-engine -- -basedir ~/Games/hexen2 --definition hexen2
```

The last word is the map. Without one, Quake starts on `start`, and Hexen II shows its menu.

| To play | Add |
| --- | --- |
| A mod | `-game <the mod's folder>` |
| QuakeWorld | `--definition quakeworld` |
| A mod made for FTEQW with `#pragma target fte` | `--opcodes fteqw` |
| A deathmatch against three bots | `-listen 4 --bots 3` |
| The levels together with a bot | `-listen 2 --rules coop --bots 1` |
| With a second person on this computer | `-listen 2 --players 2`, which opens a window for each |
| At another skill | `--skill <0 to 3>` |

`--help` explains every option. Options have two dashes. Quake's own, such as `-basedir`, `-game` and
`-listen`, work with one dash too, as they do in other Quake engines.

## Keys

Click in the window to look around with the mouse. Escape gives the mouse back and opens the menu.

| Key | Does |
| --- | --- |
| W, A, S, D | Move |
| Mouse, left button | Look, fire |
| Space | Jump |
| Shift | Run |
| E and C | Swim up and down. In Hexen II, C crouches and Z swims down |
| 1 to 8, mouse wheel | Change weapon |
| F6 and F9 | Save and load quickly, in Quake |

These are the default keys. The menu changes them. The console takes Quake's commands, such as `map`, `save`,
`record` and `playdemo`. Saved games and demos go in the game's folder.

## With the IDE

The IDE talks to the game over a local socket, which it names with `-bridge`. Through it the IDE sets
breakpoints, loads changed QuakeC and maps into the running game, takes pictures and lets an agent play.
[The bridge](../../docs/spec/bridge-protocol.md) lists every command and event.

The IDE keeps this window beside its own and moves the two together. On Linux with Wayland a program cannot
place its own window, so there the window stays where the desktop put it.

The IDE does not need this program to show the game in its Game tab. There it runs `qs-game` itself.

## With no window

`--headless`, with `-bridge`, runs the game with no window and no sound. Tests and agents use it. Each run
with the same commands goes the same way. It can still take pictures when the computer can draw without a
window.

Other options run the game to measure or compare it, and then exit: `--benchmark`, `--timerefresh` and
`--view-script`.
