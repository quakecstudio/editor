# Games beside Quake

How the foundations run a second QuakeC game, QuakeWorld first (L-93) and Hexen II after it
(L-91), without changing what they do for Quake.

## Prior art

id's own code keeps the games apart by copying: `QW/server/` is WinQuake's server forked, with
its own `progdefs.h`, `pr_cmds.c` and `sv_phys.c`. ericw-tools' qbsp
does the opposite for maps: one pipeline over a game definition (`gamedef_t`), which
`docs/design/extended-qbsp.md` follows with a `Game` that has Quake as its only value so far.

The model here is ericw-tools': one implementation per layer, and a game definition that says
what each game does differently. Copying id's fork would duplicate the VM, the edicts and the
simulation for differences that are tables and a few rules.

## The game definition

`qc_progs::Game` names the game: `Quake`, then `QuakeWorld`. It lives in L0, the lowest crate
that tells the games apart, and carries what the program file itself shows: the file the server
loads (QW-1.1) and the header CRC of its system definitions (PROGS-3.2, QW-1.2). A read requires
one game's CRC (`ReadOptions::of(game)`) or none (`ReadOptions::UNCHECKED`).

Two other types share the name and are not this one. `qs_map_bsp`'s private `Game` is
ericw-tools' `gamedef_t` for the map compiler; it gains QuakeWorld's or Hexen II's BSP rules, if
they differ, in its own crate. `qs_client::Game` chooses Quake's mission packs (CLIENT-3.2), an
axis within Quake; when the client plays QuakeWorld (step 4 below) it takes `qc_progs::Game`
beside it, and the mission-pack type is renamed then, in the change that first needs both.

Each layer above answers for the game in its own crate, as a value chosen by `Game`, never a
branch through Quake's code:

- L1: `qc_edict::system::SystemDefs::of(game)`, each game's system globals and fields
  (EDICT-2, EDICT-3, QW-1.3, QW-1.4). The builtins' table and what each builtin does follow as
  their QW sections are written.
- L4: the server simulation and player movement (`qs-sim`), as the inventory reaches them.

A game's differences are written in `docs/spec/` from its own source first (`quakeworld.md` for
`QW/` at id's pinned commit), each a statement with a test, and only then ported. Where a game's
spec is silent it does what Quake does, so Quake's statements, tests and differentials stay as
they are.

## Order

1. The program file and its system definitions (QW-1): `Game`, the CRC, `SystemDefs`.
2. Strings, edicts and the builtins' table and bodies, in L1.
3. The server: physics, player movement, spectators, serverinfo and userinfo, in `qs-sim`, proved
   against id's `qwsv` (`oracles/`) frame by frame.
4. What the preview host's client needs to play it, from what a mod can observe.
