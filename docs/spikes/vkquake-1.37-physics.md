# The physics vkQuake 1.37.0 and QuakeSpasm 0.97.0 fixed for mods

Spike for L-100 (#1184, ENG-15). vkQuake 1.37.0's release notes name two fixes: "Fixed additional
moving-platform and collision compatibility issues, including mod-defined ground state, disabled
platforms retaining riders and incorrect downward velocity after landing" and "Fixed give all to use
the active mod's weapon and item rules". QuakeSpasm 0.97.0 has "SV_PushMove: preserve pusher solid
field instead of overwriting with SOLID_BSP." qs-sim is proved against id's server (DIFF-16) and the
preview host follows id (ADR-0005). So the question for each fix is which side of id's code it is
on.

Sources: Novum/vkQuake, every commit between the tags `1.36.0` and `1.37.0` that touches the
server's physics, read from its patch; sezero/quakespasm@6a8b72e061cb; vkQuake's `Quake/sv_phys.c`
and `Quake/world.c` at `1.37.0` for the settings' defaults; and id's code at
id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d. The verdicts:

- **agrees with id**: qs-sim does what id's code does, which the engine returned to; the test
  named pins it.
- **differs from id**: the engine now does other than id's code on purpose; qs-sim keeps id's,
  and `docs/compatibility.md` notes it for mods that rely on the engine's.

No row is one where qs-sim differs from id's code or no statement covers the case, so the spike
files no plan issue. Six of the tests named are new with this spike: each pins the very case
the engine's fix is about, which the earlier tests of the statement did not.

## The rows

| Fix | Function | id's code | qs-sim | Verdict |
| --- | --- | --- | --- | --- |
| vkQuake `1aa13a56cdf1` "Release riders from disabled pushers" | `SV_UpdatePersistentPusherSupport`, `SV_BreakPusherSupport` | No such state: `SV_PushMove` moves what stands on the pusher each time it moves ("`// if the entity is standing on the pusher, it will definately be moved`", `PROG_TO_EDICT(check->v.groundentity) == pusher`) and keeps nothing between moves. | PHYS-3.3, `a_lift_carries_its_rider` | differs from id: vkQuake's persistent riders are its own (`sv_gameplayfix_elevators`, "3" by default at 1.37.0); the fix is to them |
| vkQuake `78b219443ef5` "Preserve mod-defined pusher ground state" | `SV_UpdatePersistentPusherSupport`, `SV_AdoptPusherSupport`, `SV_Physics` | As above: a rider's `FL_ONGROUND` and `groundentity` are what QuakeC and the moves leave them. | PHYS-3.3, `a_lift_carries_its_rider` | differs from id: the same `sv_gameplayfix_elevators` system |
| vkQuake `fd03e23f79da` "Restore touch callbacks for removed impact entities" | `ED_Free`, `ED_Alloc`, the free list | `SV_Impact` runs the second entity's touch on its own terms whatever the first's did (`if (e2->v.touch && e2->v.solid != SOLID_NOT)`), and `ED_Alloc` reuses a slot freed more than 0.5 seconds ago (`if (e->free && ( e->freetime < 2 \|\| sv.time - e->freetime > 0.5 ) )`). | PHYS-6.1, `a_touch_that_removes_its_entity_leaves_the_others_touch` (new); EDICT-6.1, `alloc_waits_more_than_half_a_second` | agrees with id: vkQuake returned to both |
| vkQuake `25a7d7a43357` "Apply gravity before collision callbacks" | `SV_FlyMove`, `SV_AddGravity` | `SV_Physics_Toss` adds the frame's gravity (`SV_AddGravity (ent);`) before it moves the entity (`trace = SV_PushEntity (ent, move);`), whose touches see that velocity, and clips it after (`ClipVelocity (ent->v.velocity, trace.plane.normal, ent->v.velocity, backoff);`); `SV_Physics_Step` likewise adds it before `SV_FlyMove`, whose touches see it. | PHYS-4.2 and PHYS-6.4, `a_tossed_entitys_touch_sees_the_velocity_after_gravity` (new); PHYS-5.1, `a_falling_step_entitys_touch_sees_the_velocity_after_gravity` (new), through `SV_FlyMove`, where the fix is | agrees with id: vkQuake's split gravity was its own, for frames of other lengths, and the fix returns it to the whole frame's gravity first |
| vkQuake `2da9ffaeeb08` "Honor sv_gameplayfix_setmodelrealbox 0 with the vanilla alias model box" | `PF_setmodel`, `SetModelSize` | An alias model's box is fixed (`mod->mins[0] = mod->mins[1] = mod->mins[2] = -16;`, `mod->maxs[0] = mod->maxs[1] = mod->maxs[2] = 16;`) and `setmodel` takes it (`SetMinMaxSize (e, mod->mins, mod->maxs, true);`). | BUILTIN-9.4, `setmodel_sets_bounds` | differs from id: vkQuake gives an alias model its real bounds unless `sv_gameplayfix_setmodelrealbox` is 0, and it is "1" by default; the fix makes 0 give id's box |
| vkQuake `de11770190e9` "Don't write .oldorigin for noclip clients" | `SV_Physics_Client` | A noclip client thinks and moves, and writes nothing else (`case MOVETYPE_NOCLIP: if (!SV_RunThink (ent)) return; VectorMA (ent->v.origin, host_frametime, ent->v.velocity, ent->v.origin);`). | PHYS-8.2, `a_noclip_client_keeps_its_oldorigin` (new) | agrees with id: vkQuake removed its own write |
| vkQuake `a96f91636b4c` "Default sv_fte_createareanode to 0 and stop archiving FTE physics cvars" | `world.c` | The area tree is id's, built to depth `AREA_DEPTH` (4) by `SV_CreateAreaNode`. | WORLD-5.1, `area_nodes_split_the_world_in_halves` | agrees with id: FTE's area nodes are off by default again |
| vkQuake `44732b916e2d` "Route give all through QuakeC impulse 9" | `Host_Give_f` | `give` has no `all`: it switches on the first character of its word (`switch (t[0])`), with no `'a'` case, so `give all` does nothing. | PHYS-11.6, `give_all_gives_nothing` (new), which also checks no impulse is sent | differs from id: `give all` is vkQuake's, now the mod's own impulse 9 |
| QuakeSpasm `6a8b72e061cb` "SV_PushMove: preserve pusher solid field instead of overwriting with SOLID_BSP." | `SV_PushMove` | The pusher is `SOLID_NOT` while it moves each entity and `SOLID_BSP` after, whatever it was (`pusher->v.solid = SOLID_NOT; SV_PushEntity (check, move); pusher->v.solid = SOLID_BSP;`). | PHYS-3.4 and PHYS-3.5, `a_pusher_is_solid_bsp_after_it_pushes` (new), whose push is blocked and goes back | differs from id: QuakeSpasm 0.97.0 keeps the pusher's own `solid`, and pushes nothing when it is not `SOLID_BSP`, `SOLID_BBOX` or `SOLID_SLIDEBOX` |

`a_pusher_is_solid_bsp_after_it_pushes` was checked against QuakeSpasm's behaviour: with qs-sim
changed to keep the pusher's `solid` it fails, and with id's it passes. Likewise
`a_tossed_entitys_touch_sees_the_velocity_after_gravity` fails with qs-sim changed to add the
gravity after the move.
