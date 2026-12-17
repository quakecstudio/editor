# Lighting (light)

Prefix: `LIGHT` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes what id's `light` does:

- reading the light entities from a BSP's entity lump;
- finding each face's sample points;
- lighting them;
- writing the lightmaps into the BSP's lighting lump (BSP-10) with each face's styles and offset
  (BSP-9.6).

It also describes what ericw-tools' `light` does, which our `qs-map-light` does in the extended
dialect (ADR-0027):

- coloured light and the `.lit` file (BSP-18);
- sunlight, the sky dome and surface lights;
- minimum light and phong shading;
- dirt and bounce.

It is the contract for our `qs-map-light` (P6-06, L-22, L-23) and the light half of the map compiler
differential (P6-07, P7-01).

The id dialect (LIGHT-1 to LIGHT-5) is written from id's `light` and holds its lightmaps to it
byte for byte. The extended dialect (LIGHT-8 to LIGHT-22) is ported from ericw-tools' `light/`
under ADR-0025, at the commit [`../porting.md`](../porting.md#upstreams) pins. Both tools are
run as oracles (`cargo xtask oracles maps`):

| Short name | Repository and commit | Files read |
| --- | --- | --- |
| light | [id-Software/Quake-Tools](https://github.com/id-Software/Quake-Tools)@`c0d1b91c74eb654365ac7755bc837e497caaca73` | `qutils/LIGHT/LIGHT.C`, `LIGHT.H`, `LTFACE.C`, `TRACE.C`, `ENTITIES.C`, `ENTITIES.H` |
| ericw-tools | [ericwa/ericw-tools](https://github.com/ericwa/ericw-tools)@`36eec1da2a194467e6baac2f444c2dd04b57d266` | `light/light.cc`, `entities.cc`, `ltface.cc`, `phong.cc`, `bounce.cc`, `write.cc`, `trace.cc`, `trace_embree.cc`; `common/settings.cc`, `entdata.cc`, `bsputils.cc`, `mathlib.cc`, `imglib.cc`; `include/common/qvec.hh`, `polylib.hh`; `qbsp/map.cc`, `writebsp.cc` for the files its qbsp writes beside a BSP |

`light` is built without `DOUBLEVEC_T`, as `qbsp` is, so `vec_t` is `float`.

## LIGHT-1 The run and its modes

**Source:** light `LIGHT.C`, `main`, `LightWorld`, `LightThread`.

### Behaviour

- **LIGHT-1.1** `light [-threads n] [-extra] [-dist f] [-range f] file` reads `file` with its
  extension replaced by `.bsp`, lights every face of every model, and writes the lighting lump,
  each face's `styles` and `lightofs`, and the entity lump back. Any other option starting with
  `-` stops the run with `Unknown option "<option>"`.
- **LIGHT-1.2** `-dist` sets `scaledist` (default 1) and `-range` sets `rangescale` (default
  0.5); `scalecos` is 0.5 and has no option.
- **LIGHT-1.3** The fast mode, the default, takes one sample per 16 texels of each face (LIGHT-3.3).
  The full mode, `-extra`, takes four, every 8 texels, and averages each two by two (LIGHT-5.2).
- **LIGHT-1.4** Our `qs-map-light` offers the same two modes: fast is LIGHT-1.3's default, full
  its `-extra`.
- **LIGHT-1.5** Faces are lit in face order and their lightmaps written one after another, each
  starting at a multiple of 4 bytes from the start of the lump. A lump past
  `MAX_MAP_LIGHTING` stops the run with `GetFileSpace: overrun`.
- **LIGHT-1.6** `light` writes the entity lump back as `WriteEntitiesToString` does. Each entity
  with keys is between `{` and `}` lines, one `"key" "value"` line each. Its keys are in the reverse
  of the order they were read (`LoadEntities` puts each new pair first, and writes from the first).
  Then comes a NUL that the lump's length counts. A key `SetKeyValue` sets replaces the value of the
  key of that name read last, or is added before every other. The entity with no keys is not
  written. Text past `MAX_MAP_ENTSTRING` (65536) once an entity is written stops the run with
  `Entity text too long`; more than `MAX_MAP_ENTITIES` (1024) entities stop it with `LoadEntities:
  MAX_MAP_ENTITIES`.
- **LIGHT-1.7** **Withdrawn** 2026-11-13: it said everything but the fixed tables is the same
  in both dialects, which stopped being true when the extended dialect began leaving the faces
  `light` stops on unlit; replaced by LIGHT-1.9 and LIGHT-1.10.
- **LIGHT-1.8** `light` lays its lightmaps into `dlightdata`, which still holds the input's lighting
  lump, and writes each lump with `AddLump`, which writes `(len+3)&~3` bytes from the lump's array.
  So two kinds of byte are what the input's lump held at those offsets, and zero past its end: those
  skipped to bring a face's lightmaps to a multiple of 4, and the padding after the lighting and
  entity lumps. Every other lump's padding is zero. The file is laid out as VIS-5.6 states for vis.
- **LIGHT-1.9** **Withdrawn** 2026-11-17: it said the extended dialect is id's `light` without
  its fixed tables, which stopped being true when the extended dialect became ericw-tools'
  `light` (ADR-0027); replaced by LIGHT-1.11 and LIGHT-8.1.
- **LIGHT-1.10** **Withdrawn** 2026-11-17: it said the extended dialect leaves a face the id
  dialect stops on unlit with a warning; the extended dialect now places samples as
  ericw-tools does; replaced by LIGHT-8.3.
- **LIGHT-1.11** Our `qs-map-light` has `qs-map-bsp`'s two dialects (QBSP-14). The id dialect is
  id's `light` (LIGHT-1 to LIGHT-5) with coloured light (LIGHT-6) and with `light`'s fixed
  tables: LIGHT-1.5's `MAX_MAP_LIGHTING`, LIGHT-1.6's `MAX_MAP_ENTITIES` and
  `MAX_MAP_ENTSTRING`, and LIGHT-2.8's line. The extended dialect, the default, is ericw-tools'
  `light` (LIGHT-8), limited only by the file's fields, a lightmap whose offset does not fit
  `lightofs` stopping the run.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `LIGHT_SCALEDIST` | 1.0 | `LIGHT.C`, `scaledist` |
| `LIGHT_SCALECOS` | 0.5 | `LIGHT.C`, `scalecos` |
| `LIGHT_RANGESCALE` | 0.5 | `LIGHT.C`, `rangescale` |
| `LIGHT_ON_EPSILON` | 0.1 | `LIGHT.H`, `ON_EPSILON` |

## LIGHT-2 Light entities

**Source:** light `ENTITIES.C`, `LoadEntities`, `LightStyleForTargetname`, `MatchTargets`;
`ENTITIES.H`, `DEFAULTLIGHTLEVEL`.

### Behaviour

- **LIGHT-2.1** Any entity with a non-zero `light` value is a light. The value is read with
  `atof` from the key `_light` or any key whose first five bytes are `light` (`light`, and also
  `lightning`); the last such key in the entity wins, and it is stored as an `int`, truncated.
- **LIGHT-2.2** An entity whose classname starts with `light` and has no light value, or a value
  of 0, gets 300.
- **LIGHT-2.3** `origin` must be three numbers (`LoadEntities: not 3 values for origin`); `angle`
  is the spotlight's cone (LIGHT-4.4); `style`, read with `atof` into an `int`, must be 0 to 254
  (`Bad light style <n> (must be 0-254)`).
- **LIGHT-2.4** An entity of class `light` (exactly) with a `targetname` and no `style`, or style 0,
  is a switchable light. It gets style 32 plus the number of distinct targetnames given styles
  before it, in entity order. The same targetname gets the same style. The key `style` is written to
  it. More than 32 distinct targetnames overrun `light`'s table, which is undefined in C; this spec
  fixes the answer: the 33rd is refused.
- **LIGHT-2.5** An entity with a `target` points at the first entity whose `targetname` equals
  it; with none it prints `WARNING: entity at (x,y,z) (<class>) has unmatched target`. When the
  target has a non-zero style, the entity gets that style and the key `style` is written to it.
- **LIGHT-2.6** A light that targets an entity is a spotlight, aimed from its origin at the
  target's origin.
- **LIGHT-2.7** The entity lump is read up to its first NUL as `COMMON/CMDLIB.C`, `COM_Parse`, reads
  tokens:
  - Bytes up to a space, and bytes over 127 (negative in a signed `char`), are white space.
  - `//` starts a comment to the end of the line.
  - A `"` starts a string that runs to the next `"`.
  - Each of `{`, `}`, `(`, `)`, `'` and `:` is a token alone.
  - Any other run of bytes ends before white space or one of those six.

  A string with no closing `"` reads past the text's end, which is undefined in C; this spec fixes
  the answer: it runs to the end. An entity must start with `{` (`LoadEntities: found <token> when
  expecting {`); a key or value missing at the end stops the run with `LoadEntities: EOF without
  closing brace`, and a value that starts with `}` with `LoadEntities: closing brace without data`.
  Keys and values longer than `light`'s buffers (`char key[64]`, `MAX_KEY` 32 and `MAX_VALUE` 1024
  in an `epair_t`, and the `classname`, `target` and `targetname` fields) overrun them, which is
  undefined; this spec fixes the answer: they are kept whole.
- **LIGHT-2.8** `WriteEntitiesToString` formats each pair into `char line[128]`, so a key and
  value of more than 121 bytes together overflow it, which is undefined (a build with stack
  checks stops there, as on LibreQuake's maps, whose `wad` and `_credits` values are longer).
  This spec fixes the answer as MAP-2.10 does for qbsp: the id dialect refuses such a pair, and
  the extended dialect writes it whole.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `LIGHT_DEFAULT_LEVEL` | 300 | `ENTITIES.H`, `DEFAULTLIGHTLEVEL` |
| `LIGHT_FIRST_SWITCHED_STYLE` | 32 | `ENTITIES.C`, `LightStyleForTargetname` |
| `LIGHT_MAX_SWITCHED` | 32 | `ENTITIES.C`, `lighttargets[32]` |

## LIGHT-3 Sample points

**Source:** light `LTFACE.C`, `CalcFaceVectors`, `CalcFaceExtents`, `CalcPoints`, `CastRay`.

### Behaviour

- **LIGHT-3.1** A face with `TEX_SPECIAL` in its texinfo's flags is not lit: its `lightofs` is -1
  and every style 255.
- **LIGHT-3.2** A face's extents are its vertices' texture coordinates `s` and `t` (BSP-8.1); its
  lightmap is `floor(min / 16)` to `ceil(max / 16)` on each axis, `size = max - min` luxels plus
  one. A size over 17 stops the run with `Bad surface extents`.
- **LIGHT-3.3** In the fast mode each luxel's sample is the point of the face's plane at texture
  coordinates `16 * (texmin + s)`, `16 * (texmin + t)`; in the full mode samples are every 8
  texels from half a luxel before the first, twice as many each way.
- **LIGHT-3.4** A sample point may be one from which the face's middle cannot be reached by a line
  through empty space (LIGHT-4.1). It is then tried again, up to five more times, each time 8 texels
  nearer the middle on `t` then `s` alternately, stopping at the middle. When the sixth try fails
  too, the point used is the last one moved 8 units toward the middle in space.
- **LIGHT-3.5** Sample points lie one unit in front of the face's plane: the texture origin is
  moved along the texture normal until it is.
- **LIGHT-3.6** `CalcFaceVectors` takes the texture normal, the cross product of the texinfo's
  t and s axes, normalized; a texture normal at right angles to the face, its dot product with
  the face's normal exactly 0, stops the run with `Texture axis perpendicular to face`. It is
  flipped to point the face's way, and each texture axis is projected back into the face along
  it. `VectorNormalize` and `VectorLength` sum the squares in `double`, and `VectorMA` works in
  `double` (its scale is a `double`), each result stored as `float`.

## LIGHT-4 Lighting a sample

**Source:** light `LTFACE.C`, `SingleLightFace`, `CastRay`; `TRACE.C`, `TestLine`,
`MakeTnodes`.

### Behaviour

- **LIGHT-4.1** A light reaches a sample when the line between them crosses no solid leaf of the
  world model's tree (model 0 only): only `CONTENTS_SOLID` blocks it, so light passes through sky
  and liquid. At each node a line goes one of three ways:
  - When its two ends are both more than `-ON_EPSILON` from the plane, it goes to the front child
    alone.
  - Otherwise, when its ends are both less than `ON_EPSILON`, it goes to the back child alone.
  - Otherwise it is split at the plane.
- **LIGHT-4.2** A light whose origin is not in front of the face's plane, or is farther from it
  than its light value (`scaledist` times the distance), lights nothing on the face.
- **LIGHT-4.3** A reached sample at distance `d` (times `scaledist`) gets
  `(light - d) * ((1 - scalecos) + scalecos * cos)`, `cos` the cosine between the face's normal
  and the direction to the light; a negative amount adds nothing.
- **LIGHT-4.4** A spotlight lights only samples within half its cone of its aim: the cone is
  `angle` degrees, 40 when `angle` is 0.
- **LIGHT-4.5** Each face has up to four lightmaps, one per style, in the order its lights first
  give a sample more than 1; a light of a fifth style prints
  `WARNING: Too many light styles on a face` and adds nothing.
- **LIGHT-4.6** `light` has a minimum light per face (`minlights`, `FixMinlight`) that nothing
  sets, so it never applies.
- **LIGHT-4.7** A light of a style the face has no lightmap for yet starts one in the next slot
  by clearing its first `(texsize[0]+1) * (texsize[1]+1)` samples, one per luxel. That is every
  sample in the fast mode, but only the first quarter in the full mode, which has four per
  luxel; and a light that gives no sample more than 1 leaves what it added in the slot. So in
  the full mode the next light to start a lightmap in that slot adds to what the earlier one left
  in its last three quarters.
- **LIGHT-4.8** `TestLine` keeps the far parts of a split line on a stack of 64
  (`tracestack_t tracestack[64]`); a line split more than 64 times overruns it, which is
  undefined; this spec fixes the answer: the stack has no limit.
- **LIGHT-4.9** `ON_EPSILON` (`LIGHT.H`) is a `double`, so each `float` distance of LIGHT-4.1 is
  widened to be compared with it: a distance of exactly `0.1f`, a little over 0.1, is beyond
  it.

## LIGHT-5 Writing a lightmap

**Source:** light `LTFACE.C`, `LightFace`; `LIGHT.C`, `GetFileSpace`.

### Behaviour

- **LIGHT-5.1** A face no light reaches keeps `lightofs` -1 and styles 255. Otherwise its styles
  are its lightmaps' styles, 255 for unused slots, and its lightmaps are written one after
  another, each `size` bytes, row by row.
- **LIGHT-5.2** Each byte is the sample's light times `rangescale`, clamped to 255 and converted to
  a byte, truncating. In the full mode a luxel is the mean of its four samples first.
- **LIGHT-5.3** A negative byte stops the run with `light < 0`; none arises, every amount added
  being positive.

## LIGHT-6 Coloured light

**Source:** ericw-tools `light/entities.cc`, the light setting `color` (default
`255.0, 255.0, 255.0`); `include/common/qvec.hh`, `normalize_color_format`; `light/ltface.cc`,
`Light_ClampMin` (`color[i] * (light / 255.0f)`); `light/write.cc`, `LightFace_ScaleAndClamp`
and the sample output.

id's `light` has no colour. ericw-tools reads a light's colour from `_color` and writes a `.lit`
file beside the BSP (BSP-18) as well as the grey lump.

### Behaviour

- **LIGHT-6.1** A light's `_color` is three numbers; when all three are 0 to 1 they are scaled by
  255, otherwise taken as they are. A light with no `_color` is white, 255 255 255.
- **LIGHT-6.2** A light adds to each sample its colour times its amount (LIGHT-4.3) divided by
  255, per channel.
- **LIGHT-6.3** A sample's colour is clamped at 0, scaled by `rangescale`, and, when its largest
  channel is over 255, scaled down so that channel is 255.
- **LIGHT-6.4** The `.lit` file holds the three channels of each sample, as bytes, in the order of
  the lighting lump (BSP-18.1), and the grey lump's byte is the largest of the three ("This must be
  max(), see LightNormalize in MarkV 1036").
- **LIGHT-6.5** In the id dialect our `qs-map-light` writes a `.lit` when any light has a colour
  other than white, and the grey lump by LIGHT-6.4, so a map with white light only lights as
  id's `light` does. The extended dialect's rule is LIGHT-18.6.

## LIGHT-7 Light previews

**Source:** this project's design (P7-09, MAP-10): the map editor draws each light as `light`
lights the map, read by the same reader (LIGHT-2), so what the modder sees is what compiles.

### Behaviour

- **LIGHT-7.1** A light's preview radius is its light value (LIGHT-2.1, LIGHT-2.2) over
  `scaledist` (LIGHT-1.2): a face farther than it lights nothing (LIGHT-4.2), and at it the
  amount (LIGHT-4.3) is 0.
- **LIGHT-7.2** A light's preview colour is its `_color` as LIGHT-6.1 reads it, each channel
  over 255; white for a light with none.
- **LIGHT-7.3** A spotlight's preview has its cone: the aim, the unit direction from its origin
  to its target's (LIGHT-2.6), and the whole cone's angle, its `angle` in degrees, 40 when it is
  0 (LIGHT-4.4).
- **LIGHT-7.4** The map view draws the previews of the selected lights, or of every light with
  **Every light** in its **Show** list. It draws them from the map as the editor holds it in each
  frame, so an edit of a light's key shows in the frame it is made. A preview is a sphere of three
  circles at the radius in the light's colour, and for a spotlight the cone's edge out to the
  radius.

## LIGHT-8 The extended dialect's run

**Source:** ericw-tools `light/light.cc`, `light_main`, `LightWorld`; `light/ltface.cc`,
`Face_IsLightmapped`, `DirectLightFace`, `IndirectLightFace`, `PostProcessLightFace`;
`light/entities.cc`, `LoadEntities`, `WriteEntitiesToString`; `common/entdata.cc`,
`EntData_Write`.

### Behaviour

- **LIGHT-8.1** In the extended dialect `qs-map-light` lights a BSP as ericw-tools' `light` does
  with no options:
  - The world's settings and each light's are keys of the map (LIGHT-9, LIGHT-10).
  - Shadows are cast by triangles (LIGHT-11).
  - The lightmaps are written as LIGHT-18 says.

  Besides the BSP it takes what ericw-tools' qbsp writes beside it, each texinfo's flags (LIGHT-9.8)
  and each leaf's contents (LIGHT-9.9), and the game's palette (LIGHT-11.6); without them the BSP
  alone is lit.
- **LIGHT-8.2** The fast mode takes one sample a luxel. The full mode is ericw-tools' `-extra`:
  two samples a luxel each way, from a quarter of a luxel before its middle, averaged as
  LIGHT-18.4 says.
- **LIGHT-8.3** A face has a lightmap when it has at least three edges, a model, a texinfo
  without `TEX_SPECIAL`, and a texture named neither `trigger` nor `skip`, whatever its case.
  A face whose two texture axes and normal do not span space (`Bad texture axes on face`) is
  left unlit; a face of any size is lit, where id's `light` stops past 17 luxels (LIGHT-3.2).
- **LIGHT-8.4** Every face is lit directly first: its dirt (LIGHT-19), then each light and sun
  whose light is over 0, then the local minimum lights (LIGHT-17.3). Then each bounce
  (LIGHT-20) is added to every face. Last, for each face, the minimum light (LIGHT-17.1), for
  a brush model the light at its middle (LIGHT-17.4), and each light and sun whose light is
  under 0, which take light away. A model with `_lightignore`, or a face with the flag
  `light_ignore`, takes only the minimum light.
- **LIGHT-8.5** **Withdrawn** 2026-12-04: it said the entity lump is read as LIGHT-2.7 reads
  its tokens and that the white space about a key is taken off; ericw-tools reads it with its
  own `parser_t`, whose tokens and trim differ. Replaced by LIGHT-8.10.
- **LIGHT-8.6** The entity lump is written back with each entity between `{` and `}` lines and
  its keys in the order read, a key that was set keeping its place and a new one going last,
  then a NUL. In each value a `\b` is taken out and the bytes from it to the next `\b` have
  their high bit set.
- **LIGHT-8.7** **Withdrawn** 2026-12-04: it said `qs-map-light` has no command line and listed the
  `LMSHIFT` lumps and what the options turn on as not ported. The command line is now read
  (LIGHT-9.12), and what it listed is ported. The debug output is LIGHT-22.
- **LIGHT-8.10** The entity lump, and a surface lights file (LIGHT-16.6), is read token by token
  (`parser_t::parse_token`). Bytes up to 32, and bytes past 127, which a signed `char` holds as
  negative, are white space; a NUL ends the text. `//` or `;` at a token's start comments out the
  rest of the line. A token is a quoted string or a run of bytes over 32: braces are not tokens of
  their own, so `{` must stand apart. In a quoted string a backslash is kept with the byte after it
  when that is `n`, `'`, `r`, `t`, `\` or `b`. It is kept before a digit or `x`. It is kept with a
  quote, which then does not end the string, unless a carriage return or newline follows the quote
  (`WARNING: <file>: escaped double-quote at end of string`, and the quote ends the string). It is
  kept before any other byte with `WARNING: <file>: Unrecognised string escape - \<c>`. A quoted
  string the text ends in stops `light` (`EOF inside quoted token`). Lines are counted at each
  newline between tokens and in comments, not in quoted strings. An entity is `{`, then keys each
  with a value, then `}` (`found <t> when expecting {`, `EOF without closing brace`, `closing brace
  without data`); each key is kept once, a key read again replacing the first's value where it
  stands. A key has the white space (`isspace`) at its front taken off, then, while it ends in white
  space, its first byte taken off (the loop erases at `cbegin()`), so a key with white space at its
  end is empty. The first entity must be the worldspawn (`WorldEnt() failed to get worldspawn`). A
  key `lightmap_scale` is renamed `_lightmap_scale`. Source: `common/parser.cc`,
  `parser_t::parse_token`; `common/entdata.cc`, `entdict_t::parse`, `EntData_ParseInto`,
  `EntData_Parse`; `light/entities.cc`, `LoadEntities`.
- **LIGHT-8.8** `qs-map-light` offers a quick light for playing a map at once (MAP-13): the
  extended dialect's lighting without dirt (LIGHT-19) and bounce (LIGHT-20), the two that
  cost the most; everything else is as the final light's (MAP-14). ericw-tools has no such
  mode.

## LIGHT-9 Settings

**Source:** ericw-tools `common/settings.cc`, `setting_container::find_setting`,
`set_setting` and each setting's `parse`; `light/light.cc`, `worldspawn_keys::worldspawn_keys`,
`modelinfo_t::modelinfo_t`, `FixupGlobalSettings`, `FindModelInfo`; `common/bspfile_common.cc`,
`surfflags_t::from_json`, `LoadExtendedTexinfoFlags`, `LoadExtendedContentFlags`;
`include/common/qvec.hh`, `normalize_color_format`.

### Behaviour

- **LIGHT-9.1** A key names a setting by its name with every leading underscore taken off, so
  `_sunlight`, `sunlight` and `__sunlight` are one setting; some settings have several names.
- **LIGHT-9.2** **Withdrawn** 2026-12-04: it read a number as C89's `strtod` and a whole
  number's digits however many; `std::stod` and `std::stoull` read C99's numbers and throw
  past their range. Replaced by LIGHT-9.17.
- **LIGHT-9.3** A setting remembers who gave its value: nothing, another setting, or a key of
  the map, each outweighing the one before. A value from a lighter source does not replace
  one from a heavier, whatever the order of the keys. A setting is changed once anything but
  its default gave its value.
- **LIGHT-9.4** **Withdrawn** 2026-12-04: it quoted the invalid-value warning without the
  value and held a number to its bounds without a word; replaced by LIGHT-9.14 and LIGHT-9.13.
- **LIGHT-9.5** `_dirt` on the world turns on, unless the map set them, dirt on the minimum
  light (`_minlight_dirt`), on sunlight (`_sunlight_dirt` 1) and on the sky dome
  (`_sunlight2_dirt` 1). A light's or a model's `_dirt` is 1 for dirt, -1 for none, and
  anything else for what the world's `_dirt` says.
- **LIGHT-9.6** A colour is three numbers; when each is 0 to 1 they are scaled by 255,
  otherwise taken as they are.
- **LIGHT-9.7** Each brush model takes the settings of the entity whose `model` is `*<n>`
  (`Couldn't find entity for model *<n>` when none is): `_minlight`, `_maxlight`,
  `_minlight_color` or `_mincolor`, `_shadow`, `_shadowself` or `_selfshadow`,
  `_shadowworldonly`, `_switchableshadow`, `_dirt`, `_phong`, `_phong_angle`, `_alpha`,
  `_lightignore`, `_lightcolorscale`, `_object_channel_mask`, `_autominlight` and
  `_autominlight_target`. Its faces are moved by the entity's `origin`. The world always casts
  shadow, and its phong angle is the worldspawn's `_phong_angle`.
- **LIGHT-9.8** Each texinfo may carry flags. ericw-tools' qbsp writes them beside the BSP as
  `<map>.texinfo.json` from the keys of the brush entity a face came from. So the keys of a
  `func_group` or `func_detail`, whose faces are the world's, reach `light`: `phong_angle`,
  `phong_angle_concave`, `phong_group`, `minlight`, `minlight_color`, `maxlight`, `lightcolorscale`,
  `light_alpha`, `light_twosided`, `no_dirt`, `no_shadow`, `no_bounce`, `no_minlight`,
  `light_ignore`, `object_channel_mask` and `surflight_group`. A model's own key, where it has the
  same meaning, outweighs its faces' flags.
- **LIGHT-9.9** Each leaf may carry its own contents, which ericw-tools' qbsp writes beside the
  BSP as `<map>.content.json`: the BSP's contents are only the nearest the format has, and
  call the inside of a fence or a window solid. A leaf whose contents there have `SOLID`,
  `DETAIL_WALL` or `SKY` holds no sample (LIGHT-12.7); any other may. Without the file a
  solid or sky leaf of the BSP holds none.
- **LIGHT-9.10** **Withdrawn** 2026-12-04: it said a light's `style` is held to 0 to 254 and
  quoted the warning of too many styles without its `INFO:` form; replaced by LIGHT-9.15,
  LIGHT-9.13 and LIGHT-18.13.
- **LIGHT-9.11** Texinfo flags (LIGHT-9.8) that name a texinfo the BSP does not have are
  another BSP's: none of them is taken (`if (index >= bsp->texinfo.size()) {
  logging::print("WARNING: Extended texinfo flags in {} does not match bsp, ignoring\n",
  filename); memset(result.data(), 0, ...); return result; }`). Leaf contents (LIGHT-9.9) in
  another number than the BSP's leaves are not taken either, and the BSP's own are used (`if
  (!j.isArray() || j.size() != bsp->dleafs.size()) { logging::print("ERROR: malformed
  extended content flags file\n"); return result; }`). Each is warned of. Source:
  `common/bspfile_common.cc`, `LoadExtendedTexinfoFlags`, `LoadExtendedContentFlags`.

- **LIGHT-9.12** `light` keeps the worldspawn's keys and its own options in one container
  (`light_settings` inherits `worldspawn_keys` and `common_settings`), so a key or an option reaches
  any of them: the worldspawn's `_gate` sets `-gate`, and `-sunlight 100` sets `_sunlight`. The
  command line is read first. Each option is a token starting with `-`, any number of hyphens and
  then leading underscores taken off its name, followed by the tokens its value takes. The options
  end at the first token not starting with `-`, the map's name. A flag takes the next token only
  when it is `1`, `0` or `-1` (`0` and `-1` off), and is on otherwise. `log` and `defaultpaths` also
  have a `no` name that turns them off. `quiet` (`noverbose`) sets `nopercent`, `nostat` and
  `noprogress` by its value. A number takes the next token when `std::stod`, or for a whole number
  `std::stoull` cut to 32 bits, reads its start. It is an invalid value otherwise, with two
  exceptions:
  - `bounce` is then 1.
  - `soft` is then -1 unless no token follows.

  A vector or colour takes the next three tokens whatever they are; a mangle up to three, each while
  it is a number. A choice takes a label, compared exactly, or a whole number: `emissivequality`
  `LOW`, `MEDIUM`, `HIGH` (a number past 1 is `HIGH`); `visapprox` `auto`, `none`, `vis`, `rays` (a
  number past 3 is `none`); `lightgrid_format` `octree`, `lightgrids` (any other number writes no
  grid); `filepriority` `loose`, `archive`. A string, path or set takes the next token; a set adds
  it to the values it has. `extra` and `extra4` set the supersampling to 2 and 4, and the output and
  debug options act at once, taking no token. Each of these stops `light`:
  - a lone hyphen, with `stray "-" in command line; please check your parameters`;
  - `help`, `h` and `?`, with the usage;
  - `rst`, with the documentation;
  - a name that is no setting, with `unknown option "<name>"` (the name as given, its underscores
    kept);
  - a value that does not read, with `invalid value for option "<name>"; should be in format
    <format>`.

  A second debug mode, from either place, stops it with `Only one debug mode is allowed at a time`.
  Then, before the map's keys:
  - A `-gate` over 1 is warned of (`WARNING: -gate value greater than 1 may cause artifacts`).
  - `-soft` at -1 becomes 1 with `-extra`, 2 with `-extra4` and 0 otherwise.
  - `-litonly` writes a `.lit`.
  - `-dirtdebug` turns `dirt` on and the bounce debug modes `bounce`.
  - `-debugneighbours` with no `-debugface` stops `light` with `-debugneighbours without -debugface
    specified`.
  - `-q2rtx` turns on `-nolighting` and `-wrnormals` unless given.
  - `-facestyles` makes `compilerstyle_max` 65535 unless given.

  The worldspawn's keys are read after, at the map's weight, which the command line's outweighs
  (LIGHT-9.3). These options change the light:
  - `-gate` is the brightness at or under which a light is not traced at a sample (0.001 by
    default).
  - `-sunsamples` (64, 8 to 2048) is the suns a penumbra or a dome is made of (LIGHT-14.4,
    LIGHT-15.1).
  - `-extra` and `-extra4` are the samples a luxel takes on each axis (LIGHT-8.2).
  - `-soft` blurs each lightmap after its hidden samples are filled (`BoxBlurImage`). Each sample
    becomes the mean of the seen ones within that many samples of it, those past the edge read at
    the edge. With none seen it is the mean of all and still hidden.
  - `-highlightseams` draws each hidden sample red, as if seen, before the fill.
  - `-lightmap_scale` is written into the worldspawn as `_lightmap_scale` (LIGHT-12.9).
  - `-nolights`, `-arghradcompat` and `-nolighting` are LIGHT-10.12.

  Source: `common/settings.cc`, `setting_container::parse`, `setting_bool::parseInternal`,
  `setting_invertible_bool::parse`, `setting_redirect::parse`, `setting_set::parse`,
  `setting_vec3::parse`, `setting_mangle::parse`; `include/common/settings.hh`,
  `setting_numeric::parse`, `setting_enum::parse`; `light/light.cc`,
  `light_settings::light_settings`, `light_postinitialize`, `setting_soft::parse`,
  `setting_extra::parse`, `LightWorld`; `light/write.cc`, `HighlightSeams`, `BoxBlurImage`,
  `WriteSingleLightmap`; `light/ltface.cc`, `CullLight`, `LightFace_Entity`, `LightPoint_Entity`,
  `LightFace_Sky`, `LightPoint_Sky`; `light/entities.cc`, `SetupSun`, `SetupSkyDome`.
- **LIGHT-9.13** A number past a setting's bounds, from the command line or a key, is held at
  the bound and warned of by the setting's first name: `WARNING: '<name>': <value> is less
  than minimum value <bound>.` or `... is greater than maximum value <bound>.`, the numbers as
  `fmt` writes them, in the order the values are read. This holds for the world's settings,
  `light`'s own, and a light's `wait`, `_samples`, `_falloff` and `style`, which is 0 to
  65534 (`style{this, "style", 0, 0, INVALID_LIGHTSTYLE - 1}`). Source:
  `include/common/settings.hh`, `setting_numeric::set_value`; `light/entities.cc`,
  `light_t::light_t`.
- **LIGHT-9.14** The worldspawn's keys set the world's settings (the table below) and `light`'s
  own (LIGHT-9.12). A key that names one and whose value does not read is reported,
  `WARNING: worldspawn key <key> has invalid value of "<value>"`, and the setting keeps its
  value; a key that names none is passed over. Source: `light/entities.cc`, `LoadEntities`.
- **LIGHT-9.15** Besides LIGHT-9.13's and LIGHT-10.11's, the light warns, and goes on, of:
  - an entity with an empty key or value (`WARNING: {} has empty key/value "{}" "{}"`,
    `EntDict_CheckNoEmptyValues`);
  - a `lightmap_scale` key, which it reads as `_lightmap_scale` (`WARNING: lightmap_scale should be
    _lightmap_scale`);
  - a `_falloff` on a light that is not linear, which it takes as none (`WARNING: _falloff is
    currently only supported on linear (delay 0) lights`);
  - a `delay` it does not know, which puts the light out (`WARNING: unknown delay {} on {} at
    [{}]`);
  - a sun light with no target and no `mangle`, which shines toward the map's origin (`WARNING: sun
    missing target, entity origin used.`);
  - a light that stays in solid when moved 2 units each way (`WARNING: couldn't nudge light out of
    solid at {}`);
  - a `_surface` light whose texture no face has (`WARNING: no faces found with texture {} (qbsp may
    have been run with .wad's missing?)`).

  What it warns of as it writes the lightmaps is LIGHT-18.9 and LIGHT-18.13. Source:
  `light/entities.cc`, `CheckEntityFields`, `LoadEntities`, `FixLightOnFace`, `MakeSurfaceLights`.
- **LIGHT-9.16** `-threads` is the most threads the light runs on; 0, the default, or less
  is as many as the machine has (`configureTBB` sets `max_allowed_parallelism` only for a
  number over 0). What is written is the same on any number (LIGHT-1.5). Source:
  `common/settings.cc`, `common_settings`; `common/threads.cc`, `configureTBB`.
- **LIGHT-9.17** A value is read token by token, tokens parted by white space. A number is the start
  of a token as `std::stod` reads it, C99's `strtod`, then cut to a `float`. It is one of these, in
  either case and after an optional sign:
  - decimal with an optional exponent;
  - `inf` or `infinity`;
  - `nan`;
  - hexadecimal, `0x` then digits with an optional point and a `p` exponent of two.

  A token with no such start, or one whose number is past a `double`'s range (`ERANGE`: infinite, or
  with a digit not 0 and under the least normal `double`), throws, and leaves the setting as it was.
  A whole number is `std::stoull` of the token's decimal digits after an optional sign, negated with
  a `-`, and cut to 32 bits; past 64 bits it throws, and the setting is left. A flag is on unless
  its first token is `0` or `-1`, also with no token. A vector is three numbers; a mangle is up to
  three, the rest 0. A string is the first token. An entity's whole number (`entdict_t::get_int`) is
  `atoi`, glibc's `strtol` on a 64-bit `long`: the digits after white space and a sign, held to the
  `long`'s bounds, cut to its low 32 bits, 0 with no digits. Source: `include/common/settings.hh`,
  `setting_numeric::parse`, `setting_int32::parse`; `common/settings.cc`, `setting_vec3::parse`,
  `setting_mangle::parse`; `common/entdata.cc`, `entdict_t::get_int`.

### Constants

The world's settings, each with its default; a second name is another key for the same.

| Key | Default | Bounds | What |
| --- | --- | --- | --- |
| `_dist` | 1 | 0 to 100 | How much a light's distance counts |
| `_range` | 0.5 | 0 to 100 | What a sample is scaled by (LIGHT-18.1) |
| `_anglescale`, `_anglesense` | 0.5 | 0 to 1 | How much the angle of incidence counts |
| `_gamma` | 1 | 0 to 100 | LIGHT-18.1 |
| `_addmin` | off | | LIGHT-17.2 |
| `light`, `_minlight` | 0 | | LIGHT-17.1 |
| `_maxlight` | 0 | | LIGHT-18.1 |
| `_minlight_color`, `_mincolor` | 255 255 255 | | LIGHT-17.1 |
| `_spotlightautofalloff` | off | | LIGHT-10.5 |
| `_compilerstyle_start`, `_compilerstyle_max` | 32, 64 | | LIGHT-10.2 |
| `_dirt`, `_dirty`, `_dirtmode`, `_dirtdepth`, `_dirtscale`, `_dirtgain`, `_dirtangle`, `_minlight_dirt` | off, 0, 128, 1, 1, 88, off | depth from 1; scale and gain 0 to 100; angle 1 to 90 | LIGHT-19 |
| `_phong`, `_phong_angle` | on, 0 | | LIGHT-13 |
| `_bounce`, `_bouncestyled`, `_bouncescale`, `_bouncecolorscale`, `_bouncelightsubdivision` | 0, off, 1, 0, 64 | bounce 0 to 100; scale 0 to 100; colour scale 0 to 1 | LIGHT-20 |
| `_sunlight`, `_sun_light`; `_sunlight_color`, `_sun_color`; `_sunlight_mangle`, `_sun_mangle`, `_sun_angle`; `_sunlight_penumbra`; `_sunlight_dirt` | 0; white; straight down; 0; 0 | penumbra 0 to 180 | LIGHT-14 |
| `_sun2`, `_sun2_color`, `_sun2_mangle` | 0, white, straight down | | LIGHT-14.2 |
| `_sunlight2`; `_sunlight2_color`, `_sunlight_color2`; `_sunlight3`; `_sunlight3_color`, `_sunlight_color3`; `_sunlight2_dirt` | 0; white; 0; white; 0 | | LIGHT-15 |
| `_minlight_mottle`, `_minlightMottle` | 0 | | A number: mottle on when it is not 0 (LIGHT-17) |
| `_surflightscale`, `_surflightskyscale`, `_surflightskydist` | 1, 1, 0 | | LIGHT-16 |
| `_surflightsubdivision`, `_choplight` | 16 | 1 to 8192 | `-emissivequality HIGH`'s cut (LIGHT-20.9) |
| `_surflight_minlight_scale`, `_surflight_atten` | 1, 1 | 0 to 510; from 0 | LIGHT-16 |
| `_sky_surface`, `_sun_surface` | 0 0 0 | | A colour (LIGHT-9.6) for a sky's surface light (LIGHT-16) |
| `_surflight_radiosity` | 0 | | LIGHT-16.4 |

## LIGHT-10 Lights in the extended dialect

**Source:** ericw-tools `light/entities.cc`, `light_t::light_t`, `LoadEntities`,
`LightStyleForTargetname`, `CheckEntityFields`, `MatchTargets`, `SetupSpotlights`,
`JitterEntity`, `FixLightOnFace`, `EstimateVisibleBoundsAtPoint`, `SetupLights`;
`light/ltface.cc`, `GetLightValue`, `GetLightValueWithAngle`, `GetLightContrib`, `CullLight`,
`LightFace_Entity`; `common/settings.cc`, `setting_light::parse`.

### Behaviour

- **LIGHT-10.1** Every entity whose classname starts with `light` is a light. Its `light` is
  one number, the brightness; or four, a colour and the brightness; or three, a colour, the
  brightness left at 300. `_color` outweighs a colour `light` gives (LIGHT-9.3). A light with
  no `light` is 300; one with `light` 0 gives no light.
- **LIGHT-10.2** Every such entity with a `targetname` gets the style of that name in its `style`
  key, whatever style it had. The first name gets 32 (`_compilerstyle_start`) and each new name the
  next. A name that would be 64 (`_compilerstyle_max`) stops the run with `Too many unique light
  targetnames (max=64)`.
- **LIGHT-10.3** A light's settings are put right: `wait` of 0 or less is 1; an `_anglescale`
  outside 0 to 1 is the world's; `_falloff` counts only on a linear light; a `delay` that is no
  formula makes the light linear and puts it out. `delay` is 0 `linear`, 1 `inverse`, 2 `inverse2`,
  3 `infinite`, 4 `localmin` (LIGHT-17.3) or 5 `inverse2a`, by number or name. At distance `d`, with
  `v = _dist * wait * d`, a light of brightness `L` gives:
  - linear: `L - v` and no less than 0, or with `_falloff` `f`, `L * (1 - d / f)` within `f` and
    nothing beyond;
  - inverse: `L / (v / 128)`;
  - inverse2: `L / (v * v / (128 * 128))`;
  - inverse2a: the same with `v + 128` for `v`;
  - infinite: `L`.

  A light under 0 takes away by the same formulas. A light with `_deviance` shares an inverse,
  inverse2, infinite or inverse2a brightness among its `_samples`.
- **LIGHT-10.4** **Withdrawn** 2026-12-04: it found what each light sees when the BSP has
  no visibility; `-visapprox` chooses it (LIGHT-10.15); replaced by LIGHT-10.16.
- **LIGHT-10.5** A light with a target is a spotlight shining at the target's origin; one with
  `mangle` shines along it (LIGHT-14.2). Its cone is `angle` degrees, 40 with none or 0; its
  inner cone `_softangle`, the cone itself when that is 0 or less or wider than the cone. A
  sample outside the cone gets nothing, one inside the inner cone everything, and one between
  them in proportion, by the cosine of its angle from the aim. With `_spotlightautofalloff`
  on the world, a spotlight with a target and no `_falloff` gets one: the distance to its
  target plus that distance times the tangent of half the cone.
- **LIGHT-10.6** A light with `_deviance` over 0 gets `_samples` less one copies, 16 samples
  with none given, each moved on each axis by up to the deviance, drawn as LIGHT-14.5 draws.
  A sun is not scattered.
- **LIGHT-10.7** A light is moved when all of these hold:
  - Its origin is in the world's solid (LIGHT-12.7).
  - It gives light.
  - It has not `_nonudge`.
  - It is on the default channel.

  It is moved to the first of the six points 2 units from it along x, y and z, back before forward
  on each, that is not in solid. It stays when none is.
- **LIGHT-10.8** **Withdrawn** 2026-12-04: it tied the culling by rays to a BSP with no
  visibility; `-visapprox` chooses it (LIGHT-10.15); replaced by LIGHT-10.13.
- **LIGHT-10.10** **Withdrawn** 2026-12-04: it tied the culling by visibility to a BSP with
  visibility; `-visapprox` chooses it (LIGHT-10.15); replaced by LIGHT-10.14.
- **LIGHT-10.9** A light lights a face when both of these hold:
  - It is in front of the face's plane, or the face is curved (LIGHT-13.6) or lit from both sides,
    or the light has `_bleed`.
  - Its brightness at the nearest point of the sphere around the face is over 0.001.

  Each sample gets the light's colour over 255 times its brightness at the sample's distance
  (LIGHT-10.3) times `(1 - anglescale) + anglescale * cos`, `cos` the cosine between the sample's
  normal and the direction to the light, nothing when the light is behind the sample. A sample
  nearer than 0.1 is taken as 0.1 away, the light straight above. A contribution whose mean channel
  is at most 0.001 is not traced. The rest reach the sample when nothing stops the ray from it to
  the light (LIGHT-11).
- **LIGHT-10.11** A light with `_project_texture` projects that texture of the map, named in any
  case. A sample it lights takes the texture's colour where the sample falls in the projector's
  picture, in place of the light's colour. Each channel is times the light's own over 255. A sample
  outside the picture takes nothing (`GetLightContrib`: `if
  (LightFace_SampleMipTex(entity->projectedmip, entity->projectionmatrix, surfpoint, col)) { ...
  col[i] *= entcol[i] * (1.0f / 255.0f); } color_out = col * add * (1.0f / 255.0f);`). The projector
  is at the light's origin as the map gives it, turned by `_project_mangle`, yaw, pitch and roll (20
  0 0 by default). With no such key it is the light's `mangle`. With neither it is the light's
  `angles` as yaw, minus pitch and roll, the light then a spotlight with no direction of its own.
  Its field of view is `_project_fov` degrees (90 by default) across the texture's longer side and
  `CalcFov`'s across the other, `atan(shorter / (longer / tan(fov / 2)))` doubled; a `_project_fov`
  under 1 or over 179 stops the run (`Unsupported fov`). The picture is
  `Matrix4x4_CM_MakeModelViewProj`'s, under `Matrix4x4_CM_Projection_Inf` with a near plane of 4 and
  no far plane. The view is made in this order:
  - turned from Quake's axes (`modelview[2] = -1; modelview[4] = -1; modelview[9] = 1; modelview[15]
    = 1`);
  - turned by minus the roll about x, the pitch about y and minus the yaw about z;
  - moved by minus the origin.

  A point is in the picture when it is not behind the near plane and falls strictly between 0 and 1
  each way (`Matrix4x4_CM_Project`). The colour there is of the four texels about `s * (width - 1)`,
  `(1 - t) * (height - 1)`, the texture repeating, each by how near it is, the sum doubled
  (`LightFace_SampleMipTex`, `result *= 2`); a texel's colour is the palette's, white with none
  (LIGHT-11.6). A texture the map has not, or one with no texels, is the warning `light has
  "_project_texture" "NAME", but this texture was not found`, and the light is a plain one. Source:
  `light/entities.cc`, `LoadEntities`, `Matrix4x4_CM_MakeModelViewProj`, `CalcFov`;
  `light/ltface.cc`, `GetLightContrib`, `LightFace_SampleMipTex`, `Matrix4x4_CM_Project`.
- **LIGHT-10.12** With `-nolights` no entity is read as a light; the rest of `LoadEntities`
  (LIGHT-8.10, LIGHT-10.2) is done. With `-arghradcompat` each light's Arghrad keys are renamed
  before it is read, in this order: `_falloff` to `delay`, `_distance` to `_falloff`, `_fade` to
  `wait`, `_angfade` and then `_angwait` to `_anglescale`. A rename takes the pair out and adds it
  last under the new key. A pair that key already has stays beside it, and is the one read and the
  one written first. Then an `_anglescale` is halved and held to 0 to 1, written as `std::to_string`
  writes a `float`, six places after the point. With `-nolighting` a light with neither `style` nor
  `switchshadstyle` is not read. Source: `light/entities.cc`, `LoadEntities`; `common/entdata.cc`,
  `entdict_t::rename`.
- **LIGHT-10.13** With `rays` (LIGHT-10.15), what each light, surface light and bounce light can see
  is a box. It is the box of where 1024 rays spread over the sphere about it end, each at what it
  reaches or 65536 units out, grown on every side by a quarter of its size. A light on the default
  channels whose box is more than 0.001 from a face's box lights nothing on it; a surface or bounce
  light whose box is lights nothing on it either.
- **LIGHT-10.14** With `vis` (LIGHT-10.15) and visibility in the BSP, each face has what its leaves
  see between them. These are the rows of the leaves that list a face of the world, or of the leaves
  a brush model's samples are in. A row is unpacked from its runs, a 0 and a count standing for that
  many bytes of 0. A face has everything when one of them is a liquid or has no row. A light on the
  default channels whose leaf is not among them lights nothing on the face, unless its leaf is
  solid, sky or a liquid. A bounce light (LIGHT-20) is passed over for a face that cannot see every
  leaf its own face is in. With `vis` and no visibility nothing is culled.
- **LIGHT-10.15** `-visapprox` chooses how lights are culled:
  - `auto`, the default, is `vis` for a BSP with visibility and `rays` for one without
    (`light_main`).
  - `vis` culls by the BSP's visibility (LIGHT-10.14).
  - `rays` culls by what each light sees (LIGHT-10.13) whether or not the BSP has visibility.
  - `none` culls by neither.

  Source: `light/light.cc`, `light_main`; `light/entities.cc`, `SetupLights`; `light/ltface.cc`,
  `CullLight`, `LightFace_Entity`, `SurfaceLight_SphereCull`, `SurfaceLight_VisCull`;
  `light/bounce.cc`, `MakeBounceLight`; `light/surflight.cc`, `MakeSurfaceLight`.
- **LIGHT-10.16** Lights are set up in this order:
  - Surface lights are made (LIGHT-16).
  - Lights with `_deviance` are scattered (LIGHT-10.6).
  - Targets are matched, a light's target being the first entity whose `targetname` is its `target`
    but for case.
  - Spotlights are aimed (LIGHT-10.5).
  - Suns and domes are made (LIGHT-14, LIGHT-15).
  - Lights in solid are moved (LIGHT-10.7).
  - With `rays`, what each light sees is found (LIGHT-10.13), or with `vis` the leaf each light is
    in (LIGHT-10.14).

  Source: `light/entities.cc`, `SetupLights`.

## LIGHT-11 Shadows

**Source:** ericw-tools `light/trace_embree.cc`, `Embree_TraceInit`, `CreateGeometry`,
`Embree_FilterFuncN`, `PerRay_FilterFuncN`; `include/light/trace_embree.hh`; `light/trace.cc`,
`SampleTexture`; `light/light.cc`, `FindModelInfo`.

### Behaviour

- **LIGHT-11.1** Light is stopped by triangles: each shadow-casting face cut into the
  triangles of its second to last corners, each with the one before and the first, moved with
  its model. A model casts shadow when it is the world, or has `_shadow`, `_shadowself`,
  `_shadowworldonly` or `_switchableshadow` over 0, or is not on the default channel; a face
  with the flag `no_shadow` casts none. Either side of a triangle stops a ray.
- **LIGHT-11.2** A face is what its texture's name makes it: sky when the name starts with
  `sky` in any case, liquid when it starts with `*`, a fence when it starts with `{`. A sky
  face is sky, which sunlight comes from and which stops every other light. A liquid face of
  the world casts no shadow; one of another model is solid. Any other face of the world, or
  of a model with `_shadow`, is solid. The faces of a switchable shadow, of a model not on
  the default channel, of glass, of fences, and of a model that shadows only itself or only
  the world, are asked of each ray (LIGHT-11.4 to LIGHT-11.8).
- **LIGHT-11.3** A light reaches a sample when no triangle stops the ray from the sample
  toward it within its distance. Sunlight reaches a sample when the first thing the ray along
  the sun's direction reaches is sky.
- **LIGHT-11.4** A model with `_shadowworldonly` stops only the rays of the world's samples;
  one with `_shadowself` only those of its own.
- **LIGHT-11.5** An entity with `_switchableshadow` 1 gets a style of its own in
  `switchshadstyle`, by its `targetname` as LIGHT-10.2 gives styles, a new one each time it
  has none. Its faces stop no ray; a ray that crosses one carries its style, and a light of
  style 0 lights that sample in the lightmap of that style instead, so the shadow can be
  switched. A ray from a model of the same `switchshadstyle` is stopped by it. A light with
  `_switchableshadow_target` gives no light of its own and makes the model of that
  `targetname` a switchable shadow of the light's style.
- **LIGHT-11.6** Glass, a face whose alpha is under 1 (the flag `light_alpha`, else its
  model's `_alpha`), stops no ray. A ray that leaves it, meeting its back, takes its colour:
  the light is turned toward the light times the texel's colour over 255, by the glass's
  alpha. The texel is the nearest of the face's texture at the point, the texture repeating;
  its colour is the palette's. A missing texture gives no colour, and with no palette a texel
  is white, which changes no light.
- **LIGHT-11.7** A fence stops a ray only where its texel is not see-through: index 255 of a
  fence's texture is. A missing texture is see-through everywhere.
- **LIGHT-11.8** A face is on the channels of the flag `object_channel_mask`, else of its model's
  `_object_channel_mask`, 1 by default. A light lights the faces whose channels its
  `_light_channel_mask` shares. Its rays are stopped by those its `_shadow_channel_mask` shares,
  which is the light mask when not given. A ray of the default mask is stopped by every sky and
  solid triangle.
- **LIGHT-11.9** ericw-tools asks Embree, whose tree of boxes and whose arithmetic are its own, what
  a ray meets; which triangle a ray that touches an edge meets is not specified by either. This spec
  fixes our answers. A ray through the edge of a triangle hits it, the products of the test fused
  into its sums as Embree works them. A ray that does not move along an axis lies in a plane of the
  grid maps are built on. Embree's slab test loses it at a box that ends on that plane, a distance
  of 0 times an infinite reciprocal. Such a ray is stopped by a triangle that spans its plane. It is
  stopped by one that ends on it only where another across the plane from it is hit at the same
  distance. So it is stopped by a surface it crosses and passes the edge of one it only touches. A
  ray that moves less than a millionth of its length along an axis is stopped by a triangle that
  ends on its plane only on the side it moves toward.
- **LIGHT-11.11** The rays between one light, or one face that gives light, and the samples of a
  face are asked in turn. The triangle that stopped one is tried first for the next. When it is in
  that ray's way and stops it (LIGHT-11.4 to LIGHT-11.7), the ray is stopped. This is ours, for
  speed. What stops a ray is the same triangle or another, so the light a sample takes is the same.
  The exception is a ray that grazes a triangle's very edge, which the tree's boxes may lose
  (LIGHT-11.9) and this does not. A ray in a plane of the grid is asked as LIGHT-11.9 has it, with
  nothing tried first.
- **LIGHT-11.10** A brush model with `_shadow`, not a switchable shadow, that has no faces, as one
  whose brushes are all of `skip`, casts the shadow of its brushes (`if (modelinfo->model->numfaces
  == 0) { MakeFaces(bsp, modelinfo, modelinfo->model, skipwindings); }` over the models that always
  cast shadow). Each solid leaf of its hull 0 (`leaf->contents == CONTENTS_SOLID`) gives a side for
  each plane of the nodes above it, the plane turned to face out of the leaf (`MakeFaces_r`,
  `Leaf_MakeFaces`). A side is a square on the plane ten million units each way
  (`from_plane(faceplane, 10e6)`). It is cut to what is in front of every other of those planes
  (`clip_front`, a corner within 0.1 of a plane on it, a cut on an axial plane at the plane's own
  distance). A side with nothing left is given up. Each side is moved with the model and is a fan of
  triangles from its first corner. These triangles stop every ray, whatever its model or channel, as
  the world's solid faces do, and are no face: they have no texture and bounce no light. Source:
  `light/trace_embree.cc`, `MakeFaces`, `MakeFaces_r`, `Leaf_MakeFaces`, `Embree_TraceInit`;
  `include/common/polylib.hh`, `from_plane`, `clip_front`.

## LIGHT-12 Sample points in the extended dialect

**Source:** ericw-tools `light/ltface.cc`, `Lightsurf_Init`, `CalcPoints`, `CalcPointNormal`,
`PositionSamplePointOnFace`, `Light_PointInAnySolid`; `common/bsputils.cc`,
`faceextents_t::faceextents_t`, `WorldToTexSpace`, `TexSpaceToWorld`, `Light_PointInSolid`;
`common/mathlib.cc`, `MakeInwardFacingEdgePlanes`, `EdgePlanes_PointInside`,
`ClosestPointOnPolyBoundary`.

### Behaviour

- **LIGHT-12.1** A face's lightmap is, as LIGHT-3.2's, `floor(min / 16)` to `ceil(max / 16)`
  of its corners' texture coordinates on each axis, each coordinate worked in `double` and
  kept as a `float`. The world point of a lightmap coordinate is found by the inverse, worked
  in `double`, of the map whose rows are the two texture axes and the face's normal.
- **LIGHT-12.2** Sample `s`, `t` of a face is wanted at lightmap coordinates
  `-0.5 + 0.5 / n + s / n` on each axis, `n` the samples a luxel takes each way: at the
  luxel's own coordinates in the fast mode.
- **LIGHT-12.3** A sample lies one unit in front of its face.
- **LIGHT-12.4** The wanted point is put on the face's plane and lifted a unit. It is on the
  face when it is in front of every edge's plane or no more than 0.05 behind one.
- **LIGHT-12.5** A point off the face goes to the face across the edge it is behind, that edge where
  it is least past the edge's ends. It goes there when that face is smoothed with this one
  (LIGHT-13.3) or lies on its plane the same way round. It is placed there by LIGHT-12.4 on, up to
  three faces away. The face across an edge is the first that walks the edge's two vertices the
  other way.
- **LIGHT-12.6** A point with no such face, when it is within a luxel of the face in the
  lightmap, snaps to the nearest point of the face's edges; farther, the sample is hidden.
- **LIGHT-12.7** A sample placed on a face takes the face's normal, or with phong (LIGHT-13.5) the
  normal there. When it is in solid it is moved by half a unit on each axis, each of the eight ways
  in turn from all down to all up, to the first that is not; when none is, it is hidden. A point is
  in solid when it is in a solid or sky leaf (LIGHT-9.9) of one of these hulls:
  - hull 0 of its own model;
  - hull 0 of the world, when its model is on the default channel;
  - hull 0 of a model of its channel that has `_shadow` and an alpha of 1.

  At a node whose plane it is within 0.1 of, both sides are tried.
- **LIGHT-12.9** A luxel is 16 texels unless the worldspawn has `_lightmap_scale` (a
  `lightmap_scale` is renamed to it, LIGHT-8.10). Its whole number, when over 0, is the size of a
  luxel for every face of every model (`float lightmapscale = WorldEnt().get_int("_lightmap_scale");
  if (!lightmapscale) lightmapscale = LMSCALE_DEFAULT;`, given to each `modelinfo_t`). That size is
  used in LIGHT-12.1's floor and ceiling and in the world point of a lightmap coordinate. A scale
  under 0 stops the run (`lightmap scale is 0 or negative`). The lightmaps are written to the BSP's
  own lighting at that scale, with nothing in the file but the worldspawn's key to say so
  (`SaveLightmapSurface(bsp, f, nullptr, nullptr, &surf, surf.extents, surf.extents, ...)` when the
  BSP has no `LMSHIFT` lump): id's engine, QuakeSpasm, Ironwail and vkQuake read every lightmap at
  16 texels to the luxel, so a map lit at another scale is for an engine that reads the key. A BSP
  that carries an `LMSHIFT` BSPX lump, a scale for each face, is lit by LIGHT-18.8 instead. Source:
  `light/light.cc`, `LightWorld`; `common/bsputils.cc`, `faceextents_t::faceextents_t`;
  `light/write.cc`, `SaveLightmapSurfaces`.
- **LIGHT-12.8** A face whose lightmap would be 4096 luxels or more on an axis, or whose texture
  coordinates are not numbers, is given no lightmap. This is ours: ericw-tools warns of `Bad surface
  extents` from 256 luxels, sixteen at the default scale to `MAXDIMENSION`, and goes on to light the
  face whatever its size. 4096 is sixteen times that, past any face of a map. It keeps a BSP that is
  not a map's from asking for memory without end.

## LIGHT-13 Phong shading

**Source:** ericw-tools `light/phong.cc`, `CalculateVertexNormals`, `MakeEdgeToFaceMap`,
`Face_EdgeIndexSmoothed`; `common/bsputils.cc`, `TexSpaceToWorld`; `light/light.cc`, `modelinfo_t::getResolvedPhongAngle`;
`common/mathlib.cc`, `InterpolateNormal`.

### Behaviour

- **LIGHT-13.1** A model's phong angle is its `_phong_angle`, or 89 with `_phong` over 0;
  rounded to a whole number, to even on a half, and held to 255, it is the `phong_angle` of
  the texinfo of every face of the model.
- **LIGHT-13.2** A face is smoothed within its `phong_angle`, 89 when it has none and has a
  `phong_group`; and, where it meets another in a hollow, within its `phong_angle_concave`,
  the `phong_angle` when that is 0.
- **LIGHT-13.3** Two faces that share a vertex are smoothed together when all of these hold:
  - Both are smoothed.
  - Both or neither is `TEX_SPECIAL`.
  - Their `phong_group`s are the same.
  - The cosine between their normals is at least that of the lesser of their two angles. The angles
    are the concave ones when the middle of the second is more than 0.1 in front of the first.
- **LIGHT-13.4** A face's normal at a corner is the sum, made unit, of its own normal and of each
  face's it is smoothed with that has the corner. Each is weighed by that face's area times its
  angle at the corner. It is the face's own normal when the sum is nothing.
- **LIGHT-13.5** With phong a sample's normal is its face's corners' normals at the sample:
  those of the first triangle fanned from the first corner that holds it, by its barycentric
  coordinates.
- **LIGHT-13.6** A face is curved when its `phong_angle` is not 0 or it has a `phong_group`.
  The worldspawn's `_phong` 0 turns phong off: no normal is interpolated.
- **LIGHT-13.7** A face's texture tangents are the first two columns of the inverse of its texture
  matrix (its s and t axes with their offsets, and its plane), the second made a unit. They are the
  world's step along the texture's s and its direction along t. A corner's tangent and bitangent are
  summed with its normal, each face's by the same weight (LIGHT-13.4), and made units; when the
  normal's sum is nothing they are the face's own. A tangent that is NaN (a texture matrix with no
  inverse among the faces summed) is the face's own, and nothing when that is NaN too. Source:
  `light/phong.cc`, `CalculateVertexNormals`; `common/bsputils.cc`, `WorldToTexSpace`,
  `TexSpaceToWorld`.

## LIGHT-14 Sunlight

**Source:** ericw-tools `light/entities.cc`, `AddSun`, `SetupSun`, `SetupSuns`;
`light/ltface.cc`, `LightFace_Sky`; `include/common/qvec.hh`, `vec_from_mangle`;
`common/mathlib.cc`, `Random`.

### Behaviour

- **LIGHT-14.1** A sun is a direction light comes from wherever the sky is seen along it. It
  is put 16384 units against the way its light goes. A sun of no light is not made.
- **LIGHT-14.2** The world's sun has the brightness `_sunlight` and the colour `_sunlight_color`,
  and shines along `_sunlight_mangle`, straight down with none; a second, `_sun2`, has `_sun2_color`
  and `_sun2_mangle`. A mangle is a yaw and a pitch in degrees: the direction `(cos yaw * cos pitch,
  sin yaw * cos pitch, sin pitch)`. A light entity with `_sun` and a brightness over 0 is a sun of
  its brightness, colour, `_anglescale`, `_dirt` and style. It shines at its target, or along its
  `mangle`, or from its origin toward the map's origin. It gives no light of its own.
- **LIGHT-14.3** A sun with no penumbra is one sun.
- **LIGHT-14.4** A sun with a penumbra of `d` degrees, the world's `_sunlight_penumbra` or a sun
  light's `_deviance`, is 64 suns sharing its brightness. The first is along its direction. Each
  other has its yaw and its pitch each moved by up to `d` degrees. The draw is taken again while the
  two moves, in radians, squared and added, are over `d * d`, `d` in degrees, which they never are.
- **LIGHT-14.5** The moves are drawn as `rand() / RAND_MAX * 2 - 1` from the C library's
  `rand`, which no call seeds, so each sequence is a platform's: ericw-tools scatters
  otherwise on Linux, on macOS and on Windows. `qs-map-light` offers glibc's sequence, the
  default, and the BSDs', which is macOS's.
- **LIGHT-14.6** A sun takes dirt (LIGHT-19) when its dirt is 1, not when it is -1, and
  otherwise when the world's `_dirt` is on: the world's suns' is `_sunlight_dirt`, the
  dome's `_sunlight2_dirt`, a sun light's its `_dirt`.
- **LIGHT-14.7** A sun lights a face that is not turned more than 0.01 from it, or is curved or lit
  from both sides, and is on the default channel. Each sample gets the sun's colour over 255 times
  its brightness times `(1 - anglescale) + anglescale * cos`, `cos` at least 0, with the world's
  `_anglescale` for the world's suns. The sun reaches the sample when the ray along the sun's
  direction reaches sky first (LIGHT-11.3), within 1000000 units.
- **LIGHT-14.8** A sun or a dome of a light with `_suntexture` reaches a sample only through sky of
  the texture of that name, in any case (`if (sun->suntexture_value) { const triinfo *face =
  rs.getPushedRayHitFaceInfo(j); if (sun->suntexture_value != face->texture) { continue; } }` in
  `LightFace_Sky`). A name no texture of the map has leaves the sun to every sky
  (`sun.suntexture_value = img::find(suntexture)`, null when it is not found). The world's own suns
  and domes have none. The light at a point (LIGHT-17.7) does not ask the texture. Source:
  `light/ltface.cc`, `LightFace_Sky`; `light/entities.cc`, `AddSun`.
- **LIGHT-14.9** ericw-tools asks, for every sample, whether a ray toward each sun reaches sky
  (`LightFace_Sky`: `rs.pushRay(i, surfpoint, incoming, MAX_SKY_DIST, &color, &normalcontrib);` for
  each sample not hidden). With more than one sample a luxel each way, we do it another way for
  speed. The ray is first asked once for each luxel, from where its samples that are not hidden are
  taken together (LIGHT-20.7):
  - A luxel whose answer is that of each of the eight luxels around it lies well inside the sun's
    light or its shadow. The answer is each of its samples'.
  - A luxel with a neighbour answered otherwise, or with none of its samples seen, lies on the
    shadow's edge. It asks at each sample, as ericw-tools does.

  Each sample's light is still its own: its angle to the sun and its dirt (LIGHT-14.7). With one
  sample a luxel every sample asks. A face none of whose rays can reach sky toward a sun asks none
  (the box round its samples, moved toward the sun, meets no sky), which changes no sample's light.

## LIGHT-15 The sky dome

**Source:** ericw-tools `light/entities.cc`, `SetupSkyDome`, `SetupSkyDomes`.

### Behaviour

- **LIGHT-15.1** `_sunlight2` is a dome of 65 suns over the upper hemisphere sharing its brightness,
  of the colour `_sunlight2_color`. There are four rings of sixteen, at 9, 27, 45 and 63 degrees
  above the horizon, each ring starting a quarter of a step on from where the last ended. One is
  straight overhead. The angles are kept and stepped in single precision.
- **LIGHT-15.2** `_sunlight3` is the same dome under the lower hemisphere, of the colour
  `_sunlight3_color`, lighting from below. A light entity with `_sunlight2` and a brightness
  over 0 is an upper dome of its brightness, colour, `_anglescale`, `_dirt` and style, and
  one with `_sunlight3` a lower; it gives no light of its own.

## LIGHT-16 Surface lights

**Source:** ericw-tools `light/entities.cc`, `MakeSurfaceLights`,
`FaceMatchesSurfaceLightTemplate`, `GL_SubdivideSurface`, `SubdividePolygon`,
`CreateSurfaceLightOnFaceSubdivision`, `CreateSurfaceLight`.

### Behaviour

- **LIGHT-16.1** A light entity with `_surface` is a template and gives no light itself. Every
  face whose texture's name is `_surface`'s, whatever its case, and whose `surflight_group`
  is the template's `_surflight_group`, gets copies of it. Faces are taken leaf by leaf in
  the order of the leaves' face lists, each once; the liquid faces of a leaf that is not
  empty are passed over.
- **LIGHT-16.2** A face is cut along each axis in turn at the multiple of 128 nearest the
  middle of its extent, when the cut leaves at least 8 units on each side, and each part cut
  again, until no cut does.
- **LIGHT-16.3** A copy of the template is put over the middle of each part, the mean of its
  fanned triangles' middles by area, 2 units along the face's normal, or `_surface_offset`,
  and moved with the face's model. With `_surface_spotlight` the copy is a spotlight along
  the normal.
- **LIGHT-16.4** A `_surface` light whose `_surface_radiosity` is 1, or with no such key the world's
  `_surflight_radiosity`, puts no lights over its faces (LIGHT-16.1 is for 0). Instead each face of
  its texture and surface light group that can give light is itself a light, as a face that gives
  light back is (LIGHT-20.2), `MakeSurfaceLight`. Any face but one of `trigger` with an area of at
  least 1 (`PolyArea`) can. Its colour is the first of these there is:
  - the face's flag `surflight_color`;
  - the light's `_color`;
  - for a light with `_surface_is_sky`, the world's `_sky_surface` (or `_sun_surface`) times 255;
  - the mean colour of its texture, grey with no palette.

  The colour is taken over 255 and times the light's brightness. Its brightest channel is the face's
  intensity and, when over 1, the colour is divided by it. It shines from a unit above the middle of
  the face's corners, those on a straight edge left out, moved with its model, with its brightness
  the intensity times the face's area. Its style is the style of the name in the flag
  `surflight_targetname`, else the flag `surflight_style`, else the light's `style`. With
  `_surface_spotlight` 0 on the light it shines every way, as a sky does; else by its face's normal,
  and then faces nearly across from it are brightened (`rescale`) unless the flag
  `surflight_rescale` says not, or the light has `_surface_is_sky`. It lights each face in the
  direct pass after the suns (`LightFace_SurfaceLight(..., std::nullopt, cfg.surflightscale.value(),
  cfg.surflightskyscale.value(), 16.0f)`) as LIGHT-20.4 has a bounce's light, with these differences
  (`GetSurfaceLighting`):
  - Its light is scaled by the world's `_surflightscale`.
  - Its distance is clamped at 16 units and multiplied by the flag `surflight_atten` (1 with none).
  - One that shines every way is counted by half the cosine at the sample alone, scaled by
    `_surflightskyscale`, with `_surflightskydist` added to its distance.
  - A rescaled one has each cosine halved and half added.

  It is culled as a bounce's is (LIGHT-20.5), its whole light scaled by `_surflightscale`, or
  `_surflightskyscale` for one that shines every way. A face lit this way gives no light back
  (`Face_ShouldBounce`). Of the qualities of ericw-tools' `-emissivequality` only the default,
  `LOW`, is here: one point to a face. Source: `light/surflight.cc`, `MakeSurfaceLight`,
  `MakeSurfaceLightsThread`; `light/entities.cc`, `FaceMatchesSurfaceLightTemplate`;
  `light/ltface.cc`, `GetSurfaceLighting`, `SurfaceLight_SphereCull`, `LightFace_SurfaceLight`.
- **LIGHT-16.5** A face that is such a light is raised, after the world's and its own minimum light,
  to the product of these when it is over 0:
  - the light's brightness;
  - the light's `_surflight_minlight_scale` (the world's when the light has none, 1 by default);
  - the face's flag `surflight_minlight_scale` (1 with none).

  It is raised in the light's colour, or its texture's mean, and the light's style (`if
  (lightsurf.vpl) { if (auto value = IsSurfaceLitFace(bsp, face)) { ... minlight =
  std::get<0>(value.value()) * surface_minlight_scale; ... LightFace_Min(...,
  std::get<1>(value.value())); } }`). The light is the first of the lights the face matches. Source:
  `light/ltface.cc`, `PostProcessLightFace`; `light/surflight.cc`, `IsSurfaceLitFace`.
- **LIGHT-16.6** Surface light templates also come from files. `light` reads these in turn, the
  first two before the BSP and the last after the entities:
  - `lights.rad` from the directory it runs in, unless the map's own is that name;
  - `<map>.rad` beside the map;
  - the first name of `-radlights`' set, the command line's and the worldspawn's `_radlights` (an
    `unordered_set`, whose first is not fixed; here the least by its bytes).

  A file that is not there is passed over, but the named one is warned of (`Unable to read surface
  lights file <name>`). The named file is read as entities (LIGHT-8.10) when its name ends in
  `.ent`. Every other is read line by line, each line's tokens as LIGHT-8.10 reads them. A line with
  none is passed over. Otherwise:
  - Its first token is `_surface`.
  - The next three are numbers (LIGHT-9.17; one that is not stops `light`, as the uncaught
    `std::stod` exception does). They are cut to `float`s and written as `fmt`'s `{}` writes them,
    space apart, to `_color`.
  - The next, or nothing, is `light`.

  Each file's templates are kept in the order read, and come before the map's own `_surface` lights
  (LIGHT-16.1). Each has its keys as a light's settings and nothing more (`set_settings`):
  - There is no check of its keys (`CheckEntityFields`). So its `_anglescale` stays at its default
    of -1, not the world's, and its `light` and `wait` are not set when missing or under 0.
  - There is no style for a name.
  - The world's `_surflight_minlight_scale` is not given to it.

  `-nolights` and `-nolighting` do not reach them. They are not entities of the map and are not
  written back. This library reads no file: its caller reads the three and gives their text, and
  `Light::radlights` names the third. Source: `light/light.cc`, `light_main`,
  `light_postinitialize`; `light/entities.cc`, `ParseLightsFile`, `ParseEntityLights`,
  `MakeSurfaceLights`.

## LIGHT-17 Minimum light

**Source:** ericw-tools `light/ltface.cc`, `LightFace_Min`, `LightFace_LocalMin`,
`LightFace_AutoMin`, `Light_ClampMin`, `CalcLightgridAtPoint`, `LightPoint_Entity`,
`LightPoint_Sky`, `LightPoint_ScaleAndClamp`; `light/lightgrid.cc`,
`FixPointAndCalcLightgrid`.

### Behaviour

- **LIGHT-17.1** A face's minimum light is its model's `_minlight`, else its flag `minlight`,
  else the world's, with the colour of the same; when that is not over the world's, the
  world's with the world's colour. Every sample of the face, hidden or not, has each channel
  of its style 0 lightmap raised to the colour's times the minimum over 255. A face with the
  flag `no_minlight` takes none.
- **LIGHT-17.2** With `_addmin` on the world the minimum light is added to each sample
  instead, as is a local minimum light's.
- **LIGHT-17.3** A light with `delay` 4 is a local minimum light. A sample it can see, whose light's
  mean channel is under its brightness, has each channel raised to its colour times its brightness
  over 255, in the lightmap of its style.
- **LIGHT-17.4** A brush model's face with any hidden sample has its hidden samples raised to the
  light at the model's middle. That is the middle of its box or the origin of the entity
  `_autominlight_target` names. With `_autominlight` 1 every sample is, and with 0 none. All its
  samples then count as seen (LIGHT-18.3).
- **LIGHT-17.6** With `_minlight_mottle` (or `_minlightMottle`) on a brush model, else on the world,
  a face's minimum light that is not added (LIGHT-17.2) has a mottle added at each sample before the
  sample is raised to it (`if (lightsurf->minlightMottle) { value += Mottle(surf_sample.point); }`).
  The mottle is a noise from 0 to under 48 that tiles in the world:
  - The sample's point over 16 (`world_to_tex = 1 / 16.0f`) names a cell and a place in it.
  - A cell's value is from a table of 0 to 255 shuffled, `MottlePermutation256`, looked up three
    times. It is looked up by the cell's x, then that value plus its y, then that value plus its z,
    each taken modulo 256 and never negative (`mod_round_to_neg_inf`).
  - The values of the eight cells about the point are mixed along x, then y, then z, by `a * (1 -
    f) + b * f`.
  - The result over 255 times 48 is the mottle.

  Source: `light/ltface.cc`, `Mottle`, `LightFace_Min`, `Lightsurf_Init`.
- **LIGHT-17.5** **Withdrawn** 2026-12-05: it took a light counted by `1 + (c - 1) *
  anglescale` and a bounce whole, with no surface lights and no sight of the point's leaf;
  replaced by LIGHT-17.7.
- **LIGHT-17.7** The light at a point is LIGHT-21.2's, for each of up to four styles, each side of
  the cube kept apart and the light taken whole beside it. It is made in this order:
  - the lights that add light;
  - the surface lights;
  - the lights that take it away;
  - the bounces.

  A model's hidden samples (LIGHT-17.4) take the light taken whole of style 0 and each other style.
  A point in the world's solid is moved as LIGHT-10.7 moves a light; when it cannot be, the samples
  are left.

## LIGHT-18 Writing lightmaps in the extended dialect

**Source:** ericw-tools `light/write.cc`, `LightFace_ScaleAndClamp`, `Lightsurf_HasColor`,
`CalculateLightmapStyles`, `FloodFillTransparent`, `IntegerDownsampleImage`,
`LightmapNormalsToGLMVector`, `WriteSingleLightmap`, `SaveLightmapSurface`,
`SaveLightmapSurfaces`, `WriteLitFile`, `WriteLuxFile`, `GetFileSpace`; `light/light.cc`, `SetLitNeeded`, `LightWorld`, `light_main`;
`common/litfile.cc`, `HDR_PackE5BRG9`.

### Behaviour

- **LIGHT-18.1** Each sample's colour goes through these in order:
  - It has nothing under 0.
  - It is held to twice the face's `_maxlight`, its model's or its flag's, else the world's, the
    whole colour scaled down.
  - With `_lightcolorscale` under 1 it is faded toward the grey of its brightest channel.
  - It is scaled by `_range`.
  - With `_gamma` `g` other than 1 each channel is `(c / 255) ^ (1 / g) * 255`.
- **LIGHT-18.2** **Withdrawn** 2026-12-04: it held every face to four styles whatever
  `-facestyles` says, and dropped dim lightmaps when HDR is written; replaced by LIGHT-18.13.
- **LIGHT-18.3** A hidden sample takes the mean of the seen samples among the eight about
  it, row by row, a sample filled counting as seen at once, until none is hidden or all are.
- **LIGHT-18.4** In the full mode a luxel is the mean of those of its four samples that were
  seen, or of all four when none was.
- **LIGHT-18.5** A luxel whose brightest channel is over 255 is scaled down to it. Each
  channel is cut to a byte; the grey byte is the brightest channel (LIGHT-6.4).
- **LIGHT-18.6** **Withdrawn** 2026-12-04: a coloured map writes its `.lit` only when no
  output is asked for; replaced by LIGHT-18.12.
- **LIGHT-18.7** The BSP's BSPX lumps (BSP-24) are written back after its own lumps, in
  their order, but those that held an earlier lighting: `LMSTYLE16`, `LMSTYLE`, `LMOFFSET`
  and `DECOUPLED_LM` (`bspdata->bspx.entries.erase("LMSTYLE16"); ... erase("LMSTYLE"); ...
  erase("LMOFFSET"); ... erase("DECOUPLED_LM");` in `SaveLightmapSurfaces`), `RGBLIGHTING`,
  `LIGHTINGDIR` and `LIGHTING_E5BGR9` (`bspdata->bspx.entries.erase("RGBLIGHTING"); ...
  erase("LIGHTINGDIR"); ... erase("LIGHTING_E5BGR9");` in `light/write.cc`), and
  `FACENORMALS` (`// invalidate normals` `bspdata.bspx.entries.erase("FACENORMALS");`).
  Source: `light/light.cc`, `light/write.cc`.

- **LIGHT-18.8** A face's lightmap is written in one of four ways (`SaveLightmapSurfaces`). First
  `-lightmap_scale` takes the BSP's `LMSHIFT` lump out, or else `-lmshift` writes one with its
  shift's low byte for every face. There are BSPX entries for the faces (`faces_sup`) when the BSP
  has an `LMSHIFT`, `-lit2` is written or `-facestyles` is past 4. An entry's scale is 1 shifted by
  the low five bits of its face's `LMSHIFT` byte, read as a signed `char`, as x86 shifts an `int`
  (`nth_bit(reinterpret_cast<const char *>(...)[i])`). With no `LMSHIFT` it is the world's scale
  (LIGHT-12.9). A face is lit at the smaller of its entry's scale and the world's
  (`CreateLightmapSurface`). With no entries a face is written in the BSP's own face. A face with an
  entry is written one of three ways:
  - With an entry at the world's scale it is written once, the BSP's face sharing the entry's place.
  - With `-novanilla` and another scale it is written only in the entry, the BSP's face left with no
    place.
  - Otherwise it is written in the entry at its own scale and again at 16 texels a luxel for the
    BSP's face, in a place of its own.

  Each face's lightmaps take the next place from a four-byte boundary, in face order, and the run
  stops (`exceeded max lightmap space`) when a place is past `int`'s range (`GetFileSpace`). Each
  luxel written at a size reads the face's luxel at `(int)((s / (float)output) * actual)` on each
  axis, worked in `float`, so even at the face's own size a luxel can read the one before it: `(15 /
  29.0f) * 29` is under 15 (`WriteSingleLightmap`). Source: `light/light.cc`, `LightWorld`;
  `light/ltface.cc`, `CreateLightmapSurface`; `light/write.cc`, `GetFileSpace`,
  `WriteSingleLightmap`, `SaveLightmapSurface`, `SaveLightmapSurfaces`.
- **LIGHT-18.9** With BSPX entries, a style lump is written when any entry's styles differ from its
  face's first four or the most styles any entry has is past 4. It has as many styles a face as that
  most:
  - It is `LMSTYLE16`, two bytes each, if any entry has a style of 255 or more.
  - Otherwise it is `LMSTYLE`, a byte each, no style 255.

  `LMOFFSET` is written when any entry's place differs from its face's, four bytes a face. When the
  most styles any entry has is `-facestyles` or more, the light warns `WARNING: styles per face {}
  exceeds compiler-set max styles {}; use `-facestyles` if you need more.` and writes `-facestyles`
  a face. Source: `light/light.cc`, `LightWorld`.
- **LIGHT-18.10** Where ericw-tools at this commit writes what no engine can read, we write
  what its code sets out to, a deliberate divergence. An entry of a face with no lightmap
  has no style and no place, where ericw-tools leaves it zeroed (`faces_sup.resize`), which
  gives such a face style 0 at place 0 and counts 16 styles for it. A BSP face that shares
  its entry's place takes the entry's new place, where ericw-tools reads the entry's place
  before writing it (`f->lightofs = faces_sup[i].lightofs;` ahead of `SaveLightmapSurface`),
  so every such face is at place 0. A face written at both scales is written at 16 texels a
  luxel in the place kept for it (`vanilla_lightofs`), where ericw-tools writes it in the
  entry's place and then writes the entry over it. Source: `light/light.cc`, `LightWorld`;
  `light/write.cc`, `SaveLightmapSurfaces`.
- **LIGHT-18.11** `-hdr` and `-bspxhdr` write each luxel as E5BGR9 before it is held to 255, its
  colour over 128 (`HDR_ONE`):
  - Each channel is held to 0 and to `511 / 512 * 2^16`, a NaN made 0.
  - The exponent is `max(-16, floor(log2(most))) + 16`, one more when the brightest channel rounds
    to 512, held to 0 to 31.
  - Each channel is `floor(c / 2^(e - 24) + 0.5)` held to 0 to 511.
  - It is packed as the exponent in the top five bits, then blue, green and red in nine bits each,
    little-endian.

  Source: `common/litfile.cc`, `HDR_PackE5BRG9`; `light/write.cc`, `WriteSingleLightmap`.
- **LIGHT-18.12** What the light writes is what is asked:
  - `-lit` writes a `.lit` of version 1 and the colours.
  - `-hdr` writes a `.lit` of version `0x10001` and the E5BGR9 samples, a `-lit` written after it
    over it.
  - `-bspxlit` writes an `RGBLIGHTING` lump of the colours.
  - `-bspxhdr` writes a `LIGHTING_E5BGR9` lump.
  - `-novanilla` with `RGBLIGHTING` writes an empty lighting lump.

  When nothing is asked and any sample of any lightmap, kept or not, has two channels more than
  0.001 apart once scaled, the light writes a `.lit`, or with `-novanilla` `RGBLIGHTING`
  (`SetLitNeeded`). `-lit2` leaves the BSP as it was, and when it is the one output asked for
  (`write_litfile == lightfile_t::lit2`) writes its `.lit` alone; with another, that other is
  written and the second `.lit` is not. The second `.lit` is, in order:
  - `QLIT` and version 2;
  - the counts of faces and of samples;
  - each face's entry (its place, four styles of two bytes, its size in luxels of two bytes each,
    and the least shift of 1, at most 31, that reaches its scale);
  - three bytes of colour and three of direction a sample.

  Where ericw-tools writes the directions from an empty buffer when `-lux` is not given, and counts
  the samples of the BSP's old lighting, we write zeros and count the new lighting's samples, a
  deliberate divergence. Source: `light/write.cc`, `WriteLitFile`, `SaveLightmapSurfaces`;
  `light/light.cc`, `SetLitNeeded`, `light_main`.
- **LIGHT-18.13** A face keeps the lightmaps of the styles a light reached up to 255, with or
  without BSPX entries (`lightmap.style > maxstyle || (facesup && lightmap.style >
  INVALID_LIGHTSTYLE_OLD)`). Of these:
  - Unless HDR is written, it keeps only those with a sample whose mean channel is 1 or more.
  - The brightest on average is first, the later of two as bright first.
  - It keeps at most `-facestyles`, held to 16 for a face written in its entry and 4 otherwise.

  A face with none is unlit (LIGHT-5.1). Two warnings are each given once:
  - a style past 255, `WARNING: a face has exceeded max light style id ({}). Use -verbose to find
    which faces.`;
  - a face with more styles than it keeps, `WARNING: a face has exceeded max light styles ({}). Use
    -verbose to find which faces.`.

  With BSPX entries each is an `INFO:` saying the BSPX lumps hold them, the first naming 65535 for a
  face written in its entry. Source: `light/write.cc`, `CalculateLightmapStyles`.
- **LIGHT-18.14** `-lux` writes a `.lux` file, `QLIT` and version 1 then three bytes a sample,
  `-bspxlux` (and `-bspxonly`) the same bytes as a `LIGHTINGDIR` lump, and `-lit2` with `-lux` them
  as its directions; `-lit2` writes no `.lux`. Each sample's direction is a sum over the rays of
  point lights and suns that reach it. Each adds the unit vector to the light times the light's
  value. A point light's value is with its angle and before dirt (`GetLightValueWithAngle`), and a
  sun's after its angle and dirt. No other light gives a direction. Each luxel's is the mean of its
  seen samples', or of all when none was seen, neither filled nor blurred
  (`IntegerDownsampleImage`), read at the same place as its colour (LIGHT-18.8). It is written along
  the face's axes:
  - the texture's s axis made a unit;
  - its t axis made a unit and turned round;
  - the plane's normal.

  The three are made a unit, or `(0, 0, 1)` when all three are exactly 0. Each component `c` is the
  byte `int((c + 1) * 128)`, 255 when that is over 255, else its low byte. Source:
  `light/ltface.cc`, `CreateLightmapSurface`, `LightFace_Entity`, `LightFace_Sky`; `light/write.cc`,
  `LightmapNormalsToGLMVector`, `WriteSingleLightmap`, `WriteLuxFile`, `SaveLightmapSurfaces`.
- **LIGHT-18.15** `-litonly` (which asks for a `.lit`) lights the map and writes the `.lit`, and
  with `-lux` the `.lux`, to fit the BSP's own lighting, and leaves the BSP as it was. A BSP with no
  lighting stops it: `no light data, but litonly was specified`. The files are the size of the BSP's
  lighting. Each face whose `lightofs` is not -1 has, for each of its styles up to the first 255,
  the lightmap of that style at its size. They are written from its place on, style after style, and
  nothing is written where the face has no lightmap of the style. Every lightmap a face has may be
  written: none is dropped or warned of, as `CalculateLightmapStyles` is not run. Source:
  `light/write.cc`, `SaveLitOnlyLightmapSurface`, `SaveLightmapSurfaces`; `light/light.cc`,
  `CreateLightmapSurfaces`, `light_main`.
- **LIGHT-18.16** `-onlyents` sets the lights up (`SetupLights`), a switchable light given its style
  and the lights' warnings given. It writes the BSP with its entities rewritten and its faces,
  lighting and BSPX lumps as they were. No `.lit` or `.lux` is written. A `.lit` already beside the
  BSP is kept, where without the option `light` deletes it first. `-lit2` does not stop it writing
  the BSP. Source: `light/light.cc`, `light_main`.
- **LIGHT-18.17** `-wrnormals` (and `-q2rtx` unless it is given) writes the `FACENORMALS` lump after
  the lighting. It holds each corner's normal, tangent and bitangent (LIGHT-13.4, LIGHT-13.7), each
  snapped (`qv::Snap`: the first component within 0.000001 of 1 or -1 makes the vector exactly that
  axis). In order it is:
  - the count of distinct vectors as four bytes;
  - each of them as three floats, in order component by component with 0 and -0 the same, the first
    of equal vectors kept;
  - for each corner of each face in order, the places of its three among them, four bytes each.

  A face with fewer than three corners gives each corner nothing, `(0, 0, 0)`. Any `FACENORMALS` the
  BSP had is taken out first. Source: `light/light.cc`, `WriteNormals`, `light_main`;
  `include/common/qvec.hh`, `Snap`.
- **LIGHT-18.18** `-world_units_per_luxel` lights every face over the world rather than its texture.
  Its luxels are a number of world units square, the surface flag's `_world_units_per_luxel`, else
  the setting's. They lie along the normal's tangent and bitangent
  (`MakeTangentAndBitangentUnnormalized` of the normal snapped to its first axis of largest
  magnitude, each over the units). They run from the floor of the least of each to the ceiling of
  the most, of any size. Each lit face keeps at most four styles, as without BSPX entries, and its
  lightmaps take a place of their own at that size. Unless `-novanilla` the BSP's face first takes a
  place for its lightmaps at 16 texels a luxel (taken even for a face with no style, of no size),
  and points at it. There:
  - Each luxel is the colour of the lightmap over the world read at the same point of the world,
    scaled by the samples a luxel takes, cut toward 0 and mixed bilinearly with the next sample each
    way. Those past an edge are the edge's.
  - It is read from the samples as they are, neither filled nor blurred.
  - It is held to 255 by its brightest channel, its HDR written before and its `.lit` colours after.
  - Its grey bytes and its directions are 0 (`FIXME: implement`).

  With `-novanilla` the BSP's face has no place. `DECOUPLED_LM` is written, 40 bytes a face,
  little-endian: the width and height in two bytes each, the place in four, then the world to the
  lightmap's s and t as two rows of four floats. A face with no lightmap has 0, 0, place -1 and a
  matrix of 0. The layout takes over from BSPX entries, whose faces are then left unwritten
  (LIGHT-18.10). Where ericw-tools with BSPX entries leaves such a face's place 0, and the BSP
  face's styles and place as the BSP had them, we write -1 and no style, a deliberate divergence as
  in LIGHT-18.10. We work out where each luxel at 16 texels falls in the lightmap over the world
  point by point, where ericw-tools multiplies the two matrices, so the two can differ in the last
  bits of a float. Source: `light/light.cc`, `LightWorld`, `CreateLightmapSurfaces`;
  `common/bsputils.cc`, `faceextents_t`; `include/common/qvec.hh`,
  `MakeTangentAndBitangentUnnormalized`; `light/write.cc`, `WriteSingleLightmap_FromDecoupled`,
  `SaveLightmapSurface`, `SaveLightmapSurfaces`; `include/common/bspxfile.hh`,
  `bspx_decoupled_lm_perface`.

## LIGHT-19 Dirt

**Source:** ericw-tools `light/ltface.cc`, `SetupDirt`, `LightFace_CalculateDirt`,
`Dirt_GetScaleFactor`; `include/common/qvec.hh`, `MakeTangentAndBitangentUnnormalized`.

### Behaviour

- **LIGHT-19.1** Dirt is worked out when the world's `_dirt` or `_minlight_dirt` is on, a
  sun's or the dome's dirt is over 0, or any light's `_dirt` is over 0.
- **LIGHT-19.2** Each sample casts 48 rays over a dome about its normal: 16 directions round
  it, at each of three angles from it, the middles of three equal parts of `_dirtangle`. Each
  goes `_dirtdepth` units and counts how far it got before meeting anything but sky.
- **LIGHT-19.3** A sample's occlusion is one less the mean of those distances over the depth. A
  contribution is scaled by `1 - min(1, min(1, occlusion ^ gain) * scale)`, the world's `_dirtgain`
  and `_dirtscale` or a light's own. A light's is scaled only when dirt applies to it (LIGHT-9.5).
  Between its `_dirt_off_radius` and `_dirt_on_radius`, when both are given, it is scaled by how far
  along from the first to the second the sample is, and nothing nearer. A face with the flag
  `no_dirt`, a model with `_dirt` -1, and a liquid face take none. Sunlight takes it by LIGHT-14.6,
  the minimum light with `_minlight_dirt`, and bounced light always.
- **LIGHT-19.4** With the world's `_dirtmode` 1 each of the 48 rays of each sample goes a way
  drawn at random within `_dirtangle` of the normal, not the dome's (`GetDirtVector`: `float
  angle = Random() * DEG2RAD(360.0f); float elevation = Random() * DEG2RAD(cfg.dirtangle.value());
  return {cos(angle) * sin(elevation), sin(angle) * sin(elevation), cos(elevation)};`): the
  turn about the normal is drawn first, then the tilt from it, each product worked in
  `double` and kept as a float, for each ray in turn and within a ray for each sample that is
  not hidden. `Random` is LIGHT-14.5's. ericw-tools draws from the one `rand` of the process
  on every thread at once, so its draws differ from run to run; here the sequence starts
  again for each face, which makes a compile the same each time, a divergence.

## LIGHT-20 Bounce

**Source:** ericw-tools `light/bounce.cc`, `Face_ShouldBounce`, `MakeBounceLightsThread`,
`MakeBounceLight`, `MakeBounceLights`; `light/ltface.cc`, `LightFace_SurfaceLight`,
`GetSurfaceLighting`, `SurfaceLight_ColorAtDist`, `SurfaceLight_SphereCull`,
`LightPoint_SurfaceLight`; `light/light.cc`, `CacheTextures`; `common/imglib.cc`,
`calculate_average`; `include/common/polylib.hh`, `winding_base_t::area`, `center`, `plane`,
`remove_colinear`.

### Behaviour

- **LIGHT-20.1** `_bounce` is how many times light bounces. A face bounces light when it is
  a solid shadow caster (LIGHT-11.2), has a lightmap, an area of at least 1, and not the flag
  `no_bounce`.
- **LIGHT-20.2** On each bounce such a face gives back the light its samples took since the last,
  summed and divided by its samples, times its texture's colour (LIGHT-20.6). It is a light a unit
  above the middle of its corners, not counting those on a straight edge, shining along its normal.
  Its colour is that light's, scaled so its brightest channel is at most 1; its brightness is that
  brightest channel times the face's area. A bounce on which no face gives any ends the bounces.
- **LIGHT-20.3** Only the light of style 0 bounces, unless `_bouncestyled` is on, when each
  style's bounces into its own lightmap.
- **LIGHT-20.4** A bounce light gives a sample the product of these:
  - its colour;
  - its brightness over the square of `_dist` times the distance, which is taken as at least 128;
  - half of `_bouncescale`;
  - the cosine at the light between its normal and the way to the sample;
  - the cosine at the sample between its normal and the way back.

  It gives nothing when either cosine is under -0.01. A sample of a face lit from both sides takes
  the cosine at it as 1.
- **LIGHT-20.5** A bounce light is passed over for a face when either of these holds:
  - What it sees misses the face's box (LIGHT-10.13).
  - Its whole light at the far side of the sphere around the face is at most 0.01 on every channel.

  It is passed over for a sample when what it gives that sample is at most 0.01 on every channel.
  The rest reach the sample when nothing stops the ray from the light to it. Bounced light takes
  dirt (LIGHT-19.3) and counts toward the next bounce.
- **LIGHT-20.6** A texture's colour is grey, 127 over 255, turned toward its own mean colour by
  `_bouncecolorscale`. The mean is over its texels that are not see-through of their palette
  colours, each channel cut to a whole number. It is black for a texture with no texels. With no
  palette given a texture's own colour is not known and it bounces grey. A face with no texture name
  bounces a half.
- **LIGHT-20.7** ericw-tools asks, for every sample and every bouncing face that gives it more than
  the gate, whether anything stops the ray from the face to the sample (`LightFace_SurfaceLight`).
  With more than one sample a luxel each way, we do it another way for speed. What a bounce gives is
  still worked out for each sample (LIGHT-20.4). The ray is first asked once for each luxel that has
  a sample given light, to where its samples that are not hidden are taken together, the mean of
  their points:
  - A luxel whose answer is that of each of the eight luxels around it lies well inside the bounce's
    light or its shadow. The answer is each of its samples'.
  - A luxel with a neighbour answered otherwise lies on the shadow's edge. It asks at each sample,
    as ericw-tools does.

  A face at least four luxels each way asks first by blocks of two luxels a side, one ray to the
  first luxel of a block that is given light. A block answered as each of the eight blocks around it
  gives that answer to its luxels. The luxels of the rest ask their own. The surface lights' own
  light (LIGHT-16.4) is still asked at every sample. With one sample a luxel every sample asks.
  `cargo xtask light-diff` holds the result to ericw-tools' `-extra` on every corpus map.
- **LIGHT-20.8** A bounce or surface light is also passed over for a face, ours alone, when no
  sample of the face could be given more than the gate (LIGHT-20.5). That is when the most
  LIGHT-20.4 gives is at most 0.01 on every channel, by a hundredth to spare. The most is worked out
  with these:
  - the distance at the nearest the box round the face's samples is to the light;
  - the cosine at the light no more than the box's height over the light's plane leaves at that
    distance;
  - the cosine at the samples, when they share a normal, no more than the light's height over their
    plane leaves.

  No sample's light differs for it.
- **LIGHT-20.9** `-emissivequality` places the points a radiosity surface light (LIGHT-16.4) and a
  bounce give their light from. At `LOW` it is the one a unit above the middle. At `MEDIUM` a
  surface light adds each corner of its face, those on a straight edge left out, a unit out along
  the normal and a unit toward the middle, and a bounce each corner a unit out. At `HIGH` each is
  the middle of a piece of the face, a unit out. The face is cut by the plane along x, then y, then
  z at the first multiple of the subdivision past its box's least corner plus 1, where that is under
  the multiple below its box's most corner less 1. The part in front comes before the part behind,
  each part cut again. A corner within 0.1 of a cut goes to both parts. A corner made on the cut
  takes its distance exactly on that axis. The subdivision is `_surflightsubdivision` for a surface
  light, `_bouncelightsubdivision` for a bounce. A surface light's point other than its middle that
  is in the world's solid is moved half a unit along an axis, back before forward, x first, to the
  first place out of it, or dropped. A surface light with no point gives none. The brightness of
  each point is the whole over the points placed, before any is dropped, for a surface light, and
  over its points for a bounce. Each point's light reaches a sample, or the light grid's point
  (LIGHT-21.2), as LIGHT-20.4 to LIGHT-20.8 say with the ray from that point. The whole is still
  culled from the middle (LIGHT-20.5). What it sees with `rays` is the box of what the middle and
  each point sees. At `HIGH` the gate a point's light must pass is 0, not 0.01, and no emitter is
  culled by its sphere. Source: `light/surflight.cc`, `MakeSurfaceLight`; `light/bounce.cc`,
  `MakeBounceLight`, `MakeBounceLightsThread`; `light/entities.cc`, `FixLightOnFace`;
  `include/common/polylib.hh`, `dice`, `clip`, `calc_sides`; `light/ltface.cc`,
  `LightFace_SurfaceLight`, `LightPoint_SurfaceLight`, `SurfaceLight_SphereCull`.

## LIGHT-21 The light grid

**Source:** ericw-tools `light/lightgrid.cc`, `LightGridBounds`, `MakeOctreeLump`,
`LightGrid`, `FixPointAndCalcLightgrid`; `light/ltface.cc`, `CalcLightgridAtPoint`,
`LightPoint_Entity`, `LightPoint_Sky`, `LightPoint_SurfaceLight`, `LightPoint_ScaleAndClamp`;
`common/lightgrid.cc`, `get_octant`; `include/common/bspxfile.hh`, `lightgrid_header_t`,
`bspx_lightgrid_samples_t`, `lightgrids_sampleset_t`; `common/prtfile.cc`,
`WriteDebugPortals`.

### Behaviour

- **LIGHT-21.1** With `-lightgrid` light is taken at a grid of points over the world, after the
  lightmaps are written. The grid's box is that of the entities whose `_lightgrid_hint` is not 0
  (`atoi`), their origins, when it has some size on every axis; else that of the corners of the
  world model's faces. Its points start at the box's least corner, `-lightgrid_dist` apart (32 on
  each axis by default). There are as many on each axis as the box's size over the spacing rounded
  up, converted to `int` as x86 converts (`INT_MIN` for NaN or past `int`'s range, so no points). A
  point's place counts x fastest, then y, then z.
- **LIGHT-21.2** The light at a point: a point in the world's solid is moved out as a light is
  (LIGHT-10.7), and one that cannot be is in solid and has no light. Otherwise each light on the
  default channel that is not a local minimum light or `_nostaticlight` gives its light with nothing
  in the way and over the gate, those that add light first. It gives it to two places:
  - the side of a cube, `+x`, `-x`, `+y`, `-y`, `+z` or `-z`, its direction lies most along, counted
    by `1 * (1 - anglescale) + c * anglescale`, `c` that part of the direction;
  - the light taken whole, uncounted.

  Suns do likewise. Between the two passes each surface light's faces give their light as to a
  sample (LIGHT-16.4), but only from a face in a leaf the point's leaf can see, when the BSP has
  visibility. After the second each bounce's faces do so too. Each side and the whole is scaled as a
  sample is (LIGHT-18.1), with up to four styles each.
- **LIGHT-21.3** `-lightgrid_format` `octree` writes the BSPX lump `LIGHTGRID_OCTREE`, `lightgrids`
  writes `LIGHTGRIDS`, and a format of another number writes none. The lump is little-endian, in
  this order:
  - the spacing as three floats, the size as three ints and the first point as three floats;
  - the most styles of any point in a byte;
  - the root as four bytes;
  - the count of nodes, then each node's division, three ints, and its eight children, four bytes
    each;
  - the count of leaves, then each leaf's first point and size, three ints each, and its samples, x
    fastest, then y, then z.

  The octree is built from the whole grid:
  - A block every point of which is in solid is `FLAG_OCCLUDED` (`1 << 30`).
  - One fewer than four points across on any axis, at depth 5, or with fewer than eight points in
    solid is a leaf, `FLAG_LEAF` (`1 << 31`) with its number.
  - Any other is a node divided at its first point plus half its size. Its child `i` is past the
    division on x when bit 4 is set, on y for 2 and on z for 1.

  Each child is made before the node, so the root is the last. A `LIGHTGRID_OCTREE` sample is 255 in
  solid, else its count of styles, then each style's low byte and its light taken whole. A
  `LIGHTGRIDS` sample adds after the style a byte with a bit for each side that is not black, `+x`
  the lowest. It then holds only those sides' light. `LIGHTGRIDS` puts each leaf's most styles after
  its size, and the lump's size, four bytes, before it all. A channel is rounded half away from 0,
  converted to `int` as x86 converts, and held to 0 to 255.
- **LIGHT-21.4** With `-debug_lightgrid_octree` too the octree's leaves are written as portals
  beside the BSP, `<map>.octree.prt`: `PRT1`, `0` and the count of faces. Then for each leaf come
  the six faces of the box from its first point to its last in the world, `+x`, `-x`, `+y`, `-y`,
  `+z` then `-z`. Each is its count of corners, `0 0 ` and each corner as `(x y z) `. A face that
  the other planes cut away, as a box of no thickness's are, is written with no corners; ericw-tools
  reads an empty `std::optional` there, undefined behaviour, so this is a deliberate divergence.

## LIGHT-22 Debug output

**Source:** ericw-tools `light/light.cc`, `light_main`, `FindDebugFace`, `Face_NearestCentroid`,
`FindDebugVert`, `Vertex_NearestPoint`, `ExportObj`, `ExportObjFace`, `SetupLights`;
`light/ltface.cc`, `LightFace`, `LightFace_DirtDebug`, `LightFace_PhongDebug`,
`LightFace_OccludedDebug`, `LightFace_DebugNeighbours`, `LightFace_DebugMottle`,
`CalcPoints_Debug`, `PrintFaceInfo`; `light/surflight.cc`, `MakeSurfaceLights`;
`light/entities.cc`, `WriteEntitiesToString`; `include/common/qvec.hh`, `mangle_from_vec`;
`light/phong.cc`, `GetSurfaceVertexNormal`.

### Behaviour

- **LIGHT-22.1** One debug mode at most (LIGHT-9.12) takes the place of the light on every face. In
  any of them no light, sun, local minimum light, surface light or bounce is cast, and the minimum
  light is not added. The debug modes write these:
  - `-dirtdebug` writes each sample's ambient dirt times 255 to every channel.
  - `-phongdebug` writes its normal, each channel made positive, times 255, with no dirt worked out.
  - `-debugoccluded` writes red for a sample in solid and green for the rest.
  - `-debugneighbours` writes red for a sample on `-debugface`'s face, green for every sample of a
    face one of whose samples is on it, and black for the others.

  The last two then count every sample as not in solid, so none is filled from beside it
  (LIGHT-18.3). `-debugmottle` writes, after the samples' light, 20 (`LightFace_DebugMottle`'s
  `minlight`, "for preview purposes") plus the mottle (LIGHT-17.6) to every channel. `-bouncedebug`
  and `-bouncelightsdebug` light nothing and, with no light, bounce nothing. Each is then written as
  any sample is (LIGHT-18.1), so at the default `-range` of 0.5 full red is 127.
- **LIGHT-22.2** `-debugface x y z` takes the face, of every face in the BSP, the centroid of whose
  corners is nearest the point, the first of equals. It notes `FindDebugFace: dumping face <n>
  (texture '<name>' model <m>)`, `-1` for a face of no model. With no face whose distance is a
  number `light` stops with `FindDebugFace: f == NULL`. `-debugvert x y z` notes `FindDebugVert:
  dumping vert <n> at <x y z>` for the first vertex nearest the point; with no vertex ericw-tools
  reads past the vertex array, undefined behaviour, and this port notes nothing, a deliberate
  divergence. `-debugneighbours` needs `-debugface` (LIGHT-9.12).
- **LIGHT-22.3** For `-debugface`'s face, after the lightmaps are written, each of its samples, row
  by row, is written as an entity:
  - `classname` is `light` and `origin` its point.
  - `mangle` is the yaw, pitch and roll along its normal (`atan2(y, x)` and `-(acos(z) - pi/2)` in
    degrees, 0).
  - `face` is the face it was put on or `-1`.
  - `occluded` is `true` or `false`.
  - `s` and `t` are its place.

  `wrote face <n>'s sample points (<w>x<h>) to calcpoints.map` is noted. ericw-tools writes
  `calcpoints.map` in the working directory; this port writes it beside the BSP, a deliberate
  divergence, since a library has no working directory of its own. Then the face is noted: `face
  <n>, texture <name>, <e> edges; vectors:`, its two texture axes as `[ a b c d ]`, and a line for
  each corner, `    verts ` before the first and eleven spaces before the rest, then its vertex
  `%3d`, ` (x, y, z) :: normal (x, y, z) :: edge <e>`, each number `%3.3g`, the normal phong's.
- **LIGHT-22.4** With `-surflight_dump` each light put over a surface light's face (LIGHT-16.3), for
  the Quake games, is written to `<map>-surflights.map` beside the BSP as an entity. It has its
  template's keys in their order but `_surface`, and `origin` set to its point. It is written as
  `{`, a `"key" "value"` line for each key, `}`. It is written while the lights are set up, before
  `-onlyents` returns, so with that too; with no surface light no file is written.
- **LIGHT-22.5** With `-exportobj` the world model's faces are written, after the lighting, to
  `<map>.obj` beside the BSP. Each face is these, in order:
  - each corner's point as `v x y z` and its phong normal as `vn x y z`, each number `%.9g`;
  - `f` and each corner, last first, as `i//i`, counted from 1 over the whole file.

  `-lit2` returns before it is written, so nothing is. With `-onlyents` the normals are never worked
  out and ericw-tools stops on `light/phong.cc:277: Q_assert(s_builtPhongCaches) failed.` at the
  first corner; this port returns that error when the world has a corner. `-phongdebug_obj` writes
  the same file once the normals are worked out and returns, lighting nothing and leaving the BSP as
  it was.
- **LIGHT-22.6** The numbers these write as `{fmt}`'s `{}` are the shortest digits that read back as
  the same `float`. They have an exponent of a sign and at least two digits below 1e-4 or from 1e16,
  and `nan` and `inf` by name. `{:3.3}` and `{:.9}` are C's `%3.3g` and `%.9g`. That is that many
  significant digits, fixed for an exponent from -4 to under the precision, trailing zeros taken
  off, right-aligned in the width.
