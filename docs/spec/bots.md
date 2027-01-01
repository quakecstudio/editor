# Bots

Prefix: `BOT` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the bots the preview host plays coop and deathmatch with (L-87, ENG-18,
[ADR-0031](../adr/0031-bots-and-local-players.md)). It is this project's design, not engine
behaviour: a bot is a client with no connection whose moves come from Rust code, so the mod's
own player QuakeC plays it and the server stays id-exact. The prior art is Quake III Arena's
bot library (navigation areas, goals weighted by item, aim and combat apart from moving); the
Reaper Bot and Frogbot are bots written in QuakeC. Implemented by `qs-sim` (the slots and the
console, BOT-1), `qs-bots` (the mind, BOT-3 to BOT-8, and the playthrough, BOT-12) and
`qs-game` and `qs-workbench` (the host and the commands, BOT-9). BOT-10 is what differs for
Hexen II's bots. How a bot finds its way is [navigation](navigation.md)'s (`qs-nav`).

The QuakeC values a bot reads are id's, from
id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73 `qcc/v101qc/defs.qc`:
`FL_CLIENT` 8, `FL_MONSTER` 32, `FL_ONGROUND` 512, `SOLID_TRIGGER` 1, `DEAD_NO` 0, the weapon
bits `IT_SHOTGUN` 1 to `IT_LIGHTNING` 64 and `IT_AXE` 4096.

## BOT-1 The bot's slot

**Source:** this design, over the several-client server of NET-7.

### Behaviour

- **BOT-1.1** A bot the host drives is a client slot of its own kind. It has no connection, so it is
  sent nothing (NET-7.3). Each frame its move is the one the host last set. The move is read as a
  local client's is read off the wire (PHYS-9.6): its angles and speeds quantized, its buttons and
  impulse set on its edict. `status` lists its address as `BOT`, and `clienttype` answers 2,
  `CLIENTTYPE_BOT`, for it, as for any slot with no connection (BUILTIN-18.20).
- **BOT-1.2** The console's `addbot [skill] [name]` brings a bot into the first slot not active
  (NET-7.4). It connects with `SetNewParms`' parms, or those it carries from the last level. It
  sends `name` and `color` as a client does, then `prespawn`, `spawn` and `begin`. So the mod's
  `ClientConnect` and `PutClientInServer` make its player. With every slot active it prints
  "`addbot: every client slot is taken (<n> max)`". `removebot [name]` drops the active bot named
  `name`, ASCII case apart, or with no name the bot in the highest slot, as `SV_DropClient` drops a
  client (NET-7.9); with none it prints "`removebot: no bot named <name>`" or "`removebot: no
  bots`". Neither touches a local client.
- **BOT-1.3** A bot named in `addbot` takes the name with its quotes and control bytes left out, cut
  to 15 bytes. An unnamed one takes a name from this list: `Ash`, `Birch`, `Cedar`, `Dune`, `Ember`,
  `Flint`, `Gale`, `Heron`, `Iron`, `Jade`, `Kestrel`, `Lumen`, `Moss`, `Nettle`, `Onyx`, `Pike`. It
  takes the first that no active slot has, ASCII case apart. When every one is taken it is `bot` and
  its slot's number from 1. Its shirt and pants colours are its slot's, from a list of sixteen.
- **BOT-1.4** A bot plays at a skill from 0 to 3. `addbot`'s first argument is the skill when it
  is digits alone, `atoi` of it rounded and kept to 0 to 3, and the name is the next; any other
  first argument, `2Fast` among them, is the name. With no skill given, the bot plays at the `skill`
  setting, rounded and kept to 0 to 3 as the server reads it (DIFF-3.2).
- **BOT-1.5** Each bot brought in or dropped is told to the host once, in order, with its slot,
  and a bot brought in with its skill, so the host gives it a mind or takes its mind away.
- **BOT-1.6** A bot's mind reads, each frame, every edict in use, the world first. Of each it reads:
  - its number and `classname`;
  - `origin`, `velocity`, `absmin`, `absmax`, `view_ofs` and `v_angle`;
  - `health`, `armorvalue`, `items`, `weapon` and the four ammunition counts;
  - `deadflag`, `flags`, `solid`, `takedamage`, `frags`, `team`, `modelindex` and `waterlevel`.

  It sees along a line traced through the world and its entities from inside its own box, its own
  edict passed through.
- **BOT-1.7** A bot the last level had comes into the next in the slot it had, its name and skill
  the same. So it carries the spawn parms that slot kept (PHYS-10.4). It does not come in when that
  slot is taken.
- **BOT-1.8** A bot the host drives has a console of its own, as each other local player does
  (NET-7.12). No client reads the text `stuffcmd` sends it. The text joins that console's buffer and
  runs at the start of the next frame. So a mod that has its clients set their colours or team
  (`color`, QW-15.9) sees the bot do so. What the console itself prints, and a command it would send
  as a client's input, go nowhere: the bot has no screen and its mind sends its moves. What the
  server prints while the console runs is the server's and is kept. A setting or an alias it is
  stuffed is its own (NET-7.12): Team Fortress stops a client with `cl_forwardspeed 0`, which stops
  no other player.
- **BOT-1.9** The text `centerprint` shows a bot the host drives is kept for its mind, which
  reads each once; a later one takes the place of one not read. No screen draws it.
- **BOT-1.10** A bot the host drives turns to the angles that the QuakeC sets with `fixangle`, as a
  spawn or a teleporter does. The server tells a client its angles once, clears `fixangle`, and from
  then on turns the player as the client's moves say (NET-4.3, PHYS-9.2). A bot is sent nothing, so
  at the end of the frame the server sets the bot's `v_angle` to its `angles` and clears `fixangle`
  itself. In QuakeWorld a bot has a modelled client, which is told.
- **BOT-1.11** A *thing* stands in a player's way, such as an exploding box in Quake or a tombstone
  in Hexen II. It is an edict that does not move and is neither a client nor a monster: its `flags`
  hold neither `FL_CLIENT` nor `FL_MONSTER`. It is also one of these:
  - Its `solid` is 2 or 3 (`SOLID_BBOX` or `SOLID_SLIDEBOX`).
  - It is a brush model (`solid` 4, `SOLID_BSP`) that can be broken: its `takedamage` is not 0.
    Hexen II's `breakable_brush` is one. A door (`door`, `door_rotating`) or a button
    (`func_button`) that takes damage is not.

  A player cannot stand where its box meets the thing. A brush model is met by its own shape, not by
  its box, so a player may stand between the posts of an arch. A thing whose top is at most 18 above
  the player's feet is stepped over, so it is not in the way.

## BOT-2 The ground as a graph

**Source:** this design, over the playability check's moves (`qs-map-gen`, L-77): walking up
a step of 18, falling, jumping, lifts, teleporters, trains, swimming and doors as id's QuakeC
opens them.

### Behaviour

- **BOT-2.1** **Withdrawn** 2026-12-14: a move's length was always the straight distance, so
  routes waded through slime and lava; replaced by BOT-2.4.
- **BOT-2.2** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.3** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.4** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.5** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.6** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.7** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.8** **Withdrawn** 2026-12-21: it said a push is not followed where it carries a player
  that could not go there itself. e3m5's way on is up a wind tunnel, so its exit was never
  reached. Replaced by BOT-2.31, which keeps the rest, and BOT-2.32, which follows the push.
- **BOT-2.9** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.10** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.11** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.12** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.13** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.14** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.15** **Withdrawn** 2026-12-24: replaced by BOT-1.11, which says what a thing is, and by
  NAV-3: the game's own moves go round a thing.
- **BOT-2.16** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.17** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).

- **BOT-2.18** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.19** **Withdrawn** 2026-12-22: it said that under a weaker gravity the graph has no move
  for a jump longer or higher than the measured one. So e1m8, whose gravity is 100, could not be
  finished. Replaced by BOT-2.40.
- **BOT-2.20** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.21** **Withdrawn** 2026-12-21: a route opened a shut door by rules of ours for what
  sets off each trigger, button, counter and monster, and opened none by a button. So a walk had no
  route down e1m1's lowered door, which only its button opens (L-257), and none past a door that a
  mod's QuakeC opens in a way the rules did not know. Replaced by BOT-2.23, BOT-11 and AGPLAY-4.30.
- **BOT-2.22** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).

- **BOT-2.23** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.24** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.25** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.26** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.27** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.28** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.29** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.30** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.31** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.32** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.33** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.34** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.35** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.36** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.37** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.38** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.39** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.40** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.41** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.42** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.43** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.44** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.45** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.46** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.47** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.48** **Withdrawn** 2026-12-24: a rule of the bots' graph, which is gone; replaced by
  navigation (NAV-1 to NAV-6).
- **BOT-2.49** **Withdrawn** 2026-12-24: replaced by NAV-1.8.

## BOT-3 What a bot sees

**Source:** this design.

### Behaviour

- **BOT-3.1** A bot's foes are, in deathmatch, every other client edict that is alive (`deadflag` 0,
  `health` above 0) and drawn (`modelindex` not 0). With `teamplay` not 0, none of its own team is a
  foe. Its own team is:
  - in Quake and Hexen II, the same `team` above 0, as `PF_aim` tells them (WORLD-8.8);
  - in QuakeWorld, the same `team` in their userinfo, not empty, as the scoreboard does (QW-16.8).

  A level is coop when `coop` is set or `deathmatch` is 0. FTE leaves both settings as the player made
  them, and plays coop when both are set (FTEBI-49.2).
  In coop its foes are every edict that is a monster (`flags & FL_MONSTER`), alive and can be hurt
  (`takedamage` not 0). Its friends, in coop, are the other clients that are alive.
- **BOT-3.2** **Withdrawn** 2026-12-29: a bot fought on with a foe farther off while a nearer one
  stood in its way; replaced by BOT-3.4 and BOT-3.5.
- **BOT-3.3** A dead bot (`deadflag` not 0) moves nothing and releases fire, jump and use. It
  presses fire in the next frame, and so on in turn. id's `PlayerDeathThink` waits for every button
  to be released and then for one to be pressed before `respawn`. A bot that plays first waits
  (BOT-3.6).
- **BOT-3.4** A bot sees a foe within 2048 units whose middle, its box's, is within 90 degrees
  of where the bot looks, side to side, when a line from the bot's eye to that middle meets
  nothing before the foe.
- **BOT-3.5** Of the foes that it sees, a bot fights the nearest. It turns from one that it still sees
  to a nearer one, and then counts as having seen that one for 2 seconds, so it fires with no time to
  react (BOT-5.3). So do Quake III's bots. `BotFindEnemy` (`code/game/ai_dmq3.c`) passes over a foe
  only "if this enemy is further away than the current one", and sets `enemysight_time` to
  "`FloatTime() - 2`" for a nearer one.
- **BOT-3.6** A bot that plays presses no fire for 1 second and a random part of a second after it
  finds itself dead. So do Quake III's bots: `AIEnter_Respawn` (`code/game/ai_dmnet.c`) sets
  "`bs->respawn_time = FloatTime() + 1 + random();`". A bot that is in the level to leave it, or to
  see all of it, does not wait.

## BOT-4 Where a bot goes

**Source:** this design, after Quake III Arena's goals weighted by item.

### Behaviour

- **BOT-4.1** **Withdrawn** 2026-12-23: it had a bot route along a graph of the whole map; replaced by
  BOT-4.25.
- **BOT-4.2** A bot's need of an item that lies where it can be picked up (`solid` is `SOLID_TRIGGER`),
  by its classname: a weapon of the weapon table it does not hold, the weapon's value; one it holds, 5.
  `item_health`, its missing health below 100. `item_armor1`, `item_armor2` and `item_armorInv`, 30, 50
  and 80, when its `armorvalue` is below 100, 150 and 200. An ammunition box, `item_shells`,
  `item_spikes`, `item_rockets` or `item_cells`, 20 when it holds a weapon of the table that uses it and
  has less than half of 100 of it (200 for nails), else 2. A powerup (`item_artifact_super_damage`,
  `item_artifact_invulnerability`, `item_artifact_invisibility` or `item_artifact_envirosuit`), 60.
  Anything else, nothing.
- **BOT-4.3** In coop, a bot that is more than 256 units from its nearest friend needs to go to
  that friend, 100, plus 1 for each unit past 256, so that it follows the player.
- **BOT-4.4** **Withdrawn** 2026-12-14: a bot in water waited under a place it had to swim
  up to, and jumped gaps from a standstill; replaced by BOT-4.8.
- **BOT-4.5** **Withdrawn** 2026-12-23: it passed an item over by how near the bot came to it; replaced
  by BOT-4.26.
- **BOT-4.6** **Withdrawn** 2026-12-23: it passed an item over by how little the bot had moved; replaced
  by BOT-4.26.
- **BOT-4.7** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.8** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.9** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.10** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.11** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.12** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.13** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.14** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.15** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.16** **Withdrawn** 2026-12-24: it told how a walker along the graph works out its leaps,
  too; replaced by BOT-4.29.
- **BOT-4.17** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.18** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.19** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.20** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.21** **Withdrawn** 2026-12-23: it kept a bot's routes out of shut doors; replaced by BOT-4.25,
  as a bot tries each move in the game as it is now (NAV-3.6).
- **BOT-4.22** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.23** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.24** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and
  NAV-4.
- **BOT-4.25** A bot knows of a level only what it has seen there ([NAV-6](navigation.md)), and goes
  about in it as NAV-4 has it. It chooses where to go again when any of these holds:
  - its goal is over: the item is taken or needed no more, or the friend is dead or near enough;
  - the foe that it chases (BOT-6.4) is another than when it last chose, or none;
  - it has had a goal for four seconds;
  - it has only looked about, or has come to its goal or found no way there, for half a second.

  It weighs each goal by its need of it divided by one plus the length over 256 of the way there that it
  knows (NAV-6.9), and takes the one of the greatest weight above 0. With none it looks about, for what
  it has not seen. Once it has seen all that it can, it goes to one of the places it has seen, chosen at
  random.

  A bot is in a level to play there or to leave it. One that is there to leave looks for the exit in
  place of looking about, and goes for an item only when its need of it is more than 5, that of a weapon
  it holds.
- **BOT-4.26** An item that a bot goes for, and a foe that it chases, is passed over as a goal for ten
  seconds in either of these cases:
  - the bot came to it or found no way there, and it is still its goal;
  - the bot has gone for it for longer than ten seconds and one more for each 160 units of the way, or
    for more than a minute, all the times together that it did since it last passed it over.

  Each further time doubles how long it is passed over, up to six times. So what a bot cannot get does
  not hold it there: a weapon it holds in coop, an item behind a window, or id's zombie, which no axe
  kills ("`self.health = 60;`", `zombie_pain` in `zombie.qc`). An item taken and a foe killed count
  anew.
- **BOT-4.28** A bot that is in a level to leave it may have no way out from where it is
  ([NAV-6.7](navigation.md)), as in a pit whose way out has shut for good. It then sends the console
  command `kill`, which a person that is trapped there types. It begins again where the level puts it,
  and knows the level as before. From then on it goes about as one that has died does (NAV-6.12): id's
  `ClientKill` (`client.qc`) calls `respawn` at once, so no frame shows the bot dead.
- **BOT-4.29** A player is moved by these numbers, as the game has them at that moment:
  - The gravity is `sv_gravity`, 800 as id declares it. The player's own `gravity` field scales it
    (PHYS-6.4).
  - The friction is `sv_friction`, 4.
  - The acceleration is `sv_accelerate`, 10.
  - The top speed is `sv_maxspeed`, 320, and 640 in Hexen II. A bot asks to run at 400 (BOT-7.1), so
    it runs at 400 in Hexen II and at 320 in the other games.

  QuakeWorld's server reads its settings once, when the level spawns (QW-7.3), and keeps a gravity
  scale and a top speed for each client (QW-11.4). There the numbers are what the server keeps, and
  not a setting changed since.
- **BOT-4.30** A way on may open only once some foes are dead, as a gate of a generated level does
  with a `trigger_counter`. So a bot that is in a level to leave it, or to see all of it, keeps in
  mind where each foe that it met stood when it last saw it, and where it stood itself then. When it
  finds no way on from where it is, it goes back to the foe alive that it comes to the soonest by the
  ways that it knows (NAV-6.9), and fights it. It goes to where the foe stood. With no way there, as
  to one that flies or stands on a ledge, a bot whose weapon strikes from afar goes to where it stood
  when it saw the foe, unless it was in the air. It leaves off that foe in any of these cases:
  - the foe is dead;
  - the bot came to where it goes for the foe, looked all round, and does not see it: it goes back to
    that one only when it has seen it again. A bot that is moved off before it has looked all round
    begins to look again;
  - the bot finds no way there and does not see the foe, or has gone for it for longer than a minute
    and one second more for each 160 units of the way, or two minutes in all: it does not go back to
    that one again.

  When five minutes have gone by with none killed, it goes back to no other: id's zombie is never
  killed by an axe or a shotgun. When it goes back to none and has killed one so, it tries again what
  it has tried (NAV-6.5). Only then has it no way on (BOT-4.28). When the game begins the level again,
  as id's does in single player, each foe is alive again where the bot first saw it. The bot
  goes there, or to where it stood when it first saw the foe from the ground, and the five minutes
  begin anew.
- **BOT-4.31** A bot that is in a level to leave it, or to see all of it, does not let the items that lie
  about there hold it up:
  - It goes for an item only when the way there is no longer than 480 units, which a player runs in a
    second and a half. BOT-4.32 has the one exception.
  - When it turns from an item that it still needs, it passes that item over as if it had not got it in
    time (BOT-4.26), whatever made it turn.
  - What it did not get it passes over for 30 seconds the first time, in place of ten.

  Quake III's bots do the same on the way to a goal. `BotNearbyGoal` (`code/game/ai_dmnet.c`) is called
  with "`range = 150;`", in hundredths of a second, and `BotChooseNBGItem` (`code/botlib/be_ai_goal.c`)
  takes an item only "`if (t > 0 && t < maxtime)`". It puts the item that it takes on the list of those
  to avoid at once, "`BotAddToAvoidGoals(gs, bestitem->number, avoidtime);`", for as long as the item
  takes to come back or for "`#define AVOID_DEFAULT_TIME		30`". Without this rule a bot runs to and fro
  between the two cages of id's `e4m2`, each with an item in it, for minutes.
- **BOT-4.32** A bot that finds no way on goes back to a foe that it left alive (BOT-4.30). When it has no
  weapon to shoot a foe with (BOT-6.5), it goes first for an item that it needs, however far. Without
  such an item, or a way to one, it goes back to the foe with what it has. While it knows a way on, it
  goes on without ammunition. The door out of id's `e1m3` is at the top of a lift, and a bot that had
  shot all that it had there went down again for shells.
- **BOT-4.33** A bot goes back to foes, as in BOT-4.30 and BOT-4.32, also when it still knows a way on but
  nothing new is left there (NAV-6.31). It does so before it walks over the floors that it has only seen.
  A foe that it can come to only through slime it leaves until no way on is left (NAV-4.17).
  The way out of id's `e4m7` opens once two vores are dead, and a bot that first walked over the whole
  of that level had no time left for them.

  It does not go back to a foe that it attacked in vain with the weapon in hand, and leaves it off when it
  has. It has attacked in vain when it did so for four seconds, as in BOT-6.8, and the foe's health has
  not changed. With a blade only the time counts in which the foe is within 96 units of it: the reach of
  64 (BOT-6.4) and half the width of a large foe. An axe does not kill id's zombie, and `e4m7` has several.

## BOT-5 Aim

**Source:** this design.

### Behaviour

- **BOT-5.1** A bot aims at the middle of the foe it fights, with an error side to side and up and
  down. The error is drawn afresh every half second from its own random numbers. It is uniformly
  within plus or minus 12, 7, 4 and 2 degrees at skills 0, 1, 2 and 3.
- **BOT-5.2** A bot turns its view at most 180, 360, 540 and 900 degrees a second at skills 0
  to 3, toward its aim when it fights, else toward where it moves.
- **BOT-5.3** A bot fires only once it has seen the foe it fights for its reaction time, and while
  its view is within 15 degrees of its aim. The reaction time is 0.6, 0.4, 0.25 and 0.15 seconds at
  skills 0 to 3. It holds fire otherwise.

## BOT-6 Weapons

**Source:** id's `W_ChangeWeapon` (`weapons.qc`). Impulse 1 selects `IT_AXE`, 2 `IT_SHOTGUN`, 3
`IT_SUPER_SHOTGUN`, 4 `IT_NAILGUN`, 5 `IT_SUPER_NAILGUN`, 6 `IT_GRENADE_LAUNCHER`, 7
`IT_ROCKET_LAUNCHER`, 8 `IT_LIGHTNING`. It is refused without the weapon or "not enough ammo" (fewer
than 1 shell, 2 for the super shotgun, 1 nail, 2 for the super nailgun, 1 rocket or 1 cell).

### Behaviour

- **BOT-6.1** The weapon table lists, best first, each weapon's `items` bit, its impulse, the
  ammunition it uses and the least it fires with, its pickup's classname and its value as a
  goal. id's table, the default: the rocket launcher (100), the lightning gun (90), the super
  nailgun (70), the grenade launcher (60), the super shotgun (50), the nailgun (40), the
  shotgun and the axe, with id's impulses and least ammunition. A mod may give its own.
- **BOT-6.2** A bot holds the first weapon of the table it has (`items`) with the least
  ammunition it fires with; when that is not its `weapon`, it sends the weapon's impulse, at
  most once every half second.
- **BOT-6.3** A weapon of the table says what it does fired in water. id's lightning gun
  discharges: `W_FireLightning` (`weapons.qc`) has "`// explode if under water`" and "`if
  (self.waterlevel > 1) { T_RadiusDamage (self, self, 35*self.ammo_cells, world);`", so a bot
  with a `waterlevel` above 1 does not hold one that discharges.
- **BOT-6.9** A bot holds and fires no weapon that discharges once its feet are in water, at a
  `waterlevel` above 0. The game moves the bot after the bot has chosen, and fires the weapon after that.
  So a bot at a `waterlevel` of 1 may be deeper by then. In id's `e4m5` a bot that bobbed at the surface
  of a pool shot at a foe, and its lightning gun killed it.
- **BOT-6.4** A weapon of the table says how far it strikes: from afar, or only within reach of its
  holder. id's axe strikes within reach: `W_FireAxe` traces "`traceline (source, source +
  v_forward*64, FALSE, self);`", and so do Hexen II's first weapon of each class and the Paladin's
  second (BOT-10.3): `gauntlet_fire`, `vorpal_melee`, `sickle_fire` and `fire_punchdagger` each
  trace "`source + v_forward*64`", and the Crusader's warhammer strikes with `warhammer_fire`'s
  "`v_forward*64*self.scale`". A bot whose weapon in hand strikes only within reach chases the foe
  it fights:
  - Its goal is the foe, before all others, when it knows a way to where the foe is.
  - With no way to the foe it chooses as BOT-4.25 says.
  - Once the foe is within 128 units across, twice the reach, and a step, 18, up or down, it runs
    straight at it from where it looks in place of walking its route.

  A bot that is in a level to leave it, or to see all of it, chases no foe but one that it goes back to
  (BOT-4.30). It strikes at those in its reach as it goes.
  Quake III's bots do the same. One with only a gauntlet and no quad damage has a `BotAggression` of 0
  (`code/game/ai_dmq3.c`). So `BotWantsToRetreat` holds, and the bot goes on to its goal and strikes as
  it goes (`AINode_Battle_Retreat`, `code/game/ai_dmnet.c`). id's zombie, which no axe kills, would hold
  up a bot that chased it.

  With a weapon that strikes from afar, or with no foe, it chooses its goals as BOT-4.25 says; with
  no level to go about in it stands (BOT-7.2).
- **BOT-6.5** A bot that is in a level to leave it, or to see all of it, keeps its last shots for the
  things that it is to shoot at (NAV-6.4). Some of id's levels have no way out for a player with only an
  axe: a door of `e4m8` opens when a panel behind bars is shot. Such a bot does two things:
  - It fights with the first weapon that has 5 more of its ammunition than one shot takes (BOT-6.2).
  - It does not fire a weapon that has less at a foe.

  It shoots at a thing with the best weapon that it has, down to the last shot, but for BOT-6.6.
- **BOT-6.6** A weapon of the table says how far its shot harms from where it strikes. id's rockets and
  grenades harm within 160 units: "`T_RadiusDamage (self, self.owner, 120, other);`" (`weapons.qc`)
  looks in "`findradius(inflictor.origin, damage+40)`" (`combat.qc`). The Crusader's meteor and the
  Assassin's grenade in Hexen II, of 100 damage, harm within 140. A bot that shoots at a thing (NAV-6.4)
  and is nearer to it than that takes the best other weapon that strikes from afar. It does not fire
  until it holds that one. With no other it fires what it has. The blast would push it off the ledge
  that it stands on, as before the shutters of id's `e4m2`. Quake III's bots do not fire such a weapon
  either at what is so near and is no player: "`if (trace.fraction * 1000 < wi.proj.radius)`"
  (`BotCheckAttack`, `code/game/ai_dmq3.c`).
- **BOT-6.7** A bot does not fire a weapon where it would discharge (BOT-6.3), at a foe or at a thing.
  It may still have such a weapon in hand there for a while. It changes weapons no more than twice a
  second (BOT-6.2), and it may have no other.
- **BOT-6.8** A bot that is in a level to leave it, or to see all of it, stops where it is when it sees
  a foe that it can shoot at, and shoots at it. It goes on when any of these holds:
  - it sees the foe no more, or the foe is dead;
  - it has shot in vain for four seconds, as at id's zombie, which only an explosion kills: the foe's
    health has not changed;
  - it has no weapon that strikes from afar with ammunition to spare (BOT-6.5);
  - it cannot stop where it is (NAV-4.15).

  A way on may open only once some monsters are dead, as the last door of id's `e4m7` does. A bot that
  walks by them has to come back later (BOT-4.30). Quake III's bots leave their goal for a fight as well:
  "if there is an enemy", `AINode_Seek_LTG` calls `trap_BotEmptyGoalStack` and `AIEnter_Battle_Fight`
  (`code/game/ai_dmnet.c`).

## BOT-7 How a bot moves

**Source:** this design.

### Behaviour

- **BOT-7.1** A bot moves at 400 units a second toward where it goes, as forward and side
  speeds from the angle between where it moves and where it looks, which `sv_maxspeed` then
  limits; it does not move while it waits.
- **BOT-7.2** A bot in a level whose areas were not found (NAV-1) stands where it is and still fights
  and respawns.
- **BOT-7.3** A bot that a `centerprint` (BOT-1.9) shows a menu takes one of its choices at random,
  with its own random numbers. It sends the choice's number as its impulse, as `default.cfg`'s `bind
  1 "impulse 1"` has a person's key do. It sends it when it may next send one (BOT-6.2), before a
  weapon's or a flask's. A text is a menu when two or more of its lines start with a number from 1
  to 9 of their own. The number is plain or in the font's yellow digits. It is in brackets or before
  a space, `.`, `:`, `)` or `-`, and followed by words: Team Fortress's `Menu_Team` (`MENU.QC`)
  lists "Team One", "Team Two" and "Auto Team" so, and a player who takes none stays an observer. A
  menu shown again is chosen from again.
- **BOT-7.4** A bot that looks at a foe or at a thing to shoot at moves the same way as it would with its
  view where it walks. The server reads the view's angles in steps (PHYS-9.6), and it moves a player on
  land by the pitch of its model, a third of the view's (PHYS-9.1). So the forward and side speeds are
  worked out from the angles that the server reads, and are whole numbers. A leap that was tried with
  the view along the way (NAV-3.6) would otherwise go up to two degrees beside its line.

## BOT-8 Random numbers

**Source:** this design.

### Behaviour

- **BOT-8.1** Each bot draws its random numbers from a source of its own, which starts from the
  host's seed and its slot. So the same game with the same moves gives every bot the same numbers on
  every run (SCN-2.5). Two bots never share a draw.

## BOT-9 The host

**Source:** this design.

### Behaviour

- **BOT-9.1** Before each server frame the host does these:
  - It gives each bot brought in a mind at its skill.
  - It takes the mind of each bot dropped, or whose slot is no longer a bot's the host drives, as
    after `kick`.
  - It sets each bot's move from its mind.
- **BOT-9.2** A scenario played on a game plays its bots. Its engine words choose the slots as
  id's `Host_FindMaxClients` (`WinQuake/host.c`) reads `-listen`: "`if (i != (com_argc - 1))
  svs.maxclients = Q_atoi (com_argv[i+1]); else svs.maxclients = 8;`", then "`if
  (svs.maxclients < 1) svs.maxclients = 8; else if (svs.maxclients > MAX_SCOREBOARD)
  svs.maxclients = MAX_SCOREBOARD;`", and with more than one slot `deathmatch` is 1 (NET-7.1).
  Each `+<name> <value>` pair after that sets a setting before the map loads, as the command
  line's `+` commands run once the host has started, such as `+deathmatch 0 +coop 1`.
- **BOT-9.3** The commands `game.add_bot`, with an optional skill from 0 to 3 and name, and
  `game.remove_bot`, with an optional name, type `addbot` and `removebot` at the running
  game's console and answer what it printed. The name is written in quotes, its own quotes
  and control characters left out, so it never ends the line; a name of digits alone with no
  skill is refused, as `addbot` would take it for the skill (BOT-1.4).
- **BOT-9.4** A level that loads with its spawning stopped at a breakpoint (WORLD-9.7) brings
  the last level's bots in only once it is loaded again to its end, after the player.
- **BOT-9.5** **Withdrawn** 2026-12-23: it had the host make the bots' graph again; replaced by
  BOT-9.7.
- **BOT-9.6** When `game.add_bot` is refused because every client slot is taken, its answer adds
  after the console's line how to start a game with room for bots: a coop or deathmatch game,
  from `preview.play`'s `game`, `preview.set_game` or the toolbar's Play options.
- **BOT-9.7** The host gives the bots of a game with room for them the level's areas (NAV-1) as the
  level loads, and those of the new map after it is swapped in play (BRIDGE-4.14). They know nothing of
  it yet.

## BOT-10 Hexen II's bots

**Source:** this design, over Hexen II's game code at
`sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`: `gamecode/hc/h2/constant.hc`,
`entity.hc`, `weapons.hc` (`W_ChangeWeapon`, `W_CheckNoAmmo`), `items.hc`, `wp_art.hc`,
`artifact.hc`, `impulse.hc` (`ImpulseCommands`) and `invntory.hc` (`Inventory_Quick`).

A Hexen II bot is brought in, sees, routes, aims and moves as a Quake bot does (BOT-1 to BOT-9);
what differs is its class, what it reads of a player, its weapons, its goals and its inventory.
Hexen II's `FL_CLIENT` 8, `FL_MONSTER` 32, `SOLID_TRIGGER` 1 and `DEAD_NO` 0 are Quake's.

- **BOT-10.1** A Hexen II bot sends "`playerclass %i\n`" between its `name` and `color`, as
  `CL_SignonReply` does (H2-29.1), with the class of its slot in turn (H2-29.2).
- **BOT-10.2** A Hexen II bot's mind reads, besides BOT-1.6, a player's `playerclass`,
  `bluemana`, `greenmana`, `max_mana`, `max_health`, `cnt_h_boost`, `flags2` and its four
  armour pieces `armor_amulet`, `armor_bracer`, `armor_breastplate` and `armor_helmet`, of the
  client edicts, 1 to `maxclients`, alone.
- **BOT-10.3** Its weapons are its class's four, best first. Each is selected by its impulse,
  `W_ChangeWeapon`'s 4, 3, 2 and 1. Each is held when it holds two things:
  - the weapon's bit, `IT_WEAPON4` 4, `IT_WEAPON3` 2, `IT_WEAPON2` 1 or `IT_WEAPON1` 4096;
  - the mana `W_CheckNoAmmo` asks of its class without the Tome of Power, as listed here.

  The mana for the second, third and fourth weapons is:
  - the Paladin's none, 2 green, 2 of each;
  - the Crusader's 1 blue, 8 green, 2 of each;
  - the Necromancer's 2 blue, 1 green, 8 of each;
  - the Assassin's 3 blue, 3 green, 1 of each.

  The first weapon needs none.
- **BOT-10.4** It needs:
  - `item_health` is worth as much as its `max_health` is above its `health`.
  - An armour piece is worth 30 when that piece is 0.
  - `item_mana_blue`, `item_mana_green` and `item_mana_both` are worth what Quake's ammunition boxes
    are (BOT-4.2), low below half its `max_mana`. A box of one mana refills a weapon that fires with
    both, and a box of both a weapon that fires with either.
  - `wp_weapon2` and `wp_weapon3` are worth 50 and 70, and `wp_weapon4_head` and `wp_weapon4_staff`
    100, when it does not hold the weapon. They are worth 5 when it does or carries the pickup's own
    bit, which `weapon_touch` refuses in coop ("`if (other.items&self.items) return;`"). The head's
    bit is "`self.items=IT_WEAPON4_1;`" 16, and the staff's "`self.items=IT_WEAPON4_2;`" 32.
  - The flask, `art_HealthBoost`, is worth 60, as Quake's powerups, while it carries fewer than
    `artifact_touch` takes ("`if ((other.cnt_h_boost + 1) >
    30||(other.playerclass!=CLASS_CRUSADER&&other.cnt_h_boost + 1 > 15))`"). That is 30 for the
    Crusader and 15 for the rest.

  It needs no other artifact, since it uses none (BOT-10.5).
- **BOT-10.5** A bot whose `health` is below half its `max_health` with a flask, `cnt_h_boost` above
  0, drinks it. It sends impulse 101, which `ImpulseCommands` passes to
  "`Inventory_Quick(self.impulse - 99)`", `INV_HP_BOOST` 2. It does so at most once every half
  second, the impulse's time apart (BOT-6.2), and before a change of weapon. It does not when it is
  held by chains, `flags2` with `FL_CHAINED` 2048, as `UseInventoryItem` refuses it then
  ("`if(self.flags2&FL_CHAINED&&self.inventory!=INV_TELEPORT&&self.inventory!=INV_BLAST) return;`").
- **BOT-10.6** **Withdrawn** 2026-12-24: it read the graph in the format of the map's game. The
  areas are cut from the hulls that the running game has loaded (NAV-1.1).
- **BOT-10.7** **Withdrawn** 2026-12-24: it measured where a bot stands against its graph; NAV-3.1
  has where a player is, for each game.

## BOT-11 What the level's QuakeC opens

**Source:** this design, over `World::fire` (FIRE-1 to FIRE-3).

What a button or a trigger opens is read from the level's own QuakeC, not from rules of ours. So a
mod's buttons, counters and doors open what its code opens.

- **BOT-11.1** **Withdrawn** 2026-12-24: the graph it opened doors in is gone; replaced by NAV-6: a
  player tries what it finds.
- **BOT-11.2** **Withdrawn** 2026-12-24: the graph it opened doors in is gone; replaced by NAV-6: a
  player tries what it finds.
- **BOT-11.3** **Withdrawn** 2026-12-24: the graph it opened doors in is gone; replaced by NAV-6: a
  player tries what it finds.
- **BOT-11.4** **Withdrawn** 2026-12-24: the graph it opened doors in is gone; replaced by NAV-6: a
  player tries what it finds.

## BOT-12 A level played to check it

**Source:** this design (ADR-0036).

To find out whether a level can be finished, one bot plays it in a game of its own. The level's compiled
QuakeC opens the doors, moves the lifts and gives the items. So the check knows nothing of any entity.

- **BOT-12.1** **Withdrawn** 2026-12-25: the bot went everywhere before it looked for the way out;
  replaced by BOT-12.7.
- **BOT-12.2** The player is in `god`, so no foe ends the playthrough. A player that is not in it, as
  after a death, asks for it again a second after it last asked. What the level itself does to the player
  still counts (BOT-12.11).
- **BOT-12.3** **Withdrawn** 2026-12-26: the player sent `kill` to begin again, which a mod need not
  answer with its level as it was; replaced by BOT-12.10.
- **BOT-12.4** A player has come to an edict when one of these holds:
  - the box of the edict, `absmin` to `absmax`, met the player's box;
  - the game removed the edict while the player played.
- **BOT-12.5** **Withdrawn** 2026-12-25: a player that goes straight for the way out plays the level once;
  replaced by BOT-12.9.
- **BOT-12.6** In single player the game asks for its level again when the player dies or sends `kill`
  (PHYS-10.6). That is not a way out. The level begins again as it was at first, and the server's time
  goes on. The player still knows what it has seen.
- **BOT-12.7** The bot plays from the player start, as a bot does in a game (BOT-4, NAV-6), and looks for
  the way out from the first. It takes the keys and uses the buttons and triggers that it finds, as far
  as the way out needs them. The playthrough ends in one of these ways:
  - the player leaves the level;
  - the player finds no way out (BOT-12.10);
  - the time to play is over.
- **BOT-12.8** Once the player has left, the places beside its way are looked at for traps. A place may be
  one when the level's moves (NAV-2) lead there from where the player has been, and none lead back. In a
  copy of the game as it was a second or two before the player left, with all that the player had, a
  player that knows nothing of the level is put in the place. No move counts that leads on out of lava.
  The place is a trap when both of these hold:
  - that player dies there (BOT-12.11), or finds no way out of the level, nor back to a place from which
    moves lead to the way;
  - a move into the place, or into one that it leads on to, is made in the game from outside.

  A place that leads only into a trap is not told apart from it. One part of a pool of lava is not told
  apart from another that is a trap. That a player gets out of one part does not say that it gets out of
  another. The places of the way itself are not looked at. A point on the way where the level killed the
  player does not stand for the pits beside it. When something stands at the middle of the place, the
  player is put at another point of it. When no point of it has room, the place is looked at in a copy
  of the game with no monster or missile in it (BOT-12.11), as a monster that stands there says nothing
  of the level. A game that asks for its level again while the player is in the
  place has trapped it. The time that each such player plays counts toward the time to play. The place
  has not been settled when no point of it has room for a player even so, or when the player still looks after
  60 seconds.
- **BOT-12.9** The playthrough says which of the edicts it was asked for a player cannot come to. An edict
  that the player has come to is not such a one. Nor is one that it would touch from a place to which moves
  lead from its way, though a door may stand between. For the rest the game goes back to a second or two
  before the player left, and the player goes everywhere (NAV-6.8) until it has come to each. A player
  that found no way out begins the level again (BOT-12.6) and goes everywhere for each that it has not
  come to. In both cases a player with no way on, dead, or out of the level by chance, begins the level
  again. It cannot come to the rest when it has no way on within 32 units of a point where it had none
  before, or when the level has killed it ten times. The rest has not been settled when it has gone out
  of the level ten times. When a place that may be a trap has not been settled, the player does not go
  everywhere, and the rest has not been settled either. The playthrough also says whether it has settled every such edict and every
  place that may be a trap.
- **BOT-12.10** A player that looks for the way out is trapped where it stands when it has no way on, or
  when the level kills it. The point is noted as a trap. The level begins again, as in BOT-12.6, and the
  player looks for the way out once more. There is no way out when one of these holds:
  - it has no way on within 32 units of a point where it had none before;
  - the level has killed it ten times.
- **BOT-12.11** The level can kill the player, though it is in `god`: lava, slime and a trigger that hurts
  take what they would take from a player in a game. In a frame where the player is in a liquid, or within
  28 units of a trigger, the frame is played first in a copy of the game. There the player is not in `god`.
  Each monster is taken out of the copy, and so is each other edict that is `SOLID_BBOX` or
  `SOLID_SLIDEBOX`, as a missile is. It is dead when it has no health left there, or when `deadflag` is above 0.
  Else the same copy is played with the player in `god`, and the player loses in the game as much health
  as it has less in the first copy than in the second. So what heals it still does. These are not counted:
  - what a door that shuts on the player, a fall or a trap's missile takes;
  - that the player drowns, as the bot does not come up for air as a person does: in the copy its
    `air_finished` is 12 seconds ahead.
- **BOT-12.12** The game may stop with an error at a place that may be a trap, as id's `start` does at a
  teleporter that leads nowhere. That ends the look at that place and not the check. The playthrough names
  the point where the player stood, with what the game said, when a player gets into the place as into a
  trap (BOT-12.8), or the game stops as it goes in. The places that lead there are still looked at. A place
  that a player finds no way out of, and that it only gets into by a move that stops the game, has not been
  settled. The point where such a move begins is named.

  The game may also stop while the player goes everywhere (BOT-12.9). That point is named too, and counts
  as a death. What the player had then not come to when it gives up has not been settled.

  The playthrough does not look for such places. The player tries a move in a copy of the game first
  (NAV-3.6), and does not make one that stops the copy. When the game stops before the player has left the
  level, there is no answer but that error.
- **BOT-12.13** Nothing that hits the player pushes it, with one exception: a trigger that hurts it.
  `god` keeps a blow from hurting the player, but not from pushing it: id's `T_Damage` (`combat.qc`)
  adds to `velocity` before it looks at `FL_GODMODE`. So each frame is also played in a copy of the
  game in which the player's `takedamage` is 0. `T_Damage` begins with "`if (!targ.takedamage)`",
  "`return;`". After the frame the player has the velocity that it has in that copy. When a trigger
  hurt the player in the frame, it has its velocity in the copy with `god` of BOT-12.11 instead, which
  has the trigger's push. That is so only where the player is at the same point in both.

  Nothing else is taken from the copy. The game itself goes on with a player that can be hit, as the
  game may count on that:
  - id's `hurt_touch` (`triggers.qc`) hurts once a second, as it rests after a hit;
  - a hit wears armour down;
  - a game may set `takedamage` itself.

  So the playthrough does not find these:
  - a ledge from which monsters keep knocking players into lava;
  - a trap whose missiles do so.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FRAME` | 1/72 s | `Host_FilterTime`'s frame (BOT-12.7) |
| `FL_GODMODE` | 64 | `WinQuake/server.h` (BOT-12.2) |
| `ASKS_AGAIN` | 1 s | This design (BOT-12.2) |
| `SAME_TRAP` | 32 units | This design: a player's width (BOT-12.9, BOT-12.10) |
| `KEPT_EVERY` | 1 s | This design (BOT-12.8) |
| `LOOKS_FOR` | 60 s | This design (BOT-12.8) |
| `APART` | 32 units | This design: a player's width (BOT-12.8) |
| `MOST_LIVES` | 10 | This design (BOT-12.9, BOT-12.10) |
| `NEXT_FRAME` | 28 units | `sv_maxvelocity`, 2000 a second, for a frame (BOT-12.11) |
| `BREATH` | 12 s | id's `WaterMove`: `air_finished = time + 12` (BOT-12.11) |
| `LAST_SHOTS` | 5 | This design (BOT-6.5) |
| `BLAST` | 160 | id's `T_RadiusDamage` of 120 (BOT-6.6) |
| `H2_BLAST` | 140 | Hexen II's `T_RadiusDamage` of 100 (BOT-6.6) |
