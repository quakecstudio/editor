# FTE server vectors

Each `.qc` file here is a program for a server. It defines `test`, which prints what builtins do. The `.txt` file
beside it is what FTEQW's own dedicated server printed while it ran `test`, so no expected result is written by hand.

- `added/` holds the programs that a program here adds with `addprogs`. The game has `added/addon.qc` as `addon.dat`.
- `room.map` is the map every program runs on. An `.ent` file beside a program has the entities that the map has for it,
  in place of its own.
- `models/` has the same small model in every format that FTEQW reads. `models/make.py` writes them all, so none of
  them is from a game.
- `builtins.qh` has the declarations, copied from the ones FTE's server writes for its builtins.

`cargo test -p qs-differential` runs every program in our server and compares it with the recording.
`cargo xtask oracles fte-server` builds FTE's server from its pinned source, runs the programs there and checks the
recordings; `--record` writes them.

The programs avoid what differs from one computer to another: the time, the last bits of `sin`, and how far apart
`strncmp` says two texts are.
