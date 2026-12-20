# Bots

Prefix: `BOT` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes the bots the preview host plays coop and deathmatch with (L-87, ENG-18,
[ADR-0031](../adr/0031-bots-and-local-players.md)). It is this project's design, not engine
behaviour: a bot is a client with no connection whose moves come from Rust code, so the mod's
own player QuakeC plays it and the server stays id-exact. The prior art is Quake III Arena's
bot library (navigation areas, goals weighted by item, aim and combat apart from moving); the
Reaper Bot and Frogbot are bots written in QuakeC. Implemented by `qs-sim` (the slots and the
console, BOT-1), `qs-map-gen` (the graph, BOT-2), `qs-bots` (the mind, BOT-3 to BOT-8) and
`qs-game` and `qs-workbench` (the host and the commands, BOT-9). BOT-10 is what differs for
Hexen II's bots.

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
  at
  the end of the frame the server sets the bot's `v_angle` to its `angles` and clears `fixangle`
  itself. In QuakeWorld a bot has a modelled client, which is told.

## BOT-2 The ground as a graph

**Source:** this design, over the playability check's moves (`qs-map-gen`, L-77): walking up
a step of 18, falling, jumping, lifts, teleporters, trains, swimming and doors as id's QuakeC
opens them.

### Behaviour

- **BOT-2.1** **Withdrawn** 2026-12-14: a move's length was always the straight distance, so
  routes waded through slime and lava; replaced by BOT-2.4.
- **BOT-2.2** The place of a point is the graph's place nearest it, a height apart counting
  twice: first among the places over the 64-unit squares around the point, else among all.
- **BOT-2.3** A route from one place to others is the shortest along the moves, by the sum of their
  lengths. There is one for each place sought, and none for a place the moves do not lead to. A
  route lists the places it passes from its start to its end. A route to the start itself is that
  place alone, of length 0. A path from one point to another is the route along the graph reached
  from the first, from its place to the place nearest the second, which is on the first's side of a
  wall when nothing leads past it.
- **BOT-2.4** A map's graph is every place a player reaches from its spawns, and the moves between
  them:
  - The spawns are each `info_player_start`, `info_player_coop` and `info_player_deathmatch` the
    game keeps at its skill and deathmatch setting (EDICT-8.4).
  - A place is a cell of the playability check's search, whatever the player has opened there.
  - A move goes from one place to another wherever a player makes it in some state.

  Every place is on one lattice, a pace (16 units) apart across from the map's origin. A spawn, a
  teleporter's destination and a train's stop put the player at the nearest point of it. That point
  is one of the four around, where the player's box fits at that height. So a pace links each place
  to its neighbours, whichever way the search came to them. A place on the ground bears the player
  only in two cases:
  - With its box moved 8 units across either way along either axis, something is under it within a
    step (18) down or it meets a wall.
  - It is on a lift at its top or a plat at its bottom.

  A walker comes near a place and not onto it. So the edge of a ledge the box overhangs by less than
  that is none. A move that lands there slips off it. It falls from a pace that way and lands where
  that stands. A leap goes on past it to the ground beyond, and is made toward it from the pace
  before as toward any drop. A fall over a plat (`func_plat`) lands on it at its bottom, where it
  waits (`plats.qc`: `setorigin (self, self.pos2)`) and goes back after a ride (`plat_hit_top`),
  once one waiting at its top has been fired, and not in its shaft below. A swimmer strokes a pace
  across at its own depth. Where its box does not fit there, it strokes at the highest depth within
  a step (18) below that it fits. It swims down so along a ceiling that slopes or steps down ahead
  (`SV_FlyMove`, "slides along multiple planes"). So a flooded tunnel barely a box high is swum. A
  spawn a search already reached adds nothing. A move is one way: a fall or a teleporter is not
  walked back. A place hurts when a player standing there has slime or lava 1 unit above its feet,
  its `watertype` (PHYS-8.4). id's `WaterMove` hurts the player every second there, `T_Damage (self,
  world, world, 4*self.waterlevel)` in slime and `10*self.waterlevel` in lava (`client.qc`,
  `qcc/v101qc`). A move's length is the straight distance between its places, with two exceptions:
  - It is 64 times that when the place it goes to hurts. So a route goes round a pool of slime or
    lava when the way round is less than that many times as long.
  - It is 4 times that for a move onto the brink of a place that hurts, which is a place with a move
    into one, or onto the edge of a drop. The edge of a drop is a place out of a liquid where the
    box, moved a pace (16) across one way along an axis, has nothing under it within a step down and
    meets no wall. So a route keeps back from the edge where it can, as a walker carried on by its
    speed at a turn would go over it.

  A leap counts twice its distance, because it can miss. A leap more than 40 across that scrapes by
  something counts 4 times its distance. Such a leap is one on which the player's box, flown 8 to
  one side of the line where it fits at the start, meets something that it passes on the line. A
  player that takes off a little off the line is stopped by it and falls. A leap onto higher ground
  clears less than `LEAP`, 240 edge to edge, as the jump is over its landing for a shorter time. The
  player's box, 32 wide, flies 208 times (1 + sqrt (1 - rise / `JUMP`)) / 2, as measured in
  `qs-sim`. No leap lands on a place that hurts: the player steps or falls in. The playability check
  does not follow some classes (L-77's classes not judged, as Hipnotic's `trigger_damagethreshold`).
  The graph takes an entity of one so:
  - One that names a `target` is taken to fire it once a player sees it, as a monster with a
    `target` is.
  - One that names a `killtarget` is taken to remove what has that name.

  So a door only it opens, through any relays, and a wall only it removes, are passed in the graph.
  The check itself takes no such entity to fire, and lists it.
- **BOT-2.5** Dissolution of Eternity's plats (`func_new_plat`, the rerelease's
  `rogue/newplats.qc`) are in the graph, and in the playability check, as each kind moves. The
  kind is the first of the `spawnflags` `DN_N_WAIT` 1, `PLT_TOGGLE` 2, `ELEVATOR` 4 and `PLAT2`
  16 set ("`if (self.spawnflags & DN_N_WAIT)`", then "`else if`" of each); with none nothing
  moves it. A plat but an elevator has two places, where it is drawn and `height` lower, or with
  no `height` its own height less 8 ("`self.height = self.size_z - 8;`"); a `height` below 0, or
  none, spawns it at the lower ("`setorigin (self, self.pos2);`"). Until something moves it, a
  plat is solid where it spawns: a floor on its top, a wall at its sides.
  - A `DN_N_WAIT` plat, fired by its `targetname`, goes down, waits and comes back up, carrying a
    player each way. `dn_and_wait_use` moves it only from its top ("`if (self.state !=
    STATE_TOP) return;`"), so one that spawns at the lower place never moves.
  - A `PLT_TOGGLE` plat goes to its other place each time it is fired (`toggle_use`).
  - An `ELEVATOR` stops at `cnt` floors `height` apart, upward from where it is drawn, or with
    `START_AT_TOP` (8) downward. Only a `func_elvtr_button` (`elevatr.qc`) that targets it moves
    it: `elvtr_use` returns "`if (elvButnDir == 0)`", which only that button sets, and reads the
    button's height (`btnPos`). The button is pressed, or shot, as a `func_button` is.
  - A `PLAT2` goes to its other place when a player touches its trigger, 25 units in from its sides
    over its whole travel (`plat2_spawn_inside_trigger`). It comes back `delay` seconds later. One
    with a `targetname` does not move until it is fired (`plat2_use`). A player on it rides it there
    and back. One that spawns at its top also comes down to a player under it ("`self.plat2Called =
    1;`"), in water or out of it, where its box leaves room for a player to stand, at most a step
    below its top there. It is solid where it spawns but while it carries a player, so one that
    fills its shaft is ridden down and not back up from beside it. Once fired, a plat of the first
    three kinds may be at any of its stops. A player passes where one of them leaves room and lands
    on it at each. A player rides from each to every other where the player's box fits.
- **BOT-2.6** Scourge of Armagon's `func_togglewall` (`hipnotic/hip_part.qc`), often a wall with no
  model drawn, is in the graph and the playability check as `blocker_use` moves it. It is solid
  where it is drawn until something fires its `targetname`, which puts it "`'8000 8000 8000'`" away.
  With `START_OFF` (1) it is away until then. Each firing toggles it, so once fired a player passes.
  With no `targetname` it stays as it spawns.
- **BOT-2.7** At some places nothing is under the player but a thing that moves, as a bridge brought
  in by a button or a boat's deck. The thing is one of these:
  - a door that something fires and that stays where it goes;
  - a train at one of its stops;
  - a plat with a `targetname` at its bottom, which waits at its top until it is fired ("`self.state
    = STATE_UP;`", `plats.qc`);
  - a button that goes up or down, as BOT-2.18 has it.

  Such a place is kept with the brush model of each such door, train, plat or button, and how far from where
  it is drawn it bears a player there. A route makes no move to or from one while none of them is
  within 8 units of there as the game has it, or is a plat with a `nextthink`. A plat fired comes
  back down by itself. It has a `nextthink` while it moves ("`self.nextthink = self.ltime +
  traveltime;`", `subs.qc`, `SUB_CalcMove`) and while it waits at its top ("`self.nextthink =
  self.ltime + 3;`", `plat_hit_top`). One not yet fired has none. Otherwise a bot that walked on
  would fall into what is under the bridge. So a train is boarded where it is and left where it has
  come to, and a route over a bridge is found once the bridge is in. A walker beside such a bridge
  while it is away starts its route from the nearest place that is not kept out of. One on a door or
  a train that bears a player somewhere, its feet at the top of its box, starts from the nearest of
  all. So from a boat between its stops no route leads. A door that opens when touched, and one that
  comes back by itself, is taken as BOT-2.4 has it.
- **BOT-2.8** No move goes against a `trigger_push` that is always on. Such a push has:
  - no `targetname` and no `target`;
  - none of the first eight `spawnflags`, by which a mod's turns off or only adds to a player's
    speed;
  - a `speed`, 1000 when it has none, above 10;
  - `angles`.

  Each touch sets the player's velocity ("`other.velocity = self.speed * self.movedir * 10;`",
  `triggers.qc`, `trigger_push_touch`), which a player running at it takes back no more than 44 of
  in a frame (PHYS-9.4), so a walk into a fan's wind ends where it began. A move is taken to go up
  to the higher of its two places, across and down. It goes against a push when the player's box
  touches the push on one of those with any part of that way opposite the push's. A move into a
  teleporter goes only as far as the teleporter. Where a push carries a player it could not go
  itself is not followed.
- **BOT-2.9** A `func_door` with a `movedir` key of its own opens by that much, as the rerelease's
  add-ons take it ("`self.pos2 = self.pos1 + self.movedir;`", Dimension of the Machine's
  `doors.qc`, `func_door`), whatever its `angles`, size and `lip`. id's own `SetMovedir` sets
  `movedir` from `angles`, so no map for id's games gives the key.
- **BOT-2.10** A `func_door` with `DOOR_TOGGLE` (32) does not come back by itself ("`if
  (self.spawnflags & DOOR_TOGGLE) return;           // don't come down automatically`", `doors.qc`,
  `door_hit_top`). So one fired once at most in a game stays where that takes it. It is taken as a
  door with a `wait` of -1: solid there, and a floor (BOT-2.7). That is one with a `targetname`, no
  key, no `health` and no other named door linked to it, which one entity alone targets. The entity
  is one of these:
  - a `trigger_counter`, `trigger_once` or `trigger_secret`, each of which sets its own `wait` to -1
    (`triggers.qc`);
  - a `func_button`, `trigger_multiple` or `func_door` that does not toggle, with a `wait` below 0;
  - a monster, which dies once;
  - a `trigger_relay` itself fired once at most.

  Any other is, once fired, at either place, and a player passes where one of them leaves room.
- **BOT-2.11** In a running game a `func_plat` goes between its `pos1` and `pos2`, not between where
  it is drawn and `height` below. Its spawn function sets them ("`self.pos1 = self.origin;`",
  "`self.pos2_z = self.origin_z - self.height;`", `plats.qc`). This holds where those are fields of
  the progs and the first is the higher. The two agree for id's plats. A mod's may not: Arcane
  Dimensions' with `spawnflags` 16 is drawn at its bottom, so "`self.origin_z = self.origin_z +
  self.height;`" comes first. One that also waits to be fired stands at that top until it is. The
  playability check, which has no running game, takes every plat as id's.
- **BOT-2.12** An entity's `target2`, `target3` and `target4` are fired as its `target` is, in the graph
  and in the playability check. Copper, Arcane Dimensions and progs_dump declare the three fields
  (`defs.qc`, `defscustom.qc`), and fire them with or after `target`: Copper's button `target2` once it
  is pressed in ("`if (!SUB_UseTargetsAlt(target2))`", `button_wait`), `target3` as it comes back and
  `target4` once it is back. Id's and the add-ons' programs have no such fields, so no map of theirs
  opens anything by them.
- **BOT-2.13** A player is carried up by a plat at its bottom only from some places. Its box must
  touch the plat's trigger there though it stands up to 4 units off the place (BOT-4.8). The trigger
  is 25 within the plat's `mins` and `maxs` ("`tmin = self.mins + '25 25 0';`", "`tmax = self.maxs -
  '25 25 -8';`", `plat_spawn_inside_trigger`). Along an axis where the plat's `size` is 50 or less
  it is a unit wide in its middle ("`tmin_x = (self.mins_x + self.maxs_x) / 2;`", "`tmax_x =
  tmin_x + 1;`"). Nearer its edge the player walks on it as on a floor, for nothing sends it up. In
  a running game the trigger is the edict with `solid` 1 whose `enemy` is the plat ("`trigger.enemy
  = self;`"), where there is one: Copper's plat with a `target` takes the trigger of that name in
  place of its own (`plat_try_find_trigger`). The `mins`, `maxs` and `size` are the engine's, which
  spreads the file's a unit a side (BSP-15.4).
- **BOT-2.14** A swimmer climbs out of the water only from a place where it can come up to the
  surface. A player jumps out with the middle of its box at the surface (PHYS-8.4, QW-10.11). Under
  a bridge its head meets the bridge first, so the graph has no move out of the water there.
- **BOT-2.15** A route goes round a thing that stands in the level, such as an exploding box in
  Quake
  or a tombstone in Hexen II. Such a thing is an edict with `solid` 2 or 3 (`SOLID_BBOX` or
  `SOLID_SLIDEBOX`) that does not move and is neither a client nor a monster (its `flags` hold
  neither `FL_CLIENT` nor `FL_MONSTER`). A brush model (`solid` 4, `SOLID_BSP`) is one too when it
  can be broken (its `takedamage` is not 0), such as Hexen II's `breakable_brush`. A door
  (`door`, `door_rotating`) or a button (`func_button`) that takes damage is none, because the graph
  already has it or the player uses it.
  - A player cannot pass a place when its box there, 8 wider on each side, meets the thing.
  - A brush model is met by its own shape, not by its box. A player walks between the posts of an
    arch.
  - A thing whose top is at most 18 above the player's feet is stepped over, so it is not in the
    way.
  - A move to a place the thing takes up counts 64 times its length. A route goes through the thing
    only when every other way is longer than that. The player may then shoot it or push it. The
    length of the route itself stays as
    BOT-2.3 has it.
  - A walker on top of the thing starts its route from the nearest place that the thing does not
    take
    up. It walks off the edge to get there.
- **BOT-2.16** A player does not stand on a floor that is too steep. The engine takes a plane for
  ground only when its normal points more than 0.7 up (PHYS-7.2), which is a slope of about 45
  degrees.
  - A player that comes down on a steeper floor slides down it, along the axis it falls most
    along, until it comes to ground or into a liquid. Where a wall is in the way, it slides along
    the other axis that the floor falls along. The graph has that move down.
  - No place of the graph is on such a floor, so no route climbs it. A player has no ground there
    to walk or jump from. It jumps over a low curb whose side is that steep.
- **BOT-2.17** The graph reads a door's keys as the QuakeC of the map's game reads them. A compiled
  level in Hexen II's BSP format is Hexen II's; any other is Quake's.
  - In Quake (`doors.qc`), flag 32 makes a door toggle. Flag 8 makes it need the gold key, and flag
    16 the silver key. A door with both flags needs the gold key.
  - In Hexen II (`doors.hc`), flag 8 makes a door toggle, and flag 2 makes it open the other way.
    Flag 16 names no key. `level` is how far the door moves, in place of its size, before its `lip`
    is taken off. A door with `health` and a `thingtype` opens when it is touched as well as when
    it is shot. A named one does not open at a touch: `LinkDoors` spawns no trigger field for it
    ("`if (self.targetname) return;`", `gamecode/hc/h2/doors.hc`, uHexen2). A door with a
    `v_angle` turns, and the graph takes an open one to be out of the way.
  - A Hexen II door, `trigger_once` or `trigger_multiple` needs every puzzle piece that its
    `puzzle_piece_1` to `puzzle_piece_4` name. It opens or fires for a player that holds them all.
    Flag 128 on a door, or 32 on a trigger, turns this round: the pieces then keep it shut, so the
    graph takes it to need none.
  - A trigger with `health` needs no piece, because a shot fires it ("`multi_killed`").
  - A trigger that needs a piece fires only to a player that touches it. When something else fires
    it, Raven's games differ: one looks for the piece on what fired it, and the mission pack on no
    one. The check does not judge such a trigger.
  - A `puzzle_piece` with flag 2 floats 6 above where it is placed. Any other falls to the floor.
  - A `puzzle_piece` gives the piece its `puzzle_id` names. One that waits to be fired (flag 1) is
    taken to lie there from the start.
  - What a key or a piece opens stays open in the graph, with all that it fires.
  - `map.build_passage` builds a locked door that needs the silver key in Quake, and the piece that
    its `piece` names in Hexen II. It is an error to give no piece for a locked Hexen II door, or a
    piece for anything else.

- **BOT-2.18** A button (`func_button`, or Dissolution of Eternity's `func_elvtr_button`) is solid
  ("`self.solid = SOLID_BSP;`", `buttons.qc`). Pressing it moves it along its `angle` by its size
  that way less its `lip`, which is 4 when it has none ("`self.pos2 = self.pos1 +
  self.movedir*(fabs(self.movedir*self.size) - self.lip);`").
  - A button that goes up or down bears a player on its top. It does so where it stands before it is
    pressed, and where pressing takes it. The button must still be under the player's box 8 to each
    side along the axes, by its own shape: a button may be turned.
  - A player that comes to its top is taken up or down with it. One that comes to the button while
    something holds it pressed is at its other height at once.
  - A button comes back by itself `wait` seconds later, unless its `wait` is below 0. It does not
    come back up under a player. A player that stands on it touches it, and it goes down again
    ("`if (self.state == STATE_UP || self.state == STATE_TOP) return;`", `button_fire`).
  - No route goes over the place of a button that is away, even when the button is due back. A walker
    that set off for it then would come down on it too low to go on.
  - A button that a `killtarget` removes is out of the way from then on.
  - A button that goes aside bears no player that way, because it goes from under the player. Its top
    is a floor only where it stands both before it is pressed and after.
  - A player passes where the button leaves room in either place. So no route goes through a button
    in a wall, which goes most of the way into the wall and no farther.
- **BOT-2.19** The jumps of a map's graph (BOT-2.4) follow the game's gravity and top speed
  (BOT-4.16), as the level has them when the graph is made. They were measured at a gravity of 800
  and a top speed of 320.
  - Under a stronger gravity a jump is lower, by as much as its speed up, 270, rises less: 270
    squared over twice the gravity. A leap is also shorter, as it is in the air for 800 over the
    gravity of the time.
  - At a lower top speed a leap is shorter by that speed's share of 320.
  - Under a weaker gravity, or at a higher top speed, the jumps stay as measured. A player still
    makes each of them, since it is in the air for longer or runs faster. It could also make longer
    and higher ones, and the graph has no moves for those. Such a jump rises past walls and
    ceilings that the measured one stays under, so the room the graph looks for along a leap would
    not be the room the jump needs.
- **BOT-2.20** A move fires each trigger that the player's box passes through on the way. A trigger
  opens what it fires (BOT-2.7) from the place the move ends at. The box goes straight from each
  point of the move to the next:
  - A fall goes from where it leaves the ground to where it lands.
  - A leap goes on as it rises. It goes from where it leaves the ground to the top of its jump,
    reached halfway along the run that a jump clears on the level, or over where it comes down if
    that is nearer. From there it goes across at that height to over where it comes down, then
    down to where it lands.
  - A ride up on a lift or a door goes from where the player boards it to its top.
  - A ride on a train goes from where the player boards it through each of its corners in turn to
    the stop it gets off at.

  Each corner goes on to the one its `target` names (`train_next`, "`self.target =
  targ.target;`", `plats.qc`, `qcc/v101qc`). So from its last corner a train goes to the corner
  that one names, which may be partway along, and never comes back to the corners before it.
  Corners are known by their names, not their points: a corner that stands where another does is
  a stop of its own. A train stopped there may be at either corner. So a ride from there passes
  only the triggers that the ride from each corner passes. A ride that only one of the corners
  makes is still made, and passes no trigger. A train with more corners than the
  check follows (`MOST_STOPS`) is taken to stop at the last one it follows. A door that only a
  trigger in a lift's shaft opens is passed after a ride up through it. id's e1m1 has one beside
  its first lift.

  A move made more than one way, as a step and a leap, or from more than one state, passes only
  the triggers that every way of it passes. So when one way passes no trigger, the move passes
  none, and a route counts only on what any walker making the move sets off.
- **BOT-2.21** A door that the player's touch does not open is kept out of while the game has it
  closed. The graph opens it once anything reached in some state fires it (BOT-2.4). A walker that
  goes to it before then walks into it and is stuck. These doors open by no touch:
  - A `func_door` with a `targetname` or `health`, and no key. `LinkDoors` spawns no trigger field
    for one ("shootable, fired, or key doors just needed the owner/enemy links, / they don't spawn
    a field", `doors.qc`, `qcc/v101qc`). `door_touch` opens only a key door ("`if (!self.items)
    return;`").
  - A `func_door_secret`. Its `secret_touch` only prints its message.
  - A `func_togglewall`, a wall a `killtarget` removes, and a target a shot fires. A trigger with
    `health` is such a target. `trigger_multiple` makes it `SOLID_BBOX` after `InitTrigger` set
    its `modelindex` to 0, so the game's entity for it is found by its box, linked within 4 units
    of its brush model's bounds.

  A route makes no move into the box of such a door, with one exception. A route that has passed a
  trigger that opens the door passes it, when both of these hold:
  - The trigger is within 128 units of where the door may stand (`FIRED_NEAR`).
  - The trigger still stands and is set off by a touch now. `InitTrigger` sets its `modelindex` to
    0, so the trigger is found by its box: `solid` 1 (`SOLID_TRIGGER`), linked within 4 units of
    its brush model's bounds. `multi_trigger` does nothing while a think is due ("`if
    (self.nextthink > time) return;`", `triggers.qc`). That is the wait of a `trigger_multiple`,
    or the removal of a trigger that fires once. When other triggers of the map with no `health`
    have a box within those 4 units of its own, the box cannot tell them apart. So the trigger
    stands only while every one of them does.
  - The trigger opens the door at once. Nothing on the way from the trigger to the door has a
    `delay`, which `SUB_UseTargets` waits out before it fires ("`t.nextthink = time +
    self.delay;`", `subs.qc`, `qcc/v101qc`). No `trigger_counter` is on that way either:
    `counter_use` fires only once its `count` runs out ("`if (self.count != 0)`", `triggers.qc`,
    `qcc/v101qc`). The check still counts such a door opened. A Hexen II trigger that needs a
    puzzle piece counts as opening its door: a route cannot tell what the walker holds.

  In the graph, a place passes a trigger in two cases:
  - The player's box there touches the trigger.
  - The player walks straight across to it from there, a pace at most, and its box meets nothing
    solid anywhere on the way: the world, a wall, or a door, plat or button where the player's
    state has it. The way is tried every unit (`WALK_STEP`), so a corner it passes stops it.
    That state is the one after the move that brings the player there, with the doors that move
    opened on its way. Places stand a pace apart, so a trigger over a door or flush with it is
    touched only by a walker that comes up against the door.

  A walker comes within 4 units across of each place at which its route sets a trigger off, and
  of the place before it (`FIRED_ACROSS`, BOT-4.8). It does so even past a leap (BOT-4.17): there
  it goes back to the place on the ground. A route whose first place already opens doors sets their
  triggers off there. So a route counts a trigger touched only where a walker so near
  surely touches it:
  - A route passes the trigger at a place of the first case whose every point within 4 units
    across touches the trigger.
  - From any other place of the two cases, in any state the graph reaches the place in, a route
    passes the trigger on the moves that do. At a place of the first case, a move does so when it
    goes to a place where the route passes the trigger. At a place of the second case, a move does
    so when the player's box, 4 units off its way across, still comes within 2 units of the
    trigger (`TOUCH_GAP`). Such a move may go into the door the trigger opens: the walker comes up
    against the door, touches the trigger and waits for the door. A move along the trigger, or
    away from it, passes nothing.
  - A move that passes through the trigger passes it when every way of making it does with the
    player's box 4 units narrower across.

  A route passes no trigger that only one way sets off. `InitTrigger` sets the `movedir` of a
  trigger with `angles` ("`if (self.angles != '0 0 0')`", "`SetMovedir ();`", `subs.qc`), and
  `multi_touch` does nothing for a player that faces against it ("`if (v_forward * self.movedir
  < 0)`", "`return;`", `triggers.qc`, `qcc/v101qc`; the same in uHexen2's `triggers.hc`). A route
  cannot tell which way the walker faces.

  A door that opens at a touch fires its targets from its trigger field. Doors that touch are
  linked, and the group gets one field: the box round all of them, 60 units wider on each side
  across and 8 above and below ("`self.owner.trigger_field = spawn_field(cmins, cmaxs);`",
  `LinkDoors`). The field opens the group, and each door fires its own targets. The route counts
  the field as it does any trigger. A door that links to no other (flag 4) gets no field ("`if
  (self.spawnflags & 4)`", `LinkDoors`), so a touch never opens it. One that nothing names, shoots
  or unlocks is shut for good.

  A door past the doors the check tells apart (BOT-2.5) has no bit, and the check judges it open.
  So a route goes through it too.

  A ride counts only for the triggers that the player's box passes on its way. So a trigger just
  before a door opens it as the walker comes to it. These are not counted on:
  - A trigger farther off. The door may close again first, and a walker finds it by exploring.
  - An item. Once taken it is gone, and the door it opened may have closed again.
  - A button beside the route. A walker may pass it without pressing it.
  - A target that a shot or a sight fires.

  A route keeps a door it has opened only while it stays within 128 units of where the door may
  stand. Farther off, the door may close again before the route comes back. So a search keeps at
  each place only the doors near it. It keeps at most 64 sets of them that no other set kept there
  covers (`MOST_LABELS`). A set covers another when it has opened every door of the other, and
  more, and is reached as soon.

  A Hexen II door that turns on its hinges (`v_angle`) keeps no move out. Its origin stays where it
  is drawn when it opens, so where it stands does not show whether it is open.

  The door's box is its model where the game has it now, with the player's box round it, 4 units
  less on each side across (`FIRED_ACROSS`) and 1 unit less above and below (`THROUGH_DEPTH`). A
  walker comes only so near a place where its route fires the door's trigger. A move goes across at
  the higher of its two heights and up or down at its lower end, as a step up and a fall do. So a
  step onto the door's top, or off it, does not pass into it. A leap goes along its arc and its
  fall, and a ride along the train's corners (BOT-2.20). A move every way of which goes such a way
  of its own passes into the door when any of those ways does. A move one way of which is walked
  straight there is judged by that way. These doors keep no move out:
  - A door that is gone, or that no longer stops a player.
  - A door moving out of the way: its velocity takes it away from where it is drawn, which is
    where it stands in the way. A door that starts open (`DOOR_START_OPEN`) is fired into that
    place too.

  A door that moves back, or stands, keeps out the moves into where it is now. So does a
  `func_door_secret` between its moves, as what it does next does not show.

  The check takes every brush entity where its `origin` key moves its brush model, as the engine
  links its box at `origin + mins`. That origin is where a door is drawn. These are placed
  otherwise:
  - A train has its origin set by its first corner (`func_train_find`).
  - A plat's trigger is spawned at origin 0 from its model's own bounds ("`trigger = spawn();`",
    "`tmin = self.mins + '25 25 0';`", `plat_spawn_inside_trigger`, `plats.qc`). So it stays
    where the model's coordinates put it.
  - A `func_new_plat`'s `PLAT2` trigger is spawned the same way (`plat2_spawn_inside_trigger`,
    `newplats.qc`, the rerelease's `quakec_rogue`), so it stays there too.
  - A door's trigger field is spawned the same way ("`trigger = spawn();`", "`setsize (trigger,
    t1 - '60 60 8', t2 + '60 60 8');`", `spawn_field`, `doors.qc`, `qcc/v101qc`). So the targets
    of a door that opens at a touch fire beside where its model's coordinates put it.

  A running game's `pos1` and `pos2` of a plat (BOT-2.11) are origins. So the check measures them
  from where the `origin` key puts the plat.

  An open door keeps out only the moves into where it stands open. A route opens at most 64 such
  doors on its way (`MOST_SHUT`); the moves into any more are kept out. A door that no trigger
  standing in the level opens is kept out at once, so it counts for none of the 64. The 64 are the
  doors nearest the walker, by the middle of each door's box.
- **BOT-2.22** A dry route (AGPLAY-4.11) makes no leap that would come down in a place that hurts if
  the player fell short. Such a leap is one where the player's box, dropped at any pace along the
  leap where it fits, comes to rest in a place that hurts. It is dropped from the higher of the
  leap's two ends, at each pace within a pace across of a place that hurts below the leap. So a dry
  walk does not leap a gap over slime or lava, as a jump that falls short lands in it. The graph
  keeps one move for each pair of places, whatever is open. So a dry route keeps out of such a move
  only when both of these hold:
  - It comes down in a place that hurts in every state it is leapt in.
  - It is made on foot in no state. A move that one landing leaps and another makes on foot in
    the same state, as a walk off a ledge and a leap from it that land alike, is made on foot, and
    a route counts it at its own length.

  It is judged once the whole graph is made, so every place that hurts is known.

## BOT-3 What a bot sees

**Source:** this design.

### Behaviour

- **BOT-3.1** A bot's foes are, in deathmatch, every other client edict that is alive (`deadflag` 0,
  `health` above 0) and drawn (`modelindex` not 0). With `teamplay` not 0, none of its own team is a
  foe. Its own team is:
  - in Quake and Hexen II, the same `team` above 0, as `PF_aim` tells them (WORLD-8.8);
  - in QuakeWorld, the same `team` in their userinfo, not empty, as the scoreboard does (QW-16.8).

  In coop its foes are every edict that is a monster (`flags & FL_MONSTER`), alive and can be hurt
  (`takedamage` not 0). Its friends, in coop, are the other clients that are alive.
- **BOT-3.2** A bot sees a foe within 2048 units whose middle, its box's, is within 90 degrees
  of where the bot looks, side to side, when a line from the bot's eye to that middle meets
  nothing before the foe. Of the foes it sees, it fights the nearest, and keeps fighting the
  one it fights while it still sees it.
- **BOT-3.3** A dead bot (`deadflag` not 0) moves nothing and releases fire, jump and use. It
  presses fire in the next frame, and so on in turn. id's `PlayerDeathThink` waits for every button
  to be released and then for one to be pressed before `respawn`.

## BOT-4 Where a bot goes

**Source:** this design, after Quake III Arena's goals weighted by item.

### Behaviour

- **BOT-4.1** A bot chooses where to go:
  - when it has no route, at most every half second: it has come to the end of its route or found
    none;
  - when it has moved less than 32 units in two seconds while it has a route, and then it also
    jumps;
  - when it reaches the item it went for;
  - every four seconds.

  It weighs each goal by its need of it divided by one plus the route's length over 256. It takes
  the goal of the greatest weight above 0. With none it goes to a place of the graph chosen at
  random.
- **BOT-4.2** A bot's need of an item that lies where it can be picked up (`solid` is
  `SOLID_TRIGGER`), by its classname: a weapon of the weapon table it does not hold, the
  weapon's value; one it holds, 5. `item_health`, its missing health below 100. `item_armor1`, `item_armor2` and `item_armorInv`, 30, 50
  and 80, when its `armorvalue` is below 100, 150 and 200. An ammunition box, `item_shells`,
  `item_spikes`, `item_rockets` or `item_cells`, 20 when it holds a weapon of the table that
  uses it and has less than half of 100 of it (200 for nails), else 2. A powerup
  (`item_artifact_super_damage`, `item_artifact_invulnerability`, `item_artifact_invisibility`
  or `item_artifact_envirosuit`), 60. Anything else, nothing.
- **BOT-4.3** In coop, a bot that is more than 256 units from its nearest friend needs to go to
  that friend, 100, plus 1 for each unit past 256, so that it follows the player.
- **BOT-4.4** **Withdrawn** 2026-12-14: a bot in water waited under a place it had to swim
  up to, and jumped gaps from a standstill; replaced by BOT-4.8.
- **BOT-4.5** An item a bot comes within 48 units of across, and 48 up or down, is passed over as a
  goal for ten seconds. So one it cannot take, as a weapon it holds in coop, does not hold it there.
- **BOT-4.6** A bot is stuck short of an item it goes for when it has moved less than 32 units in
  two seconds (BOT-4.1). That item is passed over as a goal for ten seconds, as one it reached is
  (BOT-4.5). So one it cannot reach, as behind a window, does not hold it there.
- **BOT-4.7** A bot's jump (BOT-4.8) is pressed for one place of its route at a time, and only while
  `flags` has `FL_ONGROUND`, 512; it is held for that place in the air. It is let go in two cases:
  - the place it jumps for changes, to the next place or to a new route;
  - the bot lands short of the place.

  So a later stride presses it anew, and a jump that fell short is jumped again. id's `PlayerJump`
  (`client.qc`) jumps only when the button was let go since the last jump, "`if ( !(self.flags &
  FL_JUMPRELEASED) ) return; // don't pogo stick`". QuakeWorld's `JumpButton` does not jump while it
  was held the command before (QW-10.7). So a jump held from one leap into the next is no jump.
- **BOT-4.8** A bot walks its route a place at a time: it moves toward the next place of its route,
  and takes the one after once it comes to that place. It comes to a place within 24 units of it
  across, or 4 at a place where its route sets a trigger off and at the place before it (BOT-2.21),
  and no more than these up or down:
  - 48 below it, or 18 waist deep (`waterlevel` 2) or deeper;
  - 18, a step, above it, so a swimmer dives to a place under it rather than taking it from the
    surface.

  Out of water and off the ground it does not come to these places:
  - one whose move from the place before climbs more than 18, a ledge. So a jump for a ledge comes
    to its place only once it lands, and not beside the ledge's edge at its height.
  - the place of a leap, more than 40 across, while the walker's speed carries it past the floor
    there.

  The place a ledge is jumped from has a closer bound. On the ground, out of water, it is not come
  to from more than 1 below it, as from the foot of the step it is on, where the ledge may be out of
  a jump's reach. It is come to from up to 4 below it, as beside it on a slope, where the ledge is
  at most 40 up from the walker, which a jump reaches in every game (`QW_JUMP`). A walker too low
  within 24 across of that place runs at the place itself. One that stands so low once it came to it
  goes back to it. So does one on the ground more than 18 below a ledge whose move is at most 40
  across, and more than 24 across from that place. A jump that fell short may have slid it along the
  ledge, whose edge may be higher there. A leap carries a walker past where it lands. So on the
  ground past the far side of a leap, more than 40 across, the leap's place is come to wherever the
  walker is past it along the leap's line and within 24 of that line. It jumps when the next place
  is more than 18 and at most 48 above it and within 64 across, and the move to it from the place
  before, if any, climbs more than 18. Up a slope, where each move climbs less, it runs. A move more
  than 40 across may have its far side so far below that running off the edge at 200 units a second
  crosses it in the time it falls there (`sv_gravity`, 800, `sv_phys.c`). That is no gap: the walker
  runs off, with no run-up and no jump. A move to the next place from the place before that is more
  than 40 across is a leap over a gap. The walker jumps once at the place before, across along the
  move, or past it, where the graph measured the leap from. The walker goes back 64 from the place
  before along the move and runs up from there when all of these hold:
  - It is within 24 of the place before or past it, on the ground within 18 of its height, with no
    jump held.
  - It runs toward the next place slower than it must, or is more than 8 off the move's line, along
    which alone the graph knows the leap to be clear.

  It must run 200 units a second, or for a longer leap a share of 320 (`sv_maxspeed`, at which
  `LEAP`, 240, the widest gap a running jump clears, was measured). The share is what the move
  across is of 240, over how many times as long a jump (`client.qc`: "`self.velocity_z =
  self.velocity_z + 270;`") is in the air to the far side's height as to its own, up to 288. The
  walker gives up going back in three cases, and runs up from where it stands:
  - It is still on the ground for 4 strides on its way back, as against a wall behind it.
  - It has gone back for this gap once and comes to it too slow or off the line again, as where a
    wall beside the way back slid it aside.
  - It has no floor within 18 under its feet 24 behind it, as the game has the level now, on a
    bridge or a boat. It goes back no farther, and runs up once it has come on to the line within 8
    at the place before.

  Such a run-up goes on across the floor there is until it is fast enough. The walker jumps at its
  end however slow it is, once no floor is within 18 under its feet under its middle nor 16 ahead of
  it. The walker may be on the ground more than 40 past the place before, on floor the leap goes
  over within a step of the far side's height. It then runs on across that however fast it is, and
  jumps at its end the same way. In the air on its way across such a gap or up a ledge, a walker
  faster than 30 toward the place may drift. It runs square across the line against the drift when
  its speed carries it more than 8 wide of the move's line by the time it comes down to the place's
  height. While it is under the place that time is 0.675 seconds, a standing jump's. A player in the
  air gains speed only up to 30 the way it runs (PHYS-9.4). So running at the place, as fast as it
  flies there already, takes no drift off. In the air on its way across a move more than 40 across
  or up a ledge, a walker may be about to overshoot. Its speed carries it past the place by the time
  it falls to the place's height, farther than its route walks straight on from there. It then runs
  back along the
  line, unless going 160 units a second slower from a twentieth of a second on would be enough to
  end
  the overshoot. In the air running back takes 160 a second off its speed in a
  twentieth of a second (`sv_accelerate`, 10, times 320, PHYS-9.4), as long a frame as a game runs
  at. So a leap onto a short ledge comes down on it, and not over it nor short of the place. Past
  the far side of a gap and still in the air otherwise it runs on along the line, and does not turn
  back over the gap. Out of water it waits when the next place is more than 48 above it and within
  24 across, as on a lift going up. On the ground it first comes within 4 across of it. A player
  beside the lift's place may not touch the trigger that sends it up, 25 within the lift's edge
  ("`tmin = self.mins + '25 25 0';`", `plat_spawn_inside_trigger`). The place before may be the
  lowered top of a plat that comes down to whoever stands under it (BOT-2.5), so the walker stands
  on the ground more than 2 below that place. The walker then does these in order:
  - It waits 0.3 seconds, past the tenth of a second the plat does ("`self.plat2GoTime = time +
    0.1;`").
  - It goes back along its route to a place 128 across from it, or the route's first.
  - It waits there, not stuck, for as long as the plat takes to come down at its default speed, 150,
    and 0.3 seconds more.
  - It walks on, onto the plat, which rests 1.5 seconds there.

  It calls a plat once for each route. A route chosen meanwhile that rides the same plat goes on
  with the call, going back the way it came even when it starts under the plat. One chosen once the
  plat has had its time to come down calls it again. A route may ride a plat before it leads 128
  across from it, as one that starts under it. It is given the way there over the graph's moves at
  most 40 across and 18 up or down, none to a place that hurts. The walker goes back along that. A
  level loaded ends every call. Waist deep (`waterlevel` 2) or deeper it swims up toward a place
  above it and down toward one below. A place within 24 across where its route sets a trigger off,
  or the place before it, is run at itself, so the walker comes right to it and not past it to one
  side (BOT-2.21). Any other place within 24 across is faced along the move to it from the place
  before, as a swimmer faces the rim it climbs out over (`CheckWaterJump` looks ahead of the view,
  QW-10.11). Once the walker is past it along the move and above it, as on a lip over
  where a leap lands, the walker turns back to it. Farther off, unless it jumps a gap, it keeps to
  the move's line, as along a beam: it runs at the point of the move 32 units past the one beside
  it, and at most the place. Still on the ground and out of water, slower than 10 units a second for
  4 strides in a row, it runs 45 degrees aside for 4 strides, as off a corner it is caught on. It
  runs to the left and the next time to the right.
- **BOT-4.9** A plat with a `targetname` on its way back down may bear the walker at a place
  (BOT-2.7) its route has ahead. When that place is within 96 across and neither more than 18 below
  the walker nor more than 48 above, the walker stands clear of it, so it is not under the plat when
  it comes. A plat that meets a player turns back ("`plat_go_up ();`", `plats.qc`, `plat_crush`). So
  a walker that went under would hold it up for good. Nearer than 40 across to such a place it goes
  back along its route to the last place that is not, and there it waits, not stuck, until the plat
  is down; then it walks on. One on the plat rides it, and one whose route has no place clear of it
  walks on.
- **BOT-4.10** A walker goes down a lift by standing on it. This holds when its next place is more
  than 48 below it, at the bottom of a plat that is not there yet and will go there by itself (its
  `nextthink` is above 0).
  - While the plat is at its top, or goes up, the walker waits. It stands at the last place of its
    route that is clear of the plat's trigger. A player who touches the trigger holds the plat at
    its top ("`self.nextthink = self.ltime + 1;	// delay going down`", `plats.qc`,
    `plat_center_touch`).
  - The walker is not stuck while it waits there. A plat rests at its top for 3 seconds
    ("`self.nextthink = self.ltime + 3;`", `plats.qc`, `plat_hit_top`). When the plat has stayed at
    its top for 4 seconds, something else holds it, and the stuck check of BOT-4.1 applies again.
  - Once the plat goes down, the walker follows its route onto the plat.
  - When it stands on the plat, within 4 across of its next place, it turns to the place after that.
    It then leaves the plat as soon as it can. If it stayed, it would touch the trigger at the
    bottom, and the plat would carry it up again.
- **BOT-4.11** A route may cross the top of a plat. If the plat goes down with the walker, the places
  on its top hang in the air. The walker passes each of them once it is more than 18 below it, and
  goes on from where it is.
- **BOT-4.12** When a route goes through a teleporter, the walker walks on into the teleporter until
  it is sent. The route has no place inside the teleporter: it goes from a place beside it straight
  to
  the far end.
  - The graph keeps, for each move that a teleporter makes, where the player comes to the
    teleporter.
    The walker walks to that point as it walks to any place (BOT-4.8). It jumps onto a ledge and
    swims
    up or down on the way.
  - A walker nearer the far end than the teleporter was sent there. It has come to that place,
    though
    its speed carries it on past, and goes on along its route.
  - A walker that passes a teleporter on a move that the teleporter does not make walks past it.
- **BOT-4.13** A leap whose far side is a ledge needs its speed as any leap does (BOT-4.8). It is a
  move more than 40 across that climbs more than 18. A walker too slow for it, as one that has just
  climbed out of water, goes back and runs up. It does not jump at once as it does for a ledge
  nearer than that. One that came down more than 40 past the near side, at the ledge's foot, jumps
  for the ledge at once.
- **BOT-4.14** A walker that turns back for a run-up (BOT-4.8) may still run toward the gap. It then
  comes on before it stops, by its speed squared over 6400 and 4 times its speed. Running back takes
  3200 a second off it (`sv_accelerate`, 10, times 320, `sv_user.c`, `SV_Accelerate`). Friction
  takes off 4 times its speed a second (`sv_friction`, "4", `sv_phys.c`), and its speed halves on
  average. When no floor is within 18 under its feet 16 short of where it would stop, and there is
  floor 24 behind it, it would go over the edge. So it gives the run-up up, runs on, and leaps at
  the gap's near side.
- **BOT-4.15** A walker in the air on a leap may strike the side of the ledge it leaps for and slide
  along it. It then runs square across its course, toward the place, when all of these hold:
  - It goes faster than 30, and nearer to the place.
  - Its course passes the place more than 8 to one side.
  - It is not past the place along the leap's line.
  - BOT-4.8 does not turn it across the leap's line.

  In the air a player gains speed only up to 30 the way it runs (PHYS-9.4). It slides faster than
  that, so running at the place would not bring it on to the ledge.
- **BOT-4.16** A walker works its jumps, run-ups and falls out from the numbers the game moves its
  player by at that moment. BOT-4.8 and BOT-4.14 give them as they are with id's own settings. The
  numbers are these:
  - The gravity is `sv_gravity`, 800 as id declares it. The player's own `gravity` field scales it
    (PHYS-6.4).
  - The friction is `sv_friction`, 4.
  - The acceleration is `sv_accelerate`, 10.
  - The top speed is `sv_maxspeed`, 320, and 640 in Hexen II. A walker asks to run at 400 (BOT-7.1),
    so it runs at 400 in Hexen II and at 320 in the other games.

  QuakeWorld's server reads its settings once, when the level spawns (QW-7.3), and keeps a gravity
  scale and a top speed for each client (QW-11.4). There a walker uses what the server keeps, and not
  a setting changed since. These follow from the numbers:
  - The speed a leap needs (BOT-4.8) is taken times the gravity over 800. It is still at least 200,
    and at most nine tenths of the speed the walker runs at, which is the 288 of BOT-4.8 at 320.
  - Running back takes the acceleration times the speed the walker runs at off its speed in a
    second, on the ground (BOT-4.14) and in the air. In the air a walker does not go back faster than
    30 (PHYS-9.4). So it counts on no more than what leaves it going back at 30 when it judges, as
    BOT-4.8 has it, whether it may run back later.
  - A standing jump is in the air for twice 270 over the gravity, the 0.675 seconds of BOT-4.8. It is
    taken to last 10 seconds at most, and 10 where the gravity is 0 or less.
  - A walker whose top speed is below 200 runs off an edge (BOT-4.8) at that speed and not at 200.
- **BOT-4.17** A leap may carry a walker far past where the leap's place is, as under a weak gravity.
  On the ground past the leap's place, the walker has come to each next place of its route that
  holds all of these, and does not turn back for it:
  - The route walks to it from the leap's place, with no gap, ledge or drop on the way (BOT-4.8).
  - It is within 8 of the leap's line, and so is the walker.
  - The walker is level with it or past it along that line.
- **BOT-4.18** A walker in the air, out of water, is not stuck (BOT-4.1) until it lands. Under a weak
  gravity it stays about as high for seconds near the top of its jump. Its two seconds are then up
  when it lands, or a standing jump's time (BOT-4.16) later if it has not landed by then.
- **BOT-4.19** A walker comes to the last place of its route only on the ground, in water, or not
  going down. A walker that runs over a lip toward it passes it in the air. It may then land far
  below it. So the walk is done only where the walker lands within reach of that place (BOT-4.8). A
  walker rising there, as a `trigger_push` throws it up, is done there, as it does not land there.
  So is one standing still on a monster or a player: `SV_FlyMove` sets `FL_ONGROUND` only on a
  brush ("`if (trace.ent->v.solid == SOLID_BSP)`", `sv_phys.c`), and `ClipVelocity` stops its fall.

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
- **BOT-6.4** A weapon of the table says how far it strikes: from afar, or only within reach of its
  holder. id's axe strikes within reach: `W_FireAxe` traces "`traceline (source, source +
  v_forward*64, FALSE, self);`", and so do Hexen II's first weapon of each class and the Paladin's
  second (BOT-10.3): `gauntlet_fire`, `vorpal_melee`, `sickle_fire` and `fire_punchdagger` each
  trace "`source + v_forward*64`", and the Crusader's warhammer strikes with `warhammer_fire`'s
  "`v_forward*64*self.scale`". A bot whose weapon in hand strikes only within reach chases the foe
  it fights:
  - Its goal is the foe, its route the graph's to the foe's place. The route is chosen afresh every
    half second and when it starts or stops chasing or chases another.
  - With no route to the foe it chooses as BOT-4.1 says, once for that foe.
  - Once the foe is within 128 units across, twice the reach, and a step, 18, up or down, it runs
    straight at it from where it looks in place of walking its route.

  With a weapon that strikes from afar, or with no foe, it chooses its goals as BOT-4.1 says; with
  no graph it stands (BOT-7.2).

## BOT-7 How a bot moves

**Source:** this design.

### Behaviour

- **BOT-7.1** A bot moves at 400 units a second toward where it goes, as forward and side
  speeds from the angle between where it moves and where it looks, which `sv_maxspeed` then
  limits; it does not move while it waits.
- **BOT-7.2** A bot with no graph stands where it is and still fights and respawns.
- **BOT-7.3** A bot that a `centerprint` (BOT-1.9) shows a menu takes one of its choices at random,
  with its own random numbers. It sends the choice's number as its impulse, as `default.cfg`'s `bind
  1 "impulse 1"` has a person's key do. It sends it when it may next send one (BOT-6.2), before a
  weapon's or a flask's. A text is a menu when two or more of its lines start with a number from 1
  to 9 of their own. The number is plain or in the font's yellow digits. It is in brackets or before
  a space, `.`, `:`, `)` or `-`, and followed by words: Team Fortress's `Menu_Team` (`MENU.QC`)
  lists "Team One", "Team Two" and "Auto Team" so, and a player who takes none stays an observer. A
  menu shown again is chosen from again.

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
- **BOT-9.5** After the map is swapped for a new build of it in play (BRIDGE-4.14), the host
  makes the bots' graph again from the new map, and the bots route along it once it is made.
- **BOT-9.6** When `game.add_bot` is refused because every client slot is taken, its answer adds
  after the console's line how to start a game with room for bots: a coop or deathmatch game,
  from `preview.play`'s `game`, `preview.set_game` or the toolbar's Play options.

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
- **BOT-10.6** The graph is read from the map in its game's format (`World::bsp_format`):
  Hexen II's models have eight hull head nodes (H2-10.1), so a Hexen II map read as Quake's, or
  a Quake map read as Hexen II's, fails, and its bots would stand where they are (BOT-7.2). Its
  entities are the ones the world's spawn keeps (`World::inhibit`, BOT-2.4): Hexen II's by its
  own flags (H2-13.8), Quake's and QuakeWorld's by theirs.
- **BOT-10.7** A bot measures where it stands against its graph (BOT-4.1 to BOT-4.8) from its feet.
  Its feet are its `absmin` height and the 1 `SV_LinkEdict` takes off it ("`ent->v.absmin[2] -=
  1;`"). The point it measures from is 24 above them, where a Quake player's origin is and the
  graph's places are. A Hexen II player's box starts at its origin, "`setsize (self, '-16 -16 0',
  '16 16 56');`" (`PutClientInServer`), so its origin is 24 below the places it stands on; a Quake
  player's origin is where it stands.
