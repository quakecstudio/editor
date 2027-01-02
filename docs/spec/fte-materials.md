# FTE's materials

Prefix: `FTEMAT` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

A material says how a surface, a model or a picture is drawn. FTE calls it a shader, and reads the
scripts of Quake III, Doom 3 and other games besides its own. This file describes how the preview
host reads and draws a material for an FTE project. It is ported from `fte-team/fteqw` at the commit
in [`docs/porting.md`](../porting.md#upstreams), and implemented by `crates/qs-render`.

Materials are worn here by models whose bones move them (FTEMDL-16). Quake's own models, sprites and
the surfaces of the map are drawn as [`rendering.md`](rendering.md) says, whatever a script says of
them.

## FTEMAT-1 The words of a script

**Source:** `gl/gl_shader.c`, `COM_ParseExt`, `Shader_ParseString`, `Shader_ParseSensString`,
`Shader_ParseExactString`, `Shader_Skip`.

- **FTEMAT-1.1** A word ends at a space, a control character or a comma. A comma at the start of a
  word belongs to the word. A word in double quotes ends at the next double quote.
- **FTEMAT-1.2** A comment runs from `//` to the end of its line, or from `/*` to `*/`. It is no
  word.
- **FTEMAT-1.3** Keys and their values are the same in capital and small letters. The names of
  images keep their case.
- **FTEMAT-1.4** A word that is sought on a line is empty when the line ends first, or when a `}` is
  next.

## FTEMAT-2 Where a material is found

**Source:** `gl/gl_shader.c`, `R_LoadShader`, `Shader_ParseShader`, `Shader_MakeCache`,
`Shader_DoReload`.

- **FTEMAT-2.1** The files of materials are `materials/*.mtr`, `shaders/*.shader`,
  `scripts/*.shader` and `scripts/*.rscript`, in that order. Each material in them has a name, then
  a script in braces. Of two materials of one name, the first counts.
- **FTEMAT-2.2** A material is sought by its whole name, then by its name without the extension.
  What is behind a `#` in the name are arguments. They are no part of the name that is sought.
- **FTEMAT-2.3** The file `<name>.mat` counts before the files of FTEMAT-2.1. It holds the script of
  one material, which may have a name before it.
- **FTEMAT-2.4** A skin that no file has is drawn by the material `defaultskin`, when the game has
  one. Otherwise it has these passes, in order: its image in the light round the entity, its
  trousers, its shirt, and what shines of it. With the argument `#BLEND`, the first pass is blended.
- **FTEMAT-2.5** Not FTE's: a game of another engine has no materials. The scripts are read when a
  level is loaded, so a script or a setting that changes later is seen in the next level.

## FTEMAT-3 The script of a material

**Source:** `gl/gl_shader.c`, `Shader_ReadShader`, `Shader_Conditional_Read`,
`Shader_EvaluateCondition`, `Shader_Parsetok`, `Shader_ParseFloat`, `Shader_ParseVector`,
`Shader_ParseFunc`, `Shader_SetImageFlags`.

- **FTEMAT-3.1** A script has a key and its values on each line, and passes in braces. A key that is
  not known is ignored with the rest of its line.
- **FTEMAT-3.2** A number is a number, `$name` for the value of a setting, or `$#name` for an
  argument of the material. An argument without a number is 1, and one that is not given is 0. Three
  numbers may be in brackets, or a colour `0xRRGGBB`.
- **FTEMAT-3.3** `if`, `elif`, `else` and `endif` choose which lines are read. They may be seven
  deep. An `else` or `endif` with no `if` ends the script. Doom 3's materials have no such lines.
- **FTEMAT-3.4** A condition is a value, `!` and a value, or two values with `!=`, `==`, `<`, `<=`,
  `>` or `>=` between them. `&&` and `||` join it to all that follows. A value is one of these:
  - a number;
  - `#name`, which is 1 when the material has that argument;
  - a word such as `$lightmap` or `$haveprogram`, for what the renderer has;
  - the name of a setting, with or without a `$`.

  The renderer has lightmaps, unless `r_fullbright` is set, and images for skins. `$haveprogram` is
  1 when the script has named a program before. Words that ask for GLSL, `$programs` among them, are
  0, because none is run here (FTEMAT-6.3).
- **FTEMAT-3.5** A key may have the name of the engine that it is from before it: `fte`, `dp`,
  `doom3` or `rscript`. The key is then only read when it is one of that engine's.
- **FTEMAT-3.6** These may be before the name of an image, and there may be several:
  - `$rt:` says that a program draws on it.
  - `$clamp:` says that its edges go on.
  - `$premul:` says that its colours are multiplied by its alpha.
  - `$nearest:` and `$linear:` say how it is read.

## FTEMAT-4 The passes

**Source:** `gl/gl_shader.c`, `Shader_Readpass`, `Shader_EndPass`, `Shaderpass_MapGen`,
`Shaderpass_RGBGen`, `Shaderpass_BlendFunc`, `Shader_BlendFactor`, `Shaderpass_TcMod`,
`Shaderpass_CoD_NextBundle`, `Shaderpass_CoD_Requires`, `Shaderpass_DefineMap`,
`Shaderpass_QF_Material`; `gl/gl_backend.c`, `DrawPass`.

- **FTEMAT-4.1** A material has at most 16 passes, and each `nextbundle` counts as one. Those that
  follow are ignored. Each pass is drawn over the one before.
- **FTEMAT-4.2** The keys of a pass say its image, its colour and alpha, where each corner is on the
  image, how it is mixed, and what it does with the depth. A pass that says none of this has its
  image as it is, and replaces what is there.
- **FTEMAT-4.3** `rgbgen vertex` also takes the alpha of the corners, when the pass has not said
  another before.
- **FTEMAT-4.4** `blendfunc` has a name or two factors. A factor that is not known, or cannot be at
  its place, is `one`. A comma between the two needs a space after it, or the second factor is `one`
  too.
- **FTEMAT-4.5** A pass that mixes with `one` and `zero` writes its depth.
- **FTEMAT-4.6** A pass for bumps or for shine, as Doom 3 has them, is not drawn.
- **FTEMAT-4.7** `nextbundle` gives a pass one more image, which the next `map` names. The pass is
  multiplied with it. All other keys are still of the pass itself. Not FTE's: each image more is a
  pass of its own, drawn where the first was. So it is only drawn when the first replaces what is
  there or multiplies it, because FTE mixes the product of all of them.
- **FTEMAT-4.8** A block in braces in a pass is ignored. FTE also ignores all up to the next `}`,
  which loses the rest of the material. This is a divergence.
- **FTEMAT-4.9** A pass that names several images has the last one. After the key `program` in the
  pass, it has the first. The others are then more images for the program.
- **FTEMAT-4.10** A pass with the key `material` shows the image of the skin in the light of the
  corners. The first word behind the key is that image, unless it is `-`.
- **FTEMAT-4.11** When the condition of `requires` is false, the whole pass is left out with all its
  images, wherever the key stands.

## FTEMAT-5 What the script leaves open

**Source:** `gl/gl_shader.c`, `Shader_Finish`, `Shader_Sort`.

- **FTEMAT-5.1** A material without a pass has its own image in the colours of its corners. These
  have no pass: a portal, a sky, one with `fogparms`, and one with `surfaceparm nodraw`.
- **FTEMAT-5.2** When a script does not say when a material is drawn, the first of these that is
  true does:
  - One whose first pass shows the screen is drawn with the nearest.
  - One with `polygonoffset` is drawn with the decals.
  - One with a pass that replaces what is there is drawn with the opaque things, or behind them when
    that pass leaves texels out.
  - One whose first pass adds is drawn with the additive things.
  - All others are drawn with the blended things.
- **FTEMAT-5.3** When a pass replaces what is there and no pass speaks of depth, the first pass
  writes the depth.
- **FTEMAT-5.4** What is not a surface of the map has no lightmap. A pass of the light alone becomes
  the colours of the corners. Otherwise the material becomes one pass, the first that is in the
  colours of its corners. A material that has no other pass than the light is white in the colours
  of its corners.

## FTEMAT-6 What is not here

- **FTEMAT-6.1** These images are not here, and a pass with one draws nothing: normal maps, shine,
  reflection, refraction, shadows, the screen and the buffers of deferred light.
- **FTEMAT-6.2** These have no effect here: the fog and the sky boxes of a material, `clutter`,
  `detail`, mipmap settings and the keys for the tools that make maps. A video shows as black.
- **FTEMAT-6.3** No GLSL is run here. A material with a program is drawn by its passes, or by one
  pass of its own image when it has none. A pass that does not say its colour is then in the colours
  of its corners, because nearly every program lights what it draws. The program `unlit`, which
  Nuclide has, does not, so its pass has the colours of its image.

## FTEMAT-7 The images

**Source:** `gl/gl_shader.c`, `R_BuildDefaultTexnums`, `Shader_FindImage`; `client/image.c`,
`Image_LocateHighResTexture`, `ReadRawImageFile`, `Image_ReadKTX1File`, `Image_ReadDDSFile`;
`gl/gl_backend.c`, `Shader_BindTextureForPass`.

- **FTEMAT-7.1** An image is read once for a model, and once more for each other way that it is
  asked for.
- **FTEMAT-7.2** An image's name is taken without an extension that images have. Several names may
  have a `:` between them. With `<base>` the last part of the name, its file is sought at these
  places, in order:
  1. `dds/<name>.dds`.
  2. `<name>`, when it has a folder.
  3. `textures/<folder>/<base>`, then `<folder>/<base>`, for each folder where the images of models
     are (FTEMAT-7.4).
  4. `textures/<name>`, then `override/<name>`.
  5. `<name>.lmp`.

  At all but the first and last, the extensions are `.dds`, `.ktx`, `.tga`, `.png`, `.jpg`, `.pcx`
  and none. A name after `file:` is sought as it is, and nowhere else.
- **FTEMAT-7.3** Of the files of FTEMAT-7.2 that are there, the one that is the soonest in the
  search path counts. Of two that are as soon, the one that is sought first does.
- **FTEMAT-7.4** The folders of models are `models`, and before it that of the model itself. They
  are only sought in for an image with the material's own name, with or without an ending. The
  model's own is only sought in when that name has no folder. An image that a script names is not
  sought in any of them.
- **FTEMAT-7.5** An image may be taken without its alpha, which makes it solid, or with its colours
  multiplied by its alpha.
- **FTEMAT-7.6** `$whiteimage` and `$blackimage` are no files. An image that a pass names and that
  is not there is black. A skin that is not there is the checker of a missing texture, in the black
  and white of the palette.
- **FTEMAT-7.7** What is in a file says which kind it is, whatever its extension: PNG, JPEG, BMP,
  DDS, KTX, TGA, PCX, or a picture of Quake's. A file that cannot be read counts as one that is
  there. Not FTE's: of a `.ktx` file ours reads the blocks of S3's compression alone.
- **FTEMAT-7.8** The first of these that is there is an image of a skin:
  - For the skin itself: the model's own picture, the material's `diffusemap`, the image of
    FTEMAT-7.9, and the image with the material's name. The last is solid, unless the name starts
    with `{`.
  - For what lies over it: the model's own picture, the one that the material names, and a file with
    the name of FTEMAT-7.9 or of the material, and an ending. The ending is `_luma` or `_glow` for
    what shines, `_shirt` for the shirt and `_pants` for the trousers. A pass of one that is not
    there is not drawn.
- **FTEMAT-7.9** The image that names the others of its skin is that of `diffusemap`. Without one it
  is the first that a `map` or an `animmap` names, when both of these hold:
  - Its name does not start with `$`.
  - The pass has not said before that its corners are elsewhere on the image.
- **FTEMAT-7.10** A block of S3's compression has the colours of four by four texels. Two colours of
  5, 6 and 5 bits are in it, and each texel has one of four:
  - the first, the second, or one of the two that are a third of the way from either to the other;
  - in `DXT1`, when the first is no higher a number than the second: the first, the second, the one
    halfway, or a hole. A hole is black and has the alpha 0. In a `.ktx` file of OpenGL's first
    kind it is solid.

  The alpha is in the block too in the other kinds. `DXT2` and `DXT3` have 4 bits for each texel.
  `DXT4` and `DXT5` have two alphas, and each texel has one of eight: the two and the six between
  them, or, when the first is no higher than the second, the two, the four between them, 0 and 255.
  An image whose sides are no multiple of four has a part of its last blocks.
- **FTEMAT-7.11** A `.dds` file has blocks of FTEMAT-7.10, or texels of 1 to 4 bytes. Masks say which
  bits of a texel are red, green, blue and alpha. A texel without a mask for its alpha is solid.
  One of a single colour that has an alpha, or that the file calls a luminance, is grey. A file is
  refused when it says a size for its rows or for the image, and that is not the size of its texels.
  Not FTE's:
  - Any masks will do. FTE knows a list of them.
  - Only the first image of several is read.
  - Blocks of other kinds than S3's and numbers of 16 bits and more are not read.

## FTEMAT-8 How a pass is drawn

**Source:** `gl/gl_backend.c`, `BE_SendPassBlendDepthMask`, `DrawPass`, `GLBE_SubmitBatch`;
`gl/gl_shader.c`, `Shader_PolygonOffset`; `gl/gl_alias.c`, `R_GAlias_GenerateBatches`;
`gl/gl_hlmdl.c`, `Mod_LoadHLModel`.

- **FTEMAT-8.1** Each pass draws the whole surface, by what its material says:
  - Its colour is that of the image by that of the corner. It is mixed with what is there as
    `blendfunc` says: the colour by its factor, and what is there by the other. What is there is
    solid.
  - `depthfunc` and `nodepthtest` say what it is hidden by. It hides what is behind it when it
    writes its depth.
  - `maskcolor` and its like keep some of the channels as they are.
  - `cull` says which side of a triangle is not drawn: the back one, unless the script says another.
  - `polygonoffset` draws it nearer than it is, by 25 of the smallest steps of depth for each unit,
    and by 0.05 of its slope.
  - `animmap` shows its images in turn, so many in a second.
- **FTEMAT-8.2** `alphafunc` leaves texels out: `gt0` those with an alpha of 0, `lt128` those of
  half and more, and `ge128` those of less than half.
- **FTEMAT-8.3** What is drawn first is said by the material. Of two that are drawn at the same
  time, the one that the scene has first is first.
- **FTEMAT-8.4** Not FTE's: the fog of the map is on each pass, by how the pass is mixed. FTE has no
  fog on a pass without GLSL. In the fog a pass goes to what leaves the fog as it is, so far away no
  pass is seen:
  - One that adds goes to black, and so does one that leaves the less of what is there, the
    brighter it is.
  - One that multiplies goes to white, and to grey when it doubles the product.
  - One of `blendfunc premul` goes to the colour of the fog, multiplied by its alpha.
  - Another goes to the colour of the fog.
- **FTEMAT-8.5** A Half-Life texture whose name starts with `DM_Base` has the colours that the
  player chose. The shirt is on the texels with the colours 160 to 191, and the trousers on those
  with 192 to 223.
- **FTEMAT-8.6** An entity that is seen through blends each pass that would replace what is there,
  or that leaves out texels of less than half. It leaves out those with an alpha of 0. The material
  is then drawn no sooner than the blended things, unless it is a portal.

The preview host draws one model with eight materials below. Above, from the left: one that replaces
what is there, one with `blendfunc blend`, one with `add` and one with `filter`. Below: one with
`alphafunc ge128`, one with `tcgen environment`, one with a second pass that adds stripes, and one
with the program `unlit` and `progblendfunc add`.

![Eight models in a room, each with its own material](vectors/fte-server/models/materials.png)

## FTEMAT-9 What a script does to the corners

**Source:** `gl/gl_backend.c`, `FTableForFunc`, `tcgen`, `tcgen_environment`, `tcmod`, `colourgen`,
`alphagen`, `deformgen`, `GLBE_Init`.

- **FTEMAT-9.1** A wave has a shape, a base, a size, a phase and a rate. Its value is the height of
  its shape by the size, above the base. With `t` the phase and the rate by the time, the shape is
  at the part of `t` after its point, in steps of 1/1024:

  | Shape | Its height from 0 to 1 |
  | --- | --- |
  | `sin` | The sine of a whole turn |
  | `triangle` | Up to 1, down to -1 and back to 0 |
  | `square` | 1 for the first half, then -1 |
  | `sawtooth` | From 0 up to 1 |
  | `inversesawtooth` | From 1 down to 0 |
  | `noise` | A random number from 0 to 1, by the part of `t` after its point |

  Not FTE's: the random numbers are those of the time, so a frame that is drawn again is the same.
- **FTEMAT-9.2** `tcgen` says where each corner is on the image:
  - `base` is the place in the model, and so is `lightmap` here.
  - `environment` is the reflection of FTEMDL-16.8.
  - `vector` has two vectors. The place is the product of each with the corner.
  - `normal` is the first two parts of the corner's normal.
  - `skybox` is the first two parts of the way from the eye.
- **FTEMAT-9.3** `tcmod` moves each place `(s, t)`. There may be several, one after another:
  - `rotate` turns it round the middle of the image, so many degrees in a second, the other way
    round.
  - `scale` multiplies it.
  - `scroll` adds so much in a second.
  - `stretch` divides its way from the middle by a wave. A wave of 0 leaves it.
  - `transform` has the numbers `a b c d x y`. The place is `(s a + t c + x, s b + t d + y)`.
  - `turb` adds a sine of each place to it. Its second number is how high the sine is, and how close
    its waves are too.
  - `page` shows the parts of an image that is cut in columns and rows, each for so many seconds.
- **FTEMAT-9.4** `rgbgen` says the colour of each corner:
  - `identity` is white, and so is a pass that says nothing.
  - `vertex`, `lightingdiffuse` and `entitylighting` are the light on the corner.
  - `entity` is the colour of the entity.
  - `topcolor` and `bottomcolor` are those of the shirt and the trousers.
  - `const` has a colour.
  - `wave` has a wave, from 0 to 1.
  - `oneminusentity` and `oneminusvertex` are what is left to white.
- **FTEMAT-9.5** `alphagen` says how solid each corner is:
  - `vertex`, `entity` and a pass that says nothing are as solid as the entity.
  - `const` has a number, and `wave` a wave from 0 to 1.
  - `portal` is how far the eye is from the first corner, by how far the portal is seen.
  - `lightingspecular` is the fifth power of how much the corner faces the eye, and 0.2 without
    normals.
- **FTEMAT-9.6** `deformvertexes` moves the corners before they are drawn. There may be several, one
  after another:
  - `wave` moves them along their normals. The wave is further on by the sum of the three parts of
    the corner's place, by the first number.
  - `bulge` moves them along their normals, by a sine that runs across the image.
  - `move` moves them all one way, by a wave.
- **FTEMAT-9.7** `autosprite` turns each four corners to the eye, as a square with its image
  upright. `autosprite2` keeps the long side of each two triangles where it is, and turns them round
  it to the eye.
