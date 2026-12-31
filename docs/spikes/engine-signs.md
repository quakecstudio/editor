# What in a mod's files tells which engine it was made for

Spike for P8-06 (#1550, ENG-2). `game.play_installed` starts a mod that a person has as a folder of
files. No project says which engine the mod is for, so this spike looked for the answer in the
files. P8-07 (#1551) uses the rule below, which ENGT-6 of
[`engine-targets.md`](../spec/engine-targets.md) states.

## The rule

A server program is FTEQW's when any one of these holds. Any other program is for the engine of the
game that its header CRC names.

- Its format is one of FTE's: version 7 with 16-bit or with 32-bit statements.
- Its header CRC is Quake's or QuakeWorld's, and it has an opcode past 65, id's last.
- Its header CRC is Hexen II's or no game's, and it has an opcode past 104, Hexen II's last.

The third case is needed because FTE and Hexen II use the numbers 66 to 104 for the same opcodes.
HexenWorld's programs have those opcodes and a header CRC that is no game's. A rule that looked at
opcodes alone would take HexenWorld for FTE's.

## Which signs can be trusted

| Sign | Trusted | Why |
| --- | --- | --- |
| The format | yes | id's engine, QuakeSpasm, Ironwail and vkQuake stop at a version 7 program with `wrong version number` |
| The opcodes | yes, with the header CRC | id's engine stops at an opcode past its last with `Bad opcode` |
| Builtins declared | no | Arcane Dimensions declares 337 and runs on id's opcodes alone. A declaration costs nothing until it is called |
| Builtins called | no | Mods ask `checkextension` first, so that they can call a builtin only where it is. Arcane Dimensions, Copper, Swab and crmod7 all call builtins that id's engine lacks |
| `csprogs.dat` | no | Ironwail, vkQuake, DarkPlaces and FTEQW all load one. Alkaline, Copper and Swab ship one |
| `menu.dat` | no | DarkPlaces and FTEQW both load one. Xonotic, made for DarkPlaces, has one |
| An FTE manifest, a `.fmf` file | not known | No codebase of the corpus has one |

The issue took FTE's opcodes and format to be FTE's alone. That is not quite so: DarkPlaces also
loads version 7 programs and executes many of FTE's opcodes (`prvm_edict.c`, `prvm_execprogram.h`).
The rule still says FTEQW, because it is the only engine that our preview host plays them as.

## What the rule gets wrong

"Wrong" here means that the engine found is not the one the mod's author made it for. Each of these
gets the engine that it had before this work, but crmod7, whose program id's engine cannot load.

| Program | Made for | Engine found |
| --- | --- | --- |
| crmod7 `progs` | FTE, QuakeSpasm-Spiked and DarkPlaces: its `progs.src` says "Targetting engines using QSG extensions (FTE/QSS/DP)" | FTEQW, one of the three |
| crmod7 `csprogs` | the same | Vanilla, which loads no client program. It does not matter, as the server's program decides |
| Arcane Dimensions | several engines: its `world.qc` asks for the extensions of DarkPlaces, FTE and QuakeSpasm-Spiked | Vanilla |
| Copper and Swab, `progs` and `csprogs` | several engines: `world.qc` asks for `QUAKE_EX` and `EXT_CSQC`, and has a case for Ironwail | Vanilla |
| Alkaline `csprogs` | engines with client QuakeC, which id's has not | Vanilla. The program that decides is its server's, which has no row of signs |
| Xonotic, all three programs | DarkPlaces | Vanilla |
| The rerelease and its five add-ons | KEX | Vanilla |
| HexenWorld and Siege | HexenWorld's own server, which the host does not have | Vanilla. The host refuses their header CRC on every engine |

No sign in the files separates these from a mod for id's engine. So the launch says which engine
it chose, and a person can choose another in the dialog, or with `engine` in `game.play_installed`.
The dialog lists only the engines that the preview host has rules for (ENGT-6.8). For now it plays a
DarkPlaces or KEX mod as id's engine does, whichever way it is started.

## The table

`cargo xtask engine-signs <codebase>...` made it on 2026-12-31. The command compiles each module of a
codebase with our compiler, as `cargo xtask codegen-corpus` does, and reads the program. The
codebases are those that `cargo xtask corpus fetch` gets, each at its pinned commit. FreeCS and
Rad-Therapy were compiled in one tree, FreeCS's `cstrike` and Rad-Therapy's `valve`, because they
read files from each other. A `.dat` file may be given in place of a codebase.

The columns are:

- **Kind**: `Ssqc` runs on the server, `Csqc` on the client, and `Menuqc` draws the menu.
- **Header CRC**: the game whose system definitions the header names.
- **Format**: `V6` is id's. `Fte16` and `Fte32` are FTE's version 7.
- **Opcodes its game's engine lacks**: how many opcodes, with the first by name. A program with no
  game's CRC is held to id's 66 opcodes.
- **Builtins declared**: every function with a builtin number.
- **Builtins called**: those that a call statement names directly, then how many of them each engine
  that plays the game has no builtin for. A call through a variable or a field is not counted.
- **`csprogs.dat`**, **`menu.dat`** and **FTE manifest**: whether the codebase has a module that
  makes the file, or a `.fmf` file in its folder.
- **Engine found**: what the rule gives for a game folder with this program.

| Program | Kind | Header CRC | Format | Opcodes its game's engine lacks | Builtins declared | Builtins called, and how many each engine lacks | `csprogs.dat` | `menu.dat` | FTE manifest | Engine found |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| alkaline csprogs | Csqc | Quake | V6 | none | 256 | 19: Vanilla loads none, QuakeSpasm loads none, Ironwail 1, vkQuake 0, FTEQW 0, DarkPlaces 1, KEX loads none | yes | no | no | Vanilla |
| arcane-dimensions progs | Ssqc | Quake | V6 | none | 337 | 114: Vanilla 54, QuakeSpasm 54, Ironwail 40, vkQuake 26, FTEQW 15, DarkPlaces 16, KEX 60 | no | no | no | Vanilla |
| copper progs | Ssqc | Quake | V6 | none | 72 | 62: Vanilla 2, QuakeSpasm 2, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 5 | yes | no | no | Vanilla |
| copper csprogs | Csqc | Quake | V6 | none | 282 | 33: Vanilla loads none, QuakeSpasm loads none, Ironwail 2, vkQuake 0, FTEQW 0, DarkPlaces 1, KEX loads none | yes | no | no | Vanilla |
| crmod7 progs | Ssqc | Quake | Fte32 | none | 353 | 123: Vanilla 58, QuakeSpasm 56, Ironwail 34, vkQuake 0, FTEQW 0, DarkPlaces 8, KEX 77 | yes | no | no | FTEQW |
| crmod7 csprogs | Csqc | Quake | V6 | none | 290 | 19: Vanilla loads none, QuakeSpasm loads none, Ironwail 4, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX loads none | yes | no | no | Vanilla |
| hexen2 progs | Ssqc | Hexen2 | V6 | none | 97 | 83: FTEQW 0, Hexen II 0 | no | no | no | Hexen II |
| hexen2-portals progs | Ssqc | Hexen2 | V6 | none | 105 | 92: FTEQW 0, Hexen II 0 | no | no | no | Hexen II |
| hexenworld progs | Ssqc | no game's | V6 | 19, such as `ADDSTOREP_F` | 119 | 100: Vanilla 45, QuakeSpasm 41, Ironwail 30, vkQuake 17, FTEQW 12, DarkPlaces 21, KEX 48 | no | no | no | Vanilla |
| hexenworld-siege progs | Ssqc | no game's | V6 | 20, such as `ADDSTOREP_F` | 119 | 97: Vanilla 42, QuakeSpasm 39, Ironwail 28, vkQuake 16, FTEQW 13, DarkPlaces 20, KEX 45 | no | no | no | Vanilla |
| id-1.01 progs | Ssqc | Quake | V6 | none | 65 | 55: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 3 | no | no | no | Vanilla |
| librequake progs | Ssqc | Quake | V6 | none | 67 | 57: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 4 | no | no | no | Vanilla |
| progs-dump progs | Ssqc | Quake | V6 | none | 71 | 58: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 4 | no | no | no | Vanilla |
| qc-conduit progs | Ssqc | Quake | V6 | none | 84 | 60: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 6 | no | no | no | Vanilla |
| quakeworld progs | Ssqc | QuakeWorld | V6 | none | 68 | 50: FTEQW 0, QuakeWorld 0 | no | no | no | QuakeWorld |
| re-mobilize progs | Ssqc | Quake | V6 | none | 71 | 58: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 4 | no | no | no | Vanilla |
| rerelease progs | Ssqc | Quake | V6 | none | 63 | 59: Vanilla 7, QuakeSpasm 1, Ironwail 1, vkQuake 0, FTEQW 6, DarkPlaces 6, KEX 0 | no | no | no | Vanilla |
| rerelease-ctf progs | Ssqc | Quake | V6 | none | 64 | 55: Vanilla 9, QuakeSpasm 5, Ironwail 4, vkQuake 4, FTEQW 7, DarkPlaces 7, KEX 4 | no | no | no | Vanilla |
| rerelease-hipnotic progs | Ssqc | Quake | V6 | none | 63 | 60: Vanilla 6, QuakeSpasm 1, Ironwail 1, vkQuake 0, FTEQW 5, DarkPlaces 5, KEX 0 | no | no | no | Vanilla |
| rerelease-mg1 progs | Ssqc | Quake | V6 | none | 63 | 59: Vanilla 5, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 5, DarkPlaces 5, KEX 0 | no | no | no | Vanilla |
| rerelease-mg3 progs | Ssqc | Quake | V6 | none | 63 | 60: Vanilla 6, QuakeSpasm 1, Ironwail 1, vkQuake 1, FTEQW 6, DarkPlaces 6, KEX 0 | no | no | no | Vanilla |
| rerelease-rogue progs | Ssqc | Quake | V6 | none | 63 | 60: Vanilla 6, QuakeSpasm 1, Ironwail 1, vkQuake 0, FTEQW 5, DarkPlaces 5, KEX 0 | no | no | no | Vanilla |
| swab progs | Ssqc | Quake | V6 | none | 72 | 62: Vanilla 2, QuakeSpasm 2, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 5 | yes | no | no | Vanilla |
| swab csprogs | Csqc | Quake | V6 | none | 282 | 33: Vanilla loads none, QuakeSpasm loads none, Ironwail 2, vkQuake 0, FTEQW 0, DarkPlaces 1, KEX loads none | yes | no | no | Vanilla |
| teamfortress-2.5 lan | Ssqc | Quake | V6 | none | 65 | 52: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 3 | no | no | no | Vanilla |
| teamfortress-2.5 internet | Ssqc | Quake | V6 | none | 65 | 52: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 3 | no | no | no | Vanilla |
| teamfortress-2.5 quakeworld | Ssqc | QuakeWorld | V6 | none | 82 | 61: FTEQW 0, QuakeWorld 1 | no | no | no | QuakeWorld |
| teamfortress-2.5 lan-quakeworld | Ssqc | QuakeWorld | V6 | none | 82 | 61: FTEQW 0, QuakeWorld 1 | no | no | no | QuakeWorld |
| teamfortress-2.82 lan | Ssqc | Quake | V6 | none | 65 | 52: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 3 | no | no | no | Vanilla |
| teamfortress-2.82 internet | Ssqc | Quake | V6 | none | 65 | 52: Vanilla 0, QuakeSpasm 0, Ironwail 0, vkQuake 0, FTEQW 0, DarkPlaces 0, KEX 3 | no | no | no | Vanilla |
| teamfortress-2.82 quakeworld | Ssqc | QuakeWorld | V6 | none | 82 | 63: FTEQW 0, QuakeWorld 1 | no | no | no | QuakeWorld |
| teamfortress-2.82 lan-quakeworld | Ssqc | QuakeWorld | V6 | none | 82 | 63: FTEQW 0, QuakeWorld 1 | no | no | no | QuakeWorld |
| teamfortress-2.9 quakeworld | Ssqc | QuakeWorld | V6 | none | 74 | 62: FTEQW 0, QuakeWorld 1 | no | no | no | QuakeWorld |
| xonotic server | Ssqc | Quake | V6 | none | 318 | 198: Vanilla 145, QuakeSpasm 143, Ironwail 112, vkQuake 24, FTEQW 0, DarkPlaces 0, KEX 147 | yes | yes | no | Vanilla |
| xonotic client | Csqc | no game's | V6 | none | 339 | 210: Vanilla loads none, QuakeSpasm loads none, Ironwail 150, vkQuake 49, FTEQW 2, DarkPlaces 1, KEX loads none | yes | yes | no | Vanilla |
| xonotic menu | Menuqc | no game's | V6 | none | 239 | 142: Vanilla loads none, QuakeSpasm loads none, Ironwail loads none, vkQuake loads none, FTEQW 6, DarkPlaces 1, KEX loads none | yes | yes | no | Vanilla |
| freecs-tree cstrike client | Csqc | no game's | Fte16 | 101, such as `ADDSTOREP_F` | 390 | 206: Vanilla loads none, QuakeSpasm loads none, Ironwail 158, vkQuake 92, FTEQW 5, DarkPlaces 67, KEX loads none | yes | no | no | FTEQW |
| freecs-tree cstrike server | Ssqc | QuakeWorld | Fte16 | 94, such as `ADDSTOREP_F` | 340 | 173: FTEQW 9, QuakeWorld 127 | yes | no | no | FTEQW |
| freecs-tree cstrike hud | Csqc | no game's | Fte16 | 52, such as `ADD_FI` | 389 | 44: Vanilla loads none, QuakeSpasm loads none, Ironwail 21, vkQuake 9, FTEQW 1, DarkPlaces 7, KEX loads none | yes | no | no | FTEQW |
| freecs-tree cstrike counterstrike | Ssqc | QuakeWorld | Fte16 | 45, such as `ADD_I` | 337 | 45: FTEQW 0, QuakeWorld 31 | yes | no | no | FTEQW |
| freecs-tree cstrike deathmatch | Ssqc | QuakeWorld | Fte16 | 25, such as `ADD_I` | 337 | 37: FTEQW 0, QuakeWorld 28 | yes | no | no | FTEQW |
| freecs-tree cstrike zombie | Ssqc | QuakeWorld | Fte16 | 26, such as `ADD_I` | 337 | 38: FTEQW 0, QuakeWorld 28 | yes | no | no | FTEQW |
| freecs-tree cstrike gungame | Ssqc | QuakeWorld | Fte16 | 27, such as `ADD_I` | 337 | 39: FTEQW 0, QuakeWorld 30 | yes | no | no | FTEQW |
| freecs-tree valve client | Csqc | no game's | Fte16 | 101, such as `ADDSTOREP_F` | 390 | 203: Vanilla loads none, QuakeSpasm loads none, Ironwail 158, vkQuake 92, FTEQW 5, DarkPlaces 67, KEX loads none | yes | yes | no | FTEQW |
| freecs-tree valve server | Ssqc | QuakeWorld | Fte16 | 94, such as `ADDSTOREP_F` | 340 | 171: FTEQW 9, QuakeWorld 126 | yes | yes | no | FTEQW |
| freecs-tree valve hud | Csqc | no game's | Fte16 | 51, such as `ADD_FI` | 389 | 43: Vanilla loads none, QuakeSpasm loads none, Ironwail 20, vkQuake 9, FTEQW 1, DarkPlaces 6, KEX loads none | yes | yes | no | FTEQW |
| freecs-tree valve menu | Menuqc | no game's | Fte16 | 79, such as `ADDSTOREP_F` | 260 | 119: Vanilla loads none, QuakeSpasm loads none, Ironwail loads none, vkQuake loads none, FTEQW 6, DarkPlaces 36, KEX loads none | yes | yes | no | FTEQW |
| freecs-tree valve deathmatch | Ssqc | QuakeWorld | Fte16 | 29, such as `ADD_I` | 337 | 40: FTEQW 0, QuakeWorld 30 | yes | yes | no | FTEQW |
| freecs-tree valve singleplayer | Ssqc | QuakeWorld | Fte16 | 24, such as `ADD_I` | 337 | 37: FTEQW 0, QuakeWorld 27 | yes | yes | no | FTEQW |
| freecs-tree valve invasion | Ssqc | QuakeWorld | Fte16 | 26, such as `ADD_I` | 337 | 38: FTEQW 0, QuakeWorld 28 | yes | yes | no | FTEQW |

### Programs with no row of signs

These codebases have no program to read:

- **Alkaline's `progs`**: our compiler refuses it with E0320, `Opcode "<PUSH>|PUSH" not valid for
  target`, and FTEQCC refuses it too.
- **Quake Reignited**: it does not compile, E0301 `Unknown value "Demon_Melee"`, with our compiler or
  with FTEQCC.
- **Nuclide**: it is a kit that FreeCS and Rad-Therapy are built on, with no program of its own.
- **Nazi Zombies: Portable**: its own build script writes one of its source files first.
