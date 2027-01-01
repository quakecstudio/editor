# FTE server vectors

Each `.qc` file here is a program for a server. It defines `test`, which prints what builtins do. The
`.txt` file beside it is what FTEQW's own dedicated server printed while it ran `test`. Nobody writes
those lines by hand.

| File | What it is |
| --- | --- |
| [`room.map`](room.map) | The map every program runs on |
| [`text.qc`](text.qc) | Texts: their characters, encodings, colours, comparisons and info strings |
| [`numbers.qc`](numbers.qc) | Numbers, vectors and angles, and entities that turn |
| [`words.qc`](words.qc) | Texts cut into words, and `sprintf` |
| [`server.qc`](server.qc) | The builtins that FTE has by id's numbers: numbers, vectors, contents, traces, entities and settings |

`cargo test -p qs-differential` runs every program in our server and compares it with the recording.
`cargo xtask oracles fte-server` builds FTE's server from its pinned source, runs the programs there
and checks the recordings. With `--record` it writes them.

## Writing a program

- The system definitions come before it, and the entry points after it. `fte_server.rs` of
  `crates/qs-differential` has both.
- It names a builtin that FTEQCC works out itself `call_` and the name, such as `call_min`. Otherwise a
  call with constants never reaches the server (FTEF-32.32).
- It prints with `dprint`. Both servers run with `developer` 1.
- It avoids what differs from one computer to another, such as the time and the last bits of `sin`.
