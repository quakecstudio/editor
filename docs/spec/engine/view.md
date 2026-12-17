# The view

Prefix: `VIEW` (registered in [`../README.md`](../README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes where the player's eye and weapon are drawn from and the colour the screen is tinted with,
as implemented by `WinQuake/view.c` in [id-Software/Quake](https://github.com/id-Software/Quake) at
commit `bf4ac424ce754894ac8f1dae6a3981954bc9852d`:

- roll from sideways movement, bobbing and pitch drift;
- damage kicks, idle sway and the stepping smoothing;
- the intermission view;
- the palette blends for water, damage, bonus items and powerups.

The GLQuake path (`#ifdef GLQUAKE`) is the one described where the two differ, since the preview
host draws through the GPU and blends the view as GLQuake does; the software path's palette shifting
is noted where it differs. To be implemented by the preview host's client (P3-26, #240).

`cl.time` is the client's clock, `frametime` is `host_frametime`, and `cl.viewangles` are the
player's input angles in degrees (`PITCH` 0, `YAW` 1, `ROLL` 2). The view entity is
`cl_entities[cl.viewentity]`, the player's own entity as the server last sent it; the weapon is
`cl.viewent`. A setting named below is a cvar read by name each frame (VIEW-6.2); the value
given is its default. QuakeWorld's view (`QW/client/view.c` at the same commit), where it
differs, is VIEW-5; the screen's part, `SCR_CalcRefdef` and the crosshair, is VIEW-6.

## VIEW-1 Roll and bob

**Source:** `WinQuake/view.c`, `V_CalcRoll`, `V_CalcBob`.

### Behaviour

- **VIEW-1.1** `V_CalcRoll (angles, velocity)`: `side = velocity . right` of `angles`'
  right vector (the same `AngleVectors` as the server, PHYS-8); the sign is -1 when `side < 0`
  and 1 otherwise, and `side` becomes its absolute value. The roll is `sign * cl_rollangle *
  side / cl_rollspeed` while `side < cl_rollspeed`, and `sign * cl_rollangle` from there.
  The server calls it too, for the player's `angles[ROLL]` (PHYS-8); the client adds it to the
  view (VIEW-3.2).
- **VIEW-1.2** `V_CalcBob`: `cycle = (cl.time - (int) (cl.time / cl_bobcycle) * cl_bobcycle)
  / cl_bobcycle`, the fraction of the current bob cycle; for `cycle < cl_bobup` it is `pi *
  cycle / cl_bobup`, else `pi + pi * (cycle - cl_bobup) / (1 - cl_bobup)`. `bob = |velocity
  xy| * cl_bob`, then `bob * 0.3 + bob * 0.7 * sin (cycle)`, clamped to at most 4 and at least
  -7. `velocity` is `cl.velocity`, the player's velocity as the server last sent it.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIEW_ROLLSPEED` | 200 | `view.c`, `cl_rollspeed` default |
| `VIEW_ROLLANGLE` | 2.0 | `view.c`, `cl_rollangle` default |
| `VIEW_BOB` | 0.02 | `view.c`, `cl_bob` default |
| `VIEW_BOBCYCLE` | 0.6 | `view.c`, `cl_bobcycle` default |
| `VIEW_BOBUP` | 0.5 | `view.c`, `cl_bobup` default |
| `VIEW_BOB_MAX` | 4 | `view.c`, `V_CalcBob` |
| `VIEW_BOB_MIN` | -7 | `view.c`, `V_CalcBob` |

## VIEW-2 Pitch drift

**Source:** `WinQuake/view.c`, `V_StartPitchDrift`, `V_StopPitchDrift`, `V_DriftPitch`.

The view pitch drifts back toward `cl.idealpitch`, the pitch the server sends with the client
data (CLIENT-3), when the player runs forward without looking up or down.

### Behaviour

- **VIEW-2.1** `V_StartPitchDrift` does nothing when `cl.laststop == cl.time` ("something
  else is keeping it from drifting"); otherwise, when `cl.nodrift` is set or `cl.pitchvel` is
  0, it sets `pitchvel = v_centerspeed`, clears `nodrift` and sets `driftmove = 0`.
  `V_StopPitchDrift` sets `laststop = cl.time`, `nodrift` and `pitchvel = 0`. The `centerview`
  command starts the drift; looking with the keys or the mouse stops it (`cl_input.c`,
  not described).
- **VIEW-2.2** `V_DriftPitch`, each frame before the view is built: while the player is not on
  the ground, or noclipping, or a demo plays, `driftmove = 0` and `pitchvel = 0` and nothing
  drifts. With `nodrift` set, `driftmove` is 0 when `|cl.cmd.forwardmove| < cl_forwardspeed`
  and grows by `frametime` otherwise, and when it passes `v_centermove` the drift starts
  (VIEW-2.1); nothing moves this frame.
- **VIEW-2.3** Otherwise `delta = idealpitch - viewangles[PITCH]`; 0 sets `pitchvel = 0`.
  Else `move = frametime * pitchvel`, `pitchvel += frametime * v_centerspeed`, and the pitch
  moves toward `idealpitch` by `move`, by `|delta|` with `pitchvel = 0` when `move` would
  overshoot.
- **VIEW-2.4** `CL_ClearState`'s `memset (&cl, 0, sizeof(cl))` leaves `cl.nodrift` false, so a
  new client drifts from its first frame, before any `centerview`; only `V_StopPitchDrift`
  (looking with the keys or the mouse) sets it.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIEW_CENTERMOVE` | 0.15 | `view.c`, `v_centermove` default |
| `VIEW_CENTERSPEED` | 500 | `view.c`, `v_centerspeed` default |
| `VIEW_FORWARDSPEED` | 200 | `cl_input.c`, `cl_forwardspeed` default |

## VIEW-3 The eye and the weapon

**Source:** `WinQuake/view.c`, `V_CalcRefdef`, `V_CalcViewRoll`, `V_AddIdle`,
`V_BoundOffsets`, `CalcGunAngle`, `V_CalcIntermissionRefdef`, `V_RenderView`.

### Behaviour

- **VIEW-3.1** Each frame that is not an intermission and not paused, the view is built from the
  view entity:
  - The entity's `angles[YAW]` is set to `viewangles[YAW]` and its `angles[PITCH]` to
    `-viewangles[PITCH]` ("the model should face").
  - `bob` is VIEW-1.2.
  - The eye is `origin + (0, 0, viewheight + bob) + (1/32, 1/32, 1/32)` ("never let it sit exactly
    on a node line"), where `viewheight` is the client data's.
  - The view angles are `viewangles`.
- **VIEW-3.2** `V_CalcViewRoll` adds VIEW-1.1 of the view entity's angles and `cl.velocity` to
  the view roll. While a damage kick is pending (`v_dmg_time > 0`), roll gets `v_dmg_time /
  v_kicktime * v_dmg_roll` and pitch `v_dmg_time / v_kicktime * v_dmg_pitch`, and
  `v_dmg_time` loses `frametime`. When `STAT_HEALTH` is 0 or less the roll is 80 ("dead view
  angle") and nothing else is added.
- **VIEW-3.3** `V_AddIdle` adds `v_idlescale * sin (cl.time * cycle) * level` to each of roll,
  pitch and yaw with that angle's `v_i<angle>_cycle` and `v_i<angle>_level`; `v_idlescale`
  is 0 by default, so nothing moves outside the intermission.
- **VIEW-3.4** The eye then moves by `scr_ofsx * forward + scr_ofsy * right + scr_ofsz * up` of the
  entity's angles with the pitch negated (0 by default, and forced to 0 with more than one client).
  `V_BoundOffsets` then clamps it to within 14 units of the entity's origin on x and y, and from 22
  below to 30 above on z.
- **VIEW-3.5** The weapon's angles start as `viewangles`. `CalcGunAngle` then sets its yaw to
  `viewangles[YAW] + yaw` and its pitch to `-(viewangles[PITCH] + pitch)`. `yaw` and `pitch` are the
  smoothed gun lag:
  - Each frame the target lag is 0 for both (the code computes `angledelta (yaw - yaw) * 0.4` and
    the same for pitch, which is 0), clamped to plus or minus 10.
  - The lag moves from its previous value toward the target by at most `frametime * 20`.

  So the gun swings back to the view angles at 20 degrees per second after any lag. Then each of the
  weapon's roll, pitch and yaw loses the VIEW-3.3 idle term.
- **VIEW-3.6** The weapon's origin is the entity's `origin + (0, 0, viewheight)`, plus
  `forward * bob * 0.4` (the forward of VIEW-3.4's angles) and `bob` on z, plus 1 on z at
  `scr_viewsize` 110, 2 at 100, 1 at 90 and 0.5 at 80. Its model is
  `model_precache[STAT_WEAPON]`, its frame `STAT_WEAPONFRAME`; then `cl.punchangle` (the
  client data's `punchangle`) is added to the view angles.
- **VIEW-3.7** Stepping is smoothed: while the player is on the ground and the entity's z
  rose above the remembered `oldz`, `oldz` rises by `steptime * 80` (with `steptime =
  cl.time - cl.oldtime`, at least 0), never above the entity's z and never more than 12 below it,
  and both the eye and the weapon drop by `origin.z - oldz`; otherwise `oldz` is the entity's z.
- **VIEW-3.8** During an intermission the eye is the view entity's origin and the view
  angles its angles, the weapon has no model, and VIEW-3.3 runs with `v_idlescale` 1.
- **VIEW-3.9** The view is not built while `con_forcedup` (the console covers the screen
  before a map is loaded); while paused the previous view stands.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIEW_KICKTIME` | 0.5 | `view.c`, `v_kicktime` default |
| `VIEW_KICKROLL` | 0.6 | `view.c`, `v_kickroll` default |
| `VIEW_KICKPITCH` | 0.6 | `view.c`, `v_kickpitch` default |
| `VIEW_IYAW_CYCLE` | 2 | `view.c`, `v_iyaw_cycle` default |
| `VIEW_IROLL_CYCLE` | 0.5 | `view.c`, `v_iroll_cycle` default |
| `VIEW_IPITCH_CYCLE` | 1 | `view.c`, `v_ipitch_cycle` default |
| `VIEW_IYAW_LEVEL` | 0.3 | `view.c`, `v_iyaw_level` default |
| `VIEW_IROLL_LEVEL` | 0.1 | `view.c`, `v_iroll_level` default |
| `VIEW_IPITCH_LEVEL` | 0.3 | `view.c`, `v_ipitch_level` default |
| `VIEW_IDLESCALE` | 0 | `view.c`, `v_idlescale` default |
| `VIEW_DEAD_ROLL` | 80 | `view.c`, `V_CalcViewRoll` |
| `VIEW_OFFSET_XY` | 14 | `view.c`, `V_BoundOffsets` |
| `VIEW_OFFSET_DOWN` | 22 | `view.c`, `V_BoundOffsets` |
| `VIEW_OFFSET_UP` | 30 | `view.c`, `V_BoundOffsets` |
| `VIEW_GUN_LAG_MAX` | 10 | `view.c`, `CalcGunAngle` |
| `VIEW_GUN_LAG_SPEED` | 20 | `view.c`, `CalcGunAngle` (`host_frametime * 20`) |
| `VIEW_STEP_SPEED` | 80 | `view.c`, `V_CalcRefdef` (`steptime * 80`) |
| `VIEW_STEP_MAX` | 12 | `view.c`, `V_CalcRefdef` |
| `VIEW_NUDGE` | 1/32 | `view.c`, `V_CalcRefdef` |

## VIEW-4 Colour shifts

**Source:** `WinQuake/view.c`, `V_ParseDamage`, `V_BonusFlash_f`, `V_SetContentsColor`,
`V_CalcPowerupCshift`, `V_CalcBlend`, `V_UpdatePalette`, `BuildGammaTable`; `WinQuake/gl_rmain.c`,
`R_SetupFrame`.

The client keeps `NUM_CSHIFTS` shifts, each a colour and a percent: `CSHIFT_CONTENTS` (0),
`CSHIFT_DAMAGE` (1), `CSHIFT_BONUS` (2) and `CSHIFT_POWERUP` (3).

### Behaviour

- **VIEW-4.1** `svc_damage` (CLIENT-1.4) carries `armor` and `blood` bytes and a `from` point.
  `count = blood * 0.5 + armor * 0.5`, at least 10; `cl.faceanimtime = cl.time + 0.2`; the
  damage shift's percent grows by `3 * count`, clamped to 0 to 150, and its colour is
  (200, 100, 100) when `armor > blood`, (220, 50, 50) when `armor` is not 0, else
  (255, 0, 0). The kick is set from the direction `from - origin` of the view entity,
  normalised: `v_dmg_roll = count * (dir . right) * v_kickroll`, `v_dmg_pitch = count * (dir
  . forward) * v_kickpitch` with the entity's angles' vectors, and `v_dmg_time = v_kicktime`.
- **VIEW-4.2** The `bf` command (sent by the server when an item is picked up) sets the bonus
  shift to (215, 186, 69) at 50 percent.
- **VIEW-4.3** The contents shift follows the contents of the leaf the eye is in (BSP-6):
  `CONTENTS_EMPTY` and `CONTENTS_SOLID` give (130, 80, 50) at 0, `CONTENTS_LAVA` (255, 80, 0)
  at 150, `CONTENTS_SLIME` (0, 25, 5) at 150, and any other (water) (130, 80, 50) at 128.
- **VIEW-4.4** The powerup shift is, by the first of `cl.items` set: `IT_QUAD` (0, 0, 255) at
  30, `IT_SUIT` (0, 255, 0) at 20, `IT_INVISIBILITY` (100, 100, 100) at 100,
  `IT_INVULNERABILITY` (255, 255, 0) at 30; none gives percent 0.
- **VIEW-4.5** Each frame the damage percent loses `frametime * 150` and the bonus percent
  `frametime * 100`, each stopping at 0.
- **VIEW-4.6** GLQuake's blend (`V_CalcBlend`) folds the shifts in index order into one RGBA. For a
  shift with `a2 = (percent * gl_cshiftpercent / 100) / 255` not 0:
  - `a = a + a2 * (1 - a)`;
  - `a2 = a2 / a`;
  - each colour channel becomes `c * (1 - a2) + destcolor * a2`.

  The result is the colour over 255 and `a` clamped to 0 to 1, drawn over the whole view. The
  software renderer instead shifts the palette, each entry `c += (percent * (destcolor - c))
  >> 8` per shift in order, through the gamma table; the preview host draws the blend.
- **VIEW-4.8** `cshift_t.percent` is an `int`: `V_ParseDamage`'s `percent += 3*count` and
  `V_UpdatePalette`'s `percent -= host_frametime*150` (damage) and `*100` (bonus) compute
  the float and truncate it toward zero back into the int each frame, and `V_CalcBlend` reads
  the int.
- **VIEW-4.7** The gamma table maps `i` to `(int) (255 * pow ((i + 0.5) / 255.5, gamma) +
  0.5)` clamped to 0 to 255, the identity at gamma 1 (the default).
- **VIEW-4.9** `V_cshift_f`, the `v_cshift` command: "`cshift_empty.destcolor[0] =
  atoi(Cmd_Argv(1));`" and the same for words 2 and 3, then "`cshift_empty.percent =
  atoi(Cmd_Argv(4));`"; a word not given is `""`, so 0. `cshift_empty` is the shift VIEW-4.3
  copies for empty and solid contents, so the change shows from the next frame's contents
  shift. It and `view.c`'s other globals and statics (`v_dmg_time`, `v_dmg_roll`,
  `v_dmg_pitch`, `V_CalcRefdef`'s `oldz`, `CalcGunAngle`'s `oldyaw` and `oldpitch`, and
  QuakeWorld's `V_CalcBob`'s `bobtime` and `bob`) are not in `cl`, so they survive
  `CL_ClearState`.
- **VIEW-4.10** The leaf of VIEW-4.3 is this frame's: GL `R_SetupFrame` (`WinQuake/gl_rmain.c`
  and `QW/client/gl_rmain.c`) takes "`r_viewleaf = Mod_PointInLeaf (r_origin,
  cl.worldmodel);`" from this frame's `r_refdef.vieworg`, then "`V_SetContentsColor
  (r_viewleaf->contents);`" and "`V_CalcBlend ();`", so the blend drawn is the leaf the eye is
  in as it is drawn, in the map that is drawn. QuakeWorld's `V_RenderView` returns first "`if
  (cls.state != ca_active)`", and Quake's draws no view before its entities arrive (VIEW-3.9):
  a frame with no view leaves the contents shift as it was.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIEW_NUM_CSHIFTS` | 4 | `client.h`, `NUM_CSHIFTS` |
| `VIEW_DAMAGE_MIN_COUNT` | 10 | `view.c`, `V_ParseDamage` |
| `VIEW_DAMAGE_MAX_PERCENT` | 150 | `view.c`, `V_ParseDamage` |
| `VIEW_DAMAGE_FADE` | 150 | `view.c`, `V_UpdatePalette` (per second) |
| `VIEW_BONUS_FADE` | 100 | `view.c`, `V_UpdatePalette` (per second) |
| `VIEW_CSHIFTPERCENT` | 100 | `view.c`, `gl_cshiftpercent` default |
| `VIEW_FACE_ANIM_TIME` | 0.2 | `view.c`, `V_ParseDamage` |

## VIEW-5 QuakeWorld's view

**Source:** `QW/client/view.c`, `V_CalcRefdef`, `V_CalcIntermissionRefdef`, `V_CalcBob`,
`V_DriftPitch`, `V_SetContentsColor`, `V_ParseDamage`, `V_RenderView`; `QW/client/cl_pred.c`, `CL_PredictMove`.

QuakeWorld's client builds its view from the predicted player (QW-14.14), `cl.simorg`,
`cl.simvel` and `cl.simangles`, and from `view_message`, its own player's state in the frame read
last, "`view_frame = &cl.frames[cls.netchan.incoming_sequence & UPDATE_MASK]`". What this section
does not name is Quake's (VIEW-1 to VIEW-4).

### Behaviour

- **VIEW-5.1** `V_CalcRefdef` takes:
  - The eye from `cl.simorg` plus the bob (VIEW-5.2) on z, plus `1.0/16` on each axis ("the server
    protocol only specifies to 1/8 pixel, so add 1/16 in each axis").
  - The angles from `cl.simangles`, with `V_RenderView`'s "`cl.simangles[ROLL] = 0;`".
    `CL_PredictMove` copies them from `cl.viewangles` once past its returns for a pause, an
    intermission, no valid sequence and a full backlog. `svc_intermission` sets them too.

  VIEW-3.2's roll (of `cl.simangles` and `cl.simvel`) and kick and VIEW-3.3's idle are added. Then
  "`if (view_message->flags & PF_GIB) r_refdef.vieworg[2] += 8; // gib view height`", else with
  `PF_DEAD` "`-= 16; // corpse view height`", else "`+= 22; // view height`", and with `PF_DEAD`
  (which `PF_GIB` sets too) the roll is 80. There is no `scr_ofs` offset and no `V_BoundOffsets`.
- **VIEW-5.2** `V_CalcBob`: 0 for a spectator; "`if (onground == -1) return bob; // just use
  old value`", `onground` being the last player move's (QW-10); otherwise its static double
  `bobtime += host_frametime` and the bob is VIEW-1.2's with `bobtime` for `cl.time` and
  `cl.simvel` for `cl.velocity`, kept in its static `bob`.
- **VIEW-5.3** `V_DriftPitch` is VIEW-2.2 and VIEW-2.3 with these differences:
  - It stops while `view_message->onground == -1` or a demo plays (noclip is not checked).
  - `nodrift`'s test is
    "`fabs(cl.frames[(cls.netchan.outgoing_sequence-1)&UPDATE_MASK].cmd.forwardmove) < 200`", the
    last command sent against the number 200.
  - The pitch drifts toward 0, "`delta = 0 - cl.viewangles[PITCH];`", not `cl.idealpitch`.
- **VIEW-5.4** The weapon is VIEW-3.5 and VIEW-3.6 of `cl.simangles` and `cl.simorg` with
  "`view->origin[2] += 22;`", and has no model while `view_message->flags & (PF_GIB|PF_DEAD)`;
  its frame is `view_message->weaponframe`. The punch is added to the pitch alone,
  "`r_refdef.viewangles[PITCH] += cl.punchangle;`". VIEW-3.7's step smoothing runs while
  `view_message->onground != -1`, of `cl.simorg`, with "`steptime = host_frametime;`".
  `V_ParseDamage` kicks from `cl.simorg` along `cl.simangles`' vectors.
- **VIEW-5.5** `V_SetContentsColor`: "`if (!v_contentblend.value) { cl.cshifts[CSHIFT_CONTENTS]
  = cshift_empty; return; }`"; otherwise empty contents give `cshift_empty`, lava lava's,
  "`case CONTENTS_SOLID: case CONTENTS_SLIME:`" slime's, and any other water's.
- **VIEW-5.6** `V_CalcIntermissionRefdef`: "`VectorCopy (cl.simorg, r_refdef.vieworg);`",
  "`VectorCopy (cl.simangles, r_refdef.viewangles);`", "`view->model = NULL;`", then VIEW-3.3's
  idle with `v_idlescale` 1. Neither is the view entity's: `svc_intermission` writes "`cl.simorg[i]
  = MSG_ReadCoord ();`" and "`cl.simangles[i] = MSG_ReadAngle ();`" and clears `cl.simvel`
  (`QW/client/cl_parse.c`, `CL_ParseServerMessage`), and a mod may leave its own player with no
  model, which is never relinked.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `QUAKEWORLD_EYE_NUDGE` | 1/16 | `QW/client/view.c`, `V_CalcRefdef` |
| `QUAKEWORLD_VIEW_HEIGHT` | 22 | `QW/client/view.c`, `V_CalcRefdef` |
| `QUAKEWORLD_CORPSE_HEIGHT` | -16 | `QW/client/view.c`, `V_CalcRefdef` |
| `QUAKEWORLD_GIB_HEIGHT` | 8 | `QW/client/view.c`, `V_CalcRefdef` |
| `QUAKEWORLD_DRIFT_SPEED` | 200 | `QW/client/view.c`, `V_DriftPitch` |
| `DEFAULT_CONTENTBLEND` | 1 | `QW/client/view.c`, `v_contentblend` default |

## VIEW-6 The view on the screen

**Source:**

- `WinQuake/gl_screen.c` and `QW/client/gl_screen.c`, `SCR_CalcRefdef`, `SCR_UpdateScreen`;
- `WinQuake/view.c` and `QW/client/view.c`, `V_RenderView`, `V_Init`;
- `QW/client/gl_draw.c`, `Draw_Crosshair`;
- `WinQuake/gl_screen.c`, `SCR_SizeUp_f`, `SCR_SizeDown_f`, `SCR_TileClear`;
- `WinQuake/gl_rmain.c`, `R_SetupGL`;
- `WinQuake/gl_draw.c`, `Draw_TileClear`;
- `WinQuake/sbar.c`, `Sbar_Draw`;
- `WinQuake/r_main.c`, `R_SetVrect`;
- `QW/client/view.c`, `lcd_x`;
- QuakeSpasm's `Quake/view.c`, `V_RenderView`;
- QuakeSpasm's `Quake/gl_screen.c` at `c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, `SCR_CalcRefdef`,
  `SCR_DrawCrosshair`, `SCR_TileClear`, and its `Quake/gl_rmain.c`, `R_SetupGL`, and `Quake/sbar.c`,
  `Sbar_Draw`.

### Behaviour

- **VIEW-6.1** `SCR_CalcRefdef` bounds `viewsize` to 30 to 120 and `fov` to 10 to 170 by
  setting them, "`if (scr_viewsize.value < 30) Cvar_Set ("viewsize","30");`" and the like, and
  the view is drawn with "`r_refdef.fov_x = scr_fov.value;`" (`fov` 90 by default). Quake's
  `V_RenderView` sets `scr_ofsx`, `scr_ofsy` and `scr_ofsz` to 0 "`if (cl.maxclients > 1)`",
  "`// don't allow cheats in multiplayer`".
- **VIEW-6.2** Every setting of VIEW-1 to VIEW-6 is a cvar the client reads by name when it
  builds the frame, so a change from the console, a config or the server shows in the next
  frame. Quake registers `lcd_yaw` and the `scr_ofs` offsets, which QuakeWorld's `view.c`
  does not; QuakeWorld registers `v_contentblend` and `crosshaircolor`, and archives
  `crosshaircolor`, `cl_crossx` and `cl_crossy` with `crosshair`.
- **VIEW-6.3** The crosshair is drawn when `crosshair` is not 0, except over the intermission's or
  the finale's overlay (`cl.intermission` 1 or 2 with the game's keys). Quake's GLQuake draws
  "`Draw_Character (scr_vrect.x + scr_vrect.width/2, scr_vrect.y + scr_vrect.height/2, '+');`".
  QuakeWorld's `Draw_Crosshair`, at `crosshair 2`, draws its 8 by 8 cross image as a 16 by 16 quad
  from `(x - 4, y - 4)`. There "`x = scr_vrect.x + scr_vrect.width/2 - 3 + cl_crossx.value;`" (and
  `y` the same with `cl_crossy`). It is tinted with the palette's `crosshaircolor` (79 by default).
  At any other value but 0 it draws `'+'` at "`scr_vrect.x + scr_vrect.width/2-4 + cl_crossx.value`"
  and the same for `y`. QuakeSpasm draws `'+'` 4 back from the view rectangle's centre at
  `scr_crosshairscale` 1.
- **VIEW-6.4** `SCR_CalcRefdef`'s view rectangle: GLQuake's takes "`if (cl.intermission) size =
  120;`" and gives `sb_lines` 0 from size 120, 24 from 110 and 48 below:
  - A view of `viewsize` 100 or more is full (`y` 0), at the whole width and `vid.height - sb_lines`
    high.
  - A smaller one is `viewsize / 100` of the screen, centred above the bar. It is at least 96 wide
    ("min for icons", the height scaled by the same factor).

  QuakeSpasm's leaves `sb_lines` 0 "`if (size >= 120 || cl.intermission || scr_sbaralpha.value <
  1)`", which its default `scr_sbaralpha` "0.75" always makes, and centres a view of `min
  (viewsize, 100) / 100` of the screen, at least 96 wide, on it, in an intermission too. The status
  bar's rows follow GLQuake's `sb_lines` in both: QuakeSpasm's `Sbar_Draw` tests
  "`scr_viewsize.value < 110`" and "`< 120`", "`check viewsize instead of sb_lines`".
- **VIEW-6.5** `sizeup` and `sizedown` are "`Cvar_SetValue ("viewsize",scr_viewsize.value+10);`"
  and `-10`: the setting is written as `%f` writes it and may pass the bounds, which the next
  frame's VIEW-6.1 restores.
- **VIEW-6.6** The 3D view is drawn in the view rectangle and the 2D layer over the whole
  window. GLQuake's `R_SetupGL` scales the rectangle to the window in C's `int`, "`x =
  r_refdef.vrect.x * glwidth/vid.width;`" and the like with `y` up from the bottom, then
  "`// fudge around because of frac screen scale`": "`if (x > 0) x--; if (x2 < glwidth)
  x2++; if (y2 < 0) y2--; if (y < glheight) y++;`", the third never holding, so each side
  but the bottom that is not at the window's edge widens by a pixel. QuakeSpasm's is
  "`glViewport (glx + r_refdef.vrect.x, gly + glheight - r_refdef.vrect.y -
  r_refdef.vrect.height, r_refdef.vrect.width / scale, r_refdef.vrect.height / scale);`" with
  `r_scale` 1. Both project with the rectangle's aspect, `fov_x` across it; QuakeSpasm adapts
  `fov_x` to the screen first, "`AdaptFovx(scr_fov.value, vid.width, vid.height)`".
- **VIEW-6.7** `SCR_TileClear` draws `Draw_TileClear`, after the 3D view and before anything else of
  the 2D layer. That is the `backtile` picture of `gfx.wad` repeated every 64 units from the layer's
  origin ("`glTexCoord2f (x/64.0, y/64.0)`"). It goes left and right of a view with `x > 0`, and
  above and below one with `y > 0`, down to `sb_lines` above the bottom. GLQuake's right panel is
  "`vid.width - r_refdef.vrect.x + r_refdef.vrect.width`" wide and its top one "`r_refdef.vrect.x +
  r_refdef.vrect.width`", both past the screen's edge; QuakeSpasm "`also fixed the dimentions of
  right and top panels`". GLQuake's `Sbar_Draw` first draws "`if (sb_lines && vid.width > 320)
  Draw_TileClear (0, vid.height - sb_lines, vid.width, sb_lines);`"; QuakeSpasm's has no `sb_lines`
  with its `scr_sbaralpha`, and "`if (cl.intermission) return; //johnfitz -- never draw sbar during
  intermission`".
- **VIEW-6.8** Quake's `V_RenderView`, "`if (lcd_x.value)`", "`// render two interleaved
  views`": the first with "`r_refdef.viewangles[YAW] -= lcd_yaw.value;`" and "`r_refdef.vieworg[i]
  -= right[i]*lcd_x.value;`", the second, after "`r_refdef.viewangles[YAW] +=
  lcd_yaw.value*2;`" and "`r_refdef.vieworg[i] += 2*right[i]*lcd_x.value;`", each computed in
  that order in `float`. `right` is the global `V_CalcRoll` last wrote, "`AngleVectors (angles,
  forward, right, up);`" of the view entity's angles in `V_CalcViewRoll`, so it is kept from the
  last `V_CalcRefdef` through an intermission. The view model is not moved. QuakeWorld's
  `lcd_x` is registered with "`// FIXME: make this work sometime...`" and its `V_RenderView` has
  no such code, and QuakeSpasm's has "`//johnfitz -- removed lcd code`": neither has a second
  view.
- **VIEW-6.9** WinQuake draws the first view on the even rows of the screen and the second on the
  odd ones: "`vid.rowbytes <<= 1;`" and "`vid.aspect *= 0.5;`" with `R_SetVrect`'s "`if
  (lcd_x.value) { pvrect->y >>= 1; pvrect->height >>= 1; }`" give each the view rectangle at every
  second row, with the same projection, and "`vid.buffer += vid.rowbytes>>1;`" moves the second down
  a row. GLQuake runs the same `V_RenderView`, so its second `R_RenderView` covers the first.
  "`r_refdef.vrect.height <<= 1;`" doubles the rectangle every frame, and its `SCR_UpdateScreen`
  never recomputes it for `lcd_x`. The id look draws WinQuake's interleaved rows instead, counted
  from the window's top row. This is a deliberate divergence from that defect. The QuakeSpasm look
  draws one view (VIEW-6.8).

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `VIEWSIZE_BOUNDS` | 30 to 120 | `gl_screen.c`, `SCR_CalcRefdef` |
| `FOV_BOUNDS` | 10 to 170 | `gl_screen.c`, `SCR_CalcRefdef` |
| `DEFAULT_FOV` | 90 | `gl_screen.c`, `fov` default |
| `DEFAULT_CROSSHAIRCOLOR` | 79 | `QW/client/view.c`, `crosshaircolor` default |
| `CROSSHAIR_CHAR_OFFSET` | 4 | `QW/client/gl_draw.c`, `Draw_Crosshair` |
| `CROSSHAIR_CROSS_OFFSET` | 3 | `QW/client/gl_draw.c`, `Draw_Crosshair` |
| `VIEWSIZE_NO_BAR` | 120 | `gl_screen.c`, `SCR_CalcRefdef` |
| `VIEWSIZE_NO_INVENTORY` | 110 | `gl_screen.c`, `SCR_CalcRefdef` |
| `BAR_LINES_SHORT` | 24 | `gl_screen.c`, `SCR_CalcRefdef` |
| `BAR_LINES_FULL` | 48 | `gl_screen.c`, `SCR_CalcRefdef` (`24+16+8`) |
| `MIN_VIEW_WIDTH` | 96 | `gl_screen.c`, `SCR_CalcRefdef` |
| `VIEWSIZE_STEP` | 10 | `gl_screen.c`, `SCR_SizeUp_f`, `SCR_SizeDown_f` |
| `TILE_SIDE` | 64 | `gl_draw.c`, `Draw_TileClear` |

## VIEW-7 The screen's settings and pictures

**Source:**

- `WinQuake/gl_screen.c`, the settings `SCR_Init` registers, `SCR_DrawRam`, `SCR_DrawTurtle`,
  `SCR_DrawNet`, `SCR_DrawPause`, `SCR_DrawLoading`, `SCR_BeginLoadingPlaque`,
  `SCR_EndLoadingPlaque`, `SCR_UpdateScreen`;
- `WinQuake/host_cmd.c`, `Host_Map_f`, `Host_Reconnect_f`, `Host_Loadgame_f`;
- `WinQuake/cl_main.c`, `CL_SignonReply`, `CL_NextDemo`, `CL_ReadFromServer`;
- `WinQuake/console.c`, `con_notifytime`;
- `QW/client/gl_screen.c`, `SCR_DrawNet`, `SCR_DrawFPS`, `SCR_UpdateScreen`;
- `QW/client/cl_main.c`, `show_fps`, `Host_Frame`;
- QuakeSpasm's `Quake/gl_screen.c` at `c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, `SCR_DrawPause`,
  `SCR_DrawLoading`, `SCR_DrawFPS`, `SCR_DrawClock`.

### Behaviour

- **VIEW-7.1** The client reads `screen.c`'s and `console.c`'s settings by name each frame
  (VIEW-6.2), with id's defaults in Quake and QuakeWorld alike: They are:
  - "`{"scr_conspeed","300"}`", the console's slide in lines a second (CON-3.1);
  - "`{"scr_centertime","2"}`", how long a centre print shows, read when it is printed
    (`scr_centertime_off = scr_centertime.value;`, HUD-3.1);
  - "`{"scr_printspeed","8"}`", the finale's characters a second (HUD-3.3);
  - "`{"con_notifytime","3"}`", a notify line's seconds (CON-2.2);
  - "`{"showram","1"}`", "`{"showturtle","0"}`" and "`{"showpause","1"}`".

  QuakeWorld's client also registers "`{"show_fps","0"}`".
- **VIEW-7.2** `SCR_DrawRam` draws nothing in GLQuake: it returns "`if (!r_cache_thrash)`",
  which `gl_rmain.c` declares "`// compatability`" and only sets false.
- **VIEW-7.3** `SCR_DrawTurtle`, with `showturtle` set, resets its count "`if (host_frametime
  < 0.1)`", else counts the frame and from the third such frame in a row draws the `turtle`
  picture at the view rectangle's corner. With `showturtle` 0 the count stays as it was.
- **VIEW-7.4** `SCR_DrawNet` draws `net` at "`scr_vrect.x+64, scr_vrect.y`", never while a
  demo plays. Quake's draws it once "`realtime - cl.last_received_message`" is 0.3 seconds or
  more, the time `CL_ReadFromServer` set for the last message read; QuakeWorld's when
  "`cls.netchan.outgoing_sequence - cls.netchan.incoming_acknowledged`" reaches
  `UPDATE_BACKUP-1`.
- **VIEW-7.5** QuakeWorld's `SCR_DrawFPS`, with `show_fps` set, takes the frames counted
  since it last did once a second has passed ("`if ((t - lastframetime) >= 1.0)`"), and
  draws "`%3d FPS`" at "`x = vid.width - strlen(st) * 8 - 8; y = vid.height - sb_lines -
  8;`". `Host_Frame` counts a frame after drawing the screen, "`fps_count++;`".
- **VIEW-7.6** `SCR_DrawPause`, with `showpause` set and `cl.paused`, draws `gfx/pause.lmp`:
  GLQuake's at "`(vid.width - pic->width)/2, (vid.height - 48 - pic->height)/2`",
  QuakeSpasm's on its menu canvas at "`(320 - pic->width)/2, (240 - 48 - pic->height)/2`".
  `SCR_UpdateScreen` draws the pictures of VIEW-7.2 to VIEW-7.6 in the ordinary branch only,
  after the crosshair and before the centre print and the status bar: Quake's in the order
  ram, net, turtle, pause, QuakeWorld's with the rate between the net and the turtle.
- **VIEW-7.7** `Host_Reconnect_f`, which the server sends as it changes level (`changelevel`,
  `restart`), calls `SCR_BeginLoadingPlaque`. It stops every sound and, only "`if (cls.state !=
  ca_connected)`" and "`if (cls.signon != SIGNONS)`" do not return, clears the notify lines
  (`Con_ClearNotify`), puts the centre print's time up ("`scr_centertime_off = 0;`"), puts the
  console away ("`scr_con_current = 0;`") and draws one screen with "`scr_drawloading = true;`":
  `SCR_UpdateScreen`'s "`else if (scr_drawloading) { SCR_DrawLoading (); Sbar_Draw (); }`", "`never
  a console with loading plaque`", with `gfx/loading.lmp` where VIEW-7.6 draws the pause: GLQuake's
  "`(vid.width - pic->width)/2, (vid.height - 48 - pic->height)/2`", QuakeSpasm's "`(320 -
  pic->width)/2, (240 - 48 - pic->height)/2`" on its menu canvas. Then "`scr_disabled_for_loading =
  true; scr_disabled_time = realtime;`": the screen is not drawn again, the plaque staying on the
  display, until `SCR_EndLoadingPlaque` at the new level's last signon stage clears the notify lines
  again, or "`if (realtime - scr_disabled_time > 60)`" prints "`load failed.`". `map` calls
  `CL_Disconnect` first and `loadgame` has the call commented out, so neither draws it; nor does a
  demo the loop moves to, its client disconnected by `CL_StopPlayback` or `Host_Demos_f`.
  QuakeWorld's client never sets `scr_drawloading`. QuakeC Studio's host draws the plaque's screen
  as it is asked for, loads the level at its next frame, and holds the drawn screen in the window
  until the new client is signed on. Between the two the old level runs no server frame and no
  command, as `Host_Changelevel_f` runs none between "`SV_SaveSpawnparms ();`" and "`SV_SpawnServer
  (level);`". So the rest of the command buffer runs on the new level. Another host action while the
  screen is held leaves it up. Only the level it was drawn for, failing to load, takes it down.
- **VIEW-7.8** QuakeSpasm's `SCR_UpdateScreen` draws `SCR_DrawFPS` and `SCR_DrawClock` after
  `Sbar_Draw` in its ordinary branch, on "`CANVAS_BOTTOMRIGHT`": "`s =
  (float)glwidth/vid.conwidth; //use console scale`", a 320 by 200 canvas at the screen's
  bottom right. `SCR_DrawFPS` takes "`elapsed_time = realtime - oldtime; frames = r_framecount -
  oldframecount;`", resets its statics and draws nothing "`if (elapsed_time < 0 || frames <
  0)`", "`// update value every 3/4 second`" sets "`lastfps = frames / elapsed_time`" "`if
  (elapsed_time > 0.75)`", and with `scr_showfps` set draws "`%4.0f fps`" at "`x = 320 -
  (strlen(st)<<3); y = 200 - 8;`", "`if (scr_clock.value) y -= 8; //make room for clock`".
  `r_framecount` counts the views drawn, one each screen in every branch here. `SCR_DrawClock`
  draws "`if (scr_clock.value == 1)`" "`%i:%i%i`" of "`minutes = cl.time / 60; seconds =
  ((int)cl.time)%60;`" at "`320 - (strlen(str)<<3), 200 - 8`". GLQuake's layout has neither.
- **VIEW-7.9** QuakeSpasm's `SCR_UpdateScreen` draws `SCR_DrawDevStats` after `Sbar_Draw` and before
  `SCR_DrawFPS` in its ordinary branch, "`if (!devstats.value) return;`", `devstats` being
  `host.c`'s "`cvar_t devstats = {"devstats","0",CVAR_NONE};`". It draws on "`CANVAS_BOTTOMLEFT:
  //used by devstats`", "`s = (float)glwidth/vid.conwidth; //use console scale`", "`glOrtho (0, 320,
  200, 0, -99999, 99999); glViewport (glx, gly, 320*s, 200*s);`". It starts from "`int y = 25-9;
  //9=number of lines to print`" and "`int x = 0; //margin`":
  - It draws "`Draw_Fill (x, y*8, 19*8, 9*8, 0, 0.5); //dark rectangle`", palette colour 0 at half
    alpha.
  - Then it draws a `Draw_String` at "`(x, (y++)*8-x, str)`" for each of "`devstats |Curr Peak`",
    "`---------+---------`" and the seven counts.

  Each count is "`%4i %4i`" of the count and its peak after its label. The labels are, in
  order, "`Edicts   |`", "`Packet   |`", "`Visedicts|`", "`Efrags   |`", "`Dlights  |`",
  "`Beams    |`" and "`Tempents |`". GLQuake's layout has none.
- **VIEW-7.10** The counts are `devstats_t dev_stats, dev_peakstats;`, each taken as "`if (n >
  limit && dev_peakstats.n <= limit) Con_DWarning (...);`", "`dev_stats.n = n;`",
  "`dev_peakstats.n = q_max(n, dev_peakstats.n);`", and all zeroed at the end of
  `CL_ParseServerInfo`, "`//johnfitz -- reset developer stats`". `CL_ReadFromServer` takes four
  after `CL_RelinkEntities` and `CL_UpdateTEnts`, in this order: `cl_numvisedicts`, the visible
  entities with the temporary ones `CL_NewTempEntity` added; `num_temp_entities`; the beams
  "`if (b->model && b->endtime >= cl.time)`"; and the lights "`if (l->die >= cl.time &&
  l->radius)`", before `CL_DecayLights`, which `_Host_Frame` calls after the screen. A demo's
  frames read through it too. QuakeWorld's client is not QuakeSpasm's and takes none, so its
  counts stay 0.
- **VIEW-7.11** The server takes two. `Host_ServerFrame`, after the physics and before
  `SV_SendClientMessages`, counts the edicts below `sv.num_edicts` that are not free and takes
  them "`if (cls.signon == SIGNONS)`", the local client fully connected; its maximum is
  `sv.max_edicts`. `SV_WriteEntitiesToClient` takes the datagram's "`msg->cursize`" at its
  "`stats:`" label, where its entities end or an overflow jumped to, its maximum
  "`msg->maxsize`", for each client `SV_SendClientDatagram` writes, the last one written
  staying. QuakeC Studio's server gives the host both after each frame, which gives them to
  the client before it reads its messages, as one host frame runs `Host_ServerFrame` before
  `CL_ReadFromServer`. A QuakeWorld server takes none.
- **VIEW-7.12** `cl.num_efrags` counts the efrags the static entities take. `CL_ParseStatic` calls
  `R_AddEfrags`. It skips an entity "`if (!ent->model)`" and takes its box as "`VectorMA
  (ent->origin, scalefactor, entmodel->mins, r_emins);`" and the same for `maxs`. It walks the
  world's nodes in `R_SplitEntityOnNode`:
  - A node whose box is on both sides of its plane (`BOX_ON_PLANE_SIDE`) goes down both.
  - A leaf "`if (node->contents == CONTENTS_SOLID) return;`" takes none.
  - Any other leaf takes one, with no limit.

  So the walk is `SV_FindTouchedLeafs`' (WORLD-6.3) without its `MAX_ENT_LEAFS`. The model's box is
  `Mod_CalcAliasBounds`' for an alias model, each vertex of every pose "`poseverts[i][j].v[k] *
  pheader->scale[k] + pheader->scale_origin[k]`" from "`FLT_MAX`" and "`-FLT_MAX`";
  `Mod_LoadSpriteModel`'s "`mod->mins[0] = mod->mins[1] = -psprite->maxwidth/2;`" and "`mod->mins[2]
  = -psprite->maxheight/2;`" with the positive halves for `maxs`, divided as ints; and a brush
  model's `Mod_LoadSubmodels` box, "`// spread the mins / maxs by a pixel`". `R_CheckEfrags` takes
  the count "`if (cls.signon < 2) return; //don't spam when still parsing signon packet full of
  static ents`", after each static entity and when the signon reaches 2. QuakeC Studio's client
  finds the count when the world is given or a static entity is added, and takes it each frame once
  the signon has reached 2: the same count, taken more often.
- **VIEW-7.13** `Con_DWarning` prints "`if (!developer.value) return;`" otherwise
  "`Con_SafePrintf ("\x02Warning: ");`" and the message, the 2 colouring the line (CON-1). The
  messages and their standard limits: "`%i edicts exceeds standard limit of 600 (max =
  %d).\n`", "`%i byte packet exceeds standard limit of 1024 (max = %d).\n`", "`%i visedicts
  exceeds standard limit of 256 (max = %d).\n`", "`%i efrags exceeds standard limit of
  640.\n`", "`%i dlights exceeded standard limit of 32 (max = %d).\n`", "`%i beams exceeded
  standard limit of 24 (max = %d).\n`" and "`%i tempentities exceeds standard limit of 64 (max
  = %d).\n`". So each warns once, the first time it passes its limit, until the counts are
  zeroed.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `DEFAULT_CONSPEED` | 300 | `gl_screen.c`, `scr_conspeed` |
| `DEFAULT_CENTERTIME` | 2 | `gl_screen.c`, `scr_centertime` |
| `DEFAULT_PRINTSPEED` | 8 | `gl_screen.c`, `scr_printspeed` |
| `DEFAULT_NOTIFYTIME` | 3 | `console.c`, `con_notifytime` |
| `TURTLE_FRAMETIME` | 0.1 | `gl_screen.c`, `SCR_DrawTurtle` |
| `TURTLE_FRAMES` | 3 | `gl_screen.c`, `SCR_DrawTurtle` |
| `NET_SILENCE` | 0.3 | `gl_screen.c`, `SCR_DrawNet` |
| `NET_BACKLOG` | 63 | `QW/client/gl_screen.c`, `SCR_DrawNet` (`UPDATE_BACKUP-1`) |
| `FPS_PERIOD` | 1 | `QW/client/gl_screen.c`, `SCR_DrawFPS` |
| `NET_X` | 64 | `gl_screen.c`, `SCR_DrawNet` |
| `PAUSE_RAISE` | 48 | `gl_screen.c`, `SCR_DrawPause` |
| `LOADING_TIMEOUT` | 60 | `gl_screen.c`, `SCR_UpdateScreen` |
| `RATE_PERIOD` | 0.75 | QuakeSpasm's `gl_screen.c`, `SCR_DrawFPS` |
| `DEV_STATS_LINES`, `DEV_STATS_ROWS`, `DEV_STATS_COLUMNS` | 25, 9, 19 | QuakeSpasm's `gl_screen.c`, `SCR_DrawDevStats` |
| `EFRAG_SIGNON` | 2 | QuakeSpasm's `gl_refrag.c`, `R_CheckEfrags` |
