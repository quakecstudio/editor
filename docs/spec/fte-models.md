# FTEQW's animated models

How FTEQW reads a model that moves, and what it finds in one: its animations, their events and its bones.
The builtins that ask for these are in [`fte-builtins.md`](fte-builtins.md) (FTEBI-43 and FTEBI-44). Prefix: `FTEMDL`.

These are the formats that FreeCS and FreeHL use: Quake's, IQM and Half-Life's. The numbers that are missing here belong
to the other formats that FTEQW reads, which are issue P10-05 of the plan.

**Source:** `fte-team/fteqw` at `f937b9d88f71fc4429db5fe56c6a98d922711b2e`, under `engine/`: `common/com_mesh.c`,
`common/mathlib.c`, `gl/gl_model.c` and `gl/gl_hlmdl.c`. Each section names its functions. The port is
`crates/qs-mdl/src/animated.rs` and its folder, and for the drawing `crates/qs-render/src/animated.rs`.

**Proof:** `cargo run -p qs-differential --bin fte-server-differential` has FTE's own server and ours run the programs
`models.qc`, `skeletons.qc` and `hits.qc` on the models of [`vectors/fte-server/models/`](vectors/fte-server/models/).
`make.py` in that folder writes them. Every line that the programs print has to be the same.

A *pose* is where every bone or vertex is at one moment. An *animation* is a list of poses with a rate. FTE calls it a
frame group.

## FTEMDL-1 Bones

**Source:** `common/com_mesh.c`, `Alias_ConvertBoneData`, `Alias_BuildGPUWeights`, `GenMatrixPosQuat3Scale`;
`common/mathlib.c`, `R_ConcatTransforms`, `Matrix3x4_Invert`, `Matrix3x4_Invert_Simple`, `GenMatrixPosQuat4Scale`.

- **FTEMDL-1.1** A bone is a matrix of three rows and four columns. The first three columns say how it is turned, and
  the last says where it is.
- **FTEMDL-1.2** The bones of a pose are told from the bone that carries each, or all from the model. A bone's carrier
  is always before it in the list. A bone without one is told from the model in both.
- **FTEMDL-1.3** A vertex may be pulled by up to four bones, each with a weight. In the base pose the vertex is where
  the model has it.
- **FTEMDL-1.4** A turn of three numbers is a quaternion whose fourth part is not over 0, so that all four together are
  1 long. The fourth part is 0 when the three are longer than that.
- **FTEMDL-1.5** `Matrix3x4_Invert` divides the three parts of a column in order, and measures the column again for
  each. So the parts already divided count in the next measure, and only a column 1 long comes out as an exact inverse.

## FTEMDL-2 Blending

**Source:** `common/com_mesh.c`, `Alias_BuildSkelLerps`, `Alias_FindRawSkelData`, `Alias_BlendBoneData`,
`Alias_GetBoneInformation`.

- **FTEMDL-2.1** An animation is shown at a time. The time by the rate is the place among its poses, which is most often
  between two. Each number of a bone's matrix is then blended from the two. A place past the last pose starts again in
  an animation that loops, and stays at the last pose in one that does not.
- **FTEMDL-2.2** A place is put in an `int` with its fraction dropped, after it has been rounded down.
- **FTEMDL-2.3** An entity may show several animations at once, each with a weight. An animation that the model does not
  have is its first. An animation whose bones are told in another way than the first one's is left out, and the others
  are made stronger for it.
- **FTEMDL-2.4** The bones up to `basebone` show another animation than the rest. FTE gives the second group of bones
  the poses of the first group. Ours gives each its own, because a program asks for two.
- **FTEMDL-2.5** A model that has no animation to show has its vertices where the file has them. Bones that a program
  placed take the place of every animation.

## FTEMDL-3 Animations and events

**Source:** `common/com_mesh.c`, `Mod_GetNumBones`, `Mod_GetBoneRelations`, `Mod_GetBoneParent`, `Mod_GetBoneName`,
`Mod_TagNumForName`, `Mod_FrameNumForName`, `Mod_FrameNumForAction`, `Mod_GetModelEvent`,
`Mod_FrameNameForNum`, `Mod_FrameInfoForNum`, `Mod_GetFrameDuration`.

- **FTEMDL-3.1** Names of animations and bones are found by their exact letters. The first of several with one name
  is the one found. A name keeps its first 63 bytes.
- **FTEMDL-3.3** An action is a number that several animations may share. One of them is drawn by chance: an animation
  with twice the weight is drawn twice as often. Without one the answer is none.
- **FTEMDL-3.4** The events of an animation are in the order of their times.
- **FTEMDL-3.5** An animation lasts as many seconds as it has poses, divided by its rate.
- **FTEMDL-3.6** The events of an animation that loops happen again. FTE takes the poses times the rate for the seconds
  between, where the poses divided by the rate would be right. Ours does the same, since programs see it. In a Half-Life
  model it is the time that the animation lasts.
- **FTEMDL-3.7** An event may be asked for by its number. A number under 0 is the first event, but no event in a
  Half-Life model.

## FTEMDL-4 Telling the format

**Source:** `gl/gl_model.c`, `Mod_LoadModelWorker`; `common/common.c`, `COM_ParseType`.

- **FTEMDL-4.1** The first bytes of a file tell its format, whatever its name is:

  | First bytes | Format |
  | --- | --- |
  | `IDPO`, `RAPO`, `MD16` | Quake and its kin (FTEMDL-6) |
  | `INTERQUAKEMODEL` and a 0 | IQM (FTEMDL-11) |
  | `IDST` and the number 10, whose lowest byte is first | Half-Life (FTEMDL-14) |

  Of any other file the console says "Unrecognised model format" and its first four bytes. Ours says so of the formats
  of P10-05 too.
- **FTEMDL-4.2** FTE does not look whether a file is as long as its header says, except where a format's section names a
  message for it. It then reads what follows the file in memory. Ours refuses such a file, and says that it is
  truncated.
- **FTEMDL-4.4** The words of a text are divided by blanks, and by every byte from 128 on. A comment starts with `//` or
  is between `/*` and `*/`. A word in quotes may have blanks.
- **FTEMDL-4.5** Every format gives a model as surfaces. A surface has triangles, vertices, places on its picture and
  skins.
- **FTEMDL-4.6** FTE has no limit to the poses of a model, and a small file can ask for more than the memory there is.
  Ours refuses an IQM whose poses have over 4,194,304 bones together. The animations of a model list as many poses at
  most, and those after them have none.

FTE reads glTF, Source and Call of Duty models with plugins, which are programs beside the engine. They are not here.

## FTEMDL-5 Files beside a model

**Source:** `common/com_mesh.c`, `ParseFrameInfo`, `Mod_ParseModelEvents`, `Mod_InsertEvent`,
`Mesh_HandleFramegroupsFile`.

- **FTEMDL-5.1** The file `MODEL.framegroups`, where `MODEL` is the model's name with its extension, says what the
  animations of the model are. They take the place of its own. Each line has these words, and those in brackets may be
  missing: `first count rate loop [name [action [weight]]]`.
  - `first` is a pose, or a list of poses with commas between them. A list has at most 256.
  - `loop` is a number other than 0, `true`, `yes` or `on` when the animation loops.
  - A line without poses or without a rate is no animation.
  - An animation without a name is `groupified_N_anim`, where N counts from 0.
- **FTEMDL-5.2** The file may be JSON instead. `framegroups` is then a list of animations with these members: `name`,
  `firstpose`, `numposes`, `poses`, `fps`, `loop`, `action`, `actionweight` and `events`. An event has `timestamp` or
  `pose`, then `code` and `value`. A missing `fps` is 20, and one that is not over 0 is 10. `modelflags` beside the list
  are the model's flags, also when the list is empty.
- **FTEMDL-5.3** A number that is too big for 32 bits keeps its low 32 bits.
- **FTEMDL-5.4** In a model of Quake's, a pose is counted through all animations of the file. An
  animation ends before a pose that the model does not have.
- **FTEMDL-5.5** The file `MODEL.events` has a line for each event: `animation pose code data`. The time of the event is
  the pose divided by the rate. For an animation that the model does not have, the console says "Mod_InsertEvent:
  invalid frame index".

## FTEMDL-6 Quake, Hexen II and kin

**Source:** `common/com_mesh.c`, `Mod_LoadQ1Model`, `Q1MDL_LoadPose`, `Q1MDL_LoadPoseQF16`, `Q1MDL_LoadFrameGroup`,
`Q1MDL_LoadSkins_SV`. The format is in [`mdl.md`](mdl.md).

- **FTEMDL-6.1** The version tells what a file is. Quake's have 6, those of Quake's test have 3, and Hexen II's have 50.
  A file that starts with `MD16` has 6 and a second set of bytes for each pose, which makes each place 256 times finer.
  Of other versions the console says "has wrong version number", and the number that it should be.
- **FTEMDL-6.2** A frame of the file is an animation of one pose, and a group of frames is one that loops. The rate of a
  group is 1 divided by its first interval. An interval that is not over 0 is a tenth of a second.
- **FTEMDL-6.3** A group has the name of its first pose. A test model has no names.
- **FTEMDL-6.4** A place on the picture is the file's number and a half, divided by the size of the picture. A number is
  made a float as C does it, to the nearest and to the even one of two as near.
- **FTEMDL-6.5** A header without frames, skins, triangles or a picture, or with fewer than three vertices, is refused
  with "has an invalid quantity".

FTE looks for Hexen II's seam with `>` where the count of places needs `>=`. A number just past the places would read
what follows them, so ours refuses it.

## FTEMDL-11 IQM

**Source:** `common/com_mesh.c`, `Mod_LoadInterQuakeModel`, `Mod_ParseIQMMeshModel`, `IQM_FindExtension`,
`IQM_ImportArray4Bone`, `IQM_ImportArrayF`, `Mod_CleanWeights`, `Mod_IQMString`.

- **FTEMDL-11.1** Versions 1 and 2 are read. A bone has a place, a turn and a size. The turn has three numbers in
  version 1 and four in version 2. The parts of a pose that move are 16-bit numbers, each with a scale and a least
  value.
- **FTEMDL-11.2** The model's own animations are used when no `.framegroups` file has any. A model that bones pull and
  that has no animation gets the animation `base`, which shows its base pose. So does an animation whose first pose is
  past the last. A rate that is not over 0 is 10.
- **FTEMDL-11.3** Weights that are not 1 together are made so, and one of 0 goes after the others. A vertex without
  weights is pulled by its first bone.
- **FTEMDL-11.4** FTE adds three parts to the format: `FTE_MESH` has what each surface is and when it is seen,
  `FTE_EVENT` has events, and `FTE_SKINS` has skins.
- **FTEMDL-11.5** The console gives the reason when a file is refused: another version, another length than the
  header's, no places of vertices, too many bones, or bones that do not match the poses.
- **FTEMDL-11.6** A model without normals has the normal (1, 1, 1) at every vertex in FTE, which is lit wrong. Ours
  finds the normals from the triangles that each vertex is a corner of.

Where a file goes against its own header, FTE reads outside its lists. Ours does this instead:

- A version 2 file whose count of moving parts is wrong has its base pose alone.
- A triangle that names a vertex outside its mesh is dropped, as FTE drops those with too big a number.
- A file that has only animations gets the carriers of its bones from the poses.

## FTEMDL-14 Half-Life

**Source:** `gl/gl_hlmdl.c`, `Mod_LoadHLModel`, `HLMDL_FrameForAction`, `HLMDL_GetModelEvent`, `HLMDL_GetBoneParent`,
`HLMDL_GetBoneName`, `HLMDL_GetAttachment`, `HLMDL_FrameInfoForNum`, `HL_CalculateBones`, `HL_CalcBoneAdj`,
`HL_SetupBones`, `HLMDL_GetBoneData_Internal`, `QuaternionGLAngle`, `QuaternionGLMatrix`, `HLMDL_PrepareVerticies`,
`HLMDL_DeDupe`; `common/mathlib.c`, `QuaternionSlerp`.

- **FTEMDL-14.1** A model with more bones or controllers than FTE has room for is refused with "too many
  bones" or "too many controllers".
- **FTEMDL-14.2** A sequence is an animation. Its last pose is its first again, so it lasts the time of one pose less
  than it has. A sequence that the model does not have is its first.
- **FTEMDL-14.3** A bone is a place and three angles. Between two poses the place is blended in a straight line, and the
  turn along the shorter arc.
- **FTEMDL-14.4** A sequence may have several ways of aiming. The entity's `subblend` values from -1 to 1 say how much
  of each is shown. Four or nine ways aim in two directions, and any other number in one. FTE gives the two weights of
  one direction the wrong way round, and ours does the same.
- **FTEMDL-14.5** A controller adds one of the entity's numbers to one part of a bone. The number is kept in the
  controller's range, but not when the controller turns all the way round.
- **FTEMDL-14.6** Attachments are counted after the bones. One without a name is `Unnamed Attachment`. They are not
  found by name.
- **FTEMDL-14.7** Textures may be in another file, `NAMEt.mdl`. The animations of a group may be too, and the group has
  the file's name. When that file is missing, the console says "Unable to load" and the name. FTE stops the whole
  program when the sequence is shown. In ours all numbers of its bones are 0.
- **FTEMDL-14.8** The weights of actions are whole numbers. So is what is left of the chance, with its fraction dropped.

## FTEMDL-15 Sprites

**Source:** `gl/gl_model.c`, `Mod_LoadSpriteModel`, `Mod_LoadSpriteFrame`. The format of Quake's own sprites is in
[`spr.md`](spr.md).

- **FTEMDL-15.1** FTE reads three versions of a sprite: 1, which is Quake's, 2, which is Half-Life's, and 32. Another
  version is refused.
- **FTEMDL-15.2** A Half-Life sprite has two more parts than Quake's. A number after the type is its render type. After
  the header come a 16-bit count of colours and a palette of three bytes to a colour. A count other than 256 is refused
  with "has wrong number of palette indexes (we only support 256)".
- **FTEMDL-15.3** The render type says how solid each colour of a Half-Life sprite is:

  | Render type | How solid |
  | --- | --- |
  | 2 | Each colour as much as its number, of 255 |
  | 3 | Colour 255 is clear and black, and the others are solid |
  | Any other | Every colour is solid |

- **FTEMDL-15.4** A dot of version 32 is four bytes: red, green, blue and how solid it is.
- **FTEMDL-15.5** A sprite whose type is not 0 to 4 turns to the view as type 2 does.

FTE gives a frame no picture when the file ends before its dots. Ours refuses the whole file, as it does one of
Quake's. On FTE's server without a window a sprite has no count of frames. Ours counts them there as well, as the same
engine does in a game that it draws.

## FTEMDL-16 Drawing

**Source:** `client/cl_ents.c`, `CL_UpdateNetFrameLerpState`, `CL_LerpNetFrameState`; `gl/gl_alias.c`,
`R_GAlias_GenerateBatches`, `GL_ChooseSkin`; `gl/gl_hlmdl.c`, `Mod_LoadHLModel`, `R_HalfLife_GenerateBatches`,
`R_HL_BuildFrame`; `gl/gl_backend.c`, `tcgen_environment`; `gl/model_hl.h`, the texts that start with `HLSHADER_`.

- **FTEMDL-16.1** An entity that gets another animation changes to it over a time. Both are shown while it lasts, each
  from its own start, and the weight of the new one grows from 0 to 1.
  - The change takes until the moment that the server says. Without one it takes as long as the animation before was
    shown.
  - It takes at most `cl_lerp_maxinterval` seconds, which is 0.3.
  - A new entity shows its animation at once, and so does a weapon that the player changes to. Ours does so as well when
    `r_lerpmodels` is 0.
- **FTEMDL-16.2** A model that the client cannot read shows nothing. The console says "Unable to load" and its name.
  Only the map ends the game.
- **FTEMDL-16.3** The vertices are where the bones put them. The model is then turned, sized and moved as an `.mdl` is,
  with its pitch the other way round.
- **FTEMDL-16.4** A surface is drawn when both of these hold:
  - It has no least distance.
  - It is the first choice of its set, or it is in no set. For a Half-Life model the set is the part.
- **FTEMDL-16.5** A surface shows the skin with the entity's number, or the first when there is no such skin. A skin is
  a list of pictures with a speed. The picture shown is the client's time by the speed, and the list starts again after
  its last. A surface without skins is not drawn.
- **FTEMDL-16.6** Each skin of a surface is a material of FTE's ([`fte-materials.md`](fte-materials.md)). For an IQM
  model it is the one with the name in the file, or the script that the file has for it.
- **FTEMDL-16.7** A Half-Life texture has its own palette, and is the skin of a material that its flags say. The first
  row that fits counts. A game may have its own material of that name:

  | Flags | Material | How it is drawn without a script |
  | --- | --- | --- |
  | `0x0004` full bright, with `0x0002` | `common/hlmodel_fullbrightchrome` | In its own colours, as a reflection |
  | `0x0004` full bright | `common/hlmodel_fullbright` | In its own colours |
  | `0x0040` masked, or `0x0800` | `common/hlmodel_masked` | Dots less than half solid are left out |
  | `0x0002` chrome | `common/hlmodel_chrome` | As a reflection |
  | None | `common/hlmodel` | As any skin (FTEMAT-2.4) |
  | Any other | `common/hlmodel_other` | As its picture, in the light |

  Colour 255 of a masked texture is clear, unless the texture is chrome too. A place on the picture is the file's
  number divided by the size of the picture.
- **FTEMDL-16.8** The place on a picture that is a reflection is found in the model's own space. With `v` the direction
  from the vertex to the eye and `n` the normal, the reflection is `r = 2 (n . v) n - v`. The place is then
  `0.5 + r.y / 2` across and `0.5 - r.z / 2` down.

The preview host draws one model of each format below. From the left: an IQM model, a Half-Life model and one of
Quake's. Above them are a Half-Life sprite and one of version 32.

![Three models and two sprites in a room](vectors/fte-server/models/drawn.png)

What the preview host does in its own way:

- The light is the one that the chosen look gives an `.mdl`.
- The picture inside a file that starts with `MD16` is not read, so it is white.
