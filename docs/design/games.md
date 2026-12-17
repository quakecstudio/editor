# Games beside Quake

How the foundations run a second QuakeC game, QuakeWorld first (L-93) and Hexen II after it
(L-91), without changing what they do for Quake.

## Prior art

id's own code keeps the games apart by copying: `QW/server/` is WinQuake's server forked, with its
own `progdefs.h`, `pr_cmds.c` and `sv_phys.c`. ericw-tools' qbsp does the opposite for maps: one
pipeline over a game definition (`gamedef_t`). `docs/design/extended-qbsp.md` follows that pipeline,
with a `Game` that has Quake as its only value so far.

The model here is ericw-tools': one implementation per layer, and a game definition that says
what each game does differently. Copying id's fork would duplicate the VM, the edicts and the
simulation for differences that are tables and a few rules.

## The game definition

`qc_progs::Game` names the game: `Quake`, then `QuakeWorld`. It lives in L0, the lowest crate
that tells the games apart, and carries what the program file itself shows: the file the server
loads (QW-1.1) and the header CRC of its system definitions (PROGS-3.2, QW-1.2). A read requires
one game's CRC (`ReadOptions::of(game)`) or none (`ReadOptions::UNCHECKED`).

`qs_map_bsp`'s private `Game` is a different type of the same name: ericw-tools' `gamedef_t` for
the map compiler, which gains another game's BSP rules, if they differ, in its own crate. The
client's choice of Quake's mission packs (CLIENT-3.2) is an axis within Quake, so it is named
`qs_client::MissionPacks`, and the client takes `qc_progs::Game` beside it when it plays
QuakeWorld.

Each layer above answers for the game in its own crate, as a value chosen by `Game`, never a
branch through Quake's code:

- L0: `Game`'s limits, `max_edicts` and `max_clients` (LIMIT-6, QW-2.1).
- L1: `qc_edict::system::SystemDefs::of(game)`, each game's system globals and fields
  (EDICT-2, EDICT-3, QW-1.3, QW-1.4). The VM and the builtins name a system variable as Quake
  does and read it at the slot the loaded progs' game gives that name (`field_slot`,
  `global_slot`, QW-1.5), as id's shared C compiles against each game's own struct. The edict
  store takes its game from the layout (QW-2). The VM asks the builtins for the game's table
  size (`Builtins::limit(game)`), and the dispatch answers QuakeWorld's own numbers before the
  table both games share (QW-3). Engine strings are compared by text in both games, so
  QuakeWorld's string table needs no code (QW-4).
- L4: the server simulation and player movement (`qs-sim`), as the inventory reaches them.

A game's differences are written in `docs/spec/` from its own source first (`quakeworld.md` for
`QW/` at id's pinned commit), each a statement with a test, and only then ported. Where a game's
spec is silent it does what Quake does, so Quake's statements, tests and differentials stay as
they are.

## Order

1. The program file and its system definitions (QW-1): `Game`, the CRC, `SystemDefs`.
2. The edict array (QW-2), the builtins' table and the bodies that need only the VM (QW-3), and
   strings (QW-4), in L1.
3. The server: physics, player movement, spectators, serverinfo and userinfo with `infokey`,
   `multicast` and the frag log, in `qs-sim`, proved against id's `qwsv` (`oracles/`) frame by
   frame.
4. What the preview host's client needs to play it, from what a mod can observe.
