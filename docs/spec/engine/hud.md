# The status bar and the screen's text

Prefix: `HUD` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes these, as implemented by `WinQuake/sbar.c` and `screen.c` in
[id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`:

- the status bar and the inventory bar above it;
- the frag list and the scoreboards;
- the intermission and finale overlays;
- the text printed in the centre of the screen.

To be implemented by the preview host's client (P3-26, #240). The rerelease draws its text through
the localization of RRE-1.

Positions are in the 320 by 200 coordinates of the pictures in `gfx.wad` (WAD-3). The bar is drawn
`HUD_SBAR_HEIGHT` pixels above the bottom of the screen. On a screen wider than 320 pixels it is
centred, `(width - 320) / 2` from the left. In deathmatch it stays at the left instead. Numbers are
the `num_0` to `num_9` and `num_minus` pictures (24 pixels wide), or the red `anum_` set when
`color` is 1. `sb_lines` is how many rows of the bar the view size leaves: 24 shows the bar alone
and more shows the inventory too.

## HUD-1 The status bar

**Source:** `WinQuake/sbar.c`, `Sbar_Draw`, `Sbar_DrawInventory`, `Sbar_DrawFace`,
`Sbar_DrawNum`, `Sbar_itoa`, `Sbar_Init`, `Sbar_DrawCharacter`; `WinQuake/gl_draw.c`,
`Draw_Character`.

### Behaviour

- **HUD-1.1** Nothing is drawn while the console fills the screen. With more than 24 lines the
  inventory (HUD-1.4) is drawn, and the frag list (HUD-1.5) when `maxclients` is not 1. What is
  drawn depends on the state:
  - With the scores shown (`+showscores`) or `STAT_HEALTH` at or below 0, the `scorebar` picture and
    the scoreboard (HUD-2) replace the bar.
  - Otherwise, with any lines, the `sbar` picture is drawn. Over it go the armour, the face, the
    health, the ammo icon and the ammo count.
- **HUD-1.2** Armour:
  - With `IT_INVULNERABILITY`: the number 666 at (24, 0) in red and the `disc` picture at (0, 0).
  - Else: `STAT_ARMOR` at (24, 0), red when 25 or less. The `sb_armor3`, `sb_armor2` or `sb_armor1`
    picture is at (0, 0), by the first of `IT_ARMOR3`, `IT_ARMOR2`, `IT_ARMOR1` set.

  Health: `STAT_HEALTH` at (136, 0), red when 25 or less. The ammo icon at (224, 0) is `sb_shells`,
  `sb_nails`, `sb_rocket` or `sb_cells` by the first of `IT_SHELLS`, `IT_NAILS`, `IT_ROCKETS`,
  `IT_CELLS` set; `STAT_AMMO` at (248, 0), red when 10 or less. Rogue's items read its `RIT_` bits
  and its own pictures instead (HUD-5.3), and Hipnotic draws its two keys at (209, 3) and (209, 12)
  (HUD-4.1).
- **HUD-1.3** The face at (112, 0): `face_inv2` with both `IT_INVISIBILITY` and
  `IT_INVULNERABILITY`, else `face_quad` with `IT_QUAD`, `face_invis` with
  `IT_INVISIBILITY`, `face_invul2` with `IT_INVULNERABILITY`; otherwise `face<n>` with
  `n = 5 - f` for `f = 4` at health 100 or more and `health / 20` below, and the pain face
  `face_p<n>` while `cl.time <= faceanimtime` (VIEW-4.1). Rogue's team modes (teamplay 4 to
  6) draw a team border and the frags there instead (HUD-5.4).
- **HUD-1.4** The inventory at 24 pixels above the bar:
  - The `ibar` picture.
  - For each weapon bit `IT_SHOTGUN << i` (`i` 0 to 6) that is set, a picture at (`i * 24`, -16). It
    is `inva<k>_<weapon>` with `k = flashon - 1` while `flashon = (int) ((cl.time -
    item_gettime[i]) * 10)` is below 10, where the drawn frame is `(flashon % 5) + 2`. Otherwise it
    is `inv2_<weapon>` when it is the active weapon, else `inv_<weapon>`.
  - The four ammo counts `STAT_SHELLS` to `STAT_CELLS`, as three right-aligned digits of the small
    yellow font (character `18 + digit`) at `((6 * i + d + 1) * 8 - 2, -24)`, spaces not drawn.
  - The items `sb_key1`, `sb_key2`, `sb_invis`, `sb_invuln`, `sb_suit`, `sb_quad` for the bits 17 to
    22 at (`192 + i * 16`, -16).
  - The sigils for bits 28 to 31 at (`288 + i * 8`, -16).
- **HUD-1.5** The frag list draws up to four clients sorted by frags, descending (a stable bubble
  sort, ties in slot order). For each it draws:
  - a top and bottom colour block (CLIENT-1.6's rows, `Sbar_ColorForMap` adding 8), 28 by 4 and 28
    by 3 pixels, at `(x * 8 + 10, height - HUD_SBAR_HEIGHT - 23)`;
  - the frags as three characters at `((x + 1) * 8, -24)`, the local client's bracketed by
    characters 16 and 17.

  `x` starts at 23 and grows by 4 per client.
- **HUD-1.6** `Sbar_DrawNum (x, y, num, digits, color)` draws `num` as decimal digits, a
  `-` as the minus picture, keeping the last `digits` digits of a longer number and
  right-aligning a shorter one by 24 pixels per missing digit.
- **HUD-1.7** `Draw_Character` (`WinQuake/gl_draw.c`) draws any character of the screen's
  text, the bar's included: it skips "`if (y <= -8) return; // totally off screen`" and a
  space (`if (num == 32) return;`), the y in the coordinates of the layer it draws on. The
  bar's characters reach it through `Sbar_DrawCharacter`, which moves them onto that layer
  first. id's draws on its one 2D layer, `Draw_Character ( x + ((vid.width - 320)>>1) + 4 ,
  y + vid.height-SBAR_HEIGHT, num)` (without the centring in deathmatch), so the test is the
  screen's y. QuakeSpasm (`Quake/sbar.c` and `Quake/gl_draw.c` at
  `sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`) tests the y of the canvas
  `GL_SetCanvas` set (REND-13.7), and its `Sbar_DrawCharacter` draws at `y + 24` on the bar's
  canvas, 48 high. Either way the inventory row's characters at the bar's y -24 are drawn.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `HUD_SBAR_HEIGHT` | 24 | `sbar.h`, `SBAR_HEIGHT` |
| `HUD_NUM_WIDTH` | 24 | `sbar.c`, `Sbar_DrawNum` |
| `HUD_LOW_ARMOR` | 25 | `sbar.c`, `Sbar_Draw` |
| `HUD_LOW_HEALTH` | 25 | `sbar.c`, `Sbar_Draw` |
| `HUD_LOW_AMMO` | 10 | `sbar.c`, `Sbar_Draw` |
| `HUD_FLASH_FRAMES` | 10 | `sbar.c`, `Sbar_DrawInventory` |

## HUD-2 Scoreboards and overlays

**Source:** `WinQuake/sbar.c`, `Sbar_SoloScoreboard`, `Sbar_DrawScoreboard`,
`Sbar_DeathmatchOverlay`, `Sbar_IntermissionOverlay`, `Sbar_FinaleOverlay`,
`Sbar_SortFrags`.

### Behaviour

- **HUD-2.1** The solo scoreboard prints `Monsters:%3i /%3i` (`STAT_MONSTERS`,
  `STAT_TOTALMONSTERS`) at (8, 4), `Secrets :%3i /%3i` at (8, 12), `Time :%3i:%i%i` of
  `cl.time` as minutes, tens and units at (184, 4), and the level name centred on 232 at
  (232 - 4 * length, 12). In deathmatch the deathmatch overlay follows.
- **HUD-2.2** The deathmatch overlay draws `gfx/ranking.lmp` centred at y 8 and every client with a
  name, sorted by frags:
  - colour blocks 40 by 4 at `(80, 40 + 10 * i)` (plus the centring offset);
  - the frags as three characters from x 88;
  - character 12 before the local client;
  - the name from x 144.
- **HUD-2.3** The intermission overlay (not deathmatch) draws:
  - `gfx/complete.lmp` at (64, 24) and `gfx/inter.lmp` at (0, 56);
  - `completed_time` as minutes at (160, 64), with the colon and two second digits at 234, 246 and
    266;
  - the secrets found and total at (160, 104) and (240, 104), with the slash at 232;
  - the monsters at y 144 the same way.

  In deathmatch HUD-2.2 is drawn instead. The finale draws `gfx/finale.lmp` centred at y 16.

## HUD-3 Centre print

**Source:** `WinQuake/screen.c`, `SCR_CenterPrint`, `SCR_DrawCenterString`,
`SCR_CheckDrawCenterString`.

### Behaviour

- **HUD-3.1** `SCR_CenterPrint (str)` keeps `str` (at most 1023 bytes), sets
  `centertime_off = scr_centertime` and `centertime_start = cl.time`, and counts its lines
  (one more per `\n`).
- **HUD-3.2** Each frame `centertime_off` loses `frametime`; the text is drawn while it is
  above 0 or an intermission is on, and only while the game has the keys. Each line is at
  most 40 characters, centred (`x = (width - 8 * length) / 2`), 8 pixels per row from
  `y = 0.35 * height` for up to four lines and `y = 48` for more.
- **HUD-3.3** During an intermission the characters appear one at a time: `remaining =
  (int) (scr_printspeed * (cl.time - centertime_start))`, and `remaining + 1` characters are
  drawn, since the count is tested after each character is drawn (`if (!remaining--)
  return`), so the first appears at once.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `HUD_CENTERTIME` | 2 | `screen.c`, `scr_centertime` default (seconds) |
| `HUD_PRINTSPEED` | 8 | `screen.c`, `scr_printspeed` default (characters per second) |
| `HUD_CENTER_LINE_LENGTH` | 40 | `screen.c`, `SCR_DrawCenterString` |

## HUD-4 Hipnotic's status bar

**Source:** `WinQuake/sbar.c`, `Sbar_Init`, `Sbar_DrawInventory`, `Sbar_Draw`, each where it
tests `hipnotic`; `WinQuake/quakedef.h`, the `HIT_` bits. The game is Hipnotic's as
CLIENT-3.4 chooses it. Positions are the bar's, as HUD-1's.

### Behaviour

- **HUD-4.1** After the `sbar` picture, before the armour, the keys are drawn on the bar:
  `sb_key1` at (209, 3) with `IT_KEY1` and `sb_key2` at (209, 12) with `IT_KEY2`. The
  inventory's items (HUD-1.4) leave out the first two, the keys (`if (!hipnotic || (i>1))`);
  the other four stay where they are.
- **HUD-4.2** After the seven weapons, `hipweapons` is `{HIT_LASER_CANNON_BIT,
  HIT_MJOLNIR_BIT, 4, HIT_PROXIMITY_GUN_BIT}`, bits 23, 7, 4 and 16. For each bit `b` set in
  `cl.items`, the frame `flashon` is HUD-1.4's, read from `item_gettime[b]` and compared with
  `1 << b` for the active weapon, and the picture is `hsb_weapons[flashon][column]`: `inv_`,
  `inv2_` or `inva1_` to `inva5_` of `laser`, `mjolnir`, `gren_prox`, `prox_gren` or
  `prox`, columns 0 to 4. The laser cannon (entry 0) and Mjolnir (entry 1) are drawn at
  (`176 + i * 24`, -16), their own columns.
- **HUD-4.3** The grenade launcher (entry 2) and the proximity gun (entry 3) share the
  grenade launcher's slot at (96, -16), over the launcher's own picture of HUD-1.4. With the
  proximity gun (`HIT_PROXIMITY_GUN`) also held and a `flashon` not 0, the launcher draws
  `gren_prox` in its frame and marks `grenadeflashing`; else it adds nothing. The proximity
  gun then draws, with `IT_GRENADE_LAUNCHER` held, nothing when `grenadeflashing` is set,
  `prox_gren` in its frame when its `flashon` is not 0, and `inv_prox_gren` otherwise;
  without the launcher, `prox` in its frame.
- **HUD-4.4** Bits 24 and 25 (`1<<(24+i)`) draw `sb_wsuit` and `sb_eshld` at
  (`288 + i * 16`, -16), each while it is held. These are the bits `Sbar_DrawInventory`
  reads; `quakedef.h`'s `HIT_WETSUIT` and `HIT_EMPATHY_SHIELDS` are bits 25 and 26, which
  it does not. The sigils of HUD-1.4 are still
  drawn after them, over the same columns.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `HIT_PROXIMITY_GUN_BIT` | 16 | `quakedef.h` |
| `HIT_MJOLNIR_BIT` | 7 | `quakedef.h` |
| `HIT_LASER_CANNON_BIT` | 23 | `quakedef.h` |
| `HIT_WETSUIT`, `HIT_EMPATHY_SHIELDS` | `1 << 25`, `1 << 26` | `quakedef.h`, `(1<<(23+2))`, `(1<<(23+3))`; not read by `Sbar_DrawInventory` (HUD-4.4) |

## HUD-5 Rogue's status bar

**Source:** `WinQuake/sbar.c`, `Sbar_Init`, `Sbar_DrawInventory`, `Sbar_DrawFace`,
`Sbar_Draw`, each where it tests `rogue`; `WinQuake/quakedef.h`, the `RIT_` bits. The game
is Rogue's as CLIENT-3.4 chooses it.

### Behaviour

- **HUD-5.1** The inventory bar is `r_invbar1` when `STAT_ACTIVEWEAPON >= RIT_LAVA_NAILGUN` (4096),
  a signed comparison, and `r_invbar2` otherwise, in place of `ibar`. A Rogue weapon is drawn after
  the weapons of HUD-1.4, over the plain weapon there, while the active weapon is at least
  `RIT_LAVA_NAILGUN`. It is the one of `RIT_LAVA_NAILGUN << i` (`i` 0 to 4) that equals the active
  weapon. It is drawn at (`(i + 2) * 24`, -16) as `r_lava`, `r_superlava`, `r_gren`, `r_multirock`
  or `r_plasma`. An active weapon equal to none of them draws none.
- **HUD-5.2** In place of the sigils, bits 29 and 30 (`RIT_SHIELD` and `RIT_ANTIGRAV`) draw
  `r_shield1` and `r_agrav1` at (`288 + i * 16`, -16), each while it is held.
- **HUD-5.3** The armour picture is `sb_armor3`, `sb_armor2` or `sb_armor1` by the first of
  `RIT_ARMOR3`, `RIT_ARMOR2`, `RIT_ARMOR1` set. The ammo icon is the first set of
  `RIT_SHELLS` (`sb_shells`), `RIT_NAILS` (`sb_nails`), `RIT_ROCKETS` (`sb_rocket`),
  `RIT_CELLS` (`sb_cells`), `RIT_LAVA_NAILS` (`r_ammolava`), `RIT_PLASMA_AMMO`
  (`r_ammomulti`) and `RIT_MULTI_ROCKETS` (`r_ammoplasma`): `Sbar_Init` loads `rsb_ammo` as
  lava, multi, plasma and `Sbar_Draw` indexes it as lava, plasma, multi, so the plasma's and
  the multi-rockets' pictures are swapped, as Ironwail's `sbar.c` still draws them.
- **HUD-5.4** With more than one client and `teamplay` above 3 and below 7, the face is replaced:
  These are drawn in order:
  - `r_teambord` at (112, 0);
  - the viewer's (`cl.viewentity - 1`) shirt and trousers rows (`Sbar_ColorForMap` of HUD-1.5), as
    fills 22 by 9 at (113, 3) and (113, 12) on the bar;
  - the viewer's frags as `%3i` at x 109, 116 and 123, y 3, through `Sbar_DrawCharacter`.

  When the shirt's colour is 8 (row 0) each character but a space is drawn as `18 + c - '0'` in the
  small yellow digits, so a `-` is character 15; otherwise all three are drawn as they are, spaces
  too. `teamplay` is the server's variable, which the client reads as id's single process does.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `RIT_SHELLS` .. `RIT_CELLS` | 128, 256, 512, 1024 | `quakedef.h` |
| `RIT_LAVA_NAILGUN` | 4096 | `quakedef.h` |
| `RIT_ARMOR1` .. `RIT_ARMOR3` | `1 << 23` .. `1 << 25` | `quakedef.h` |
| `RIT_LAVA_NAILS`, `RIT_PLASMA_AMMO`, `RIT_MULTI_ROCKETS` | `1 << 26`, `1 << 27`, `1 << 28` | `quakedef.h` |
| `RIT_SHIELD`, `RIT_ANTIGRAV` | `1 << 29`, `1 << 30` | `quakedef.h` |

## HUD-6 What the screen draws

**Source:** `WinQuake/screen.c`, `SCR_UpdateScreen`, `SCR_CheckDrawCenterString`,
`SCR_DrawCenterString`, `SCR_BeginLoadingPlaque`.

### Behaviour

- **HUD-6.1** After the view, `SCR_UpdateScreen` draws the 2D layer by one branch of "`else if
  (cl.intermission == 1 && key_dest == key_game) { Sbar_IntermissionOverlay (); } else if
  (cl.intermission == 2 && key_dest == key_game) { Sbar_FinaleOverlay (); SCR_CheckDrawCenterString
  (); } else if (cl.intermission == 3 && key_dest == key_game) { SCR_CheckDrawCenterString (); }
  else { ... SCR_CheckDrawCenterString (); Sbar_Draw (); ... }`", after the modal dialog's
  (MENU-3.2) and the loading plaque's branches. So with the keys the game's:
  - The level's end draws its overlay (HUD-2.3) and no centre print.
  - The finale draws its picture and the centre print.
  - A cutscene draws the centre print alone.
  - Any other frame draws the centre print and the bar.

  With the keys the console's or the menu's, the last branch is taken whatever the intermission.
  `SCR_CheckDrawCenterString` then returns before drawing ("`if (key_dest != key_game) return;`").
  So the bar is drawn and no centre print. The level's end does not take `frametime` off the centre
  print's time (HUD-3.2). No frame can see this. The typed-out print of an intermission does not
  read that time. The level's end lasts until the next level loads, when `SCR_BeginLoadingPlaque`
  sets "`scr_centertime_off = 0;`". So the time is taken off every frame here.
- **HUD-6.2** The centre print is laid out on the screen it is drawn on, as
  `SCR_DrawCenterString` reads it as it draws: "`y = vid.height*0.35;`" and
  "`x = (vid.width - l*8)/2;`". A centre print read while the screen had another size is
  placed on the screen of the frame that draws it.
