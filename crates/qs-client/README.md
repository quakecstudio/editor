# qs-client

The player's side of the game: the part of Quake that knows what one player can see and hear. The server sends
messages. This crate reads them, moves everything smoothly between two messages, and works out the picture: what
stands where, from which eye, in what light, with which numbers on the status bar.

It plays Quake, QuakeWorld and Hexen II, and does what id's own client does with the same messages. So much of the
code follows id's C, and a function that does so names id's in its first line. It draws nothing itself.
[`qs-render`](../qs-render/README.md) draws what it gives, and [`qs-game`](../qs-game/README.md) runs the two together.

- **Layer:** L4 bridges.

## Three words to know

- A **`Client`** is one player's client. It is what other crates use.
- To **relink** is to work out, each frame, where every entity stands between the last two messages. id's function
  is `CL_RelinkEntities`.
- An **`Event`** is something a message asked for that the client cannot do alone, such as playing a sound or
  printing a line.

## Where things are

| Place | What is there |
| --- | --- |
| `client.rs` | `Client`, and `Client::frame`, which runs one frame |
| `client/quake.rs`, `client/stuffed_text.rs` | Reading Quake's messages, and the commands that a server sends as text |
| `client/relink.rs`, `entity.rs` | Where each entity stands now, and one entity's smooth movement |
| `client/temp_entities.rs`, `client/lights.rs`, `particles.rs` | Explosions and lightning, moving lights, and particles |
| `client/view.rs`, `view.rs` | The player's eye: the bob, the kick of damage, the weapon and the colour over the screen |
| `client/scene.rs`, `scene.rs` | `Client::scene`, and the `Scene` that the renderer draws |
| `client/hud.rs`, `hud.rs`, `screen.rs` | `Client::hud`, the status bar, the text in the middle of the screen, and small pictures such as the pause sign |
| `client/level.rs`, `client/player.rs`, `client/clock.rs`, `client/settings.rs`, `client/heard.rs` | What the client knows, a file for each kind, and what of it a new level keeps |
| `client/game_state.rs` | Every question whose answer depends on the game, such as `interpolates` |
| `client/quakeworld.rs`, `client/quakeworld/` | QuakeWorld: its messages, its connection, and guessing the player's own move before the server answers |
| `client/hexen2.rs`, `client/hexen2/` | Hexen II: its messages, its inventory, and its effects such as rain |
| `client/demo.rs` | Recording and playing demos |
| `client/readings.rs`, `client/scoreboard.rs`, `client/intermission.rs` | What the host and an agent can ask the client |
| `message.rs` | `Reader`, which reads a message's bytes, and the numbers that messages use |
| `console.rs`, `menu.rs` | The console and the menus. They stand alone, and the host shows them over the game |
| `light.rs`, `models.rs`, `word_wrap.rs`, `class_colors.rs`, `devstats.rs` | How bright a place is, what the client asks about a model, wrapped text, Hexen II's class colours, and counts for a developer |

## One frame

A monster fires a rocket at the player in single player Quake:

1. The host calls `Client::frame` with the server's messages and the time that has passed.
2. `read_message_quake` in `client/quake.rs` reads each message. The rocket's new place goes into its entity, and the
   sound of the shot becomes an `Event`.
3. `relink_entities` in `client/relink.rs` moves the rocket to where it stands now, between its last two places. The
   rocket's model leaves a trail, so particles and a light are added behind it.
4. `update_temp_entities` builds the lightning that is alive. Lights fade and particles move.
5. `update_palette` fades the red of any damage, and the frame gives its events to the host, which plays the sound.
6. The host calls `Client::scene`. `render_view` in `client/view.rs` places the eye and the weapon, and the scene
   takes the rocket, the lights and the particles.
7. The host calls `Client::hud` for the status bar, and `qs-render` draws both.

A QuakeWorld frame starts in `frame_quakeworld` in `client/quakeworld/send.rs`. It sends the player's move and guesses
where that move ends. Hexen II's frame is Quake's with its own messages.

## Where to add things

| To add | Go to |
| --- | --- |
| A message | `client/quake.rs`, `client/quakeworld/messages.rs` or `client/hexen2/messages.rs`, with its number in `message.rs` |
| Something that differs from game to game | A method in `client/game_state.rs` |
| Something that the renderer has to draw | A field of `Scene` in `scene.rs`, filled in `client/scene.rs` |
| Something on the status bar | `hud.rs`, or that game's file in `hud/` |
| Something that the host has to act on | `Event` in `client/event.rs` |
| Something that a new level must keep | The `cleared` method of the group that holds it, in `client/` |

**Vectors** are `qs_units::Vec3`. A `[f32; 3]` is used for angles, and where a vector meets a format or the renderer.

**Spec:** [the client](../../docs/spec/engine/client.md), [the view](../../docs/spec/engine/view.md),
[the status bar](../../docs/spec/engine/hud.md), [particles](../../docs/spec/engine/particles.md),
[the console](../../docs/spec/engine/console.md), [the menus](../../docs/spec/engine/menu.md),
[agents' readings](../../docs/spec/agent-play.md), [the rerelease](../../docs/spec/engine/rerelease.md),
[QuakeWorld](../../docs/spec/quakeworld.md) and [Hexen II](../../docs/spec/hexen2.md).
