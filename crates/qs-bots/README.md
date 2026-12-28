# qs-bots

The computer players. A bot takes a player's place in the game: each frame this crate looks at what a player
there could see, and answers with a move, the same as a person's keys and mouse would give. The server and the
QuakeC treat it as any other player. So bots work in every mod.

The crate has a second use. One bot can play a level from its start to find out whether the level can be
finished, which is what the IDE's playability check runs.

Finding the way round a level is a crate of its own, [`qs-nav`](../qs-nav/README.md). This crate decides where
to go, and `qs-nav` says how to get there.

- **Layer:** L4 bridges.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Bots`: all the bots of a game. Every frame it asks each one for its move |
| `view.rs` | What a bot sees, and who its foes are |
| `mind.rs` | `Mind`: one bot. `Mind::decide` is one frame of it |
| `mind/goal.rs` | Choosing where to go: an item, a friend, a foe, or somewhere new |
| `need.rs` | How much a bot needs an item, as a number |
| `fight.rs` | Which foe to fight, where to aim, when to fire |
| `aim.rs` | How well each skill aims |
| `weapons.rs` | The weapons of Quake and Hexen II, best first |
| `hunt.rs` | Going back for monsters left alive, when a level does not go on without killing them |
| `menu.rs` | Answering a mod's menus, such as "pick a team" |
| `rng.rs` | A bot's random numbers. The same seed plays the same game |
| `mind/agent.rs` | What an AI agent that plays asks of a `Mind`, when it moves the player itself |
| `playthrough.rs` | Can this level be finished? The bot that plays it is in `playthrough/run.rs`, and the search for traps in `playthrough/pits.rs` |

## One frame of a bot

A bot in a deathmatch sees a player across the room, and a rocket launcher lies to its left:

1. `Bots::drive` runs before the server's frame. It reads every entity in the game once, for all the bots.
2. For each bot it lists the foes in sight (`Mode::foes_seen`), and hands the bot a `View`: itself, the
   entities, those foes and the time.
3. `Mind::decide` starts. A dead bot presses fire to come back, and that is all it does.
4. `Fight::pick_foe` picks the player across the room.
5. `Mind::destination` chooses where to go. A bot keeps a goal for a few seconds, so this mostly gives the
   last answer again. When it chooses, it lists everything that it could go for with how much it needs each.
   What is far away counts for less. Here the rocket launcher wins.
6. `Mind::walk_to` asks `qs-nav` for the next step to the rocket launcher, which is a move: which way, how
   fast, jump or not.
7. `Fight::fight` takes that move, turns the view toward the player as fast as the bot's skill can, and
   presses fire once the aim is close. The bot still walks to the rocket launcher.
8. `Bots::drive` gives the move to the server, and the server's frame runs.

## Where to add things

| To add | Go to |
| --- | --- |
| An item that bots should want | `Weapons::item_need` in `need.rs` |
| A mod's weapons | A table given to `Weapons::new`. The tables of `weapons.rs` show how |
| A new kind of thing to go for | `Goal` and `Mind::candidates` in `mind/goal.rs` |
| A change to how hard a skill is | `aim.rs` |
| Something that a bot does with its buttons | `Fight::press_buttons` in `fight.rs` |
| Another thing to check in a level | `Playthrough::of` in `playthrough.rs` |

A bot learns a level by going about in it, as a person does. It goes only to places that it has seen a way to.

**Spec:** [bots](../../docs/spec/bots.md) and [finding the way](../../docs/spec/navigation.md).
