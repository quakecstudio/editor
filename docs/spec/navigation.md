# Navigation

Prefix: `NAV` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how a player gets round a level: a bot, an agent and the smoke test's player alike
([ADR-0036](../adr/0036-one-navigation-system.md)). It is this project's design, not engine
behaviour. The prior art is Quake III Arena's Area Awareness System
(`id-Software/Quake-III-Arena@dbe4ddb10315479fc00086f08e25d968b4b43c49`, `code/bspc/` and
`code/botlib/`), which cuts a level into areas and links them by moves. Implemented by `qs-nav`.

## NAV-1 Areas

**Source:** this design, after `code/bspc/aas_create.c` (`AAS_Create`).

### Behaviour

- **NAV-1.1** The areas of a level are the leaves of its world's hull 1 that are not
  `CONTENTS_SOLID`. That is the hull a player moves in (WORLD-1.2, WORLD-1.4). Quake III makes such a tree for
  its areas: it expands each brush by the player's box (`AAS_ExpandMapBrush`). A Quake map's hull 1
  was expanded so by `qbsp`. Each area is convex, so a player in it goes to any other point of it in a
  straight line.
- **NAV-1.2** A point is in the area of the leaf that `SV_HullPointContents` comes to from the
  player's origin there (WORLD-2.1). A point in solid is in no area.
- **NAV-1.3** A floor of an area is where the area is over a plane of the hull and solid is under it,
  and the plane's normal, on the area's side, points up by more than 0.7, as a player stands on no
  steeper one (PHYS-7.2). Its corners are where the player's origin is as it stands there, not where
  its feet are.
- **NAV-1.4** What a player falling from a point stops on is the first solid straight below its
  origin in hull 1. In a point in solid it falls nowhere.
- **NAV-1.5** A map with no hull 1, or whose clipnodes are no tree, has no areas. Neither has one
  whose floors come to more than 4,000,000 pieces.
