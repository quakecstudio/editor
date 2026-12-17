# The New Project dialog and the add-ons

How the New Project dialog (L-28) offers the starters of the rerelease's five add-ons (L-102,
QA-12), which `project.new` and `quakec-ide new` already make (L-95). The app's
`new-project-add-ons` snapshot is this screen as drawn:
[`apps/desktop/snapshots/new-project-add-ons.png`](../../apps/desktop/snapshots/new-project-add-ons.png).

Since L-182 the dialog lists four games, each with the install it plays from, and a project
that opens without saying its game asks for it: both are drawn at the end of this page.

## Prior art

An add-on is a second choice that only makes sense inside the first. TrenchBroom asks for the
game when a map is made and sets the mods it is built on apart from that, in the map's own
settings; id's tools have no such dialog. So the dialog keeps its first question and its two
answers as they were, and the add-ons are a second question that appears under the rerelease,
the one game they belong to.

## The screen

With the rerelease marked and game data whose rerelease has add-ons:

```
New project

Which game is the mod for?

( ) Original Quake
      Starts from id's QuakeC 1.01.
(o) Quake rerelease (2021)
      Starts from the rerelease's QuakeC.

      Built on
      (o) The game alone
      ( ) Scourge of Armagon
      ( ) Dissolution of Eternity
      ( ) Dimension of the Machine
      ( ) Dawn of the Machine
      ( ) Capture the Flag
      An add-on's mod starts from its QuakeC and plays over it.

[Cancel] [Choose Folder...]
```

With the original game marked, or when the game data's rerelease has no add-on, the dialog is
the L-28 one: the "Built on" question and its note are not drawn, so a modder with no add-ons
is asked nothing new.

## The rules

1. **Only what the machine has.** An add-on is offered when the game data's rerelease has its folder
   with a `pak0.pak` (`hipnotic`, `rogue`, `mg1`, `mg3`, `ctf`, in any letter case). The game data
   is the chosen game folder or, with none chosen, every install found. That is because a project
   built on an add-on plays over the first install that has it (PRJ-2.14). An add-on the install
   lacks is not listed, greyed or explained; it simply is not there.
2. **The modder's words.** Each add-on is named as the game names it, never by its folder.
3. **The rerelease stays one answer.** "Quake rerelease (2021)" is marked whichever of its
   starters is chosen. Clicking it again keeps the add-on chosen; clicking "Original Quake"
   chooses id's starter and hides the add-ons. "The game alone" is chosen to begin with, as it
   was before the add-ons were offered.
4. **The order.** The add-ons are listed in the order `Template::ALL` and `project.new` give
   them: the two mission packs, the two Machine games, then Capture the Flag.
5. **Choose Folder makes the starter marked**, as before: `project.new` with the add-on's
   template, which names the add-on as the project's base.

## Four games and their installs (L-182)

The dialog lists every game a project can be for. Each says what it starts from and which
install it plays from, as TrenchBroom's game list shows each game's path, with a button to
change that install (or choose one when none is found). QuakeWorld and Hexen II have no
starter: they make an empty project whose `quakec.toml` names the game. Every project made
writes its `game` (PRJ-2.24). The app's `new-project` snapshot is this screen:
[`apps/desktop/snapshots/new-project.png`](../../apps/desktop/snapshots/new-project.png).

```
New project

Which game is the mod for?

(o) Original Quake
      Starts from id's QuakeC 1.01.
      Plays from /Games/Quake [Change...]
( ) Quake rerelease (2021)
      Starts from the rerelease's QuakeC.
      Plays from /Games/Quake [Change...]
( ) QuakeWorld
      Starts empty, with a progs.src that writes qwprogs.dat.
      Plays from /Games/Quake [Change...]
( ) Hexen II
      Starts empty, with a progs.src that writes progs.dat.
      No install found [Choose...]

[Cancel] [Choose Folder...]
```

The original game, the rerelease and QuakeWorld share Quake's install (`game.folder`); Hexen II
has its own (`game.hexen2_folder`, PRJ-3.14). A folder chosen with Change or Choose is kept as
the install of the title it holds, whichever row's button chose it.

## Asking the game of a project that does not say (L-182)

When the user opens a project whose `quakec.toml` does not state a module's game, or a folder
with no `quakec.toml`, the app asks once, as TrenchBroom asks for the game of a map it cannot
tell. Each module whose game is guessed is listed with the guess chosen. Save writes the answers
into `quakec.toml`, making one for a project without (PRJ-2.23); Not now writes nothing, and the
project asks again the next time it is opened. A project the agent or an MCP client opens is
not asked about. The app's `game-question` snapshot is this screen:
[`apps/desktop/snapshots/game-question.png`](../../apps/desktop/snapshots/game-question.png).

```
Which game does this project play?

The project does not say, so this is a guess from its files. Your answer is saved in
quakec.toml and not asked again.

progs
(o) Quake  ( ) QuakeWorld  ( ) Hexen II

[Not now] [Save to quakec.toml]
```

The toolbar's module picker names each module with its game, "lan - QuakeWorld", and adds
"(guessed)" while `quakec.toml` does not state it.
