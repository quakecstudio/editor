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
- **BOT-2.8** **Withdrawn** 2026-12-21: it said a push is not followed where it carries a player
  that could not go there itself. e3m5's way on is up a wind tunnel, so its exit was never
  reached. Replaced by BOT-2.31, which keeps the rest, and BOT-2.32, which follows the push.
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

  Any other is, once fired, at either place. A player passes where one of them leaves room, and
  stands on it where firing it moved it (BOT-2.48).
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
  tmin_x + 1;`"). It reaches up from the plat's top where it stands down to 8 over its top where it
  stands up. With `PLAT_LOW_TRIGGER` in its `spawnflags` it reaches only 8 up ("`tmax_z = tmin_z +
  8;`"). So a player on a floor over such a plat does not send it up. e3m1's secret door shut over
  the plat in its shaft is such a floor.
  Nearer its edge the player walks on it as on a floor, for nothing sends it up. In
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
    it is shot. A door with a `v_angle` turns, and the graph takes an open one to be out of the way.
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
  - A place where a floor beside the button also holds the player's box, at a height in the same
    cell of the search (BOT-2.4), is on that floor and not on the button. So a route goes over it
    when the button is away, and a player steps off a button pressed for good into its floor.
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
- **BOT-2.19** **Withdrawn** 2026-12-22: it said that under a weaker gravity the graph has no move
  for a jump longer or higher than the measured one. So e1m8, whose gravity is 100, could not be
  finished. Replaced by BOT-2.40.
- **BOT-2.20** A ride sets off the triggers the player's box passes on the way, as a fall does. A
  ride is a move made on a lift, a plat, a door that carries the player up, or a train. The way is
  taken as the line from the player's origin at one end of the ride to the other. A train goes
  round its corners in their order, so a ride on it passes the way to each corner before the stop
  it ends at. So a trigger in a lift's shaft opens the door it fires for the moves from the lift's
  top, as e1m1's secret door by the green armour opens (L-251).
- **BOT-2.21** **Withdrawn** 2026-12-21: a route opened a shut door by rules of ours for what
  sets off each trigger, button, counter and monster, and opened none by a button. So a walk had no
  route down e1m1's lowered door, which only its button opens (L-257), and none past a door that a
  mod's QuakeC opens in a way the rules did not know. Replaced by BOT-2.23, BOT-11 and AGPLAY-4.30.
- **BOT-2.22** A dry route (AGPLAY-4.29) makes no leap that falls short into a place that hurts. A
  player that falls short of a leap falls straight down from the line between the leap's ends, at
  the higher end's height, and comes to rest on the first floor below, or in the first liquid. The
  leap falls short into a place that hurts when, at any pace between its ends, that rest is in
  slime or lava. A point of the line inside the world, as where the leap jumps a low wall, is no
  fall. So slime beside either end, as along the rim of a pool, or under the floor the leap
  crosses, does not count. The graph keeps one move for each pair of places, so the move is judged
  as the graph first found it, in the state it was found in.

- **BOT-2.23** A route keeps out of a door that no touch opens while the door is shut. Such a door is
  one of these:
  - a `func_door` in a group that no key opens and that gets no trigger field, because one of its
    doors has a `targetname` or `health` (`LinkDoors`, `doors.qc`: "shootable, fired, or key doors
    just needed the owner/enemy links, / they don't spawn a field"), and that does not start open;
  - a `func_door_secret`, whose touch opens nothing;
  - a wall that a `killtarget` removes.

  Firing a door that starts open (`DOOR_START_OPEN`) moves it to where it is drawn, which shuts
  it, so such a door is not one of these. A door past the 128 doors the graph tells apart is not
  judged, and is not one of these either.

  The graph keeps, for each such door, the moves into the box the door stands in at rest, where its
  origin key puts it. A move goes into the box when the player's box comes more than 1 unit into
  it on the way. A move that starts in the box and heads out through its nearest face, or along
  it, comes out of the box and is not one of these. So a player who stands in a door's reach is
  not held there.

  Of those moves, a route keeps out only of the ones that come into the door's solid: the
  player's box, on the way, meets the door's brush model's player hull at that origin. The box
  only finds them quickly. A door across a passage on the diagonal has a box much larger than its
  slab, taking in the floor on both sides of it. A player who stands there beside the slab is not
  shut in by it.

  The running game has the door in one of three states:
  - shut: still within 1 unit of that origin, or moving back toward it;
  - opening: moving away from that origin, or starting to from there;
  - open: still, away from that origin, or gone from the game.

  A door moves only while its `velocity` is set: `SUB_CalcMove` sets it ("`self.velocity =
  vdestdelta * (1/traveltime);`") and `SUB_CalcMoveDone` clears it ("`self.velocity = '0 0
  0';`", `subs.qc`). A route keeps out of the moves into a door only while the door is shut. A
  Hexen II door that turns keeps nothing out, as its origin stays where it is when it is open.

  A route opens nothing on its way. A walk goes first to what opens a door in its way
  (AGPLAY-4.30), and a walker waits at a door that is opening (BOT-4.20).
- **BOT-2.24** A plat carries a player up from a place (BOT-2.13) only when the player's box rises
  from the plat's bottom to its top without meeting the world or a wall. The box is tried at the
  place and at each corner 4 units off it across, where a walker may stand (BOT-4.8). A corner
  where the player's box does not fit at the bottom is skipped. A rider that the push leaves in
  solid blocks the plat (PHYS-3.5), and its `blocked`, `plat_crush`, turns it back down; e2m3's
  first lift does so in the game. So a player whose box hangs over the edge of a plat that rises
  through a hole its own size rides up and down and never reaches the top.
- **BOT-2.25** A player on a plat at its top walks off it onto a floor up to a step higher whose
  edge reaches over the plat's top, as from a floor. A plat stays at its top while a player stands in
  its trigger (`plat_center_touch`), so a player carried up into a room whose only floor beside the
  plat is that step would otherwise have no way off. e2m2's lift up to its health is one.
- **BOT-2.26** A graph made in a running game takes each door that stays open, and that the game has
  where firing moves it, as open from every start. The game tells the graph where the entity of each
  brush model is. Such a door does not shut again: `doors.qc` documents its `wait` as "`wait before
  returning (3 default, -1 = never return)`". So a player who stands where the door was drawn, after
  the door has moved away, has the moves of that place. e1m4's walls that sink into the floor, fired
  by a trigger the player passed, are such doors. A door part way there, shut, or that comes back
  keeps the place it is drawn at.
- **BOT-2.27** A route keeps out of a key door while the door is shut and the walker lacks its key,
  as it keeps out of a door no touch opens (BOT-2.23). The running game tells which: `door_touch`
  opens a key door only to a player that holds the key. Quake's refuses a player where "`(self.items
  & other.items) != self.items`". Hexen II's refuses a player that lacks any puzzle piece the door
  names (`check_puzzle_pieces`, `client_has_piece`). A walker that holds the key walks into the
  door, and its touch opens it. e2m1's and e4m1's gold key doors are such doors.
- **BOT-2.28** A plat carries up a player who stands or swims over it in its shaft, below where it
  stops at its top, as it carries one on it at its bottom (BOT-2.13). A train carries a player who
  stands or swims over it in the same way, on its way up to its next stop, to that stop and on
  round its corners. A plat or a train moves through the world: `SV_PushMove` moves its origin with
  no trace (PHYS-3.2). As it rises, it pushes up a player whose box it comes into (PHYS-3.3). A
  `func_plat` with no `height` goes down by its own height less 8: "`self.pos2_z = self.origin_z -
  self.size_z + 8;`" (`plats.qc`). So its top at the bottom may lie under the floor of its shaft.
  e2m5's plat rises so from under the water at the foot of its shaft. e4m1's train waits under the
  floor of a flooded pit, and rises through it to the level above.
- **BOT-2.29** A player touches a trigger from a place when its box touches the trigger there, or
  on a walk of less than a pace straight toward the trigger that nothing stops. `SV_TouchLinks`
  fires a trigger whose box the player's box comes into (`world.c`). Places are a pace apart, so a
  player stands anywhere between them, up to where a wall or a door stops its box. e1m3's exit door
  opens from a trigger 6 thick, laid against the door, that no place's box reaches.
- **BOT-2.30** A running jump onto ground below where it began clears more than `LEAP`. Its box
  flies 208 times (1 + sqrt (1 - rise / `JUMP`)) / 2, as onto higher ground (BOT-2.4), with the
  rise below 0. That is the time the jump takes to come down to the landing, at the speed of the
  run. It is measured in `qs-sim` for falls of 40 to 200. A leap may land as far below as the
  bottom of the map.
- **BOT-2.31** No move goes against a `trigger_push` that is always on. Such a push has:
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
  teleporter goes only as far as the teleporter.
- **BOT-2.32** A push that is always on (BOT-2.31) carries a player whose box touches it, and one
  who jumps into it from below. The flight is followed a frame at a time, 72 frames to the second,
  for at most 10 seconds. Each frame does these, in order:
  - A push the player's box touches sets the player's velocity: "`other.velocity = self.speed *
    self.movedir * 10;`" (`triggers.qc`, `trigger_push_touch`).
  - The player steers along one axis, or not at all, and each is followed. Its speed along that
    way grows to 30 at most: "`if (wishspd > 30) wishspd = 30;`" (`sv_user.c`,
    `SV_AirAccelerate`).
  - Gravity, 800, slows its rise (`SV_AddGravity`).
  - The player moves, and stops along an axis where it meets something.

  The flight lands where the player, out of every push, comes down onto the ground or into a
  liquid. A flight into lava lands nowhere. A teleporter on the way sends the player on. e3m5's way
  on is a wind tunnel, which lifts a player up a shaft 1000 high.
- **BOT-2.33** A fired `func_door` that comes back by itself bears a player where firing moved it.
  Such a door waits there for its `wait` before it goes back ("`self.think = door_go_down;`",
  "`self.nextthink = self.ltime + self.wait;`", `doors.qc`, `door_hit_top`). A player that falls or
  walks onto its top there stands on it. The check does not time the wait, as it does not for a
  door a player passes where either place leaves room (BOT-2.10). e3m3's silver key is past a
  bridge that rises out of a pit for 10 seconds when a button fires it.
- **BOT-2.34** A running jump across a gap is taken at its peak, as high as it may be anywhere.
  Past half of a level leap's length, `LEAP` less the box's width, the jump comes down on an arc,
  `4 * h * s * (1 - s)` above where it began. Here `h` is how high a jump gets onto a ledge, and
  `s` is how far it has flown over that length. Where something there meets the peak and not the
  arc, as a lintel, the flight follows the arc from there on. A running player may jump up to half
  that length before the edge, across level ground out of liquids. In `qs-sim`, a gap 148 wide
  with a lintel 91 up, 24 short of the far side, is crossed by a jump 48 or 64 before the edge,
  and not by one at the edge. e4m2's way on is such a jump through a window from the platform its
  teleporter leads to.
- **BOT-2.35** A falling or jumping player lands on a `func_train` at any stop it makes, not only at
  the first, where the map draws it. The player stands there when the middle of its box is over the
  train's top, though the box overhangs the edge. From there the player moves as from any floor, and
  a running jump leaps off the train's edge. e4m4's way on is a jump onto a moving bridge where it
  stops away from its start.
- **BOT-2.36** A `func_door` that moves up or down carries up a player who swims over it, as it
  carries one who stands on it (BOT-2.28). Once fired, such a door goes to where firing moves it,
  waits its `wait`, and comes back: "`self.think = door_go_down;`" (`door_hit_top`), then
  "`SUB_CalcMove (self.pos1, self.speed, door_hit_bottom);`" (`door_go_down`, `doors.qc`). As it
  rises, it pushes up a player whose box it comes into (PHYS-3.3). So a door that sinks under water
  when fired lifts a swimmer over it out of the water when it comes back. e3m4's way on is such a
  pillar, which a trigger under the water sinks, up to the floor by a lift's button.
- **BOT-2.37** A `func_door` that slides sideways and comes back by itself is crossed at a run
  once fired, while it still bears the player. It moves at its `speed`, 100 with none ("`if
  (!self.speed) self.speed = 100;`", `func_door`, `doors.qc`). `SV_PushMove` carries a player
  standing on it (PHYS-3.3) until a wall stops the player, since the push is traced (PHYS-3.6).
  The door then slides on from under the player, and bears the player until its back edge passes
  the far side of the player's box. A trigger over the door fires it only where the player's box
  touches the trigger, and both boxes are widened by 1 for that (WORLD-6.2). Short of the trigger
  the door is a floor, so the run starts at the trigger's edge. e4m3's way back from the silver
  key is such a bridge over lava. It slides its width and 8 more into a wall at speed 75 when its
  trigger is touched, and a run alone back from the key falls short of the far side. From the
  trigger's edge the player runs across the door's top in a straight line, at `sv_maxspeed`. The
  run ends in one of two ways:
  - on ground beyond the door at about its height;
  - in a running jump (BOT-2.34) from the last place the door still bears the player.
- **BOT-2.38** A running jump (BOT-2.34) leaves a lift's top as it leaves a floor, in each of the
  eight ways a pace goes, across a corner too, toward a pace off the lift. A plat at its top stays
  there while a player stands on it: "`self.nextthink = self.ltime + 1;	// delay going down`"
  (`plat_center_touch`, `plats.qc`). So its top bears the player as a floor does. e4m8's way to
  the silver key is such a jump, from a plat's top across its shaft to a ledge the plat does not
  reach.
- **BOT-2.39** A move reaches the exit when the player's box passes through a
  `trigger_changelevel` on the way, as it sets off any trigger it passes (BOT-2.20). The place it
  ends at counts as the exit. So an exit that is a thin plate in a pit is reached by falling
  through it to the pit's bottom. e1m6's exit is such a plate, under a hole whose cover is a
  `func_wall` only deathmatch spawns.
- **BOT-2.40** The jumps of a map's graph (BOT-2.4) follow the game's gravity and top speed
  (BOT-4.16), as the level has them when the graph is made. They were measured at a gravity of 800
  and a top speed of 320. e1m8's QuakeC sets a gravity of 100: "`if (self.model ==
  "maps/e1m8.bsp")`", then "`cvar_set ("sv_gravity", "100");`" (`worldspawn`,
  `qw-qc/world.qc`).
  - Under a stronger gravity a jump is lower, by as much as its speed up, 270, rises less: 270
    squared over twice the gravity. A leap is also shorter, as it is in the air for 800 over the
    gravity of the time.
  - At a lower top speed a leap is shorter by that speed's share of 320.
  - Under a weaker gravity the measured jumps stay, since a player still makes each of them. A
    running jump is also followed through the air, frame by frame as `SV_Physics_Client` moves the
    player, to where it lands. It is taken at the top speed with the jump's speed up, in each way
    a leap is tried from a place, and the player holds that way in the air.
- **BOT-2.41** A player shoots a box it sees: a shootable trigger, a button with `health` or a
  monster. A line from the player's eye toward the middle of the box must meet nothing of the
  world before it meets the box. A trigger with `health` is solid to a shot: "`self.takedamage =
  DAMAGE_YES;`" then "`self.solid = SOLID_BBOX;`" (`trigger_multiple`, `triggers.qc`). So a shot's
  trace stops on its box before anything inside it. e4m6's altar is such a trigger, closed round a
  solid altar whose middle is inside the world. Shooting it opens the wall in front of the silver
  key.
- **BOT-2.42** A `func_door` that starts open (`DOOR_START_OPEN`, 1) and that a player's touch
  moves stands where it is drawn for a player beside it or on it. It spawns moved: "`setorigin
  (self, self.pos2);`" (`func_door`, `doors.qc`). Its trigger field is its drawn box grown by 60
  across and 8 up and down: "`setsize (trigger, t1 - '60 60 8', t2 + '60 60 8');`"
  (`spawn_field`). A player in the field moves the door back to where it is drawn. The door waits
  there while the player stays in the field, since each touch at its top restarts the wait: "`//
  reset top wait time`", then "`self.nextthink = self.ltime + self.wait;`" (`door_go_up`). e2m5's
  wall ledges are such doors. Each slides out as the player comes to it, up to the platforms
  above.
- **BOT-2.43** On a map with Shub-Niggurath (`monster_oldone`), a `trigger_teleport` whose target
  is a `misc_teleporttrain` counts as the exit. The train circles through Shub-Niggurath, and a
  player sent to it telefrags it. That is the only way it dies: "`self.health = 40000;		// kill
  by telefrag`". Its death ends the game: "`self.th_die = finale_1;`" (`monster_oldone`,
  `oldone.qc`, id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73,
  `qcc/v101qc/`). So Shub-Niggurath is not taken to die when a player sees it, as another monster
  with a `target` is. The check does not follow the train: it takes the train to be running when
  the player comes to the teleporter. `end`, the last map, ends at such a teleporter in single
  player.
- **BOT-2.44** A pace onto ground higher than where it starts, where the player does not stand
  (BOT-2.4), goes on along its way until a wall a pace further on stops the player's box. The
  engine moves a box up to what it meets: "`{	// actually covered some distance`", then
  "`VectorCopy (trace.endpos, ent->v.origin);`" (`SV_FlyMove`, `sv_phys.c`). The pace ends
  against the wall when the player stands there, at the height it landed. So a ledge narrower
  than a pace, against a wall, is stood on. A place off the lattice of paces is moved back onto
  it when the player stands at the same height at the nearest point of the lattice its box fits
  at. So a pace off such a ledge comes back onto the lattice, and the places on it are not
  searched twice. e2m6's left tower is climbed by such ledges.
- **BOT-2.45** A `func_train` that comes to a `path_corner` whose `wait` is below 0 stays there for
  good. It keeps the corner's `wait` as it comes to it (`train_next`), then sets its next think
  that far after its own time: "`self.nextthink = self.ltime + self.wait;`" (`train_wait`,
  `plats.qc`). That time is already past. The engine runs a pusher's think only "`if (thinktime >
  oldltime && thinktime <= ent->v.ltime)`" (`SV_Physics_Pusher`, `sv_phys.c`), so the train never
  moves again. Once something fires it, or at once when nothing need, the train stands solid at
  that corner, and its stops end there. From that corner it carries no player on to another, and
  it does not rise from there under a player over it (BOT-2.28). A corner's `wait` counts only
  when the train comes to it: not at the corner it spawns at. A train that goes on round its
  corners is still taken to be out of the way. e1m4's train parks for good at the floor of a pit, a
  jump below its deck.
- **BOT-2.46** A `func_door` that moves down when fired carries a player on it back up only when it
  rises again. It rises again in either of these cases:
  - It comes back by itself, as BOT-2.36 says.
  - It is a toggle door that a touch fires. The player standing on it at its bottom touches it, and
    that fires it again: "`if (self.spawnflags & DOOR_TOGGLE)`" then "`door_go_down ();`" when its
    state is up or at its top (`door_fire`, `doors.qc`).

  A door whose `wait` is below 0 never thinks again, as a train at such a corner does (BOT-2.45). A
  toggle door does not come back by itself: "`return; // don't come down automatically`"
  (`door_hit_top`). A toggle door that something else fires is taken to stay down, since what fires
  it may be out of reach from its bottom. e4m3's floor that sinks when a button above it is pressed
  is such a door. A player who rides it down leaves on the plat in the pit. A door that starts open spawns
  where firing moves it: "`setorigin (self, self.pos2);`" (`func_door`, under `DOOR_START_OPEN`).
  So firing such a door that is drawn above where it spawns moves it up, and it carries a player
  on it up as any door that rises does.
- **BOT-2.47** A `trigger_counter` that something fires fires its own targets once as many of the
  entities whose `target` names it have fired it as its `count` ("`self.count = self.count - 1;`",
  `counter_use`, `triggers.qc`), which is 2 when it has none ("`if (!self.count) self.count = 2;`",
  `trigger_counter`). Each of those entities counts once. A counter is taken to fire at its first
  firing when either of these holds:
  - Fewer entities fire it than it counts, so one of them has to fire it more than once.
  - There are more entities in the map to tell apart than the check has room for.

  e1m4's exit is behind such a door, which two triggers open.
- **BOT-2.48** A `func_door` with `DOOR_TOGGLE` that something fires is moved back only by its next
  firing (BOT-2.10). So it bears a player where its firing moved it, as a door that comes back by
  itself does (BOT-2.33), whatever else could fire it again. A route in a running game goes over it
  only while the game has it there (BOT-2.7). A ledge up to a step over such a door is stepped on
  to from it, and a player at that ledge's edge does not slip off it, for the door is under the
  player.

  A door that firing raises carries up only a player who fires it from on it, by a touch or in
  another way. By the time any other player comes to it, it is up, or on its way back down. e2m6's
  bridge over the slime is of such doors: triggers raise its parts out of the slime, and the player
  walks over them.
- **BOT-2.49** A player swims only where the point 1 above its feet and the middle of its box are both
  in a liquid. id's `SV_CheckWater` looks above the feet first and, with no liquid there, leaves
  `waterlevel` at 0 (PHYS-8.4). So a sheet of water thinner than from a player's feet to its middle,
  27 units, with air under it, bears no one: the player falls through it. e4m2 has one 16 thick
  over a shaft 370 deep.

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

- **BOT-4.1** **Withdrawn** 2026-12-23: it had a bot route along a graph of the whole map; replaced by
  BOT-4.25.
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
- **BOT-4.5** **Withdrawn** 2026-12-23: it passed an item over by how near the bot came to it; replaced
  by BOT-4.26.
- **BOT-4.6** **Withdrawn** 2026-12-23: it passed an item over by how little the bot had moved; replaced
  by BOT-4.26.
- **BOT-4.7** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.8** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.9** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.10** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.11** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.12** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.13** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.14** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.15** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.16** **Withdrawn** 2026-12-24: it told how a walker along the graph works out its leaps,
  too; replaced by BOT-4.29.
- **BOT-4.17** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.18** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.19** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.20** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.21** **Withdrawn** 2026-12-23: it kept a bot's routes out of shut doors; replaced by BOT-4.25,
  as a bot tries each move in the game as it is now (NAV-3.6).
- **BOT-4.22** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.23** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.24** **Withdrawn** 2026-12-24: how a walker follows the bots' graph; replaced by NAV-3 and NAV-4.
- **BOT-4.25** A bot knows of a level only what it has seen there ([NAV-6](navigation.md)), and goes about
  in it as NAV-4 has it. It chooses where to go again when any of these holds:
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
  - the bot has gone for it for longer than ten seconds and one more for each 160 units of the way, all
    the times together that it did since it last passed it over.

  Each further time doubles how long it is passed over, up to six times. So what a bot cannot get does
  not hold it there: a weapon it holds in coop, an item behind a window, or id's zombie, which no axe
  kills ("`self.health = 60;`", `zombie_pain` in `zombie.qc`). An item taken and a foe killed count anew.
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
  - Its goal is the foe, before all others, when it knows a way to where the foe is.
  - With no way to the foe it chooses as BOT-4.25 says.
  - Once the foe is within 128 units across, twice the reach, and a step, 18, up or down, it runs
    straight at it from where it looks in place of walking its route.

  With a weapon that strikes from afar, or with no foe, it chooses its goals as BOT-4.25 says; with
  no level to go about in it stands (BOT-7.2).

## BOT-7 How a bot moves

**Source:** this design.

### Behaviour

- **BOT-7.1** A bot moves at 400 units a second toward where it goes, as forward and side
  speeds from the angle between where it moves and where it looks, which `sv_maxspeed` then
  limits; it does not move while it waits.
- **BOT-7.2** A bot in a level whose areas were not found (NAV-1) stands where it is and still fights and respawns.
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
- **BOT-9.5** **Withdrawn** 2026-12-23: it had the host make the bots' graph again; replaced by
  BOT-9.7.
- **BOT-9.6** When `game.add_bot` is refused because every client slot is taken, its answer adds
  after the console's line how to start a game with room for bots: a coop or deathmatch game,
  from `preview.play`'s `game`, `preview.set_game` or the toolbar's Play options.
- **BOT-9.7** The host gives the bots of a game with room for them the level's areas (NAV-1) as the level
  loads, and those of the new map after it is swapped in play (BRIDGE-4.14). They know nothing of it yet.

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

- **BOT-11.1** The running game measures what touching each button and trigger moves. It does so
  for every edict that meets all of these:
  - its `solid` is `SOLID_TRIGGER` 1, set off by coming into it, or `SOLID_BSP` 4, set off by
    running into it;
  - it has a `touch`.

  Where a player sets it off is its box in the world, `absmin` to `absmax`, as the engine touches
  it (`SV_TouchLinks`). Its `model` names no brush model to go by: id's `InitTrigger` clears a
  trigger's `model` once the trigger is linked.

  For each, a copy of the world fires its `touch` with the player as `other` (FIRE-1.4), and the
  copy's frames run until the firing is quiet (FIRE-3). The measure is taken with the player in
  the game, as most touches do nothing for any other `other` ("`if (other.classname !=
  "player")`", `buttons.qc`, `triggers.qc`).
- **BOT-11.2** The firing moves a brush model when an entity of that model that the firing reached
  (FIRE-2.2) is removed, or has its `origin` written more than 1 unit from where it was before the
  firing (FIRE-2.7). The edict touched is not counted, as a button moves itself in.
- **BOT-11.3** A route past the movers goes through the doors the game has shut (BOT-2.23) and
  over the places whose door or train is away (BOT-2.7). The movers in its way are the brush models
  of those doors and bearers, each once, in the order the route comes to them.
- **BOT-11.4** The graph of a running game takes each measured button and trigger to open the doors
  it moves, for a player who reaches it: inside a trigger, or within a pace of a button. So the
  graph has the places past a door that only the level's QuakeC opens.

