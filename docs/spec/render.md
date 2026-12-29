# Rendering

Prefix: `REND` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how a BSP's world surfaces are drawn, as implemented by GLQuake's `gl_rsurf.c` in
[id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. Implemented by `qs-render`.

## REND-1 World surfaces

**Source:** `WinQuake/gl_rsurf.c`, `BuildSurfaceDisplayList`, `GL_CreateSurfaceLightmap`,
`R_BuildLightMap`, `R_BlendLightmaps`, `GL_BuildLightmaps` and `R_DrawBrushModel`;
`WinQuake/gl_rmain.c`, `R_RotateForEntity`; `WinQuake/gl_rlight.c`, `R_AnimateLight` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

GLQuake turns each face of the world model into a polygon with two sets of texture
coordinates, one for its texture and one for its place in a lightmap texture, and draws the
texture darkened by the lightmap. The map view and the preview host draw the world this way.

### Behaviour

- **REND-1.1** A face's polygon is its edges' vertices in order: for a surfedge `lindex > 0` the
  first vertex of edge `lindex`, otherwise the second vertex of edge `-lindex`
  (`BuildSurfaceDisplayList`). The renderer draws it as a triangle fan from its first vertex.
- **REND-1.2** A vertex's texture coordinates are `s = DotProduct (vec, vecs[0]) + vecs[0][3]`
  divided by the texture's width, and `t` the same with `vecs[1]` and the height
  (`BuildSurfaceDisplayList`). A face whose texinfo names no texture is not drawn.
- **REND-1.3** A vertex's lightmap coordinates are `(s - texturemins[0] + light_s*16 + 8) /
  (BLOCK_WIDTH*16)` and `(t - texturemins[1] + light_t*16 + 8) / (BLOCK_HEIGHT*16)`, where
  `light_s` and `light_t` are the face's texel position in its lightmap texture
  (`BuildSurfaceDisplayList`). The face takes `smax = (extents[0]>>4)+1` by
  `tmax = (extents[1]>>4)+1` texels (`GL_CreateSurfaceLightmap`). GLQuake packs faces into
  128 by 128 blocks; this renderer packs them into one texture, whose width and height take
  the place of `BLOCK_WIDTH` and `BLOCK_HEIGHT`, which keeps the mapping from a face's texels
  to its surface.
- **REND-1.4** **Withdrawn** 2026-10-30: it held every style at 256 until lightstyles animate,
  which they now do; replaced by REND-1.13 and REND-5. A lightmap texel is `t = (sum of sample * scale) >> 7`, capped at 255, summed over
  the face's styles until one is 255, at most four, `scale` being the style's value
  (`R_BuildLightMap`). A style is 256 while no light string is set for it, and otherwise
  `(letter - 'a') * 22` for the letter its string has at the time, so `m`, "normal light", is
  264 (`gl_rlight.c`, `R_AnimateLight`). This renderer draws a map before any light string
  is set, so every style is 256, until lightstyles animate (P3-26).
- **REND-1.5** A face with no samples (`lightofs` of -1) has every texel 0, so it is drawn black;
  in a map with no lighting lump every texel is 255 (`R_BuildLightMap`: "set to full bright if
  no light data").
- **REND-1.6** A sky or turbulent face (`SURF_DRAWSKY`, `SURF_DRAWTURB`) has no lightmap
  (`GL_CreateSurfaceLightmap` returns first) and is drawn at its texture's colour. This
  renderer draws both as plain textured faces; the sky's scroll and the water's warp are
  P3-26.
- **REND-1.7** The surface's colour is its texture's colour times `t / 255`: GLQuake stores
  `255 - t` in its default luminance lightmaps (`GL_BuildLightmaps`: `gl_lightmap_format =
  GL_LUMINANCE`) and blends them with `glBlendFunc (GL_ZERO, GL_ONE_MINUS_SRC_COLOR)`
  (`R_BlendLightmaps`).
- **REND-1.8** A texture's pixels are indices into the palette, `gfx/palette.lmp`: 256 colours
  of three bytes, red, green and blue. A palette of any other size is refused.
- **REND-1.9** A brush entity's model (a submodel `*n` of the map, or model 0 of a BSP of its
  own, such as `maps/b_bh25.bsp`) is drawn with its own faces moved to the entity: `R_DrawBrushModel`
  negates `angles[0]`, calls `R_RotateForEntity` and negates it back, and `R_RotateForEntity` is
  `glTranslatef (e->origin[0], e->origin[1], e->origin[2])`, `glRotatef (e->angles[1], 0, 0, 1)`,
  `glRotatef (-e->angles[0], 0, 1, 0)`, `glRotatef (e->angles[2], 1, 0, 0)`. A corner is
  therefore turned by roll about x, then by `+angles[0]` about y, then by yaw about z, then
  moved by the origin. Its texture and lightmap coordinates are its own, unmoved.
- **REND-1.10** Only the front of a face is drawn: `R_SetupGL` sets `glCullFace (GL_FRONT)` and
  enables `GL_CULL_FACE` when `gl_cull` is set, as it is by default, with GL's
  counter-clockwise front face, which keeps a polygon whose corners run clockwise on screen, a
  Quake face seen from the side its plane faces. The world walk and `R_DrawBrushModel` test
  the side too (`SURF_PLANEBACK`), except that the walk does not for a `SURF_UNDERWATER`
  surface, which the culling still removes. So a brush entity's face flush against the world's
  back to back, such as a door's underside on a floor, is never drawn.
- **REND-1.11** The world is drawn before the entities (`R_DrawWorld`, then `R_DrawEntitiesOnList`
  in `R_RenderScene`), with `glDepthFunc (GL_LEQUAL)` (`R_Clear`). A brush entity's face and a world
  face may be at the same depth, such as a lowered lift's top flush with the floor. The entity's is
  then seen.
- **REND-1.12** **Withdrawn** 2026-11-20: it moved a brush entity by QuakeSpasm's `gl_zfix`;
  ADR-0026 takes Ironwail's work-around in its place; replaced by REND-1.15. GLQuake draws such a pair as it rasterizes them, so where their depths differ
  by rounding they flicker. QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`,
  `Quake/r_brush.c`, `R_DrawBrushModel`) has the option `gl_zfix`, off by default
  (`Quake/gl_rmain.c`, `cvar_t gl_zfix = {"gl_zfix", "0", CVAR_NONE}`), which before
  `R_RotateForEntity` moves the entity's origin by `-DIST_EPSILON` on each axis and after it
  moves it back, `DIST_EPSILON` being `(0.03125)` (`Quake/quakedef.h`). The renderer offers the
  same; the viewer turns it on unless asked for GLQuake's drawing, since it removes a visible
  flicker the map's author did not intend.
- **REND-1.13** A lightmap texel is `t = (sum of sample * scale) >> 7`, capped at 255, summed
  over the face's styles until one is 255, at most four, `scale` being the style's value at
  the time (`R_BuildLightMap`; REND-5 gives the values and the arithmetic).
- **REND-1.14** A face whose texinfo names no texture, or a texture with no data, is drawn with
  QuakeSpasm's stand-in (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, BSP-20.7).
  `Quake/gl_model.c`, `Mod_LoadTexinfo`, gives such a texinfo
  `loadmodel->textures[loadmodel->numtextures-1]` when `out->flags & TEX_SPECIAL` and
  `loadmodel->textures[loadmodel->numtextures-2]` otherwise. `Mod_LoadTextures` fills those slots
  with `r_notexture_mip2` and `r_notexture_mip`. `Mod_Init` makes both with `height = ... width =
  32;` and `Mod_PolyForUnlitSurface` uses `texscale = (1.0f/32.0f); //to match r_notexture_mip`. So
  the face's texture coordinates are REND-1.2's divided by 32 either way. `Quake/gl_texmgr.c`,
  `TexMgr_Init`, sets `r_notexture_mip->gltexture = r_notexture_mip2->gltexture = notexture;`, the 2
  by 2 image `notexture_data[16] = {159,91,83,255,0,0,0,255,0,0,0,255,159,91,83,255}; //black and
  pink checker` loaded `TEXPREF_NEAREST`. `Quake/r_world.c`, `R_DrawTextureChains_NoTexture`, draws
  such faces with `GL_Bind (t->gltexture);` and `DrawGLPoly (s->polys);` alone, and the lightmap
  passes skip `SURF_NOTEXTURE`, so the face has no lightmap: it is drawn at the checker's colour,
  lit by neither its samples nor a dynamic light. The renderer gives the stand-in a slot after the
  BSP's own textures and draws it as a 32 by 32 image of the checker in squares of 16 texels, at
  full brightness as REND-1.6's faces are. It diverges in one way: the image is drawn with the
  world's sampler and mipmaps, not `TEXPREF_NEAREST`, so with linear filtering the squares' edges
  blend and at a distance the checker averages to one colour.
- **REND-1.15** **Withdrawn** 2026-11-20: it made GLQuake's drawing the option `--nozfix`; L-30
  makes it Ironwail's setting `gl_zfix`; replaced by REND-1.16. GLQuake draws REND-1.11's pair as it
  rasterizes them, so where their depths differ by rounding they flicker. Ironwail
  (`andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`) has "a more precise
  ~hack~work-around for the z-fighting issues present in the original levels" (`README.md`) under
  `gl_zfix`, "`1`" by default (`Quake/gl_rmain.c`, "`// QuakeSpasm z-fighting fix`"), where
  QuakeSpasm's is "`0`" and moves the entity's origin by `-DIST_EPSILON` on each axis.
  `Quake/r_world.c`, `R_DrawBrushModels_Real`, gives a model's draw calls `zfix = !isworld &&
  !isdecal`, a decal being a static entity's alpha-tested faces. `R_AddBModelCall` sets the call's
  `CF_USE_POLYGON_OFFSET` from it unless `gl_zfix` is 0 or `map_checks` is set. The world vertex
  shader (`Quake/gl_shaders.h`) then does "`if ((call.flags & CF_USE_POLYGON_OFFSET) != 0u)
  gl_Position.z += ZBIAS;`". `ZBIAS` is "`-1./1024`" with `REVERSED_Z` (the clip control path, depth
  from 1 near to 0 far) and "`1./1024`" without. The preview host does the same by default, under
  ADR-0026. Every brush entity's clip depth is moved 1/1024 back, in its depth from 0 near to 1 far,
  the clip control path's amount. So of such a pair the world's face is seen. It has no alpha-tested
  brush faces, so no face is a decal, and no `map_checks`. GLQuake's drawing, REND-1.11's, is the
  option, `--nozfix`. The world is never moved.
- **REND-1.16** GLQuake draws REND-1.11's pair as it rasterizes them, so where their depths differ
  by rounding they flicker. Ironwail
  (`andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`) has "a more precise
  ~hack~work-around for the z-fighting issues present in the original levels" (`README.md`) under
  `gl_zfix`, "`1`" by default (`Quake/gl_rmain.c`, "`// QuakeSpasm z-fighting fix`"), where
  QuakeSpasm's is "`0`" and moves the entity's origin by `-DIST_EPSILON` on each axis.
  `Quake/r_world.c`, `R_DrawBrushModels_Real`, gives a model's draw calls `zfix = !isworld &&
  !isdecal`, a decal being a static entity's alpha-tested faces. `R_AddBModelCall` sets the call's
  `CF_USE_POLYGON_OFFSET` from it unless `gl_zfix` is 0 or `map_checks` is set. The world vertex
  shader (`Quake/gl_shaders.h`) then does "`if ((call.flags & CF_USE_POLYGON_OFFSET) != 0u)
  gl_Position.z += ZBIAS;`". `ZBIAS` is "`-1./1024`" with `REVERSED_Z` (the clip control path, depth
  from 1 near to 0 far) and "`1./1024`" without. The preview host does the same by default, under
  ADR-0026. Every brush entity's clip depth is moved 1/1024 back, in its depth from 0 near to 1 far,
  the clip control path's amount. So of such a pair the world's face is seen. It has no alpha-tested
  brush faces, so no face is a decal, and no `map_checks`. GLQuake's drawing, REND-1.11's, is the
  setting `gl_zfix 0` (CON-7.6), read each frame. The world is never moved.
- **REND-1.17** A Quake 64 texture's `shift` (BSP-25.2) scales the texture coordinates of
  each face QuakeSpasm's `BuildSurfaceDisplayList` builds, every face not drawn tiled:
  "`// Q64 RERELEASE texture shift`" `if (fa->texinfo->texture->shift > 0)`, each
  coordinate "`/= ( 2 * fa->texinfo->texture->shift)`" (`Quake/r_brush.c`,
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). A shift of 0, every other
  version's, changes nothing.

## REND-2 Moving textures

**Source:** `WinQuake/gl_rsurf.c`, `R_TextureAnimation`; `WinQuake/gl_warp.c`,
`SubdividePolygon`, `EmitWaterPolys`, `EmitSkyPolys`, `R_DrawSkyChain` and `R_InitSky`;
`WinQuake/gl_warp_sin.h` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

Some textures change over time: animated textures step through their frames, water and other
turbulent surfaces ripple, and the sky's two layers scroll.

### Behaviour

- **REND-2.1** A texture with frames (`anim_total` above 0) is drawn as the frame for
  `reletive = (int)(cl.time*10) % anim_total`: from the base, `anim_next` is followed while
  `anim_min > reletive || anim_max <= reletive` (`R_TextureAnimation`). The world is drawn
  with frame 0, so its `alternate_anims` are not used.
- **REND-2.2** A turbulent face's texture coordinates are the raw `s = DotProduct (verts, vecs[0])`
  and `t` the same with `vecs[1]`, without the offset `vecs[n][3]` (`SubdividePolygon`). They are
  drawn as `(s + turbsin[(int)((t*0.125+realtime) * TURBSCALE) & 255]) / 64` and `(t +
  turbsin[(int)((s*0.125+realtime) * TURBSCALE) & 255]) / 64` (`EmitWaterPolys`). `turbsin[i]` is `8
  sin(2πi/256)` and `TURBSCALE` is `256 / (2π)`, so the index is the angle `t*0.125 + realtime` in
  radians.
- **REND-2.3** The sky texture is 256 by 128, cut into two 128 by 128 layers that each repeat. Its
  right half is the solid layer and its left half the alpha layer. There colour 0 is transparent and
  takes the solid layer's average colour, "to avoid a fringe on the top level" when the layers are
  filtered (`R_InitSky`). Each layer's coordinates for a point `v` seen from the eye `r_origin` are:
  `dir = v - r_origin` with `dir[2]` tripled, `length = 6*63 / |dir|`, and `s = (speedscale +
  dir[0]*length) / 128`, `t = (speedscale + dir[1]*length) / 128`, where `speedscale` is
  `realtime*8` for the solid layer and `realtime*16` for the alpha layer, less `(int)speedscale &
  ~127`. The alpha layer is blended over the solid one (`EmitSkyPolys`, `R_DrawSkyChain`).
- **REND-2.4** **Withdrawn** 2026-11-02: it said GLQuake cuts the faces at 64-unit
  boundaries; the size is `gl_subdivide_size`, 128 by default (`gl_model.c`). Replaced by
  REND-2.5.
- **REND-2.5** GLQuake computes REND-2.2 and REND-2.3 at the vertices of faces it cuts at
  multiples of `gl_subdivide_size` (`REND_SUBDIVIDE_SIZE`, 128 by default) on each axis
  (`GL_SubdivideSurface`, `SubdividePolygon`), with `turbsin` indexed in 256 steps. This
  renderer computes the same formulas for each pixel, with `8 sin` of the angle itself: a
  deliberate divergence, which draws the warp and the sky without the subdivision and gives
  each pixel the value GLQuake gives the vertices near it.
- **REND-2.6** **Withdrawn** 2026-11-20: it made `r_litwater 0` the option `--nolitwater`; L-30
  makes it the setting `r_litwater`; replaced by REND-2.7. QuakeSpasm draws lit water, a liquid
  compiled with a lightmap (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`;
  `Quakespasm.txt`, 0.95.0: "Add support for lit water"), as Ironwail does ("support for lightmapped
  liquid surfaces", `andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`,
  `README.md`). `Quake/gl_model.c`, `Mod_LoadFaces`, gives a `*` or `!` face `SURF_DRAWTURB`, and
  `SURF_DRAWTILED` only when its texinfo has `TEX_SPECIAL`; "`else if (out->samples &&
  !loadmodel->haslitwater)`" sets the model's `haslitwater` (BSP-20.11). `Quake/r_brush.c`,
  `GL_CreateSurfaceLightmap`, skips only a `SURF_DRAWTILED` face. So such a liquid has a lightmap,
  made again for its styles and dynamic lights as a lit face's (REND-5.5, REND-7).
  `BuildSurfaceDisplayList` gives it lightmap coordinates as any face (REND-1.3) and texture
  coordinates "`// match Mod_PolyForUnlitSurface`", the raw dot products. `Quake/r_world.c`,
  `R_DrawTextureChains_Water`, draws a texture's liquid faces with its world program when
  "`cl.worldmodel->haslitwater && r_litwater.value`". That is the warped texture times the lightmap
  with `gl_overbright`. `r_litwater` is "`1`" by default (`Quake/gl_rmain.c`). Otherwise it draws
  the liquid as unlit water. It asks for `TEX_SPECIAL` on the first face of a texture's chain. The
  preview host does the same by default, under ADR-0026, in a map whose world has a liquid face not
  drawn tiled with samples. Every liquid face of every model not drawn tiled is then drawn with
  REND-2.2's warp times its lightmap, as a lit face is (REND-1.7, REND-13.19), with no fullbright
  glow and with REND-9.1's alpha. It asks for each face's own flags rather than its chain's first.
  With the option `--nolitwater`, QuakeSpasm's `r_litwater 0`, every liquid is drawn at its
  texture's colour, as GLQuake draws it (REND-1.6), its lightmap still made. id's qbsp gives every
  `*` texture `TEX_SPECIAL`, so id's maps have no lit water; and GLQuake's loader draws every liquid
  tiled (BSP-9.5), so a map read with it has none either.
- **REND-2.7** QuakeSpasm draws lit water, a liquid compiled with a lightmap
  (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`; `Quakespasm.txt`, 0.95.0: "Add
  support for lit water"), as Ironwail does ("support for lightmapped liquid surfaces",
  `andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`, `README.md`).
  `Quake/gl_model.c`, `Mod_LoadFaces`, gives a `*` or `!` face `SURF_DRAWTURB`, and `SURF_DRAWTILED`
  only when its texinfo has `TEX_SPECIAL`; "`else if (out->samples && !loadmodel->haslitwater)`"
  sets the model's `haslitwater` (BSP-20.11). `Quake/r_brush.c`, `GL_CreateSurfaceLightmap`, skips
  only a `SURF_DRAWTILED` face. So such a liquid has a lightmap, made again for its styles and
  dynamic lights as a lit face's (REND-5.5, REND-7). `BuildSurfaceDisplayList` gives it lightmap
  coordinates as any face (REND-1.3) and texture coordinates "`// match Mod_PolyForUnlitSurface`",
  the raw dot products. `Quake/r_world.c`, `R_DrawTextureChains_Water`, draws a texture's liquid
  faces with its world program when "`cl.worldmodel->haslitwater && r_litwater.value`". That is the
  warped texture times the lightmap with `gl_overbright`. `r_litwater` is "`1`" by default
  (`Quake/gl_rmain.c`). Otherwise it draws the liquid as unlit water. It asks for `TEX_SPECIAL` on
  the first face of a texture's chain. The preview host does the same by default, under ADR-0026, in
  a map whose world has a liquid face not drawn tiled with samples. Every liquid face of every model
  not drawn tiled is then drawn with REND-2.2's warp times its lightmap, as a lit face is (REND-1.7,
  REND-13.19), with no fullbright glow and with REND-9.1's alpha. It asks for each face's own flags
  rather than its chain's first. With the setting `r_litwater 0` (CON-7.6), read each frame as
  QuakeSpasm reads it as it draws, every liquid is drawn at its texture's colour, as GLQuake draws
  it (REND-1.6), its lightmap still made. id's qbsp gives every `*` texture `TEX_SPECIAL`, so id's
  maps have no lit water; and GLQuake's loader draws every liquid tiled (BSP-9.5), so a map read
  with it has none either.
- **REND-2.8** QuakeSpasm loads a Quake 64 BSP's (BSP-25) sky with `Sky_LoadTextureQ64` instead of
  REND-2.3's cut: "Quake64 sky textures are 32*64", and one of another size draws a developer
  warning, `Q64 sky texture %s is %d x %d, expected 32 x 64`, and is still cut unless it is narrower
  than 1 or shorter than 2, when it has no layers. With `halfheight = mt->height / 2`, the texture's
  upper `width * halfheight` texels are the alpha layer, each at its palette colour with alpha 128
  ("this look ok to me!"). The next `width * halfheight` are the solid layer. Each is `width` by
  `halfheight`, and scrolls and is blended as REND-2.3's (`gl_sky.c`, `Sky_LoadTextureQ64`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `REND_SUBDIVIDE_SIZE` | 128 | `gl_model.c`, `gl_subdivide_size` default |
| `REND_TURBSCALE` | 256 / (2 pi) | `gl_warp.c`, `TURBSCALE` |
| `REND_TURB_AMPLITUDE` | 8 | `gl_warp_sin.h` |
| `REND_SKY_SOLID_SPEED` | 8 | `gl_warp.c`, `EmitBothSkyLayers` |
| `REND_SKY_CLOUD_SPEED` | 16 | `gl_warp.c`, `EmitBothSkyLayers` |
| `REND_SKY_SCALE` | 378 | `gl_warp.c`, `EmitSkyPolys` (`6 * 63`) |

## REND-3 Colour, filtering and the view

**Source:** `WinQuake/gl_vidnt.c`, `Check_Gamma`; `WinQuake/gl_draw.c`, `GL_Upload32`,
`GL_ResampleTexture`, `GL_MipMap`, `gl_filter_min` and `gl_filter_max`; `WinQuake/gl_model.c`,
`Mod_LoadTextures`; `WinQuake/gl_screen.c`, `CalcFov` and `scr_fov`; `WinQuake/gl_rmain.c`,
`R_SetupGL` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

How GLQuake turns the palette into colours, filters its textures and sets up its view, which
decide how bright and how smooth a frame looks.

### Behaviour

- **REND-3.1** Each byte of the palette is corrected before any texture is made from it:
  `f = pow ((pal[i]+1)/256.0, vid_gamma)` and the byte becomes `f*255 + 0.5`, kept within 0 to
  255 (`Check_Gamma`). `vid_gamma` is `-gamma`'s value when it is given, else 1 on a 3Dfx
  card and 0.7 on any other ("default to 0.7 on non-3dfx hardware"). This renderer runs on no
  3Dfx card, so its gamma is 0.7 unless the caller gives another. The lightmaps are not
  corrected.
- **REND-3.2** A world texture is loaded with mipmaps (`GL_LoadTexture (..., true, false)` in
  `Mod_LoadTextures`). Its width and height are each raised to the next power of two and the image
  point-sampled to that size (`GL_ResampleTexture`). Each smaller level, down to 1 by 1, is then the
  average of each 2 by 2 block of the one above with `(a+b+c+d)>>2` per channel (`GL_MipMap`). A
  level whose height is 1 averages no rows and keeps the bytes it starts with, as `GL_MipMap`'s
  `height >>= 1` loop does.
- **REND-3.3** World textures are drawn with `gl_filter_min = GL_LINEAR_MIPMAP_NEAREST` and
  `gl_filter_max = GL_LINEAR`: linear within the nearest mip level. The sky's layers and the
  lightmaps are drawn `GL_LINEAR` with no mipmaps (`R_InitSky`, `GL_BuildLightmaps`).
- **REND-3.4** The view's field of view is `fov` 90 degrees across, and its height
  `CalcFov (fov_x, width, height)`: `x = width/tan(fov_x/360*M_PI)`, `a = atan (height/x)`, in
  degrees `a*360/M_PI`. It draws from 4 to 4096 units (`MYgluPerspective (r_refdef.fov_y,
  screenaspect, 4, 4096)` in `R_SetupGL`).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `REND_LIGHT_SHIFT` | 7 | `WinQuake/gl_rsurf.c`, `t >>= 7` in `R_BuildLightMap` |
| `REND_UNSET_STYLE` | 256 | `WinQuake/gl_rlight.c`, `d_lightstylevalue[j] = 256` in `R_AnimateLight` for a style with no string |
| `REND_ANIM_RATE` | 10 frames a second | `WinQuake/gl_rsurf.c`, `(int)(cl.time*10)` in `R_TextureAnimation` |
| `REND_TURB_AMPLITUDE` | 8 | `WinQuake/gl_warp_sin.h`, the peak of `turbsin` |
| `REND_GAMMA` | 0.7 | `WinQuake/gl_vidnt.c`, `vid_gamma = 0.7` in `Check_Gamma` |
| `REND_FOV_X` | 90 | `WinQuake/gl_screen.c`, `scr_fov = {"fov","90"}` |
| `REND_NEAR`, `REND_FAR` | 4, 4096 | `WinQuake/gl_rmain.c`, `MYgluPerspective (..., 4, 4096)` in `R_SetupGL` |
| `REND_LIGHTMAP_TEXEL` | 16 | `WinQuake/gl_rsurf.c`, `light_s*16` and `(extents[0]>>4)+1` |

## REND-4 Alias models

**Source:** `WinQuake/gl_rmain.c`, `R_DrawAliasModel`, `R_SetupAliasFrame`,
`GL_DrawAliasFrame`, `R_DrawViewModel` and `R_RotateForEntity`; `WinQuake/gl_model.c`,
`Mod_FloodFillSkin`, `Mod_LoadAllSkins` and `Mod_LoadAliasGroup`; `WinQuake/gl_mesh.c`,
`BuildTris`; `WinQuake/gl_rlight.c`, `R_LightPoint` and `RecursiveLightPoint`;
`WinQuake/anorm_dots.h`; `WinQuake/cl_main.c`, `CL_RelinkEntities`; `WinQuake/mathlib.c`,
`anglemod`; `WinQuake/gl_vidnt.c`, `VID_SetPalette`; `WinQuake/gl_rmisc.c`,
`R_TranslatePlayerSkin`; `WinQuake/cl_parse.c`, `CL_ParseUpdate` and `CL_NewTranslation`;
`WinQuake/render.h`, `TOP_RANGE` and `BOTTOM_RANGE`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`). The colour clamp is OpenGL 1.1,
section 2.13.6. The pose blend is `Quake/r_alias.c`, `GL_DrawAliasFrame`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

GLQuake draws an alias model (`.mdl`: monsters, weapons, items, torches) as one pose of
triangles, turned and moved to its entity, its skin modulated by a shade per vertex from the
world's light below the entity.

### Behaviour

- **REND-4.1** Before each skin, and each frame of a skin group, is uploaded,
  `Mod_FloodFillSkin` runs on `skin`, the pixels after the *first* skin's type, never on the
  skin being uploaded: `skin = (byte *)(pskintype + 1)` is set once and every call passes it.
  It fills the region of `fillcolor = skin[0]` joined to pixel (0, 0), breadth first through a
  4096-entry ring (`FLOODFILL_FIFO_SIZE`) that ends when its read and write positions meet, so an
  overflow ends the fill early. Each queued pixel is marked 255; each pixel taken from the ring
  becomes the last neighbour colour that is neither `fillcolor` nor 255 seen in the order
  left, right, up, down, else `filledcolor`. `filledcolor` is the first index whose
  `d_8to24table` entry equals `255 << 0`; `VID_SetPalette` makes every entry
  `(255<<24) + r + (g<<8) + (b<<16)` and clears entry 255's alpha, so only entry 255, when its
  colour is (255, 0, 0), can match, and otherwise `filledcolor` is 0. Nothing is filled when
  `fillcolor` is `filledcolor` or 255.
- **REND-4.2** A skin has four slots, `gl_texturenum[i][4]`. A single skin fills all four. A
  group's frame `j` goes in slot `j&3`, and after the loop
  `for (; j < 4; j++) gl_texturenum[i][j&3] = gl_texturenum[i][j - k]` with `k` the group's
  count. The slot drawn is `anim = (int)(cl.time*10) & 3`. GLQuake does not check the entity's
  `skinnum`; a skin the model does not have is drawn as skin 0 here, our choice.
- **REND-4.3** A corner's skin coordinates are `s = stverts[k].s`, plus `skinwidth / 2` when the
  vertex is on the seam and the triangle does not face front, then `(s + 0.5) / skinwidth` and
  `(t + 0.5) / skinheight` (`BuildTris`). Strips join only triangles with the same
  `facesfront`, so this is the triangle's own. A skin is uploaded as a world texture is,
  `GL_LoadTexture (..., true, false)`: palette, resampling, mipmaps and filtering as REND-3.2
  and REND-3.3, every pixel opaque.
- **REND-4.4** A frame entry is one pose, or a group of poses whose `interval` is the group's
  *first* interval (`Mod_LoadAliasGroup`). The pose drawn is the frame's first, plus
  `(int)(cl.time / interval) % numposes` when it has more than one. A frame the model does not
  have draws frame 0 ("no such frame"). An interval of 0 or less is refused when the model
  loads (`Mod_LoadAliasGroup: interval<=0`); a NaN one, which loads, holds the first pose here,
  our choice: id's int conversion of a NaN quotient is undefined.
- **REND-4.5** A vertex is at `v * scale + scale_origin` in the model (`glTranslatef
  (scale_origin)`, `glScalef (scale)`), turned and moved by `R_RotateForEntity`: roll about x,
  then `-angles[0]` about y, then yaw about z, then the origin. Unlike a brush model
  (REND-1.9) the pitch is not negated first.
- **REND-4.6** **Withdrawn** 2026-10-30: it held every style at `REND_UNSET_STYLE`, which
  lightstyles now replace with their values; replaced by REND-4.10 and REND-5.6. `R_LightPoint (p)`
  is 255 in a map with no lighting lump. Otherwise it follows the line from `p` to 2048 units below
  it through the world's nodes from node 0. On a node it goes down the side `front < 0` of `start`,
  and only there when `end` is on the same side. Else it goes to the crossing `mid = start + (end -
  start) * front/(front-back)`, then the node's faces, then the far side from `mid`. A face drawn
  tiled (sky, water) is skipped. For the others, `s` and `t` are the texinfo's dot products at `mid`
  with their offsets, truncated to ints; a face is hit when `s - texturemins[0]` and `t -
  texturemins[1]` are each from 0 to its extents. A face hit with no samples gives 0; one with
  samples gives `(sum over its styles of sample * style value) >> 8` at sample `(dt>>4) *
  ((extents[0]>>4)+1) + (ds>>4)`, every style at `REND_UNSET_STYLE`. A leaf hit with nothing gives
  0.
- **REND-4.7** `ambientlight` and `shadelight` start as `R_LightPoint (origin)`. `ambientlight`
  is capped at 128, and when `ambientlight + shadelight > 192`, `shadelight` becomes
  `192 - ambientlight`. Then `progs/flame2.mdl` and `progs/flame.mdl` are set to 256 ("make
  torches full light"), and `shadelight` is divided by 200. The view model's floor of 24, the
  players' floor of 8 and the dynamic lights come before the caps: REND-4.11.
- **REND-4.8** The shade of a vertex is `shadedots[lightnormalindex] * shadelight`, with
  `shadedots` the row `((int)(angles[1] * (SHADEDOT_QUANT / 360.0))) & (SHADEDOT_QUANT - 1)` of
  `r_avertexnormal_dots`, 16 rows of 256 entries. It is given to `glColor3f`, so it is clamped
  to 0 to 1 before it is interpolated: OpenGL 1.1, 2.13.6, "After lighting (whether enabled or
  not), RGBA colors are clamped to the range [0, 1]." It is interpolated across the triangle
  (`gl_smoothmodels`, `GL_SMOOTH`), and the skin's colour is multiplied by it (`GL_MODULATE`).
- **REND-4.9** A model whose header has `EF_ROTATE` (items and weapons) is drawn with yaw
  `bobjrotate = anglemod(100*cl.time)` (`CL_RelinkEntities`), with `anglemod (a)` of the float
  `a` being `(360.0/65536) * ((int)(a*(65536/360.0)) & 65535)`.
- **REND-4.11** Before REND-4.7's caps, `R_DrawAliasModel` does this, in order:
  - It raises the view model's (`cl.viewent`) `ambientlight` and `shadelight` to 24 when below it.
  - For every live dynamic light (`die >= cl.time`) it adds `add = radius - |origin - light origin|`
    to both when `add > 0`.
  - It raises a player's (entity 1 to `cl.maxclients`) to 8 when below it.

  `ambientlight` and `shadelight` are `gl_rmain.c`'s file-scope floats (the `int` pair in
  `R_DrawViewModel` is unused), so nothing is truncated. `R_DrawViewModel` draws nothing while
  `cl.items & IT_INVISIBILITY` or `cl.stats[STAT_HEALTH] <= 0`, and draws the view model with
  `glDepthRange (gldepthmin, gldepthmin + 0.3*(gldepthmax-gldepthmin))`, the nearest 0.3 of the
  depth range, after the scene and before the water ("hack the depth range to prevent view model
  from poking into walls").
- **REND-4.12** QuakeSpasm's `GL_DrawAliasFrame` blends two poses when they differ: a vertex
  is `verts1->v[0]*iblend + verts2->v[0]*blend`, and the same of y and z, with `blend` the entity's lerp fraction
  (CLIENT-7.3) and `iblend = 1 - blend`, and its shade dot `shadedots[n1] * iblend +
  shadedots[n2] * blend` from the two poses' normals; equal poses draw the first with no
  blend. The preview host draws the blend; GLQuake (REND-4.4) is the `blend` 0 case.

- **REND-4.10** `R_LightPoint (p)` is 255 in a map with no lighting lump. Otherwise it follows the
  line from `p` to 2048 units below it through the world's nodes from node 0. On a node it goes down
  the side `front < 0` of `start`, and only there when `end` is on the same side. Else it goes to
  the crossing `mid = start + (end - start) * front/(front-back)`, then the node's faces, then the
  far side from `mid`. A face drawn tiled (sky, water) is skipped. For the others, `s` and `t` are
  the texinfo's dot products at `mid` with their offsets, truncated to ints; a face is hit when `s -
  texturemins[0]` and `t - texturemins[1]` are each from 0 to its extents. A face hit with no
  samples gives 0; one with samples gives `(sum over its styles of sample * style value) >> 8` at
  sample `(dt>>4) * ((extents[0]>>4)+1) + (ds>>4)`, the style values as REND-5.6 says. A leaf hit
  with nothing gives 0.
- **REND-4.13** `R_TranslatePlayerSkin (playernum)` (`gl_rmisc.c`) builds an identity table. Then
  for `i` in 0 to 15 it sets `translate[TOP_RANGE+i]` to `top+i` and `translate[BOTTOM_RANGE+i]` to
  `bottom+i`. For a row of 128 or more it sets `top+15-i` and `bottom+15-i` ("the artists made some
  backwards ranges"). There `top = colors & 0xf0`, `bottom = (colors &15)<<4`, `colors` is the
  slot's `cl.scores[playernum].colors`, and `TOP_RANGE` is 16 and `BOTTOM_RANGE` 96 (`render.h`). It
  translates `texels[skinnum]` of `cl_entities[1+playernum]`'s alias model, the 8-bit pixels after
  REND-4.1's flood fill and a group's first image, or `texels[0]` for a skin number out of range,
  into `playertextures + playernum`. `CL_ParseUpdate` calls it when a player's model or skin number
  changes and `CL_NewTranslation` when its colours do (`cl_parse.c`). `R_DrawAliasModel` binds
  `playertextures - 1 + i` instead of the skin for entity `i` from 1 to `cl.maxclients` when its
  colormap is not `vid.colormap`, that is, a nonzero colormap ("Heads are just uncolored"). The
  renderer keeps one translated skin per slot, up to 16, remade when the entity's model, skin or
  colours change.
- **REND-4.14** `R_DrawAliasModel` binds a player's translated skin only "`if
  (currententity->colormap != vid.colormap && !gl_nocolors.value)`" (`WinQuake/gl_rmain.c`);
  `gl_nocolors`, 0, set draws every player in its model's own skin.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `REND_SHADEDOT_QUANT` | 16 | `WinQuake/gl_rmain.c`, `#define SHADEDOT_QUANT 16` |
| `REND_SHADE_SCALE` | 200 | `WinQuake/gl_rmain.c`, `shadelight = shadelight / 200.0` in `R_DrawAliasModel` |
| `REND_LIGHT_DEPTH` | 2048 | `WinQuake/gl_rlight.c`, `end[2] = p[2] - 2048` in `R_LightPoint` |
| `REND_ROTATE_RATE` | 100 degrees a second | `WinQuake/cl_main.c`, `anglemod(100*cl.time)` in `CL_RelinkEntities` |

## REND-5 Light styles

**Source:** `WinQuake/gl_rlight.c`, `R_AnimateLight` and `R_LightPoint`; `WinQuake/gl_rsurf.c`,
`R_BuildLightMap` and `R_RenderBrushPoly`; `WinQuake/r_main.c`, `d_lightstylevalue`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`); Ironwail's `R_AnimateLight`
for REND-5.8 ([ADR-0026](../adr/0026-preview-host-later-engine-improvements.md)).

A face's lightmaps are one per light style it lists. The progs sets each style's string with
`lightstyle`, a letter a tenth of a second; GLQuake turns the letters into a scale for each
style every frame and rebuilds the lightmaps of the faces whose styles changed.

### Behaviour

- **REND-5.1** There are 64 styles (`MAX_LIGHTSTYLES`). A face lists up to four, ended by 255
  (`MAXLIGHTMAPS`).
- **REND-5.2** A style with no string, or an empty one (`!cl_lightstyle[j].length`), is 256.
- **REND-5.3** Otherwise its value at time `cl.time` is `(map[k] - 'a') * 22` with
  `k = (int)(cl.time*10) % length`, so `a` is 0, `m` ("normal light") 264 and `z` ("double
  bright") 550. A letter before `a` gives a negative value, as id's code does. A negative time
  makes id's `k` negative and reads before the string; this renderer reads the first letter
  then, our choice, since the result in id's code is undefined.
- **REND-5.4** `d_lightstylevalue` is an `int` and `R_BuildLightMap`'s `scale` an `unsigned`, so the
  products and their sum are unsigned and wrap. The sum is then read into the signed `int t`,
  shifted right by 7 and capped at 255. GLQuake's luminance texture keeps `255 - t` as a byte. So
  the light drawn is the low byte of `t` when `t` is below 256, and 255 above it.
- **REND-5.5** GLQuake rebuilds a face's lightmap when one of its styles' values differs from
  the value it was built with (`R_RenderBrushPoly`: `d_lightstylevalue[fa->styles[maps]] !=
  fa->cached_light[maps]`). This renderer builds the faces whose styles changed again in the
  atlas; the texels are the same.
- **REND-5.6** `R_LightPoint` sums `sample * scale` with the same style values into the `int r`,
  so its products wrap the same way, and shifts it right by 8 (`RecursiveLightPoint`).
- **REND-5.7** Faces made again reach the GPU as QuakeSpasm uploads its lightmaps
  (`R_UploadLightmap`, Quake/r_brush.c at
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`): each block grows a rectangle,
  `lm->rectchange`, to every face built in it, and only that is written,
  "`glTexSubImage2D(GL_TEXTURE_2D, 0, 0, lm->rectchange.t, LMBLOCK_WIDTH, lm->rectchange.h, ...)`",
  with `LMBLOCK_WIDTH` and `LMBLOCK_HEIGHT` 256 (Quake/glquake.h). This renderer keeps one atlas cut
  into 256 by 256 blocks. A face counts in the block of its top left texel. Each block's rectangle,
  clipped to the atlas, is written once a frame, its columns as well as its rows, where QuakeSpasm
  writes the block's full width. The texels drawn are the same.
- **REND-5.8** Ironwail blends a style from one letter to the next
  (`andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd`, `Quake/gl_rlight.c`,
  `R_AnimateLight`), with the option `r_lerplightstyles`, "`1`" by default (`Quake/gl_rmain.c`:
  "`0=off; 1=skip abrupt transitions; 2=always lerp`"): `f = cl.time * 10.0; base = floor(f); i =
  (int)base; f -= base;`, `f = 0.0` when the option is 0; for a style with a string, `k = i %
  cl_lightstyle[j].length; n = k + 1; if (n == cl_lightstyle[j].length) n = 0;`, both turned into
  letters less `'a'`; below 2, "only interpolate abrupt changes (e.g. flickering light in e1m1) if
  r_lerplightstyles >= 2": `if (r_lerplightstyles.value < 2.f && abs(n - k) >= ('m' - 'a') / 2) n =
  k;`; and `d_lightstylevalue[j] = (int)(k*22 + (n-k)*22*f);`, in double. The preview host blends as
  `r_lerplightstyles 1` does by default, under ADR-0026 (a visible defect, the ten steps a second of
  a fading light, fixed as the later engine fixes it). It offers 2, and keeps id's REND-5.3 as the
  option 0, `floor` and all. With 0 it truncates `cl.time*10` as id does. A negative time reads the
  first letter for `k`, and for `n` when it would read before the string, as REND-5.3 does. A
  style's value changes every frame while it fades, so its faces are made again each frame
  (REND-5.5).

## REND-6 Coloured light

**Source:** `Quake/gl_model.c`, `Mod_LoadLighting`, and `Quake/r_brush.c`, `R_BuildLightMap`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). A `.lit` file is read as BSP-18
says.

QuakeSpasm, through LordHavoc's `.lit` support, lights a map in colour when a `.lit` file sits
beside it: a red, green and blue sample for each byte of the lighting lump.

### Behaviour

- **REND-6.1** **Withdrawn** 2026-12-04: it gave a map's light as a `.lit`'s or the grey of
  each byte, before Half-Life's and Quake 64's coloured lighting was drawn; replaced by
  REND-6.3. It read: with a `.lit` file the samples of a face are its triples, from `lightdata +
  (lofs * 3)`; without one, each byte of the lighting lump is its own red, green and blue.
- **REND-6.2** **Withdrawn** 2026-12-04: it drew a map without a `.lit` as GLQuake does, a Half-Life
  or Quake 64 map's coloured light included; replaced by REND-6.4. It read: each channel is summed
  as REND-1.13 sums a texel, into an `unsigned` that wraps, shifted right by 7 and capped at 255.
  The renderer draws a map without a `.lit` file as GLQuake does (REND-5.4), and one with it as
  QuakeSpasm does.
- **REND-6.3** A face's samples are three bytes each in QuakeSpasm's `lightdata`, from
  `lightdata + (lofs * 3)` ("lit support via lordhavoc"), or `+ lofs` in a Half-Life BSP
  (BSP-22.3), `lofs` halved in a Quake 64 BSP (BSP-25.6). `lightdata` is a used `.lit`'s
  triples; without one, each byte of the lighting lump as its own red, green and blue ("expand
  the white lighting data to color"), a Half-Life BSP's lump as it is, or a Quake 64 BSP's
  samples unpacked (BSP-25.5): `qs_bsp::Bsp::light_data`. The light point of REND-13.20 reads
  the same samples.
- **REND-6.4** Each channel is summed as REND-1.13 sums a texel, into an `unsigned` that wraps,
  shifted right by 7 (`r = *bl++ >> 7`) and capped at 255. The renderer draws a map whose light is
  grey, a BSP29 or BSP2 map without a `.lit` file, as GLQuake does (REND-5.4). It draws one whose
  light is coloured, from a `.lit` or a Half-Life or Quake 64 BSP, as QuakeSpasm does.

## REND-7 Dynamic lights

**Source:** `WinQuake/gl_rlight.c`, `R_PushDlights`, `R_MarkLights`, `R_RenderDlights`,
`R_RenderDlight`, `AddLightBlend`; `WinQuake/gl_rsurf.c`, `R_AddDynamicLights`,
`R_BuildLightMap`, `R_DrawBrushModel` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The client's dynamic lights (CLIENT-5.5, CLIENT-5.7) light the faces near them for a frame.

### Behaviour

- **REND-7.1** Each frame, before the view is drawn, every live light (`die` not before `cl.time`,
  radius not 0) is pushed through the world's nodes from the root. At a node, with `dist` the
  light's origin against the node's plane:
  - Only the front child is visited when `dist > radius`.
  - Only the back child is visited when `dist < -radius`.
  - Otherwise every face of the node gets the light's bit (`1 << i`) for this frame, and both
    children are visited.

  A leaf ends the walk.
- **REND-7.2** A face with light bits this frame has its lightmap rebuilt with the lights added
  (`R_AddDynamicLights`). For each marked light, `rad = radius - |dist|` with `dist` the light's
  origin against the face's plane. A light with `rad < minlight` (the light's `minlight`) adds
  nothing. Else `minlight = rad - minlight`, the light's impact on the plane is `origin - normal *
  dist`, and `local` is its texture coordinates less the face's `texturemins`. For each lightmap
  texel `(s, t)`, with `sd = |local.s - 16 s|` and `td =
  |local.t - 16 t|` as ints, the distance is `sd + (td >> 1)` when `sd > td` and `td + (sd >>
  1)` otherwise; a texel with `dist < minlight` gets `(rad - dist) * 256` added to its
  `blocklights` sum, which REND-5.4 then shifts and caps.
- **REND-7.3** `R_LightPoint` (REND-5.6) is not changed by dynamic lights.
- **REND-7.4** `gl_flashblend` is 1 by default in GLQuake and off in the FitzQuake lineage. It is
  off here by ADR-0012's rule, since the lineage lights the lightmaps instead. With it a light is
  drawn as a fan of 16 triangles of radius `radius * 0.35` facing the view, additive, with the
  centre `(0.2, 0.1, 0)` and the rim black, and no face is marked. A light the eye is inside adds
  `(1, 0.5, 0)` at `radius * 0.0003` to the view blend (VIEW-4.6).
- **REND-7.5** When the model's `firstmodelsurface` is not 0, `R_DrawBrushModel` marks a brush
  entity's own faces the same way (REND-7.1). It starts from its model's `hulls[0].firstclipnode`,
  the model's first node, with the light's origin as it is in the world. The planes are the model's
  own, so a moved entity is lit as if it stood where its model was built.
- **REND-7.6** A face of a node the sphere straddles (REND-7.1) is marked only when the light
  reaches it. QuakeSpasm's `R_MarkLights` (Quake/gl_rlight.c at
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`, from FitzQuake) does the same. With
  `impact = origin - normal * dist`, it computes "`l = DotProduct (impact, surf->texinfo->vecs[0]) +
  surf->texinfo->vecs[0][3] - surf->texturemins[0]; s = l+0.5;if (s < 0) s = 0;else if (s >
  surf->extents[0]) s = surf->extents[0]; s = l - s;`". `t` is the same on the second axis, and each
  is assigned to an int toward zero. The face is marked when "`(s*s+t*t+dist*dist) < maxdist`",
  `maxdist` the radius squared. The squares are summed in a double here, where C's ints would
  overflow for a light some 46,000 texture units off, our choice. id's code marks every face of the
  node. A face this skips is one REND-7.2 adds no light to, since REND-7.2's texel distance is never
  less than the straight one. The exception is within a texture unit of the radius, where the two
  truncations to ints can differ. So fewer faces are made again.
- **REND-7.7** The renderer takes the first 64 of the client's lights, QuakeSpasm's
  `MAX_DLIGHTS` (Quake/client.h at sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`:
  "`#define MAX_DLIGHTS 64 //johnfitz -- was 32`"), each face keeping a bit for each
  (Quake/gl_model.h: "`unsigned int dlightbits[(MAX_DLIGHTS + 31) >> 5];`"), where id's keeps 32
  in one `int`. A client with id's limits (CLIENT-8.2) gives it at most 32.
- **REND-7.8** A light's colour (CLIENT-5.8) scales what it adds to each channel, as
  QuakeSpasm's `R_AddDynamicLights` (`Quake/r_brush.c`) does: "`cred =
  cl_dlights[lnum].color[0] * 256.0f;`" and "`bl[0] += (int) (brightness * cred);`", green and
  blue the same, `brightness` REND-7.2's `rad - dist`; a white light adds REND-7.2's `(rad -
  dist) * 256` to each. Both looks draw it so, as both draw a `.lit` (REND-6.4), our choice.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `REND_MAX_DLIGHTS` | 64 | QuakeSpasm's `Quake/client.h`, `MAX_DLIGHTS` ("64 //johnfitz -- was 32"); id's `client.h` has 32 (REND-7.7) |
| `REND_FLASHBLEND_SCALE` | 0.35 | `gl_rlight.c`, `R_RenderDlight` |

## REND-8 Skyboxes

**Source:** `Quake/gl_sky.c`, `Sky_NewMap`, `Sky_LoadSkyBox`, `Sky_ProjectPoly`,
`Sky_EmitSkyBoxVertex`, `Sky_DrawSkyBox` and `Sky_DrawSky`; `Quake/image.c`, `Image_LoadImage`,
`Image_LoadTGA` and `Image_LoadPCX`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). The two scrolling layers of id's
sky are REND-2.3.

### Behaviour

- **REND-8.1** QuakeSpasm reads the worldspawn's `sky` key (also `skyname` and `qlsky`) as a skybox
  name. It loads the six faces `gfx/env/<name><side>` for the sides `rt`, `bk`, `lf`, `ft`, `up`,
  `dn`. A map with one draws the box where its sky faces are instead of the layers. Its `skyfog` key
  (the `r_skyfog` setting, 0.5, when absent) is the fraction of the fog colour (REND-10) blended
  over the sky. That is done only while the fog density is above 0 and `skyfog` is above 0
  (`Fog_GetDensity() > 0 && skyfog > 0`). The preview host draws a skybox when the map names one,
  under ADR-0012.
- **REND-8.2** QuakeSpasm's `Sky_NewMap` reads the worldspawn's keys, a leading `_` and trailing
  spaces dropped. It calls `Sky_LoadSkyBox (value)` for each `sky`, `skyname` and `qlsky` in turn,
  so the last one read decides, an empty value turning the box off. `skyfog` is `atof (value)`, 0
  for text that is not a number. `Sky_LoadSkyBox` reads `gfx/env/<name><suf[i]>` for `suf` `rt`,
  `bk`, `lf`, `ft`, `up`, `dn` through `Image_LoadImage`, which tries `<file>.tga`, then
  `<file>.pcx`. A face it cannot read is `notexture`; when none is read it "go[es] back to scrolling
  sky". `Image_LoadPCX` takes only signature 0x0A, version 5, encoding 1, 8 bits a pixel and one
  colour plane (`Sys_Error` otherwise); the picture is `xmax - xmin + 1` by
  `ymax - ymin + 1`, the palette the file's last 768 bytes, and each row decodes until
  `bytes_per_line`
    pixels, a byte from 0xC0 a run of `byte & 0x3F` of the next byte, writing from the row's start,
    so the next row overwrites the padding and anything past the width. `Image_LoadTGA` stores rows
    from the top, flipping a file without attribute bit 0x20. The first file found decides. So a
    `.tga` that does not read is a face not read, not the `.pcx` beside it. The preview host reads
    the TGA with the `image` crate. It diverges where QuakeSpasm stops or reads outside the file: a
    file it cannot read, a PCX that ends before its pixels or its palette, or one whose
    `bytes_per_line` is less than its width (whose rows QuakeSpasm leaves zero, so a small file
    could ask for gigabytes), is a face not read. A face not read is black instead of `notexture`'s
    debug checkerboard, and the faces share one texture array at the first read face's size, a face
    of another size taken at its nearest texels. A box larger than the device's largest texture
    keeps the scrolling layers.
- **REND-8.3** `Sky_DrawSky` draws the sky faces into the depth buffer before the world. It then
  draws the box's six faces at `gl_farclip / sqrt(3)` around `r_origin` with
  `glDepthFunc(GL_GEQUAL)` and no depth write, so the box shows only through the sky faces. `#if 1
  /* FIXME */` always draws whole faces, `skymins` -1 and `skymaxs` 1. A direction `v` falls on
  `Sky_ProjectPoly`'s axis: 0 or 1 (+x, -x) when `|v[0]|` is larger than both others, else 2 or 3
  (+y, -y) when `|v[1]|` is, else 4 or 5 (+z, -z). Its `vec_to_st[axis]` gives `s` and `t` from -1
  to 1 as signed components over the axis's: {-2,3,1}, {2,3,-1}, {1,3,2}, {-1,3,-2}, {-2,-1,3},
  {-2,1,-3}. `Sky_EmitSkyBoxVertex` makes them `(s+1)*0.5` and `(t+1)*0.5`, then `s * (w-1)/w +
  0.5/w` to "avoid bilerp seam", and `1 - t`, on the texture `skybox_textures[skytexorder[axis]]`,
  `skytexorder` {0,2,1,3,4,5}. With fog, `skyfog` of the fog colour is blended over the box
  (REND-8.1), and the box is not drawn when `skyfog >= 1`. The preview host samples the box for each
  sky fragment along the direction from the eye, which is the same picture.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `REND_SKYFOG` | 0.5 | `gl_sky.c`, `r_skyfog` default |

## REND-9 Liquid alpha

**Source:** `WinQuake/gl_rsurf.c`, `R_DrawWaterSurfaces`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`). The warp is REND-2.2.

### Behaviour

- **REND-9.1** Water is drawn after the world's other faces with `r_wateralpha` (1 by
  default, so opaque): below 1 the faces are blended over the scene with that alpha. The
  preview host does the same, the alpha a setting.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `REND_WATERALPHA` | 1 | `gl_rmain.c`, `r_wateralpha` default |

## REND-10 Fog

**Source:** `Quake/gl_fog.c`, `Fog_ParseWorldspawn`, `Fog_Update`, `Fog_ParseServerMessage`,
`Fog_GetColor`, `Fog_GetDensity`, `Fog_SetupFrame`, `Fog_FogCommand_f`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

id's engine has no fog; the FitzQuake lineage's global fog is what the rerelease's and the
corpus mods' maps set, through the worldspawn `fog` key and the `svc_fog` message, so the
preview host draws it (ADR-0012).

### Behaviour

- **REND-10.1** A new map starts with no fog (density 0, colour 0.3 grey) and then reads
  the worldspawn's `fog` key as `density red green blue` with `sscanf`, so a shorter value
  sets only the leading fields.
- **REND-10.2** `Fog_Update (density, r, g, b, time)` with a `time` above 0 fades from the
  current values (or from the point a fade in progress has reached) to the new ones over
  `time` seconds, ending at `cl.time + time`; with `time` 0 it sets them at once.
  `svc_fog` carries density, red, green and blue as bytes over 255 and the time as a short
  over 100, at least 0.
- **REND-10.3** While a fade is in progress (`fade_done > cl.time`) the colour and density
  are `f * old + (1 - f) * new` with `f = (fade_done - cl.time) / fade_time`. The colour's
  channels are clamped to 0 to 1 and rounded to the nearest 1/255 ("so solid-colored sky
  can match the fog perfectly").
- **REND-10.4** The fog is `GL_EXP2` with `GL_FOG_DENSITY = density / 64`: a fragment's
  colour is mixed toward the fog colour by `1 - exp (-((density / 64) * z)^2)`, `z` its eye
  distance. The preview host computes the same in its shader.
- **REND-10.5** **Withdrawn** (L-184, #1374): it read only `fog <density>`, so a mod's stuffed
  `fog` with a colour or a fade was an unknown command. Replaced by REND-10.6.
- **REND-10.6** `fog` is the client's console command, `Cmd_AddCommand ("fog",Fog_FogCommand_f);`,
  so a mod that stuffs it changes the fog in play, in the window and headless. Its words after `fog`
  are read with `Q_atof`, by their count (`switch (Cmd_Argc())`):
  - One is the density, the colour last set kept (`case 2:`, "`d = Q_atof(Cmd_Argv(1));`", "`t =
    0.0f;`", "`r = fog_red;`").
  - Two are the density and a fade's time (`case 3: //TEST`, "`t = Q_atof(Cmd_Argv(2));`").
  - Three are the colour, the density last set kept (`case 4:`, "`d = fog_density;`").
  - Four are the density and the colour (`case 5:`).
  - Five are those and the time (`case 6: //TEST`).

  With no words, or more than five (`default: case 1:`), it prints "`usage:`", "`   fog <density>`",
  "`   fog <red> <green> <blue>`", "`   fog <density> <red> <green> <blue>`", "`current values:`"
  and "`   \"density\" is \"%f\"`" and the same for red, green and blue, each on its line, and
  changes nothing. Otherwise, on every path, "`if      (d < 0.0f) d = 0.0f;`", "`if      (r < 0.0f)
  r = 0.0f;`", "`else if (r > 1.0f) r = 1.0f;`" and the same for green and blue, then
  "`Fog_Update(d, r, g, b, t);`" (REND-10.2), at the client's `cl.time`. `fog_red` and the others
  are the values a fade ends at, so a fade in progress ends at once when no time is given. The
  preview host's view script sends its one-word form (VIEWDIFF-1.4). Replaces REND-10.5.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `REND_FOG_DEFAULT_DENSITY` | 0.0 | `gl_fog.c`, `DEFAULT_DENSITY` |
| `REND_FOG_DEFAULT_GRAY` | 0.3 | `gl_fog.c`, `DEFAULT_GRAY` |
| `REND_FOG_DENSITY_SCALE` | 64 | `gl_fog.c`, `Fog_SetupFrame` |

## REND-11 Sprites

**Source:** `Quake/r_sprite.c`, `R_GetSpriteFrame`, `R_DrawSpriteModel`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`); the frames are SPR-2 and
SPR-3.

GLQuake draws every sprite facing the view plane; QuakeSpasm honours the sprite's orientation
type, which the preview host does (ADR-0012).

### Behaviour

- **REND-11.1** A frame out of the sprite's range is drawn as frame 0. A single frame is
  itself; a frame group picks by time: `time = cl.time + syncbase` (CLIENT-2.4), `target =
  time - (int) (time / fullinterval) * fullinterval` with `fullinterval` the group's last
  interval, and the first subframe whose interval exceeds `target`, the last if none does. An
  angled group (`SPR_ANGLED`) picks subframe `dir & 7` with `dir = (int) ((atan2 (r, f) +
  1.125 pi) * 4 / pi)`, `f` and `r` the dot products of the sprite's forward with the view's
  forward and right.
- **REND-11.2** The quad's axes by the sprite's type: The types are:
  - `SPR_VP_PARALLEL_UPRIGHT` (0): up is world up and right is `forward x up` normalised.
  - `SPR_FACING_UPRIGHT` (1): forward is the sprite's origin less the eye, flattened and normalised,
    right is `(forward.y, -forward.x, 0)` and up is world up.
  - `SPR_VP_PARALLEL` (2): the view's up and right.
  - `SPR_ORIENTED` (3): the sprite's own angles' vectors, drawn with a polygon offset so it sits on
    walls.
  - `SPR_VP_PARALLEL_ORIENTED` (4): the view's right and up rotated by the sprite's roll.

  The corners are `origin + down * up + left * right`, `origin + up * up + left * right`, `origin +
  up * up + right * right` and `origin + down * up + right * right` with the frame's `up`, `down`,
  `left` and `right` (SPR-2) and the texture's `(0, tmax)`, `(0, 0)`, `(smax, 0)`, `(smax, tmax)`;
  transparent texels are cut by alpha test.

## REND-12 MD5 models

**Source:** `Quake/gl_model.c`, `Mod_LoadModel`; `Quake/gl_mesh.c`, `Mod_LoadMD5MeshModel`,
`MD5_BakeInfluences`, `MD5_ComputeNormals` and `MD5Anim_Load`; `Quake/r_alias.c`,
`R_SetupAliasFrame`; `Quake/image.c`, `Image_LoadImage`; `Quake/gl_model.h`, `MAX_SKINS`
(Shpoike/Quakespasm@`4c0c55f7830715cf8670f586c7be01ebce262d23`, cited for description only, as
[`md5.md`](md5.md) says); `Quake/r_alias.c`, `GLAlias_CreateShaders` and `R_DrawAliasModel`
(sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). The files are MD5-1 to MD5-3.

The rerelease replaces id1's `.mdl` models with skeletal MD5 models. id's rerelease engine is
not published; QuakeSpasm-Spiked reads the files, and the preview host draws them through the
alias pipeline, with QuakeSpasm's shader formula for a vertex normal.

### Behaviour

- **REND-12.1** QuakeSpasm-Spiked's `Mod_LoadModel` tries each extension of `r_replacemodels`
  (default empty) in place of a model's. It passes over a file found when the original is on a later
  search-path element ("Ignoring %s from lower priority path"). It then picks the loader by the
  file's first four bytes, `MD5V` for MD5 (MD5-2.1). The preview host replaces `progs/x.mdl` with
  `progs/x.md5mesh` by default, so a rerelease install shows its MD5 models. With `md5_models` off
  it does as QuakeSpasm-Spiked's default. The MD5 model is used when it is found and the `.mdl` is
  not found on an earlier search-path element. A mesh or animation that does not read (MD5-2,
  MD5-3), which QuakeSpasm-Spiked stops on, leaves the `.mdl` drawn; with no `.mdl` it is an error
  naming the file. A torch `.mdl` (REND-4.7) gives its MD5 model full light.
- **REND-12.2** Every frame is made when the model is read, so an animation whose `numFrames` is
  larger than its file in bytes is refused (`<file> has too many frames`), as MD5-3.11 bounds the
  components. Without an `.md5anim` (MD5-3.1) the model has one frame, the mesh's joints, which are
  absolute: `Mod_LoadMD5MeshModel` inverts them directly ("absolute, so we can just invert now"). An
  animation frame's poses (MD5-3.7) are relative: QuakeSpasm-Spiked concatenates each onto its
  parent's, in joint order ("concat it onto the parent (relative->abs)"), the position turned by the
  parent's orientation and moved to its position, the orientations multiplied. A joint whose parent
  is not before it reads a pose not yet made in QuakeSpasm-Spiked; the preview host places it as if
  it had none. A vertex in a frame is the sum over its weights (MD5-2.12) of `bias * (joint
  orientation * weight position + joint position)`, as the mesh's own pose bakes it
  (`weight[idx].pos[...] = MD5FLOAT()*weight[idx].pos[3]`, then `Matrix3x4_RM_Transform4`).
  QuakeSpasm-Spiked then keeps four influences a vertex and skins the baked pose by the frame's
  joints, which agrees for a vertex on one joint. The preview host computes every frame by the sum,
  every weight kept. A vertex's normal is `MD5_ComputeNormals`': the sum of `cross(v1 - v0, v2 -
  v0)` normalised over its triangles, normalised, a zero vector left zero. The triangles are wound
  as an `.mdl`'s are, which the alias pipeline's culling draws (REND-1.10). For that winding the
  cross product points into the model. So every vertex took the facing-away shade of REND-12.6, and
  a rerelease view model drew nearly black. The preview host takes `cross(v2 - v0, v1 - v0)`, the
  outward normal, so an MD5 model lights as its `.mdl` does. It makes it for every frame.
- **REND-12.3** Each animation frame is one frame of one pose shown for 0.1 seconds (MD5-3.10);
  a frame out of range draws frame 0. The triangles are the mesh's, in its order, each corner
  with its vertex's `s` and `t`, and are turned and moved as an alias model is (REND-4.5). Two
  frames blend by the lerp fraction (CLIENT-7.3) as REND-4.12 blends poses, positions and
  shades; QuakeSpasm-Spiked blends the joints' matrices instead. Each mesh of the file is drawn
  with its own skin.
- **REND-12.4** A mesh's skins are found from its shader name (MD5-2.13): for `n` from 0 up to
  `MAX_SKINS` (32), frames `f` from 0 to 3 of `progs/<shader>_<nn>_<ff>` until one is missing; a
  skin with no frame 0 ends the skins. Each is found by QuakeSpasm-Spiked's `Image_LoadImage`:
  the name with `.dds`, `.tga`, `.png`, `.jpeg`, `.jpg` and `.pcx` in turn, as it is, then under
  `textures/`, then its last path part under `textures/`, and at last `<name>.lmp`. The four
  slots (REND-4.2) are filled as "this stuff is hideous" fills them: one frame in all four, two
  or three as frames 0, 1, 0, 1, four in order. The first file found decides, as
  `Image_LoadImage` returns its loader's result: one that does not read gives no image. The
  preview host reads no `.dds`, and draws a mesh with no skin white; the `_luma`, `_glow`,
  `_pants` and `_shirt` images are not read, so an MD5 player wears no colours (REND-4.13).
- **REND-12.5** **Withdrawn** 2026-12-04: it lit an MD5 vertex by REND-4.7's `shadelight` in
  both looks, where QuakeSpasm's look lights it as REND-13.21 says; replaced by REND-12.6.

  It read: QuakeSpasm's GLSL alias shader shades a vertex by its normal:
  `r_avertexnormal_dot` is `1.0 + dot * (13.0 / 44.0)` when `dot(vertexnormal, ShadeVector)` is
  below 0 ("this reproduces anorm_dots within as reasonable a degree of tolerance") and `1.0 +
  dot` otherwise, the two poses' mixed by the blend and times the light. `ShadeVector` is
  `(cos(-a), sin(-a), 1)` normalised, `a = (quantizedangle / 16.0) * 2.0 * 3.14159` and
  `quantizedangle = ((int)(e->angles[1] * (SHADEDOT_QUANT / 360.0))) & (SHADEDOT_QUANT - 1)`
  (`R_DrawAliasModel`). The preview host shades an MD5 vertex so, times REND-4.7's `shadelight`,
  clamped to 0 to 1.
- **REND-12.6** QuakeSpasm's GLSL alias shader shades a vertex by its normal:
  `r_avertexnormal_dot` is `1.0 + dot * (13.0 / 44.0)` when `dot(vertexnormal, ShadeVector)` is
  below 0 ("this reproduces anorm_dots within as reasonable a degree of tolerance") and `1.0 +
  dot` otherwise, the two poses' mixed by the blend and times the light. `ShadeVector` is
  `(cos(-a), sin(-a), 1)` normalised, `a = (quantizedangle / 16.0) * 2.0 * 3.14159` and
  `quantizedangle = ((int)(e->angles[1] * (SHADEDOT_QUANT / 360.0))) & (SHADEDOT_QUANT - 1)`
  (`R_DrawAliasModel`). The preview host shades an MD5 vertex so, times REND-4.7's `shadelight`
  in GLQuake's look and REND-13.21's colour in QuakeSpasm's, each clamped to 0 to 1.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `MAX_SKINS` | 32 | QuakeSpasm-Spiked `gl_model.h` |

## REND-13 The QuakeSpasm look

**Source** (sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`):

- `Quake/gl_vidsdl.c`, `vid_gamma`;
- `Quake/gl_rmain.c`, `gl_fullbrights`, `gl_overbright` and `GLSLGamma_GammaCorrect`;
- `Quake/gl_texmgr.c`, `glmodes`, `glmode_idx` and `TexMgr_LoadPalette`;
- `Quake/gl_model.c`, `Mod_LoadTextures` and `Mod_CheckFullbrights`;
- `Quake/r_brush.c`, `R_BuildLightMap`;
- `Quake/r_world.c` and `Quake/r_alias.c`, their GLSL;
- `Quake/gl_screen.c`, `scr_fov_adapt`, `AdaptFovx`, the screen settings `SCR_Init` registers,
  `SCR_Conwidth_f`, `SCR_CalcRefdef`, `SCR_DrawCenterString`, `SCR_SetUpToDrawConsole` and
  `SCR_DrawCrosshair`;
- `Quake/gl_draw.c`, `scr_conalpha`, `GL_SetCanvas` and `Draw_ConsoleBackground`;
- `Quake/sbar.c`, `Sbar_DrawPicAlpha`, `Sbar_Draw` and `Sbar_DrawInventory`;
- `Quake/console.c`, `Con_DrawNotify` and `Con_DrawConsole`;
- `Quake/common.h`, `CLAMP`.

The engines players run exported mods on draw a frame brighter, sharper and wider than GLQuake:
QuakeSpasm keeps the palette as it is, filters between mip levels, lets fullbright texels glow,
lets light go past a texture's colour, and widens the view to the window. This renderer draws
QuakeSpasm's look by default and GLQuake's as a mode.

### Behaviour

- **REND-13.1** A frame takes one of two looks. QuakeSpasm's is the default: its `gamma`,
  texture mode, `gl_fullbrights`, `gl_overbright` and `fov_adapt` as they ship (REND-13.2 to
  REND-13.6). GLQuake's, as REND-1 to REND-7 describe it, is a mode a caller chooses
  (`Look::GlQuake`), as ADR-0012 keeps `BspLoader::WinQuake`; the preview host's `--look
  glquake` chooses it.
- **REND-13.2** QuakeSpasm's gamma defaults to 1 (`Quake/gl_vidsdl.c`: "`cvar_t vid_gamma =
  {"gamma", "1", CVAR_ARCHIVE};`") and corrects the finished frame, not the palette; at 1
  nothing is corrected (`Quake/gl_rmain.c`: "`if (vid_gamma.value == 1 && vid_contrast.value ==
  1)`"). In QuakeSpasm's look the palette is used as it is. A gamma the caller gives still
  corrects the palette as REND-3.1 says, our choice, so `-gamma` keeps GLQuake's meaning.
- **REND-13.3** **Withdrawn** 2026-12-04: it said QuakeSpasm filters a skin as a world
  texture, where it loads one "`TEXPREF_PAD`", not mipmapped, and held the texture mode to
  its default; replaced by REND-13.16 and REND-13.18.

  It read: QuakeSpasm's texture mode defaults to the last of its modes
  (`Quake/gl_texmgr.c`: "`static int glmode_idx = NUM_GLMODES - 1; /* trilinear */`"),
  "`{GL_LINEAR, GL_LINEAR_MIPMAP_LINEAR, "GL_LINEAR_MIPMAP_LINEAR"}`": a world texture, and a
  skin filtered as one (REND-4.3), is linear within each of the two nearest mip levels and
  blends between them, where GLQuake takes the nearest level (REND-3.3).
- **REND-13.4** **Withdrawn** 2026-12-04: it gave a texture with a palette of its own no
  glow, our choice, where QuakeSpasm's `Mod_CheckFullbrightsValve` gives one to a texture
  its name marks; replaced by REND-13.22 and REND-13.24.

  It read: With `gl_fullbrights` "1" (`Quake/gl_rmain.c`), a texture with a texel above 223
  (`Mod_CheckFullbrights`: "`if (*pixels++ > 223)`") is loaded twice (`Mod_LoadTextures`):
  through the palette with "224-255 ... black" (`d_8to24table_nobright`) and through the one
  with "0-223 ... black" (`d_8to24table_fbright`, `TexMgr_LoadPalette` in `Quake/gl_texmgr.c`),
  and the second is added over the lit first: "`result += texture2D(FullbrightTex,
  gl_TexCoord[0].xy);`" then "`result = clamp(result, 0.0, 1.0);`" (`Quake/r_world.c`). Only a
  regular texture is split, not the sky or a liquid. An alias model's skin is split and added
  the same way (`Quake/r_alias.c`, `FullbrightTex`). Here a texture with a palette of its own
  (MAP-24) and a player's translated skin (REND-4.13) have no glow, our choice.
- **REND-13.5** **Withdrawn** 2026-12-04: it lit alias models as REND-4.7 says in both looks,
  where QuakeSpasm's `R_SetupAliasLighting` lights them otherwise; replaced by REND-13.19 to
  REND-13.21.

  It read: With `gl_overbright` "1" (`Quake/gl_rmain.c`), `R_BuildLightMap` shifts each
  texel's unsigned sum by 8, not 7, and caps it at 255 (`Quake/r_brush.c`: "`if (overbright) { r
  = *bl++ >> 8; ...`", "`*dest++ = (r > 255)? 255 : r;`"), grey light and coloured alike, and
  the world's shader doubles it: "`if (UseOverbright) result.rgb *= 2.0;`" (`Quake/r_world.c`),
  so light can reach twice a texture's colour, before the fullbrights and the clamp (REND-13.24).
  A map with no light data is 255 either way. Alias models are lit as REND-4.7 says in both
  looks, our choice: QuakeSpasm's `R_SetupAliasLighting` is not ported.
- **REND-13.6** With `fov_adapt` "1" (`Quake/gl_screen.c`), the field of view across is
  `AdaptFovx (scr_fov.value, vid.width, vid.height)`: "`if ((x = height / width) == 0.75) return
  fov_x; a = atan(0.75 / x * tan(fov_x / 360 * M_PI)); a = a * 360 / M_PI; return a;`", the
  width that keeps a 4:3 image's height, so 90 is about 100.39 at 16:10. The view's height is
  then REND-3.4's `CalcFov` of it. The eye a click picks from uses the same width. With
  `fov_adapt` 0, "`if (!scr_fov_adapt.value) return fov_x;`".

- **REND-13.7** **Withdrawn** 2026-11-06: it made the console's background opaque when it
  fills the screen, where QuakeSpasm's code it quotes makes it opaque when forced up;
  replaced by REND-13.8.
- **REND-13.8** **Withdrawn** 2026-12-04: it put the centre print on the console's canvas at
  scale 1, where QuakeSpasm's `SCR_DrawCenterString` sets "`GL_SetCanvas (CANVAS_MENU);`", and
  held every canvas at scale 1, which only the settings' defaults give; replaced by REND-13.10
  and REND-13.11.

  It read: QuakeSpasm draws its 2D layer on canvases (`GL_SetCanvas` in `Quake/gl_draw.c`) at the
  window's own size, not GLQuake's 640 wide layer:

  - the console, the notify lines and the centre print at scale 1 (`scr_conscale` "1");
  - the menus' 320 by 200 canvas centred both ways ("`glViewport (glx + (glwidth - 320*s) / 2, gly +
    (glheight - 200*s) / 2, ...)`", `s` 1 with `scr_menuscale` "1");
  - the bar's 320 wide canvas at the bottom centre at scale 1 (`scr_sbarscale` "1").

  The fade behind a menu is "`glColor4f (0, 0, 0, 0.5)`" (`Draw_FadeScreen`), and the console's
  background is `scr_conalpha` "0.5", opaque only when the console is forced up
  (`Draw_ConsoleBackground`: "`alpha = (con_forcedup) ? 1.0f : scr_conalpha.value;`"). In GLQuake's
  look the fade is 0.8 and the background as CON-3.2 says.
- **REND-13.9** **Withdrawn** 2026-12-04: it left QuakeSpasm's `contrast` unread at 1; replaced
  by REND-13.14.

  It read: In QuakeSpasm's look the `gamma` setting is applied to the whole frame, the world, the
  models, the particles and the 2D layer, as `GLSLGamma_GammaCorrect` (`Quake/gl_rmain.c`) applies
  it once the frame is drawn: "`gl_FragColor = vec4(pow(frag.rgb, vec3(GammaValue)), 1.0);`",
  skipped when it is 1. The host draws inside egui's render pass and cannot copy the frame back. So
  it raises each fragment as it is written, which is the same for an opaque pixel. A blended one is
  raised before the blend rather than after, our choice. QuakeSpasm's `contrast` is not read here
  and stays at 1. The client's blend table is built at gamma 1 in this look, since QuakeSpasm's
  `R_PolyBlend` draws the blend as it is. In GLQuake's look `gamma` only builds the blend table
  (VIEW-4.7), as GLQuake's `V_UpdatePalette` ramps reach no screen.
- **REND-13.10** QuakeSpasm's screen settings, each read every frame in its look and none in
  GLQuake's, with its defaults: "`{"scr_menuscale", "1", CVAR_ARCHIVE}`", `scr_sbarscale` "1",
  `scr_sbaralpha` "0.75", `scr_conwidth` "0", `scr_conscale` "1", `scr_crosshairscale` "1" and
  `cl_gun_fovscale` "1", archived; `scr_showfps` "0" and `scr_clock` "0", not (VIEW-7.8); and
  `gl_draw.c`'s `scr_conalpha` "0.5", archived. `cl_gun_fovscale` is registered and read nowhere at
  the pinned commit. `GL_SetCanvas` draws the 2D layer on canvases of the window's size. Each
  viewport's float size is truncated as `glViewport` takes it, `CLAMP (minval, val, maxval)` being
  "`(val < minval) ? minval : ((val > maxval) ? maxval : val)`". The canvases are:
  - The bar's is 320 by 48 at the bottom centre at "`s = CLAMP (1.0f, scr_sbarscale.value,
    (float)glwidth / 320.0f)`". It is across the screen, "`glOrtho (0, glwidth / s, 48, 0, ...)`",
    in deathmatch.
  - The menus' is 640 by 200, its 320 centred both ways, at "`s = q_min((float)glwidth / 320.0f,
    (float)glheight / 200.0f); s = CLAMP (1.0f, scr_menuscale.value, s);`".
  - The crosshair's is centred on the view rectangle at "`s = CLAMP (1.0f, scr_crosshairscale.value,
    10.0f)`", its viewport "`scr_vrect.width & ~1, scr_vrect.height & ~1`" high from the bottom,
    with `'+'` at "`(-4, -4)`".
  - The console and its notify lines are on `vid.conwidth` by `vid.conheight` stretched over the
    screen.

  The console's size is `SCR_Conwidth_f`'s "`(scr_conwidth.value > 0) ? (int)scr_conwidth.value :
  (scr_conscale.value > 0) ? (int)(vid.width/scr_conscale.value) : vid.width`", "`CLAMP (320,
  vid.conwidth, vid.width)`", "`&= 0xFFFFFFF8`" and "`vid.conheight = vid.conwidth * vid.height /
  vid.width`". The console is drawn "`con_vislines = lines * vid.conheight / glheight`" high.
  `SCR_CalcRefdef`'s `sb_lines` is 0 "`if (size >= 120 || cl.intermission || scr_sbaralpha.value <
  1)`", else "`24 * scale`" from 110 and "`48 * scale`" below at the bar's scale, and the view is
  "`q_min((int)(glheight * size), glheight - sb_lines)`" high, centred above them.
  `Sbar_DrawPicAlpha` draws the bar's backgrounds, `sbar`, `scorebar`, `ibar` and Rogue's two,
  "`glDisable (GL_ALPHA_TEST); glEnable (GL_BLEND); glColor4f(1,1,1,alpha);`" at `scr_sbaralpha`.
  `Sbar_Draw` tiles beside a bar narrower than the screen, "`w = CLAMP (320.0f,
  scr_sbarscale.value * 320.0f, (float)glwidth); if (sb_lines && glwidth > w)`", left and right of
  it, or right of it in deathmatch; its "`if (scr_sbaralpha.value < 1)`" row is never reached,
  `sb_lines` being 0 then. The console's background is `scr_conalpha`, opaque only when the console
  is forced up (`Draw_ConsoleBackground`: "`alpha = (con_forcedup) ? 1.0f : scr_conalpha.value;`"),
  and the fade behind a menu "`glColor4f (0, 0, 0, 0.5)`" (`Draw_FadeScreen`). In GLQuake's look the
  fade is 0.8, the background as CON-3.2 says, and the bar's backgrounds opaque.
- **REND-13.11** QuakeSpasm's `SCR_DrawCenterString` draws on the menu canvas ("`GL_SetCanvas
  (CANVAS_MENU);`"), laid out as HUD-3.3 lays it out on a 320 by 200 screen ("`y = 200*0.35;
  //johnfitz -- 320x200 coordinate system`", "`x = (320 - l*8)/2;`") and a line higher with
  the crosshair set: "`if (crosshair.value) y -= 8;`". GLQuake's is on its layer.
- **REND-13.12** **Withdrawn** 2026-12-04: it said the host has no `host_timescale`, so
  `timescale` is 1; the host now has it (CLIENT-11.2); replaced by REND-13.13.

  It read: QuakeSpasm's `SCR_SetUpToDrawConsole` moves the console "`conspeed *
  (glheight/600.0) * host_frametime / timescale`", "`// ericw -- (glheight/600.0) factor makes
  conspeed resolution independent, using 800x600 as a baseline`", the sum in double stored in
  the float, with "`conspeed = (scr_conspeed.value > 0) ? scr_conspeed.value : 1e6f;`". The
  host has no `host_timescale`, so `timescale` is 1.
- **REND-13.13** QuakeSpasm's `SCR_SetUpToDrawConsole` moves the console "`conspeed *
  (glheight/600.0) * host_frametime / timescale`", "`// ericw -- (glheight/600.0) factor makes
  conspeed resolution independent, using 800x600 as a baseline`", the sum in double stored in
  the float, with "`conspeed = (scr_conspeed.value > 0) ? scr_conspeed.value : 1e6f;`" and
  "`timescale = (host_timescale.value > 0) ? host_timescale.value : 1; //johnfitz --
  timescale`", so the console slides by the time that passed whatever `host_timescale` is
  (CLIENT-11.2). `host_frametime` is the host's frame's (CLIENT-11), none on a frame of the
  window too soon to run one. GLQuake's slides `scr_conspeed` lines a second of the same frame
  time (CON-3.1).

- **REND-13.14** In QuakeSpasm's look the `gamma` and `contrast` settings are applied to the whole
  frame, the world, the models, the particles and the 2D layer, as `GLSLGamma_GammaCorrect`
  (`Quake/gl_rmain.c`) applies them once the frame is drawn: "`if (vid_gamma.value == 1 &&
  vid_contrast.value == 1) return;`", else "`frag.rgb = frag.rgb * ContrastValue;`" then
  "`gl_FragColor = vec4(pow(frag.rgb, vec3(GammaValue)), 1.0);`" with "`GL_Uniform1fFunc
  (contrastLoc, q_min(2.0f, q_max(1.0f, vid_contrast.value)));`", the result stored in the 8-bit
  frame, so a channel past 1 is 1. `contrast` is registered "`{"contrast", "1", CVAR_ARCHIVE}`"
  (`Quake/gl_vidsdl.c`). The host draws inside egui's render pass and cannot copy the frame back. So
  it corrects each fragment as it is written, which is the same for an opaque pixel. A blended one
  is corrected before the blend rather than after, our choice. The client's blend table is built at
  gamma 1 in this look, since QuakeSpasm's `R_PolyBlend` draws the blend as it is. In GLQuake's look
  `gamma` only builds the blend table (VIEW-4.7), as GLQuake's `V_UpdatePalette` ramps reach no
  screen, and there is no `contrast`.
- **REND-13.15** `gl_fullbrights` and `gl_overbright` are settings in QuakeSpasm's look,
  "`{"gl_fullbrights", "1", CVAR_ARCHIVE}`" and "`{"gl_overbright", "1", CVAR_ARCHIVE}`"
  (`Quake/gl_rmain.c`), with "`{"gl_overbright_models", "1", CVAR_ARCHIVE}`" registered
  beside them; GLQuake's look has neither and lights as both at 0 do. A change to
  `gl_fullbrights` reloads every texture loaded with the no-bright palette
  (`GL_Fullbrights_f`: "`TexMgr_ReloadNobrightImages ();`"): at 0 the palette is the whole
  one, "`if (!gl_fullbrights.value) numnobright = numcolors;`" (`TexMgr_LoadMiptexPalette`),
  and no glow is drawn, "`if (gl_fullbrights.value && (fullbright = R_TextureAnimation(...)->fullbright))`"
  (`Quake/r_world.c`) and "`if (!gl_fullbrights.value) fb = NULL;`" (`Quake/r_alias.c`), so a
  texture and a skin are drawn whole, their fullbright texels lit (REND-13.24). A change to
  `gl_overbright` makes every lightmap again (`GL_Overbright_f`: "`R_RebuildAllLightmaps
  ();`"): at 0 `R_BuildLightMap` shifts each sum by 7, "`r = *bl++ >> 7;`", and the shader
  does not double it (REND-13.19). Here the mesh keeps each texture whole and split, so a change
  rebuilds the renderer from the one or the other, and the lightmap is made again for the
  styles last applied, the dynamic lights marked again the next frame. A level loaded later is
  lit as the settings stand.
- **REND-13.16** `gl_texturemode` is a setting, "`{"gl_texturemode", "", CVAR_ARCHIVE}`" given
  "`gl_texturemode.string = glmodes[glmode_idx].name;`" before it is registered, so
  `GL_LINEAR_MIPMAP_LINEAR` (`Quake/gl_texmgr.c`). The six modes, in QuakeSpasm's order, are
  "`{GL_NEAREST, GL_NEAREST, "GL_NEAREST"}`", "`{GL_NEAREST, GL_NEAREST_MIPMAP_NEAREST, ...}`",
  "`{GL_NEAREST, GL_NEAREST_MIPMAP_LINEAR, ...}`", "`{GL_LINEAR, GL_LINEAR, ...}`", "`{GL_LINEAR,
  GL_LINEAR_MIPMAP_NEAREST, ...}`" and "`{GL_LINEAR, GL_LINEAR_MIPMAP_LINEAR, ...}`", each its
  magnification and minification filter; GLQuake's `modes` (`gl_draw.c`) are the same six with the
  same filters in another order. A mode with no `MIPMAP` takes the first level alone. On a change
  QuakeSpasm's `TexMgr_TextureMode_f` does the first of these that fits:
  - It takes a name equal to a mode's ("`!Q_strcmp (glmodes[i].name, gl_texturemode.string)`").
  - It writes the setting as the mode a name in another case names ("`q_strcasecmp`",
    "`Cvar_SetQuick (&gl_texturemode, glmodes[i].name)`").
  - It writes it as the mode "`i = atoi(gl_texturemode.string); if (i >= 1 && i <= NUM_GLMODES)`"
    numbers.
  - It prints "`"\"%s\" is not a valid texturemode\n"`" and writes the mode in use back.

  GLQuake's `gl_texturemode` is a command, `Draw_TextureMode_f`, which takes a name in any case
  ("`Q_strcasecmp (modes[i].name, Cmd_Argv(1) )`") and else prints "`"bad filter name\n"`"; it
  starts at "`gl_filter_min = GL_LINEAR_MIPMAP_NEAREST`". Here one setting serves both looks, read
  in each look's way on a change. In GLQuake's look the registered text stands for
  `GL_LINEAR_MIPMAP_NEAREST` until it changes, and a refused name writes the mode in use back as
  QuakeSpasm's does. `gl_texturemode` alone prints the setting as any setting is printed, not
  GLQuake's mode name, our choice.
- **REND-13.17** `gl_texture_anisotropy` is a setting in QuakeSpasm's look,
  "`{"gl_texture_anisotropy", "1", CVAR_ARCHIVE}`"; on a change `TexMgr_Anisotropy_f` writes it
  "1" when "`< 1`", the most when "`> gl_max_anisotropy`" (`Cvar_SetValueQuick`, a whole
  number written "`%i`"), and else sets it on every mipmapped texture
  ("`GL_TEXTURE_MAX_ANISOTROPY_EXT`"). The most is the driver's, here 16, the most wgpu takes
  ("`desc.anisotropy_clamp.min(16)`", `wgpu-core` 30.0.2), which itself sets 1 on a device
  without anisotropic filtering. The sampler's anisotropy is a whole number, the setting's
  fraction dropped, and wgpu takes one only when every filter is linear, so the other modes
  draw without it, our choice. GLQuake's look has none.
- **REND-13.18** Each look filters each kind of texture as its texture manager does, in the texture
  mode (REND-13.16). A mipmapped texture, the world's in both looks and a skin in GLQuake's
  (REND-4.3), takes the mode's filters ("`TEXPREF_MIPMAP`" in `TexMgr_SetFilterModes`;
  `Draw_TextureMode_f` changes "`if (glt->mipmap)`" textures). A texture neither mipmapped nor fixed
  takes the mode's magnification filter for both and its first level alone:
  - In QuakeSpasm, "`glTexParameterf(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER,
    glmodes[glmode_idx].magfilter);`" does so. It is for a skin ("`texflags = TEXPREF_PAD`",
    `Mod_LoadAllSkins`), a picture, a sprite frame, the sky's layers (`Sky_LoadTexture`) and a
    skybox (`Sky_LoadSkyBox`).
  - In GLQuake, `GL_Upload32`'s "`glTexParameterf(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER,
    gl_filter_max);`" does so for a picture and a sprite frame. A texture GLQuake uploaded before
    the mode changed keeps its filter, where here it takes the new one, our choice.

  Fixed: QuakeSpasm's `conchars` "`TEXPREF_NEAREST`", its particles and lightmaps
  "`TEXPREF_LINEAR`"; GLQuake's sky layers and lightmaps `GL_LINEAR` (REND-3.3) and its particles
  linear.
- **REND-13.19** With `gl_overbright` "1" (`Quake/gl_rmain.c`), `R_BuildLightMap` shifts
  each texel's unsigned sum by 8, not 7, and caps it at 255 (`Quake/r_brush.c`: "`if
  (overbright) { r = *bl++ >> 8; ...`", "`*dest++ = (r > 255)? 255 : r;`"), grey light and
  coloured alike, and the world's shader doubles it: "`if (UseOverbright) result.rgb *= 2.0;`"
  (`Quake/r_world.c`), so light can reach twice a texture's colour, before the fullbrights and
  the clamp (REND-13.24). A map with no light data is 255 either way.
- **REND-13.20** In QuakeSpasm's look an alias model's light point is QuakeSpasm's `R_LightPoint`
  (`Quake/gl_rlight.c`), coloured. In a map with no light data it is 255 in each channel. Else
  `lightcolor` starts at 0 and the line from `p` goes "`float maxdist = 8192.f; //johnfitz -- was
  2048`" down, walked as REND-4.10 says, the front side's hit ending the walk. At a node's faces,
  after the extents test of REND-4.10 with `s` and `t` from "`(int) ((double)
  DoublePrecisionDotProduct (mid, surf->texinfo->vecs[0]) + surf->texinfo->vecs[0][3])`", the face's
  distance along the ray is `dist = sfront / (sfront - sback) * VectorLength(raydelta)`, `sfront`
  and `sback` the face plane's distances of the ray's start `rayorg` and the walk's `end`. A face
  with no samples ("`if (!surf->samples)`") sets "`*maxdist = q_min(*maxdist, dist)`" after "`dist
  += nearby;`", `nearby` 8, and the next face is tried. A face with samples ends the walk as a hit.
  It adds its light only "`if (dist < *maxdist)`". For each style the four samples at `(ds>>4,
  dt>>4)`, one to the
  right and the row below, are taken. Each is multiplied by "`scale = (float)
  d_lightstylevalue[surf->styles[maps]] * 1.0 / 256.0;`" and added to an `int` per channel ("`r00 +=
  (float) lightmap[0] * scale;`"), the next style's samples a whole lightmap on. Then each channel
  gets "`(float) ((int) ((((((((r11-r10) * dsfrac) >> 4) +
  r10)-((((r01-r00) * dsfrac) >> 4) + r00)) * dtfrac) >> 4) + ((((r01-r00) * dsfrac) >> 4) +
  r00)))`" with `dsfrac = ds & 15` and `dtfrac = dt & 15`. The samples are QuakeSpasm's
  `lightdata`'s triples (REND-6.3): a `.lit`'s when the map has one, else a one-byte sample's the
  same in the three channels (`Mod_LoadLighting` spreads it), or a Half-Life or Quake 64 BSP's
  colour. It returns "`((lightcolor[0] + lightcolor[1] + lightcolor[2]) * (1.0f / 3.0f))`" as an
  `int`. A sample read past the face is the light data's next triple, and past the light data 0,
  where QuakeSpasm reads what follows its buffer; at the face's last sample row or column `dsfrac`
  or `dtfrac` is 0, so it is weighted 0.
- **REND-13.21** In QuakeSpasm's look `R_SetupAliasLighting` (`Quake/r_alias.c`) lights an alias
  model and an MD5 model in place of REND-4.7 and REND-4.11: REND-13.20's point at the
  origin, and "`if the initial trace is completely black, try again from above`", at
  `origin[2] + maxs[2] * 0.5f`, `maxs[2]` `Mod_CalcAliasBounds`' highest vertex of every pose (an
  MD5
  model's of
    every frame, our choice). Then comes every live dynamic light's `add = radius -
    VectorLength(dist)` when above 0 to each channel, `VectorMA` of its colour (CLIENT-5.8). Then
    comes the view model's "`add = 72.0f - (lightcolor[0] + lightcolor[1] + lightcolor[2])`" and a
    player's `24.0f - ...`, each a third to every channel when above 0. With `gl_overbright_models`
    "1" (`Quake/gl_rmain.c`) "`add = 288.0f / (...)`" scales the colour when below 1. With
    `gl_fullbrights` and not `gl_overbright_models` a `MOD_FBRIGHTHACK` model (`Mod_SetExtraFlags`:
    `progs/flame2.mdl`, `progs/flame.mdl` and `progs/boss.mdl`) is 256 in each channel. Last is
    "`VectorScale (lightcolor, 1.0f / 200.0f, lightcolor)`". There are no caps of 128 and 192. The
    shader lights a vertex "`LightColor * vec4(vec3(mix(dot1, dot2, Blend)), 1.0)`", the dots
    REND-12.6's `r_avertexnormal_dot` of each pose's normal; an `.mdl`'s normal is stored "`127 *
    r_avertexnormals[...]`" in a `signed char` (`GLMesh_LoadVertexBuffer`), truncated, and read
    normalised, over 127. The colour is clamped to 0 to 1 as a vertex colour, the skin multiplied by
    it, and with `gl_overbright_models` "`result.rgb *= 2.0;`" before the fullbright glow
    (REND-13.24) and the clamp. The preview host doubles the clamped colour at the vertex, the same
    after the interpolation, which is linear. `gl_overbright_models` is a setting in QuakeSpasm's
    look, read each frame. GLQuake's look has none.
- **REND-13.22** QuakeSpasm reads a texture with a palette of its own, a Half-Life BSP's
  (BSP-22) or a WAD3 palette lump's (WAD3-4.3), through it, as `SRC_INDEXED_PALETTE`:
  `TexMgr_LoadImage8Valve` reads the 16-bit colour count after the pixels and
  `TexMgr_LoadMiptexPalette` makes each of that many colours opaque; a colour past the count or
  past the bytes is black (WAD-8.4). It is split as REND-13.24 says only when
  `Mod_CheckFullbrightsValve` finds "`name[0] == '~' || (name[2] == '~' && name[0] == '+')`"
  and a texel above 223, its two palettes the first `q_min (224, numcolors)` colours with the
  rest black and the inverse (`gl_model.c`, `Mod_LoadTextures`; `gl_texmgr.c`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).
- **REND-13.23** A player's translated skin (REND-4.13) is the whole skin in its colours. It is
  loaded with "`TEXPREF_PAD | TEXPREF_OVERWRITE`" and no `TEXPREF_NOBRIGHT`
  (`R_TranslateNewPlayerSkin`, `gl_rmisc.c`), so its fullbright texels are lit. `R_DrawAliasModel`
  keeps "`fb = paliashdr->fbtextures[skinnum][anim];`" when `tx` becomes `playertextures[...]`. So
  the glow of the model's skin image drawn, REND-13.24's split, is added over it (`r_alias.c`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`). GLQuakeWorld's player textures
  (QW-25.6) draw no glow, as GLQuake's look has none (REND-13.15).
- **REND-13.24** With `gl_fullbrights` "1" (`Quake/gl_rmain.c`), a texture with a texel above 223
  (`Mod_CheckFullbrights`: "`if (*pixels++ > 223)`") is loaded twice (`Mod_LoadTextures`):
  through the palette with "224-255 ... black" (`d_8to24table_nobright`) and through the one
  with "0-223 ... black" (`d_8to24table_fbright`, `TexMgr_LoadPalette` in `Quake/gl_texmgr.c`),
  and the second is added over the lit first: "`result += texture2D(FullbrightTex,
  gl_TexCoord[0].xy);`" then "`result = clamp(result, 0.0, 1.0);`" (`Quake/r_world.c`). Only a
  regular texture is split, not the sky or a liquid. An alias model's skin is split and added
  the same way (`Quake/r_alias.c`, `FullbrightTex`).
  A texture with a palette of its own is split as REND-13.22 says, and a player's translated
  skin adds its model skin's glow as REND-13.23 says.
- **REND-13.25** QuakeSpasm's look loads a sky with `Sky_LoadTexture` in place of REND-2.3's
  `R_InitSky`: "A sky texture is 256*128", and one of another size warns, `Sky texture %s is %d x
  %d, expected 256 x 128`, and is still cut unless it is narrower than 2 or shorter than 1, when it
  has no layers. With `halfwidth = mt->width / 2`, each row's texels from `halfwidth` are the solid
  layer, and its first `halfwidth` the alpha layer, where "`if (p == 0) p = 255;`" and
  `TexMgr_LoadPalette` makes index 255 transparent ("`255 is transparent`"), so a texel of 255
  already is too. `TexMgr_LoadImage8` drops `TEXPREF_ALPHA` from a layer with no 255 ("`detect false
  alpha cases`"), which is then opaque. Otherwise `TexMgr_AlphaEdgeFix` gives each transparent texel
  the average, `c[0]/n` in integers, of those of its eight neighbours that are not transparent. The
  neighbours of an edge texel are taken from the opposite edge, so a layer 2 wide counts each side
  neighbour twice. One with none keeps palette 255's colour. Each layer is `halfwidth` by the
  texture's height (`gl_sky.c`, `gl_texmgr.c`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).
- **REND-13.26** QuakeSpasm's look loads a regular texture whose name starts `{` with
  `TEXPREF_ALPHA` ("`// ericw -- fence textures`", `Mod_LoadTextures`). `TexMgr_LoadImage8` then
  drops the flag when no texel is 255 ("`detect false alpha cases`"). Otherwise a texel of 255 is
  transparent:
  - Through `d_8to24table` it is palette 255's colour with alpha 0.
  - In a fullbright split (REND-13.24) it is through `d_8to24table_nobright_fence` and
    `d_8to24table_fbright_fence`, whose "`[255] = 0`" is black with alpha 0.

  `TexMgr_AlphaEdgeFix` colours each such texel as REND-13.25 says. The world's shader discards a
  texel "`if (UseAlphaTest && (result.a < 0.666))`", the test on for a `SURF_DRAWFENCE` chain
  (`r_world.c`); every other texture's alpha is 1, so the preview host tests every lit surface's.
  GLQuake's look has no fence textures: a `{` texture is opaque (`gl_model.c`, `gl_texmgr.c`,
  `r_world.c`; sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).
- **REND-13.27** QuakeSpasm's `TexMgr_LoadImage8` changes one texture, "`HACK HACK HACK --
  taken from tomazquake`": one whose name has `shot1sid` (`strstr(glt->name, "shot1sid")`, the
  name `model:texture`; here the texture's name), 32 by 32, whose 1024 pixels' `CRC_Block` is
  65393, b_shell1.bsp's, has its bottom row copied over its top, "`memcpy (data, data +
  32*31, 32);`", as "`They are invisible in software, but look really ugly in GL`".
  GLQuake's look keeps it (`gl_texmgr.c`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).
- **REND-13.28** QuakeSpasm's `Mod_LoadTextures` replaces a brush model's texture with an image from
  the search path, "`external textures -- first look in "textures/mapname/" then look in
  "textures/"`". `mapname` is the model's name past its first 5 bytes (`loadmodel->name + 5`) less
  its extension (`COM_StripExtension`: cut at the last `.` unless a `/` or `\` follows it). Each is
  through `Image_LoadImage`, `<name>.tga` else `<name>.pcx`, the first file found deciding. A sky
  (`sky` prefix, BSP-20.6) has none. A warping texture, `*` or `!`, is looked for as `#` and the
  rest of its name ("`this also replaces the '*' with a '#'`") and loaded with `TEXPREF_NONE`, no
  glow. Any other is looked for by its name and loaded "`TEXPREF_MIPMAP | extraflags`". A fence's
  `TEXPREF_ALPHA` keeps the image's alpha, and any other is opaque, as `gl_solid_format` drops it.
  `<file>_glow`, else `<file>_luma`, beside the file found is its fullbright glow (REND-13.24). With
  none it has no glow. GLQuake's look reads no such image. The game looks for them for the world and
  each brush model an entity shows (`gl_model.c`, `image.c`, `common.c`;
  sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`).

## REND-14 Entity alpha and scale

**Source:** QuakeSpasm (`sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5`):
`Quake/gl_rmain.c`, `R_DrawEntitiesOnList`, `R_RenderScene`, `R_RotateForEntity`;
`Quake/r_alias.c`, `R_DrawAliasModel`; `Quake/r_world.c`, `R_DrawTextureChains_GLSL`,
`GL_WaterAlphaForEntitySurface`; `Quake/r_sprite.c`, `R_DrawSpriteModel`. The alpha and scale an
entity carries in FitzQuake's protocols (NET-6.8, CLIENT-9.3), drawn as QuakeSpasm draws them,
under [ADR-0026](../adr/0026-preview-host-later-engine-improvements.md). An entity with the
default alpha and scale is drawn as REND-1 to REND-13 say.

### Behaviour

- **REND-14.1** QuakeSpasm draws the entities in two passes, "`R_DrawEntitiesOnList (false); //
  johnfitz -- false means this is the pass for nonalpha entities`" after the world and
  "`R_DrawEntitiesOnList (true)`" after the world's water, an entity going to the second when
  "`ENTALPHA_DECODE(currententity->alpha) < 1`". The preview host draws an alias model or a
  brush entity's lit faces with an alpha below 1 after its water (REND-9.1), and the weapon with
  an alpha below 1 after them, in its depth range (REND-4.11). A sprite is drawn with the
  opaque entities whatever its alpha: `R_DrawSpriteModel` reads no alpha, so its pixels are
  the same, drawn earlier.
- **REND-14.2** The alpha is `ENTALPHA_DECODE` (NET-6.8): 1 for `ENTALPHA_DEFAULT`, else
  `(a - 1) / 254`. `R_DrawAliasModel` draws nothing when it is 0 ("`if (entalpha == 0) goto
  cleanup`") and below 1 blends the model with "`glDepthMask(GL_FALSE); glEnable(GL_BLEND);`",
  its colour's alpha the entity's, its faces culled as an opaque model's (REND-1.10); the weapon takes `cl.viewent.alpha` (CLIENT-9.6).
  `R_DrawTextureChains_GLSL` blends a brush entity's lit faces the same way, and
  `GL_WaterAlphaForEntitySurface` gives its liquid faces "`if (ent == NULL || ent->alpha ==
  ENTALPHA_DEFAULT) entalpha = GL_WaterAlphaForSurface(s); else entalpha =
  ENTALPHA_DECODE(ent->alpha);`": the entity's alpha in place of REND-9.1's when it has its own.
- **REND-14.3** The scale is `ENTSCALE_DECODE` (NET-6.8). `R_RotateForEntity (origin, angles,
  scale)` turns the model and then "`if (scalefactor != 1.0f) glScalef(scalefactor,
  scalefactor, scalefactor);`", so an alias model's (and an MD5 model's) vertices and a brush
  entity's are scaled about its origin after the turn; `R_DrawSpriteModel` takes each corner as
  "`VectorMA (e->origin, frame->down * scale, s_up, point)`", its frame's offsets times the
  scale. The weapon is drawn at scale 1, as `cl.viewent`'s scale is never sent.
