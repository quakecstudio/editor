# FTE's materials

Prefix: `FTEMAT` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

A material says how a surface, a model or a picture is drawn. FTE calls it a shader, and reads the
scripts of Quake III, Doom 3 and other games besides its own. This file describes how the preview
host reads a material for an FTE project. It is ported from `fte-team/fteqw` at the commit in
[`docs/porting.md`](../porting.md#upstreams), and implemented by `crates/qs-render`.

## FTEMAT-1 The words of a script

**Source:** `gl/gl_shader.c`, `COM_ParseExt`, `Shader_ParseString`, `Shader_ParseSensString`,
`Shader_ParseExactString`, `Shader_Skip`.

- **FTEMAT-1.1** A word ends at a space, a control character or a comma. A comma at the start of a word belongs to
  the word. A word in double quotes ends at the next double quote.
- **FTEMAT-1.2** A comment runs from `//` to the end of its line, or from `/*` to `*/`. It is no word.
- **FTEMAT-1.3** Keys and their values are the same in capital and small letters. The names of images keep their case.
- **FTEMAT-1.4** A word that is sought on a line is empty when the line ends first, or when a `}` is next.

## FTEMAT-2 Where a material is found

**Source:** `gl/gl_shader.c`, `R_LoadShader`, `Shader_ParseShader`, `Shader_MakeCache`, `Shader_DoReload`.

- **FTEMAT-2.1** The files of materials are `materials/*.mtr`, `shaders/*.shader`, `scripts/*.shader` and
  `scripts/*.rscript`, in that order. Of two materials of one name, the first counts. Each has a name, then a script in braces.
- **FTEMAT-2.2** A material is sought by its whole name, then by its name without the extension. What is behind a `#` in the
  name are arguments. They are no part of the name that is sought.
- **FTEMAT-2.3** The file `<name>.mat` counts before the files of FTEMAT-2.1. It holds the script of one material, which may have a
  name before it.
- **FTEMAT-2.4** A name that no file has is drawn by the kind of thing that asks:
  - A picture is drawn over the view, in the colours of its corners. Its image's colours are multiplied by its alpha.
  - A polygon has its image in the colours of its corners, and what shines of the image.
  - A skin has its image in the light round the entity, then the trousers, the shirt and what shines.
  - The thing may give a script of its own.

  A game replaces the first and the third with materials named `default2d` and `defaultskin`.

## FTEMAT-3 The script of a material

**Source:** `gl/gl_shader.c`, `Shader_ReadShader`, `Shader_Conditional_Read`, `Shader_EvaluateCondition`,
`Shader_Parsetok`, `Shader_ParseFloat`, `Shader_ParseVector`, `Shader_ParseFunc`, `Shader_SetImageFlags`.

- **FTEMAT-3.1** A script has a key and its values on each line, and passes in braces. A key that is not known is
  ignored with the rest of its line.
- **FTEMAT-3.2** A number is a number, `$name` for the value of a setting, or `$#name` for an argument of the material. An argument
  without a number is 1, and one that is not given is 0. Three numbers may be in brackets, or a colour `0xRRGGBB`.
- **FTEMAT-3.3** `if`, `elif`, `else` and `endif` choose which lines are read. They may be seven deep. An `else` or `endif` with no `if`
  ends the script. Doom 3's materials have no such lines.
- **FTEMAT-3.4** A condition is a value, `!` and a value, or two values with `!=`, `==`, `<`, `<=`, `>` or `>=` between them. `&&` and `||`
  join it to all that follows. A value is one of these:
  - a number;
  - `#name`, which is 1 when the material has that argument;
  - `$lightmap`, `$diffuse`, `$haveprogram` and the like, for what the renderer has;
  - the name of a setting, with or without a `$`.
- **FTEMAT-3.5** A key may have the name of the engine that it is from before it: `fte`, `dp`, `doom3` or `rscript`. The key is then only
  read when it is one of that engine's.
- **FTEMAT-3.6** Before the name of an image, `$rt:` says that a program draws on it, `$clamp:` that its edges go on, `$premul:` that its
  colours are multiplied by its alpha, and `$nearest:` and `$linear:` how it is read. There may be several.

## FTEMAT-4 The passes

**Source:** `gl/gl_shader.c`, `Shader_Readpass`, `Shader_EndPass`, `Shaderpass_MapGen`, `Shaderpass_RGBGen`,
`Shaderpass_BlendFunc`, `Shader_BlendFactor`, `Shaderpass_TcMod`, `Shaderpass_CoD_NextBundle`.

- **FTEMAT-4.1** A material has at most 16 passes. Those that follow are ignored. Each pass is drawn over the one before.
- **FTEMAT-4.2** The keys of a pass say its image, its colour and alpha, where each corner is on the image, how it is mixed, and
  what it does with the depth. One that is not said has its image as it is, and replaces what is there.
- **FTEMAT-4.3** `rgbgen vertex` also takes the alpha of the corners, when the pass has not said another before.
- **FTEMAT-4.4** `blendfunc` has a name or two factors. A factor that is not known, or cannot be at its place, is `one`. A comma between the two needs a
  space after it, or the second factor is `one` too.
- **FTEMAT-4.5** A pass that mixes with `one` and `zero` writes its depth.
- **FTEMAT-4.6** A pass for bumps or for shine, as Doom 3 has them, is not drawn.
- **FTEMAT-4.7** `nextbundle` starts another pass, which is multiplied with the one before where that one was drawn.
- **FTEMAT-4.8** A block in braces in a pass is ignored. FTE also ignores all up to the next `}`, which loses the rest of the
  material. This is a divergence.

## FTEMAT-5 What the script leaves open

**Source:** `gl/gl_shader.c`, `Shader_Finish`, `Shader_Sort`.

- **FTEMAT-5.1** A material without a pass has its own image in the colours of its corners. A portal, a sky and one with
  `surfaceparm nodraw` have no pass.
- **FTEMAT-5.2** When a script does not say when a material is drawn, the first of these that is true does:
  - One whose first pass shows the screen is drawn with the nearest.
  - One with `polygonoffset` is drawn with the decals.
  - One with a pass that replaces what is there is drawn with the opaque things, or behind them when that pass leaves texels out.
  - One whose first pass adds is drawn with the additive things.
  - All others are drawn with the blended things.
- **FTEMAT-5.3** When a pass replaces what is there and no pass speaks of depth, the first pass writes the depth.
- **FTEMAT-5.4** What is not a surface of the map has no lightmap. A pass of the light alone becomes the colours of the corners.
  Otherwise the material becomes one pass, the first that is in the colours of its corners.

## FTEMAT-6 What is not here

- **FTEMAT-6.1** These images are not here, and a pass with one draws nothing: normal maps, shine, reflection, refraction, shadows and
  the buffers of deferred light.
- **FTEMAT-6.2** These have no effect here: fog and sky boxes of a material, `clutter`, `detail`, mipmap settings and
  the keys for the tools that make maps. A video shows as black.
- **FTEMAT-6.3** No GLSL is run here. A material with a program is drawn by its passes, in the colours of its corners.
