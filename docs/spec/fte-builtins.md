# FTE's builtins

What the engine functions of FTEQW do when a program calls them. A project whose engine is FTEQW has these builtins,
with the opcodes of [`fte-vm.md`](fte-vm.md). [`builtins.md`](builtins.md) has id's and vkQuake's.

**Upstream:** `fte-team/fteqw` at the commit in [`porting.md`](../porting.md#upstreams). Paths are under `engine/`.

## FTEBI-1 Which function a number is

**Source:** `server/pr_cmds.c`, `BuiltinList`, `PR_ResetBuiltins`, `PR_EnableEBFSBuiltin`, `PR_SSQC_MapNamedBuiltin`;
`client/pr_csqc.c`, `BuiltinList`, `PR_CSQC_MapNamedBuiltin`; `client/pr_menu.c`, `BuiltinList`,
`PR_Menu_MapNamedBuiltin`.

FTE lists its builtins in three tables, one for each kind of program: the server's, the client's and the menu's.
`cargo xtask engines` writes them to `crates/qc-builtins/src/fte/table.rs` from the source, as FTE's standard build
compiles them. A row whose function is `PF_Fixme` is a builtin that kind of program does not have.

- **FTEBI-1.1** The server and the menu have builtin numbers 1 to 1023, and the client 1 to 799.
- **FTEBI-1.2** The server numbers its builtins in this order:
  1. Each row has the number of the program's own game, `nqnum`, `qwnum` or `h2num`, when it is not 0.
  2. For a QuakeWorld program `precache_vwep_model` has its extension number, 532.
  3. Each row has its extension number, `ebfsnum`, when no builtin has that number yet and one of these holds:
     - the row is current, and no other current row with a function has the number;
     - the row is obsolete, and no current row with a function has the number.
- **FTEBI-1.3** The client and the menu give each row its one number. Where two rows have the same number the later
  row has it.
- **FTEBI-1.4** A function the program declares as builtin 0 is found by its name when the program loads. The first
  row with that name and a function is given the highest number that has no builtin. A name the table does not have
  stays builtin 0.
