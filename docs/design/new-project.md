# The New Project dialog and the add-ons

How the New Project dialog (L-28) offers the starters of the rerelease's five add-ons (L-102,
QA-12), which `project.new` and `quakec-ide new` already make (L-95). The app's
`new-project-add-ons` snapshot is this screen as drawn:
[`apps/desktop/snapshots/new-project-add-ons.png`](../../apps/desktop/snapshots/new-project-add-ons.png).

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

1. **Only what the machine has.** An add-on is offered when the game data's rerelease has its
   folder with a `pak0.pak` (`hipnotic`, `rogue`, `mg1`, `mg3`, `ctf`, in any letter case):
   the chosen game folder, or with none every install found, since a project built on an add-on
   plays over the first install that has it (PRJ-2.14). An add-on the install lacks is not
   listed, greyed or explained; it simply is not there.
2. **The modder's words.** Each add-on is named as the game names it, never by its folder.
3. **The rerelease stays one answer.** "Quake rerelease (2021)" is marked whichever of its
   starters is chosen. Clicking it again keeps the add-on chosen; clicking "Original Quake"
   chooses id's starter and hides the add-ons. "The game alone" is chosen to begin with, as it
   was before the add-ons were offered.
4. **The order.** The add-ons are listed in the order `Template::ALL` and `project.new` give
   them: the two mission packs, the two Machine games, then Capture the Flag.
5. **Choose Folder makes the starter marked**, as before: `project.new` with the add-on's
   template, which names the add-on as the project's base.
