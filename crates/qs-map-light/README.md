# qs-map-light

The light compiler: each face's lightmaps from the map's lights, written into the BSP's
lighting lump with each face's styles and offset, and coloured light in a `.lit` file beside
the BSP.

- **Layer:** L4 bridges (`layers.toml`). Points, directions and colours are `qs_units::Vec3`,
  as ericw-tools' `qvec3f` holds both. id's `light` `VectorNormalize`, which works in double
  precision, and ericw-tools' `qv::normalize`, which divides, stay as functions of their own.
  A box is `qs_units::Bounds`, as ericw-tools' `aabb3f` is.
- **Spec:** [`docs/spec/light.md`](../../docs/spec/light.md), LIGHT-1 to LIGHT-20, and
  [`docs/spec/bsp.md`](../../docs/spec/bsp.md), BSP-18 for the `.lit` file.
- **Dialects** (LIGHT-1.11), `qs-map-bsp`'s two:
  - **id:** id's `light` (LIGHT-1 to LIGHT-6), its lightmaps held to it byte for byte. The
    modules `entities`, `face`, `trace` and `lump`, written from the spec, which was written
    from `light`'s source at the pinned commit.
  - **extended**, the default: ericw-tools' `light` (LIGHT-8 to LIGHT-22, ADR-0027): sunlight
    with its penumbra, the sky dome, surface lights, minimum light, phong shading, dirt and
    bounce, the formulas of `delay`, and shadows from brush models, fences and glass. The
    `extended` module, ported from ericw-tools' `light/` at the commit `docs/porting.md` pins
    (ADR-0025), its debug output included (LIGHT-22).
- **Command line:** `LightOptions::parse` reads ericw-tools' `light` options, which share one
  settings table with the worldspawn's keys; `Light::with_options` lights with them, the
  command line outweighing the map (LIGHT-9.12). The extended module's `options` holds them.
- **Modes:** fast (one sample per luxel), extra (`-extra`, four samples per luxel averaged)
  and, in the extended dialect, `-extra4` (sixteen), faces lit on every thread the machine has and written in face order, so the
  result is the one a single thread gives (LIGHT-1.5).
- **Output** (LIGHT-18.8 to LIGHT-18.13): the extended module's `save` places each face's
  lightmaps and writes the BSPX lumps a face's own scale or more than four styles need
  (`LMSHIFT`, `LMSTYLE`, `LMSTYLE16`, `LMOFFSET`), the `.lit` in its three versions and the
  `RGBLIGHTING` and `LIGHTING_E5BGR9` lumps, and each luxel's direction to its light in a
  `.lux` file or the `LIGHTINGDIR` lump (LIGHT-18.14), as the command line asks.
- **Beside the BSP:** `Light::run_with` takes what ericw-tools' qbsp writes for its `light`,
  `<map>.texinfo.json` and `<map>.content.json`, read by `Sidecars` (LIGHT-9.8, LIGHT-9.9),
  the game's palette for the colour of glass and of bounced light, and the surface lights
  files `lights.rad`, `<map>.rad` and the one `-radlights` names (`RadFiles`, LIGHT-16.6),
  whose text its caller reads.

`cargo xtask light-diff` (P7-01) is the differential. Every corpus map is lit by id's `light` and
by our id dialect in both modes, and the lightmaps are compared luxel by luxel. The extended
dialect is compared with ericw-tools' `light` on the same maps, compiled by ericw-tools' qbsp:
ericw-tools asks Embree what each ray meets, so the lightmaps are held to it within a level on
average and three luxels in a hundred past the tolerance (LIGHT-11.9).
