# Design

| File | What it is |
| --- | --- |
| [`design-doc.md`](design-doc.md) | The design document (revision 38, 2026-10-15): goals, licensing, architecture, foundations, compiler, engine bridge, agent, UI, map editor, quality, MVP scope, risks |
| [`mockups/`](mockups/) | The approved mockups of the main screens (approved on [#199](https://github.com/quakecstudio/editor/issues/199#issuecomment-6202660819)) |
| [`new-project.md`](new-project.md) | The New Project dialog with the rerelease's add-ons offered under it (L-102): the screen, its exact text and its rules; the app's `new-project-add-ons` snapshot is it as drawn |
| [`usability.md`](usability.md) | The rules every panel follows so no control makes the modder think (UI-24): pick from a known set, show a name with what it names, say what an action will do; checked panel by panel in [`../audits/usability.md`](../audits/usability.md) |
| [`visual.md`](visual.md) | The visual design: colour, type, spacing, icons, motion and window chrome ([ADR-0010](../adr/0010-visual-design.md)) |
| [`semantic-model.md`](semantic-model.md) | How `qc-sema` turns source into definitions, types and diagnostics: the stages, the dialect rules and the module map |
| [`back-end.md`](back-end.md) | How `qc-codegen` turns the checked program into a progs: the typed body it reads, the intermediate layer, its passes, and the steps from today's design ([ADR-0020](../adr/0020-compiler-compatibility-tiers.md)) |
| [`extended-qbsp.md`](extended-qbsp.md) | How `qs-map-bsp`'s extended dialect is ported from ericw-tools' qbsp: the pipeline, the modules by concept, and the order and proof ([ADR-0023](../adr/0023-ericw-tools-porting-upstream.md)) |
| [`navigation.md`](navigation.md) | How the parts of `qs-nav` work together to get a player round a level: a longer example, the words and a map of the modules. The crate's README comes first ([ADR-0036](../adr/0036-one-navigation-system.md)) |
| [`games.md`](games.md) | How the foundations run a second QuakeC game beside Quake, QuakeWorld first: the game definition (`qc_progs::Game`) and what each layer answers for it |
| [`tokens.toml`](tokens.toml) | The theme tokens for dark and light, the single source the UI layer reads; `cargo xtask contrast` checks them against WCAG AA |

The plan in [`../../plan/`](../../plan/README.md) turns the design document into requirements and issues. When the two disagree, fix one of them in the same PR; `plan/check.py` only checks that every requirement is covered, not that the prose still matches.

## Mockups

These are design targets for the UI layer (L7), not screenshots. The app is built to match them on egui, the UI framework [ADR-0003](../adr/0003-ui-framework.md) chose, once the app shell exists ([#73](https://github.com/quakecstudio/editor/issues/73)).

| Image | Shows | Requirements |
| --- | --- | --- |
| [`01-play-loop.png`](mockups/01-play-loop.png) | v1 play loop: code beside the engine, which runs in its own window docked to the right; live entities, read-only properties while playing, a finished agent task, the console, a next-edit suggestion | UI-2, UI-3, UI-5, UI-7, ENG-9, ENG-13 |
| [`02-paused-inspect.png`](mockups/02-paused-inspect.png) | Paused at a breakpoint: editable properties, inline values, call stack, watches, breakpoints, "Ask about this entity" and a hunk to accept or reject | UI-8, UI-9, UI-12, UI-13, AGT-3, ENG-4, ENG-14 |
| [`03-inline-edit.png`](mockups/03-inline-edit.png) | Cmd/Ctrl+K inline edit shown as a diff in place | UI-4, UI-6 |
| [`04-command-palette.png`](mockups/04-command-palette.png) | The command palette over the registry, with command ids and shortcuts | UI-10, PRIN-3 |
| [`05-map-editor.png`](mockups/05-map-editor.png) | Map editor: 3D and top views, map tools, play from here, background full compile, typed entity keys from QuakeC, an unknown-key diagnostic, the texture browser | MAP-1 to MAP-5, MAP-7, MAP-13, MAP-14 |
| [`06-theme-and-chrome.png`](mockups/06-theme-and-chrome.png) | Theme tokens for dark and light with contrast ratios, code colours, type, spacing, and window chrome on macOS, Windows and Linux | UI-14, UI-15, QA-9 |
| [`07-play-options.png`](mockups/07-play-options.png) | The run toolbar's play options (L-86): single player, coop or deathmatch, the players on this computer and the bots, and the second player's own window; the app's `play-options` snapshot matches it | ENG-18 |

The docks and the icon toolbar (P7-15) have no board: Justin approved the app's own snapshots in [`apps/desktop/snapshots/`](../../apps/desktop/snapshots/) as their reference on 2026-11-15, so `shell.png`, `map-editor.png` and the others there supersede the boards' panel tabs and text toolbar.

The embedded game view (ENG-10) is post-MVP and is deliberately not in the v1 mockups.

The toolbar shows the preview host as a status, with no engine picker, and the palette has no "choose the engine" command: the IDE runs only its own preview host ([ADR-0005](../adr/0005-default-preview-target.md)). Boards 01 to 04 were re-exported from their sources with only that change.

### Design language

Warm graphite surfaces with one ember accent, IBM Plex Sans and JetBrains Mono, one dense layout and native window chrome. [`visual.md`](visual.md) describes it in full and [`tokens.toml`](tokens.toml) holds the values.

### Sources

`mockups/source/` holds each board as a `.dc.html` file and the SVG drawings they use. They open in a browser as plain HTML (the `support.js` they reference is the design canvas's runtime and is not needed to view them). The editable originals are in the "QuakeC Studio mockups" design canvas on claude.ai, which is private to Justin until shared.

To regenerate the PNGs after editing a source file, open it in a browser at the board's size (1920x1080 for the play loop, 1440x660 for the theme board and the play options, 1440x900 for the rest) and take a screenshot.
