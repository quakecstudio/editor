# The game seam: where each crate tells the games apart (L-127)

Quake, QuakeWorld and Hexen II are told apart by branches spread over many crates, each added
where a difference was found. This report lists every one of them, says which decide a game
rule and which the look, shows how four established engines separate their games, and ranks the
ways the seam could be drawn. It changes no code; the choice goes to Justin as
[L-128](https://github.com/quakecstudio/editor/issues/1275), and the work follows from it.

It describes `main` at d881c3ba (2026-12-11). Since then ADR-0033's work has changed the code it
counts: `Client`'s two `Option`s are one `GameState` enum (L-130), so the client-state sites and the
`hexen2_state()` and `quake_world_state()` accessors below are gone. qs-sim branches on a game only
through `match`es naming every game (L-131):

- Its comparisons are `match`es.
- A client slot's state is read through `match slot.lifecycle()`.
- The slot's `hexen2()`, `hexen2_mut()`, `quake_world()` and `quake_world_mut()` are test-only.
- `SpawnParms.quakeworld` is `KeptLevel`, one variant per game.

Every other crate follows the same rule (L-132): qs-bots' `Body.hexen2` is `GameBody`, the
`is_hexen2()` methods are gone, and `cargo xtask conventions` fails on a branch over a game that is
not a `match` naming every game (`python3 scripts/game-seam.py --check`). `python3
scripts/game-seam.py --rows` lists the sites as they are now.

## What it found

- **551 places branch on the game**, in 16 crates: 243 decide a game rule, 231 the
  look and 77 which game is running. The full list is [at the end](#every-site).
- **The server asks one question, the client and the renderer many.** qs-sim reads
  `qc_progs::Game` at 103 of its 165 sites, the way FTEQW's server reads `progstype`.
  qs-client and qs-render declare 20 types of their own, each a choice with its behaviour
  as methods (`ConsoleFont`, `GlowingColours`, `Turn`), which is what CONV-17 asks for.
- **Which game it is, is decided at the top.** qs-game (L7) holds `GameDefinition`, a copy of
  `qc_progs::Game` variant for variant (`crates/qs-game/src/args.rs:258`), and turns it into
  each lower crate's type itself (`look`, `bsp_format`, `glowing_colours`, `liquids`, and
  `MdlRules` and `EntSearch` in `load.rs`). qs-bsp, qs-mdl, qs-vfs and qs-install have no path
  to qc-progs, so today they cannot name the game. qs-client and qs-render already link it
  through qs-sim, qc-vm and qc-builtins (`cargo tree -i qc-progs`); for them a direct
  dependency is one line in `Cargo.toml` and no new layer edge.
- **The client keeps each game's state in an `Option`.** `Client` has `quake_world:
  Option<Box<QuakeWorld>>` and `hexen2: Option<Box<Hexen2>>` side by side
  (`crates/qs-client/src/client.rs:1036`). 115 of qs-client's sites read one of them and 19
  of qs-game's call `hexen2_state()` or `quake_world_state()`. Nothing stops both being `Some`,
  and a fourth game would add a third `Option`. qs-bots' `Body` holds Hexen II's fields the
  same way (`hexen2: Option<Hexen2Body>`, 7 reads).
- **332 branches would miss a new game silently.** 219 are `match`es, which the compiler makes name
  every game. Of the rest, 153 are `==`, `!=`, `matches!` and `if let` (86 of them in qs-sim).
  The other 179 are reads of a per-game `Option` or calls of an accessor that is `None` or `false`
  for any other game (`hexen2_state()`, `quake_world()`, `is_hexen2()` and the rest). A new game
  takes the `else` path of each without a word.
- **The look is a choice of its own.** `Look` has `QuakeSpasm`, `GlQuake` and `Hexen2`
  (`crates/qs-render/src/look.rs:221`): the first two are two Quake engines' looks, so the
  look cannot be derived from the game alone. The game gives its default
  (`GameDefinition::look`) and `--look` overrides it.

## How the inventory was made

`scripts/game-seam.py` finds the sites with ast-grep 0.51 and prints the tables of this report;
`--rows` adds every site, `--candidates` every enum the scan considered.

```sh
python3 scripts/game-seam.py --rows          # the tables and every site, from the root
python3 scripts/game-seam.py --candidates    # each enum with a game-named variant, and why it counts or not
python3 scripts/game-seam.py --dropped       # the matches and comparisons that named no game type
```

It works in three steps.

1. **The game types.** An ast-grep rule lists every enum outside test code with a variant named
   `Quake`, `QuakeWorld`, `Hexen2`, `Hexen2V1xx`, `Uhexen2`, `Hipnotic` or `Rogue`. Each is read by
   hand and sorted into one of the script's two lists. `GAME_TYPES` are those that choose between
   games or mission packs. `NOT_GAME_TYPES` are the rest, each with the reason: a starter project's
   name, an opcode, a Hexen II effect named `CE_QUAKE`, the engine a module is compiled for. Hexen
   II's `MissionPack` (`Absent`, `Present`) is added by hand, since its variants name no game.
   `--candidates` fails when an enum it finds is in neither list.
2. **The branches.** ast-grep rules find these, outside test code (`tests.rs`, `tests/` and modules
   under `#[cfg(test)]`, inline or in files of their own):
   - a `match` with an arm on a game type's variant;
   - an `if let`, `while let` or `let ... else` on one;
   - `==` or `!=` against one;
   - `matches!` naming one;
   - a call of an accessor that returns one game's state (`hexen2_state()`, `quake_world()` and the
     rest);
   - a read of a field holding one game's state (`Client.hexen2`, `Body.hexen2`,
     `SpawnParms.quakeworld`), through `self` in its struct's impl or used as an `Option` anywhere.

   A `Self::` variant counts inside the game type's own impl. A name resolves as the compiler would:
   a path through a crate (`qc_progs::Game::Quake`) is that crate's, a bare name is the one the
   file's `use` declarations bring in, else the crate's own enum of that name.
3. **The class.** Each site takes its type's class, by what the type decides:
   - a **game rule** (the server, the VM, the compiler and the formats they read);
   - the **look** (the client and the renderer, the client's reading of the server's messages
     included);
   - the **choice** (telling which game is installed or asked for, and handing each crate its type).

   Where the host, qs-game, reads a rule's type, it is choosing which crate's path runs, so the site
   is a choice. Accessors and fields take their crate's class.

What it cannot see:

- a per-game field read some other way (passed on whole, or matched with `match`);
- a branch on an `Option` that holds one game's data under a name that does not say so, such as
  qs-render's entity `looks` (`crates/qs-render/src/play.rs:997`, Hexen II's model flags, `None` for
  Quake's);
- a branch on a number that only one game sends.

These are not counted; the options below change them with the type they belong to.

Recorded result: run on main at `23a464c9c6f9d5c2ed7be5e81573641f15d13ba6`, 551 sites, each classified in the table at the end.

## The game types

| Type | Crate | Layer | What it decides | Class |
| --- | --- | --- | --- | --- |
| `Definitions` | qc-progs | L0 | One set of system definitions a header CRC names: the globals and fields an engine and its QuakeC share. | rule |
| `Format` | qc-progs | L0 | Which layout a file uses. | rule |
| `Game` | qc-progs | L0 | A game whose engine runs QuakeC: the program file it loads and the system definitions its header CRC stands for. | rule |
| `TargetFormat` | qc-progs | L0 | An output format of `targets[]` (`qcc_targetformat_t`). | rule |
| `BspFormat` | qs-bsp | L0 | Which game's BSP29 a map is (H2-10): the same version number, with Quake's 4 hulls per model or Hexen II's 8. | rule |
| `Edition` | qs-install | L0 | An edition of the game an install holds (FS-6.4). | choice |
| `Release` | qs-install | L0 | Which release of the game a file belongs to. | choice |
| `Title` | qs-install | L0 | The game an install is of. | choice |
| `MdlRules` | qs-mdl | L0 | Which engine's loader reads a model: Quake's reads id's format alone; Hexen II's reads Raven's newer one too, by its `ident` (H2-10.6). | rule |
| `GameEdition` | qs-vfs | L0 | The edition the search path holds, as the settings the engine leaves for QuakeC report it: Quake's `registered` (FS-4.5), or Hexen II's `registered` and `oem` (H2-8.7). | choice |
| `MissionPack` | qs-vfs | L0 | Whether Hexen II's search path holds the mission pack, uHexen2's `GAME_PORTALS` (H2-8.8). | rule in qs-sim, look in qs-client, look in qs-render, choice elsewhere |
| `Rules` | qs-vfs | L0 | Whose engine's lookup [`Vfs::find`] follows. | choice |
| `BarLayout` | qs-client | L4 | Where the status bar is drawn and how much of the screen it leaves the view (HUD-1, QW-16.1). | look |
| `ColorPoint` | qs-client | L4 | Whose coloured light point a trace follows (REND-13.20, H2-28.6). | look |
| `ConsoleFont` | qs-client | L4 | The font the console's text is drawn in, which decides how a coloured print is marked (CON-1.2, H2-24.7). | look |
| `CrossPixmap` | qs-client | L4 | Whose cross texture `Draw_Crosshair` draws (VIEW-6.3, H2-25.14). | look |
| `Dialect` | qs-client | L4 | Which `view.c` builds the view (VIEW-5, H2-25): Quake's, QuakeWorld's or Hexen II's. | look |
| `DriftRules` | qs-client | L4 | Whose `V_DriftPitch` (VIEW-2.2, VIEW-5.3), with what it drifts toward. | look |
| `Link` | qs-client | L4 | How the client tells the connection is behind, for `SCR_DrawNet` (VIEW-7.4). | look |
| `MissionPack` | qs-client | L4 | One of the two mission packs, which id's engine turns on with a flag of its own (CLIENT-3.4). | look |
| `MissionPacks` | qs-client | L4 | The mission packs the client plays Quake with (CLIENT-3.2, CLIENT-3.4): neither, or either mission pack or both, id's `standard_quake`, `hipnotic` and `rogue`. | look |
| `ParticleTexture` | qs-client | L4 | Which particle texture a frame's particles are drawn with. | look |
| `RefdefBounds` | qs-client | L4 | Whose `SCR_CalcRefdef` bounds `viewsize` and `fov` (VIEW-6.1, H2-25.15). | look |
| `StyleRates` | qs-client | L4 | How a light style's string animates, by the game's `R_AnimateLight`. | look |
| `ViewGame` | qs-client | L4 | Whose `view.c` builds the frame, with what each reads beyond Quake's input. | look |
| `Inhibit` | qs-sim | L4 | Which entities `ED_LoadFromFile` frees before their spawn functions run. | rule |
| `Lifecycle` | qs-sim | L4 | Whether a client is in a slot, and what the game's server keeps of it there. | rule |
| `ParseRules` | qs-sim | L4 | Which `COM_Parse` reads the text: Quake's or QuakeWorld's (EDICT-8.8, QW-15.12). | rule |
| `ProtocolVersion` | qs-sim | L4 | Which protocol a server speaks, `sv.protocol` (NET-6.1). | rule |
| `SwimScale` | qs-sim | L4 | How much of the wished speed a swim or a flight keeps (PHYS-9.5, H2-17.3, H2-17.4). | rule |
| `EntSearch` | qs-game | L7 | Whose `Mod_LoadEntities` looks for a map's `.ent` file. | choice |
| `GameDefinition` | qs-game | L7 | What `--definition` takes: the game definition the host plays (QW-1.2). | choice |
| `LookArg` | qs-game | L7 | What `--look` names (REND-13, H2-28.1). | choice |
| `Played` | qs-game | L7 | The demo a [`Playing`] reads: one of Quake's protocol, or a QuakeWorld `.qwd` (QW-26.5). | choice |
| `GlowingColours` | qs-render | L7 | Which of a palette's colours a texture or skin draws at full brightness, whatever the light. | look |
| `Glyphs` | qs-render | L7 | Which grid the console font's characters are cut from (H2-23.1). | look |
| `Liquids` | qs-render | L7 | Which liquids a game blends at `r_wateralpha`. | look |
| `Look` | qs-render | L7 | The look of a frame: how the palette is corrected, how textures are filtered, whether fullbright texels glow, how bright light can be and how wide the view is (REND-13). | look |
| `ModelGame` | qs-render | L7 | Which game's models are drawn. | look |
| `SkinUpload` | qs-render | L7 | Which game's rules a model's skins are uploaded by. | look |
| `Turn` | qs-render | L7 | How an alias entity is turned (H2-22.8). | look |

## Where the branches are

By crate, with how many sites sit in the game type's own `impl` (behaviour on the type) and the class of each:

| Layer | Crate | Sites | In the type's own impl | Rule | Look | Choice |
| --- | --- | --- | --- | --- | --- | --- |
| L0 | qc-progs | 32 | 22 | 32 | 0 | 0 |
| L0 | qs-bsp | 4 | 4 | 4 | 0 | 0 |
| L0 | qs-install | 9 | 4 | 0 | 0 | 9 |
| L0 | qs-mdl | 4 | 3 | 4 | 0 | 0 |
| L0 | qs-vfs | 4 | 2 | 0 | 0 | 4 |
| L1 | qc-builtins | 4 | 0 | 4 | 0 | 0 |
| L1 | qc-edict | 3 | 0 | 3 | 0 | 0 |
| L1 | qc-vm | 6 | 0 | 6 | 0 | 0 |
| L2 | qc-preproc | 2 | 0 | 2 | 0 | 0 |
| L3 | qc-sema | 3 | 0 | 3 | 0 | 0 |
| L4 | qc-codegen | 10 | 0 | 10 | 0 | 0 |
| L4 | qs-bots | 8 | 0 | 8 | 0 | 0 |
| L4 | qs-client | 162 | 13 | 2 | 160 | 0 |
| L4 | qs-sim | 165 | 4 | 165 | 0 | 0 |
| L7 | qs-game | 73 | 11 | 0 | 9 | 64 |
| L7 | qs-render | 62 | 22 | 0 | 62 | 0 |

By the type, accessor or field each reads first, with how many sites sit outside its own `impl`:

| Type or accessor | Sites | Outside its impl | Crates that branch on it |
| --- | --- | --- | --- |
| `Game` | 137 | 128 | qc-builtins, qc-edict, qc-progs, qc-vm, qs-bots, qs-game, qs-sim |
| `Client.quake_world` | 68 | 68 | qs-client |
| `Look` | 49 | 34 | qs-game, qs-render |
| `Client.hexen2` | 47 | 47 | qs-client |
| `GameDefinition` | 24 | 16 | qs-game |
| `TargetFormat` | 22 | 16 | qc-codegen, qc-progs, qc-sema |
| `BspFormat` | 14 | 10 | qs-bsp, qs-sim |
| `Format` | 13 | 8 | qc-progs, qc-vm |
| `ProtocolVersion` | 12 | 11 | qs-client, qs-sim |
| `is_hexen2()` | 11 | 11 | qc-preproc, qs-client |
| `quake_world()` | 11 | 11 | qs-sim |
| `Lifecycle` | 9 | 9 | qs-sim |
| `quake_world_state()` | 9 | 9 | qs-game |
| `Dialect` | 8 | 7 | qs-client |
| `MissionPack` | 8 | 8 | qs-client, qs-game, qs-sim |
| `ViewGame` | 8 | 5 | qs-client |
| `hexen2_mut()` | 8 | 8 | qs-sim |
| `hexen2_state()` | 8 | 8 | qs-game |
| `BarLayout` | 7 | 6 | qs-client, qs-render |
| `Body.hexen2` | 7 | 7 | qs-bots |
| `Title` | 7 | 3 | qs-install |
| `quake_world_mut()` | 6 | 6 | qs-sim |
| `MdlRules` | 4 | 1 | qs-mdl |
| `SkinUpload` | 4 | 0 | qs-render |
| `ColorPoint` | 3 | 2 | qs-client |
| `Definitions` | 3 | 1 | qc-edict, qc-progs |
| `DriftRules` | 3 | 3 | qs-client |
| `GameEdition` | 3 | 1 | qs-game, qs-vfs |
| `MissionPacks` | 3 | 0 | qs-client |
| `ModelGame` | 3 | 3 | qs-render |
| `ParticleTexture` | 3 | 3 | qs-render |
| `ConsoleFont` | 2 | 0 | qs-client |
| `EntSearch` | 2 | 0 | qs-game |
| `Inhibit` | 2 | 0 | qs-sim |
| `Link` | 2 | 2 | qs-client |
| `Played` | 2 | 2 | qs-game |
| `RefdefBounds` | 2 | 0 | qs-client |
| `Release` | 2 | 2 | qs-install |
| `Rules` | 2 | 2 | qs-vfs |
| `hexen2_state_mut()` | 2 | 2 | qs-game |
| `CrossPixmap` | 1 | 1 | qs-render |
| `GlowingColours` | 1 | 1 | qs-render |
| `Glyphs` | 1 | 0 | qs-render |
| `Liquids` | 1 | 0 | qs-render |
| `LookArg` | 1 | 0 | qs-game |
| `ParseRules` | 1 | 0 | qs-sim |
| `SpawnParms.quakeworld` | 1 | 1 | qs-sim |
| `StyleRates` | 1 | 1 | qs-render |
| `SwimScale` | 1 | 1 | qs-sim |
| `Turn` | 1 | 0 | qs-render |
| `hexen2()` | 1 | 1 | qs-sim |

Where each game type's variants are built (a `Self::` variant in its own `impl` is not counted): a type built in another crate is chosen there for the crate that owns it.

| Type | Built in its own crate | Built in other crates |
| --- | --- | --- |
| `BarLayout` (qs-client) | 4 | 0 |
| `BspFormat` (qs-bsp) | 2 | qs-game 2, qs-sim 3 |
| `ColorPoint` (qs-client) | 2 | 0 |
| `ConsoleFont` (qs-client) | 3 | 0 |
| `CrossPixmap` (qs-client) | 2 | 0 |
| `Definitions` (qc-progs) | 5 | qc-edict 1 |
| `Dialect` (qs-client) | 10 | 0 |
| `DriftRules` (qs-client) | 3 | 0 |
| `Edition` (qs-install) | 4 | 0 |
| `EntSearch` (qs-game) | 2 | 0 |
| `Format` (qc-progs) | 8 | qc-codegen 3 |
| `Game` (qc-progs) | 4 | qs-game 3, qs-sim 3, quakec-studio 1 |
| `GameEdition` (qs-vfs) | 2 | 0 |
| `GlowingColours` (qs-render) | 2 | qs-game 2 |
| `Glyphs` (qs-render) | 2 | 0 |
| `Inhibit` (qs-sim) | 4 | qs-map-gen 1 |
| `Lifecycle` (qs-sim) | 6 | 0 |
| `Link` (qs-client) | 2 | 0 |
| `Liquids` (qs-render) | 1 | qs-game 2 |
| `Look` (qs-render) | 0 | qs-game 6, quakec-studio 4 |
| `MdlRules` (qs-mdl) | 1 | qs-game 2, qs-render 2, qs-sim 1 |
| `MissionPack` (qs-client) | 9 | 0 |
| `MissionPack` (qs-vfs) | 5 | 0 |
| `MissionPacks` (qs-client) | 3 | 0 |
| `ModelGame` (qs-render) | 1 | qs-game 2 |
| `ParseRules` (qs-sim) | 12 | qs-client 2 |
| `ParticleTexture` (qs-client) | 2 | qs-render 3 |
| `Played` (qs-game) | 3 | 0 |
| `ProtocolVersion` (qs-sim) | 4 | qs-game 3 |
| `RefdefBounds` (qs-client) | 2 | 0 |
| `Release` (qs-install) | 16 | 0 |
| `Rules` (qs-vfs) | 3 | 0 |
| `SkinUpload` (qs-render) | 2 | quakec-studio 1 |
| `StyleRates` (qs-client) | 2 | 0 |
| `SwimScale` (qs-sim) | 3 | 0 |
| `TargetFormat` (qc-progs) | 22 | qc-sema 2 |
| `Title` (qs-install) | 3 | 0 |
| `Turn` (qs-render) | 5 | 0 |
| `ViewGame` (qs-client) | 3 | 0 |

## How other engines do it

Each quoted from its source at the commit [`docs/porting.md`](../porting.md#upstreams) pins.

**uHexen2** (`sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03`) builds Hexen II and
HexenWorld as two programs from three directories: `engine/h2shared/` (207 `.c` and `.h`
files), `engine/hexen2/` (70) and `engine/hexenworld/` (65). 46 file names are in both game
directories, each a whole copy that differs where the games do. Inside the shared files the
preprocessor chooses, as `engine/h2shared/pr_edict.c` does:

```c
#if !defined(H2W)
#define SV_MAXCLIENTS	svs.maxclients
#define SV_ACTIVE	sv.active
#define SV_CURSKILL	current_skill
```

and "`#if !defined(H2W) /* HEXEN2 PROGS: */`". `engine/h2shared/screen.c` has 29 lines naming
`H2W`, `gl_draw.c` 6 and `pr_edict.c` 14. The game is fixed when the program is built; nothing
chooses it at run time.

**FTEQW** (`fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e`) runs every game in one
program and asks three questions. Which game is installed is one row of a table,
`engine/common/fs.c`'s `gamemode_info[]`, of a `gamemode_info_t` with "`const char
*argname;	//used if this was used as a parameter.`", "`const char *dir[4];`" and "`const char
*customexec;`":

```c
	{"-hexen2",		"hexen2",	"FTE-Hexen2",			{"data1/pak0.pak"},				HEX2CFG,{"data1",						"*fteh2"},	"Hexen II",							UPDATEURL(H2)},
```

Much of Hexen II's look is that row's `HEX2CFG`, settings run at start: "`set gl_font
gfx/hexen2\n`", "`set r_wateralpha 0.5\n`", "`set r_meshpitch -1\nset r_meshroll -1\n`". The
server's rules branch on the program it loaded, `engine/server/progs.h`:

```c
typedef enum {PROG_NONE, PROG_QW, PROG_NQ, PROG_H2, PROG_PREREL, PROG_TENEBRAE, PROG_UNKNOWN} progstype_t;	//unknown obtains NQ behaviour
```

`engine/server/pr_cmds.c` alone has 62 lines that compare `progstype`. The client branches on
the protocol it speaks, `engine/client/client.h`'s "`enum { CP_UNKNOWN, CP_QUAKEWORLD,
CP_NETQUAKE, CP_QUAKE2, CP_QUAKE3, CP_PLUGIN } protocol;`", learnt from the server it
connects to.

**QuakeSpasm** (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`) tells Quake's
mission packs apart by three globals, `Quake/common.c`'s "`qboolean standard_quake = true,
rogue, hipnotic;`", set from the command line:

```c
	if (COM_CheckParm ("-hipnotic") || COM_CheckParm ("-quoth")) //johnfitz -- "-quoth" support
	{
		hipnotic = true;
		standard_quake = false;
```

`Quake/sbar.c` names `hipnotic` or `rogue` on 19 lines.

**Ironwail** (`andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`) keeps the
same globals and adds two, "`qboolean standard_quake = true, rogue, hipnotic, quake64, mg3;`",
and also sets them from the game directory, `Quake/common.c`:

```c
	// quakespasm enables mission pack flags automatically,
	// so e.g. -game rogue works without breaking the hud
	if (!q_strcasecmp(dir,"rogue")) {
		rogue = true;
		standard_quake = false;
	}
```

Its `Quake/sbar.c` names `hipnotic` or `rogue` on 42 lines.

What they share: none has a type per layer or a trait per game. Each answers "which game" once
(a build flag, a table row, globals) and branches on the answer where the games differ, the
server on the program and the client on the protocol. FTEQW goes furthest toward one
definition: its table row carries a game's files and much of its look as data.

## The options

Ranked; each counts the sites it changes from the inventory. The layers each touches all
depend on qc-progs (L0) at most, so none adds an upward dependency: `cargo xtask layers`
passes on main, and qc-progs depends only on qc-types and qs-bytes (both L0), so a new edge
into it from any crate makes no cycle.

### 1. Derive each crate's types from one `Game` (recommended)

`qc_progs::Game` becomes the one definition; it already holds the server's numbers
(`max_edicts`, `num_builtins`, `progs_files`). The per-crate types stay, with their behaviour as
methods, and each is made from `Game` in its own crate.

- `GameDefinition` goes: `--definition` reads a `Game`. 24 sites in qs-game.
- Each crate's type gets `From<Game>` beside it. So the conversions qs-game makes now (7 sites,
  `args.rs` and `load.rs`) move into the crates whose types they are. A new game's value for each is
  written where it is used, and the compiler checks it. qs-bsp, qs-mdl, qs-client and qs-render
  gain a dependency on qc-progs (L0 from L0, L4 and L7).
- `Client`'s two `Option`s become one enum of the game's own state, so the compiler names every
  place a new game must answer: 134 sites (115 field reads in qs-client, 19 accessor calls in
  qs-game).
- In all 158 sites in qs-game and qs-client, plus a `From<Game>` beside each type in qs-bsp,
  qs-mdl, qs-client and qs-render. The other branches stay as they are.

A later game is then one variant of `Game`. The compiler lists every derivation and every `match`
that must name it. 198 sites still would not be listed: the 153 comparisons (qs-sim 86) and 45 other
`Option` reads and accessor calls (qs-sim's `Lifecycle` accessors, qs-bots' `Body.hexen2`, the
menu's `is_hexen2()`). Turning them into `match`es or methods on their types is a further 198 sites,
which the decision may take or leave. This is FTEQW's model with Rust's checks: one answer to "which
game", read where the games differ.

### 2. Keep the branches as they are

Nothing changes: 0 sites. Hexen II was added this way. A later game adds a variant to each of 41
types and a case to each `match` the compiler lists. It then has to be found by hand at the other
332 sites. `GameDefinition` and `qc_progs::Game` stay two copies of one list.

### 3. One game type carried through every layer

Every per-crate type goes and each branch reads `Game` itself: the 414 sites that read another type
change, and the 40 types are deleted, in all 16 crates; every crate that names a game depends on
qc-progs. It is QuakeSpasm's and Ironwail's model (globals read everywhere). Two things work against
it:

- The look is not a function of the game (`Look`'s `QuakeSpasm` and `GlQuake` are both Quake), so
  `Look` stays.
- The behaviour now on the types (`ConsoleFont::glyphs`, `GlowingColours`'s range) moves back into
  the branches, which CONV-17 ("behaviour that reads one type is a method on it") asks against.

### 4. A trait per layer, implemented by each game

There is one `trait` per layer (formats, server, client, renderer) and one struct per game
implementing each, and the branches become method calls. The 466 sites outside a type's own impl
change, and the 85 inside move into the games' impls. That is 551 in all, in 16 crates. A later game
is one impl per trait. None of the four engines does this. It works against how the code is ported.
Most rule branches sit inside a port of one upstream function (158 of qs-sim's 165 are in files
whose header names the id or uHexen2 function they port). A trait method per difference moves each
line away from the function it ports.

## The decision

[L-128](https://github.com/quakecstudio/editor/issues/1275), "Decide where each crate learns
which game it runs", asks Justin to choose among the four, with option 1 recommended and, within it, whether the 198 sites it leaves become
exhaustive too.

## Every site

Each site the script finds, by layer and crate: the branch, the type or accessor it reads first (and the game type a `match` turns it into, after "to"), whether it is in that type's own `impl`, and its class.

| Layer | Crate | Site |Branch | Reads | Where | Class |
| --- | --- | --- | --- | --- | --- | --- |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:124` | matches! | `TargetFormat` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:135` | match | `TargetFormat` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:321` | match | `TargetFormat` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:599` | matches! | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:606` | matches! | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:614` | matches! | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:622` | matches! | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:629` | match | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/fte_target.rs:643` | matches! | `TargetFormat` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:79` | match | `Definitions` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:91` | match | `Definitions, to Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:126` | match | `Game, to Definitions` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:148` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:158` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:168` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:180` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:190` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:201` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:212` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/game.rs:222` | match | `Game` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/read.rs:729` | compare | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:123` | match | `Format` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:133` | match | `Format` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:144` | match | `Format` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:153` | match | `Format` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:163` | match | `Format` | impl | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:406` | match | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:434` | match | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:471` | match | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/records.rs:491` | match | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/write.rs:197` | compare | `Format` | outside | rule |
| L0 | qc-progs | `crates/qc-progs/src/write.rs:371` | compare | `Format` | outside | rule |
| L0 | qs-bsp | `crates/qs-bsp/src/lib.rs:335` | match | `BspFormat` | impl | rule |
| L0 | qs-bsp | `crates/qs-bsp/src/lib.rs:344` | match | `BspFormat` | impl | rule |
| L0 | qs-bsp | `crates/qs-bsp/src/lib.rs:353` | match | `BspFormat` | impl | rule |
| L0 | qs-bsp | `crates/qs-bsp/src/lib.rs:364` | match | `BspFormat` | impl | rule |
| L0 | qs-install | `crates/qs-install/src/known.rs:52` | compare | `Release` | outside | choice |
| L0 | qs-install | `crates/qs-install/src/known.rs:58` | compare | `Release` | outside | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:71` | match | `Title` | impl | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:79` | match | `Title` | impl | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:89` | match | `Title` | impl | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:274` | match | `Title` | outside | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:484` | match | `Title` | outside | choice |
| L0 | qs-install | `crates/qs-install/src/lib.rs:550` | match | `Title` | outside | choice |
| L0 | qs-install | `crates/qs-install/src/stores.rs:26` | match | `Title` | impl | choice |
| L0 | qs-mdl | `crates/qs-mdl/src/mdl.rs:611` | matches! | `MdlRules` | impl | rule |
| L0 | qs-mdl | `crates/qs-mdl/src/mdl.rs:617` | matches! | `MdlRules` | impl | rule |
| L0 | qs-mdl | `crates/qs-mdl/src/mdl.rs:624` | match | `MdlRules` | impl | rule |
| L0 | qs-mdl | `crates/qs-mdl/src/mdl.rs:650` | compare | `MdlRules` | outside | rule |
| L0 | qs-vfs | `crates/qs-vfs/src/lib.rs:380` | match | `GameEdition` | impl | choice |
| L0 | qs-vfs | `crates/qs-vfs/src/lib.rs:390` | match | `GameEdition, to MissionPack` | impl | choice |
| L0 | qs-vfs | `crates/qs-vfs/src/lib.rs:657` | match | `Rules` | outside | choice |
| L0 | qs-vfs | `crates/qs-vfs/src/lib.rs:686` | compare | `Rules` | outside | choice |
| L1 | qc-builtins | `crates/qc-builtins/src/dispatch.rs:86` | match | `Game` | outside | rule |
| L1 | qc-builtins | `crates/qc-builtins/src/dispatch.rs:1961` | match | `Game` | outside | rule |
| L1 | qc-builtins | `crates/qc-builtins/src/mock.rs:79` | match | `Game` | outside | rule |
| L1 | qc-builtins | `crates/qc-builtins/src/mock.rs:337` | match | `Game` | outside | rule |
| L1 | qc-edict | `crates/qc-edict/src/layout.rs:127` | match | `Game` | outside | rule |
| L1 | qc-edict | `crates/qc-edict/src/store.rs:712` | match | `Game` | outside | rule |
| L1 | qc-edict | `crates/qc-edict/src/system.rs:919` | match | `Definitions` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/exec.rs:351` | match | `Format, Game` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/exec.rs:472` | match | `Game` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/hexen2.rs:59` | match | `Game` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/ops.rs:143` | match | `Game` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/ops.rs:858` | compare | `Game` | outside | rule |
| L1 | qc-vm | `crates/qc-vm/src/ops.rs:883` | match | `Game` | outside | rule |
| L2 | qc-preproc | `crates/qc-preproc/src/frame_rate.rs:92` | accessor | `is_hexen2()` | outside | rule |
| L2 | qc-preproc | `crates/qc-preproc/src/fte_options.rs:791` | accessor | `is_hexen2()` | outside | rule |
| L3 | qc-sema | `crates/qc-sema/src/check/call.rs:638` | matches! | `TargetFormat` | outside | rule |
| L3 | qc-sema | `crates/qc-sema/src/check/call.rs:710` | matches! | `TargetFormat` | outside | rule |
| L3 | qc-sema | `crates/qc-sema/src/check/statement.rs:425` | matches! | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/lib.rs:484` | compare | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/lib.rs:539` | matches! | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/lib.rs:550` | compare | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/lib.rs:551` | compare | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/lower/fteqcc.rs:8712` | matches! | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/report.rs:105` | match | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/report.rs:107` | match | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/report.rs:116` | compare | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/report.rs:125` | match | `TargetFormat` | outside | rule |
| L4 | qc-codegen | `crates/qc-codegen/src/report.rs:192` | match | `TargetFormat` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/goals.rs:77` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/goals.rs:81` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/goals.rs:101` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/mind.rs:589` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/weapons.rs:55` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/weapons.rs:82` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/weapons.rs:338` | field | `Body.hexen2` | outside | rule |
| L4 | qs-bots | `crates/qs-bots/src/weapons.rs:463` | match | `Game` | outside | rule |
| L4 | qs-client | `crates/qs-client/src/client.rs:798` | match | `BarLayout` | impl | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:897` | match | `MissionPacks, MissionPack` | impl | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:908` | match | `MissionPacks, MissionPack` | impl | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:920` | match | `MissionPacks` | impl | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1180` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1183` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1188` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1217` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1222` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1273` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1393` | match | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1396` | compare | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1450` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1642` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1658` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1666` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1782` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1800` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1834` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1840` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1990` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1995` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:1999` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2015` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2043` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2043` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2050` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2071` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2085` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2090` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2095` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2095` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2105` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2105` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2130` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2139` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2151` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2167` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2202` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2202` | match | `ViewGame, to DriftRules` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2217` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2226` | let | `ViewGame` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2229` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2272` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2283` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2301` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2573` | match | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2577` | compare | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2578` | compare | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:2606` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-client | `crates/qs-client/src/client.rs:3200` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3264` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3337` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3348` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3357` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3442` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3487` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client.rs:3508` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/demo.rs:271` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-client | `crates/qs-client/src/client/demo.rs:490` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/demo.rs:570` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:594` | match | `MissionPack` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:803` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:809` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:818` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:823` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:833` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:846` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:883` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:905` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2.rs:909` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/effect_run.rs:1146` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/effect_run.rs:1152` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/effect_run.rs:1156` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/relink.rs:222` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/relink.rs:260` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/stream_run.rs:108` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/hexen2/stream_run.rs:112` | field | `Client.hexen2` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:876` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:884` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1124` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1155` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1342` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1363` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1543` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1795` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1877` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1897` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1920` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld.rs:1939` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/bar.rs:53` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/connectionless.rs:312` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/connectionless.rs:321` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/connectionless.rs:332` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:713` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:721` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:729` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:738` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:755` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:775` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:801` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:812` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:843` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:878` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/demo.rs:931` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/download.rs:199` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/download.rs:208` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/download.rs:493` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:71` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:91` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:111` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:137` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:254` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/link.rs:369` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/net_graph.rs:88` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/predict.rs:263` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:188` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:206` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:214` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:228` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:241` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/send.rs:280` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/skin.rs:203` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/skin.rs:212` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/skin.rs:223` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/upload.rs:35` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/upload.rs:44` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/upload.rs:67` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/client/quakeworld/upload.rs:108` | field | `Client.quake_world` | outside | look |
| L4 | qs-client | `crates/qs-client/src/console.rs:181` | match | `ConsoleFont` | impl | look |
| L4 | qs-client | `crates/qs-client/src/console.rs:190` | match | `ConsoleFont` | impl | look |
| L4 | qs-client | `crates/qs-client/src/hud/hexen2.rs:347` | compare | `MissionPack` | outside | look |
| L4 | qs-client | `crates/qs-client/src/hud/hexen2.rs:452` | compare | `MissionPack` | outside | look |
| L4 | qs-client | `crates/qs-client/src/light.rs:168` | match | `ColorPoint` | impl | look |
| L4 | qs-client | `crates/qs-client/src/light.rs:329` | match | `ColorPoint` | outside | look |
| L4 | qs-client | `crates/qs-client/src/light.rs:348` | compare | `ColorPoint` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:623` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:680` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:688` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:706` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:1080` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:1088` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu.rs:1101` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu/hexen2.rs:725` | compare | `MissionPack` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu/hexen2.rs:1240` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/menu/hexen2.rs:1250` | accessor | `is_hexen2()` | outside | look |
| L4 | qs-client | `crates/qs-client/src/screen.rs:250` | match | `Link` | outside | look |
| L4 | qs-client | `crates/qs-client/src/screen.rs:257` | let | `Link` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:89` | match | `RefdefBounds` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:98` | match | `RefdefBounds` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:325` | match | `Dialect, to CrossPixmap` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:580` | match | `Dialect` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:811` | match | `ViewGame` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:819` | match | `ViewGame` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:827` | match | `ViewGame` | impl | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:965` | match | `DriftRules` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:977` | match | `DriftRules` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:994` | match | `DriftRules` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:1071` | compare | `Dialect` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:1150` | match | `ViewGame` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:1185` | match | `ViewGame` | outside | look |
| L4 | qs-client | `crates/qs-client/src/view.rs:1190` | let | `ViewGame` | outside | look |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:247` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:333` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:517` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:553` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:620` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:961` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:970` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:1162` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:1243` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/builtins.rs:1255` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:205` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:256` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:392` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:470` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:488` | match | `SwimScale` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:558` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/client.rs:764` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:371` | match | `Game, to Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:392` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:401` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:410` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:419` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:428` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:436` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:444` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:452` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:460` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:641` | match | `Lifecycle` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:659` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:663` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:775` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:824` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/clients.rs:830` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/area.rs:375` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/area.rs:446` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/area.rs:535` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/area.rs:648` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/area.rs:702` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/hull.rs:146` | match | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/hull.rs:219` | match | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/hull.rs:455` | match | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/hull.rs:472` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/trace.rs:197` | match | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/collision/trace.rs:257` | compare | `BspFormat` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:75` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:225` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:231` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:245` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:283` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:432` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:504` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:700` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:759` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:763` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:778` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:789` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:793` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:817` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:949` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/console.rs:1015` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/host_commands.rs:99` | compare | `MissionPack` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/host_commands.rs:284` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/host_commands.rs:302` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/host_commands.rs:323` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:433` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:712` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:714` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1037` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1154` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1175` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1195` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1323` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1385` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1474` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1489` | accessor | `hexen2()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1666` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1687` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:1935` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:2096` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages.rs:2200` | match | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2.rs:394` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2.rs:683` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2/builtins.rs:239` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2/builtins.rs:438` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2/clientdata.rs:157` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/hexen2/clientdata.rs:226` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/messages/quakeworld.rs:1684` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/movement.rs:187` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/movement.rs:347` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/movement.rs:462` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/movement.rs:497` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:186` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:294` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:356` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:461` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:512` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:589` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:625` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:643` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:651` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:678` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/physics.rs:712` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:238` | match | `ProtocolVersion` | impl | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:362` | match | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:399` | matches! | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:411` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:441` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/protocol.rs:475` | compare | `ProtocolVersion` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/scenario.rs:459` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/settings.rs:514` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/settings.rs:530` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:150` | match | `Game, to ParseRules` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:158` | match | `ParseRules` | impl | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:618` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:699` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:902` | match | `Inhibit, to ParseRules` | impl | rule |
| L4 | qs-sim | `crates/qs-sim/src/spawn.rs:913` | match | `Inhibit` | impl | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:754` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:794` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:805` | field | `SpawnParms.quakeworld` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:861` | match | `Game, to Inhibit` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:927` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:945` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:976` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:989` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1040` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1077` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1085` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1091` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1170` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1315` | accessor | `hexen2_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1403` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1428` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1468` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1484` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1570` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1580` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1671` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1746` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:1760` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world.rs:2161` | match | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/bots.rs:234` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/bots.rs:258` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/bots.rs:270` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/bots.rs:375` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/hub.rs:97` | match | `MissionPack` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/hub.rs:462` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld.rs:479` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld.rs:515` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld.rs:931` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/admin.rs:131` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/admin.rs:218` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/connectionless.rs:426` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/run_cmd.rs:106` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/snap.rs:51` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/snap.rs:71` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:204` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:235` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:317` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:384` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:597` | accessor | `quake_world()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/quakeworld/userinfo.rs:645` | accessor | `quake_world_mut()` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/save.rs:410` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/save.rs:504` | compare | `Game` | outside | rule |
| L4 | qs-sim | `crates/qs-sim/src/world/save.rs:528` | compare | `Game` | outside | rule |
| L7 | qs-game | `crates/qs-game/src/args.rs:180` | match | `LookArg, to Look` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:241` | match | `GameDefinition, to Look` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:250` | match | `GameDefinition` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:258` | match | `GameDefinition, to Game` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:267` | match | `GameDefinition, to BspFormat` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:276` | match | `GameDefinition, to GlowingColours` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:284` | match | `GameDefinition, to Liquids` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:293` | match | `GameDefinition` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:302` | match | `GameDefinition` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/args.rs:404` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/audio.rs:200` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/clock.rs:64` | match | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/clock.rs:109` | match | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/clock.rs:122` | match | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/clock.rs:144` | match | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/clock.rs:183` | compare | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/demos.rs:276` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:448` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:508` | match | `MissionPack` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:508` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:655` | match | `Played` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:658` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:731` | accessor | `hexen2_state_mut()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/demos.rs:770` | let | `Played` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/game.rs:270` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/game.rs:617` | match | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/game.rs:632` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/game.rs:1350` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/headless.rs:431` | match | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/headless.rs:553` | compare | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/headless.rs:1026` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/headless.rs:1094` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/keys.rs:253` | compare | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/keys.rs:254` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:174` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:237` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:412` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:549` | match | `EntSearch` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:558` | match | `EntSearch` | impl | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:764` | match | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:789` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:793` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:898` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:985` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1000` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1014` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1045` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1157` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1191` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1248` | match | `GameDefinition, to MdlRules` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1256` | match | `GameDefinition, to EntSearch` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1268` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1341` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1352` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1411` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1457` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1467` | let | `GameEdition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1484` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1497` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1563` | compare | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1579` | accessor | `hexen2_state_mut()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1627` | match | `MissionPack` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/load.rs:1726` | match | `GameDefinition` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/map_bsp.rs:67` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/seats.rs:48` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/seats.rs:183` | match | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/seats.rs:185` | compare | `Game` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/seats.rs:256` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/seats.rs:276` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/window.rs:487` | accessor | `quake_world_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/window.rs:1195` | accessor | `hexen2_state()` | outside | choice |
| L7 | qs-game | `crates/qs-game/src/window.rs:1324` | compare | `Look` | outside | look |
| L7 | qs-game | `crates/qs-game/src/window.rs:1913` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/gpu.rs:1518` | match | `ParticleTexture` | outside | look |
| L7 | qs-render | `crates/qs-render/src/gpu.rs:1750` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/gpu.rs:1771` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/hexen2.rs:183` | match | `Turn` | impl | look |
| L7 | qs-render | `crates/qs-render/src/hexen2.rs:226` | match | `SkinUpload, to MdlRules` | impl | look |
| L7 | qs-render | `crates/qs-render/src/hexen2.rs:236` | let | `SkinUpload` | impl | look |
| L7 | qs-render | `crates/qs-render/src/hexen2.rs:254` | match | `SkinUpload` | impl | look |
| L7 | qs-render | `crates/qs-render/src/hexen2.rs:263` | match | `SkinUpload` | impl | look |
| L7 | qs-render | `crates/qs-render/src/hexen2/fonts.rs:57` | match | `Glyphs` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:247` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:266` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:277` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:295` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:299` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:318` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:329` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:341` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:354` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:384` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:395` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:412` | match | `Look, BarLayout` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:461` | compare | `BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:464` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/look.rs:536` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:219` | match | `GlowingColours` | outside | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:304` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:323` | compare | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:341` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:659` | match | `Liquids` | impl | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:1941` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/mesh.rs:1954` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/particles.rs:120` | match | `ParticleTexture` | outside | look |
| L7 | qs-render | `crates/qs-render/src/particles.rs:157` | match | `ParticleTexture` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:727` | match | `ModelGame` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:789` | compare | `ModelGame` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:817` | match | `ModelGame, to SkinUpload` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:899` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:930` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:954` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1173` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1256` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1340` | match | `BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1354` | match | `BarLayout, Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1456` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1628` | compare | `BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1633` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1644` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1653` | match | `BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1658` | match | `Look, to BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1672` | compare | `BarLayout` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1706` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1749` | match | `CrossPixmap` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1783` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1792` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1798` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1876` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/play.rs:1905` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/styles.rs:96` | match | `StyleRates` | outside | look |
| L7 | qs-render | `crates/qs-render/src/surfaces.rs:161` | match | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/surfaces.rs:318` | match | `Look` | impl | look |
| L7 | qs-render | `crates/qs-render/src/surfaces.rs:401` | compare | `Look` | outside | look |
| L7 | qs-render | `crates/qs-render/src/surfaces.rs:413` | compare | `Look` | outside | look |
