# FTEQW's animated models

How FTEQW reads a model that moves, and what it finds in one: its animations, their events, its bones and its tags.
The builtins that ask for these are in [`fte-builtins.md`](fte-builtins.md) (FTEBI-43 and FTEBI-44). Prefix: `FTEMDL`.

**Source:** `fte-team/fteqw` at `f937b9d88f71fc4429db5fe56c6a98d922711b2e`, under `engine/`: `common/com_mesh.c`,
`common/mathlib.c`, `gl/gl_model.c` and `gl/gl_hlmdl.c`. Each section names its functions. The port is
`crates/qs-mdl/src/animated.rs` and its folder.

**Proof:** `cargo run -p qs-differential --bin fte-server-differential` has FTE's own server and ours run the programs
`models.qc` and `skeletons.qc` on the models of [`vectors/fte-server/models/`](vectors/fte-server/models/). `make.py`
in that folder writes them. Every line that the programs print has to be the same.

A *pose* is where every bone or vertex is at one moment. An *animation* is a list of poses with a rate. FTE calls it a
frame group.

## FTEMDL-1 Bones

**Source:** `common/com_mesh.c`, `Alias_ConvertBoneData`, `Alias_BuildGPUWeights`, `GenMatrixPosQuat3Scale`;
`common/mathlib.c`, `R_ConcatTransforms`, `Matrix3x4_Invert`, `Matrix3x4_Invert_Simple`, `GenMatrixPosQuat4Scale`.

- **FTEMDL-1.1** A bone is a matrix of three rows and four columns. The first three columns say how it is turned, and the
  last says where it is.
- **FTEMDL-1.2** The bones of a pose are told from the bone that carries each, or all from the model. A bone's carrier is
  always before it in the list. A bone without one is told from the model in both.
- **FTEMDL-1.3** A vertex may be pulled by up to four bones, each with a weight. In the base pose the vertex is where the
  model has it.
- **FTEMDL-1.4** A turn of three numbers is a quaternion whose fourth part is not over 0, so that all four together are 1
  long. The fourth part is 0 when the three are longer than that.
- **FTEMDL-1.5** `Matrix3x4_Invert` divides the three parts of a column in order, and measures the column again for each.
  So the parts already divided count in the next measure, and only a column 1 long comes out as an exact inverse.

## FTEMDL-2 Blending

**Source:** `common/com_mesh.c`, `Alias_BuildSkelLerps`, `Alias_FindRawSkelData`, `Alias_BlendBoneData`,
`Alias_GetBoneInformation`.

- **FTEMDL-2.1** An animation is shown at a time. The time by the rate is the place among its poses, which is most often
  between two. Each number of a bone's matrix is then blended from the two. A place past the last pose starts again in an
  animation that loops, and stays at the last pose in one that does not.
- **FTEMDL-2.2** A place is put in an `int` with its fraction dropped, after it has been rounded down.
- **FTEMDL-2.3** An entity may show several animations at once, each with a weight. An animation that the model does not
  have is its first. An animation whose bones are told in another way than the first one's is left out, and the others are
  made stronger for it.
- **FTEMDL-2.4** The bones up to `basebone` show another animation than the rest. FTE gives the second group of bones the
  poses of the first group. Ours gives each its own, because a program asks for two.
- **FTEMDL-2.5** A model that has no animation to show is in its base pose. Only Unreal's and Doom 3's models keep one for
  this.

## FTEMDL-3 Animations, events and tags

**Source:** `common/com_mesh.c`, `Mod_GetNumBones`, `Mod_GetBoneRelations`, `Mod_GetBoneParent`, `Mod_GetBoneName`,
`Mod_GetTag`, `Mod_TagNumForName`, `Mod_FrameNumForName`, `Mod_FrameNumForAction`, `Mod_GetModelEvent`,
`Mod_FrameNameForNum`, `Mod_FrameInfoForNum`, `Mod_GetFrameDuration`.

- **FTEMDL-3.1** Names of animations, bones and tags are found by their exact letters. The first of several with one name
  is the one found. A name keeps its first 63 bytes.
- **FTEMDL-3.2** A model without bones may have tags, whose places each pose has. A tag between two poses is blended, and
  its three directions are made 1 long again.
- **FTEMDL-3.3** An action is a number that several animations may share. One of them is drawn by chance: an animation with
  twice the weight is drawn twice as often. Without one the answer is none.
- **FTEMDL-3.4** The events of an animation are in the order of their times.
- **FTEMDL-3.5** An animation lasts as many seconds as it has poses, divided by its rate.
- **FTEMDL-3.6** The events of an animation that loops happen again. FTE takes the poses times the rate for the seconds
  between, where the poses divided by the rate would be right. Ours does the same, since programs see it. In a Half-Life
  model it is the time that the animation lasts.
- **FTEMDL-3.7** An event may be asked for by its number. A number under 0 is the first event, but no event in a Half-Life
  model.

## FTEMDL-4 Telling the format

**Source:** `gl/gl_model.c`, `Mod_LoadModelWorker`; `common/com_mesh.c`, `Mod_ReadFlagsFromMD1`; `common/common.c`,
`COM_ParseType`.

- **FTEMDL-4.1** A file named `.obj` is read as one (FTEMDL-12). For all others the first bytes tell the format:

  | First bytes | Format |
  | --- | --- |
  | `IDPO`, `RAPO`, `MD16` | Quake and its kin (FTEMDL-6) |
  | `IDP2` | Quake II (FTEMDL-7) |
  | `IDPX` | Kingpin (FTEMDL-7) |
  | `IDP3` | Quake III (FTEMDL-8) |
  | `ZYMOTICMODEL` | Zymotic (FTEMDL-9) |
  | `DARKPLACESMODEL` and a 0 | DarkPlaces (FTEMDL-9) |
  | `ACTR` | Unreal's `.psk` (FTEMDL-10) |
  | `INTERQUAKEMODEL` and a 0 | IQM (FTEMDL-11) |
  | `MD5Version`, as the first word | Doom 3 (FTEMDL-13) |
  | `EXTERNALANIM`, as the first word | FTE's list of animations (FTEMDL-13) |
  | `IDST` and the number 10, whose lowest byte is first | Half-Life (FTEMDL-14) |

  Of any other file the console says "Unrecognised model format" and its first four bytes.
- **FTEMDL-4.2** FTE does not look whether a file is as long as its header says, except where a format's section names a
  message for it. It then reads what follows the file in memory. Ours refuses such a file, and says that it is truncated.
- **FTEMDL-4.3** Quake III's models without flags, and the formats that keep none, take those of the Quake model that they stand in for. That is the file with
  the same name and the extension `.mdl`, or `.md1` when the model itself is an `.mdl`.
- **FTEMDL-4.4** The words of a text are divided by blanks, and by every byte from 128 on. A comment starts with `//` or is
  between `/*` and `*/`. A word in quotes may have blanks.
- **FTEMDL-4.5** Every format gives a model as surfaces. A surface has triangles, vertices, places on its picture and skins.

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
  are the model's flags.
- **FTEMDL-5.3** A number that is too big for 32 bits keeps its low 32 bits.
- **FTEMDL-5.4** In the models of Quake, Quake II and Kingpin, a pose is counted through all animations of the file. An
  animation ends before a pose that the model does not have.
- **FTEMDL-5.5** The file `MODEL.events` has a line for each event: `animation pose code data`. The time of the event is the
  pose divided by the rate. For an animation that the model does not have, the console says "Mod_InsertEvent: invalid
  frame index".

## FTEMDL-6 Quake, Hexen II and kin

**Source:** `common/com_mesh.c`, `Mod_LoadQ1Model`, `Q1MDL_LoadPose`, `Q1MDL_LoadPoseQF16`, `Q1MDL_LoadFrameGroup`,
`Q1MDL_LoadSkins_SV`. The format is in [`mdl.md`](mdl.md).

- **FTEMDL-6.1** The version tells what a file is. Quake's have 6, those of Quake's test have 3, and Hexen II's have 50. A
  file that starts with `MD16` has 6 and a second set of bytes for each pose, which makes each place 256 times finer. Of
  other versions the console says "has wrong version number", and the number that it should be.
- **FTEMDL-6.2** A frame of the file is an animation of one pose, and a group of frames is one that loops. The rate of a
  group is 1 divided by its first interval. An interval that is not over 0 is a tenth of a second.
- **FTEMDL-6.3** A group has the name of its first pose. A test model has no names.
- **FTEMDL-6.4** A place on the picture is the file's number and a half, divided by the size of the picture. A number is made
  a float as C does it, to the nearest and to the even one of two as near.
- **FTEMDL-6.5** A header without frames, skins, triangles or a picture, or with fewer than three vertices, is refused with
  "has an invalid quantity".

FTE looks for Hexen II's seam with `>` where the count of places needs `>=`. A number just past the places would read what
follows them, so ours refuses it.

## FTEMDL-7 Quake II and Kingpin

**Source:** `common/com_mesh.c`, `Mod_LoadQ2Model`, `Q2MD2_LoadSkins`, `Mod_LoadKingpinModel`, `MDX_MatchVert`,
`MDX_LoadSkins`.

- **FTEMDL-7.1** Every frame of a Quake II model is an animation of one pose, with the frame's name. A vertex that has two
  places on the picture is two vertices.
- **FTEMDL-7.2** The version is 8 for Quake II and 4 for Kingpin. Another is refused with "has wrong version number". A
  Kingpin file whose header does not give its exact length is refused with "is truncated". A header that lacks something is
  refused as in FTEMDL-6.5.
- **FTEMDL-7.3** A vertex is three bytes. Each frame has a scale and a start for them, and a number for the direction.
- **FTEMDL-7.4** The triangles of a Kingpin model are in its drawing commands, each of which names a part of the model. Every
  part is a surface. FTE gives the animations of a `.framegroups` file to the last part alone, and ours to all.

## FTEMDL-8 Quake III

**Source:** `common/com_mesh.c`, `Mod_LoadQ3Model`, `Mod_LoadQ3ModelLod`.

- **FTEMDL-8.1** A vertex has its place in sixty-fourths, and its direction in two angles, of which 255 is a
  whole turn.
- **FTEMDL-8.2** Every pose is an animation named `frameN`, with N from 0 on. The rate is 1.
- **FTEMDL-8.3** The files `NAME_1.md3`, `NAME_2.md3` and so on have the model as it is seen from further away. Their
  surfaces are added, each with the distances that it is seen at.
- **FTEMDL-8.4** A surface named with an underscore and one more letter loses both.
- **FTEMDL-8.5** A triangle that names a vertex past the last becomes one of the first vertex alone, and the console says
  "has invalid vertex indexes".

## FTEMDL-9 Zymotic and DarkPlaces

**Source:** `common/com_mesh.c`, `Mod_LoadZymoticModel`, `Mod_LoadDarkPlacesModel`.

- **FTEMDL-9.1** The numbers of both formats have their highest byte first. The corners of a triangle are in the other order.
- **FTEMDL-9.2** Only type 1 of Zymotic and type 2 of DarkPlaces are read. A file without vertices, surfaces, bones or frames
  is refused, and the console says which is missing.
- **FTEMDL-9.3** A bone pulls a Zymotic vertex as strongly as each other bone that does.
- **FTEMDL-9.4** Zymotic poses are told from the bone that carries each, and a scene is an animation. A DarkPlaces frame is
  an animation of one pose.

Two parts differ from FTE, which goes wrong in them:

- FTE has room for as many of a Zymotic model's bones as its vertices have weights, so a small model writes past the end.
- FTE finds the directions of a Zymotic model's vertices from the triangles of the first surface alone. Ours uses all.

## FTEMDL-10 Unreal

**Source:** `common/com_mesh.c`, `Mod_LoadPSKModel`, `PSKGenMatrix`.

- **FTEMDL-10.1** A `.psk` file has the mesh and its bones, in named parts of records. The `.psa` file of the same name has
  the poses. A name or record size that FTE does not know refuses the file.
- **FTEMDL-10.2** Each vertex keeps the four bones that pull it the most, with weights that are 1 together.
- **FTEMDL-10.3** The `.psa` file may have the bones in another order, which their names tell. When its bones are others, the
  console says so, and the model has the animation `base` alone.
- **FTEMDL-10.4** The turns of the first bone are the other way round in one part, and those of all others in three.

When a bone comes before the one that carries it, FTE says "Invalid bones" and goes on with the bones up to there. Ours
refuses the model with that message. A vertex without weights keeps weights of 0, where FTE divides by 0.

## FTEMDL-11 IQM

**Source:** `common/com_mesh.c`, `Mod_LoadInterQuakeModel`, `Mod_ParseIQMMeshModel`, `IQM_FindExtension`,
`IQM_ImportArray4Bone`, `IQM_ImportArrayF`, `Mod_CleanWeights`, `Mod_IQMString`.

- **FTEMDL-11.1** Versions 1 and 2 are read. A bone has a place, a turn and a size. The turn has three numbers in version 1
  and four in version 2. The parts of a pose that move are 16-bit numbers, each with a scale and a least value.
- **FTEMDL-11.2** The model's own animations are used when no `.framegroups` file has any. A model that bones pull and that
  has no animation gets the animation `base`, which shows its base pose. So does an animation whose first pose is past the
  last.
- **FTEMDL-11.3** Weights that are not 1 together are made so, and one of 0 goes after the others. A vertex without weights
  is pulled by its first bone.
- **FTEMDL-11.4** FTE adds three parts to the format: `FTE_MESH` has what each surface is and when it is seen, `FTE_EVENT`
  has events, and `FTE_SKINS` has skins.
- **FTEMDL-11.5** The console gives the reason when a file is refused: another version, another length than the header's,
  no places of vertices, too many bones, or bones that do not match the poses.

Where a file goes against its own header, FTE reads outside its lists. Ours does this instead:

- A version 2 file whose count of moving parts is wrong has its base pose alone.
- A triangle that names a vertex outside its mesh is dropped, as FTE drops those with too big a number.
- A file that has only animations gets the carriers of its bones from the poses.

## FTEMDL-12 Wavefront

**Source:** `common/com_mesh.c`, `Mod_LoadObjModel`, `parseobjvert`, `Obj_FinishFace`.

- **FTEMDL-12.1** The lines `v`, `vt`, `vn`, `f`, `g`, `s` and `usemtl` are read, and all others are passed over. A line that
  starts as one of these and has no number where it needs one refuses the file, with "does not appear to be an .obj file".
  A file without faces is refused with "has no faces".
- **FTEMDL-12.2** The file's `y` is up, so `y` and `z` change places.
- **FTEMDL-12.3** A face with more than three corners is cut into triangles that all have its first corner. A number under 0
  counts back from the last.
- **FTEMDL-12.4** A new group or material starts a new surface. The model has no animation.

FTE gives a surface at most 65535 corners and a line at most 511 bytes. Ours has no such limits.

## FTEMDL-13 Doom 3

**Source:** `common/com_mesh.c`, `Mod_LoadMD5MeshModel`, `Mod_ParseMD5MeshModel`, `Mod_ParseMD5Anim`,
`Mod_LoadCompositeAnim`, `GenMatrix`.

- **FTEMDL-13.1** An `.md5mesh` has the bones of its base pose, told from the model, and vertices told from the bones. It has
  one animation, `base`.
- **FTEMDL-13.2** When `NAME.md5anim` is beside `NAME.md5mesh`, each of its poses is an animation named for the file and the
  pose. The base pose is then no animation.
- **FTEMDL-13.3** The bones of an `.md5anim` must have the names, order and carriers of the model's. When they do not, the
  console says which bone differs.
- **FTEMDL-13.4** A file that starts with `EXTERNALANIM` names a mesh with `model`, then animations. `group` is one that
  loops, `clampgroup` is one that does not, and `frames` makes an animation of each pose. An animation whose file is
  missing is passed over.
- **FTEMDL-13.5** The corners of an `.md5anim`'s boxes are read as whole numbers, so their fractions are dropped.
- **FTEMDL-13.6** A shader named without a folder is the start of the names of the rerelease's pictures,
  `SHADER_SS_FF.lmp`, where SS is the skin and FF the picture of the skin. Without such files the shader itself is the skin.

FTE stops the whole program at a mistake inside a mesh. Ours refuses the model. An `.md5anim` that is loaded as a model has
its first pose as the base pose, which ours tells from the model as the other formats do.

## FTEMDL-14 Half-Life

**Source:** `gl/gl_hlmdl.c`, `Mod_LoadHLModel`, `HLMDL_FrameForAction`, `HLMDL_GetModelEvent`, `HLMDL_GetBoneParent`,
`HLMDL_GetBoneName`, `HLMDL_GetAttachment`, `HLMDL_FrameInfoForNum`, `HL_CalculateBones`, `HL_CalcBoneAdj`,
`HL_SetupBones`, `HLMDL_GetBoneData_Internal`, `QuaternionGLAngle`, `QuaternionGLMatrix`, `HLMDL_PrepareVerticies`,
`HLMDL_DeDupe`; `common/mathlib.c`, `QuaternionSlerp`.

- **FTEMDL-14.1** A model with more bones or controllers than FTE has room for is refused with "too many
  bones" or "too many controllers".
- **FTEMDL-14.2** A sequence is an animation. Its last pose is its first again, so it lasts the time of one pose less than it
  has. A sequence that the model does not have is its first.
- **FTEMDL-14.3** A bone is a place and three angles. Between two poses the place is blended in a straight line, and the turn
  along the shorter arc.
- **FTEMDL-14.4** A sequence may have several ways of aiming. The entity's `subblend` values from -1 to 1 say how much of
  each is shown. Four or nine ways aim in two directions, and any other number in one. FTE gives the two weights of one
  direction the wrong way round, and ours does the same.
- **FTEMDL-14.5** A controller adds one of the entity's numbers to one part of a bone. The number is kept in the controller's
  range, but not when the controller turns all the way round.
- **FTEMDL-14.6** Attachments are counted after the bones. One without a name is `Unnamed Attachment`. They are not found by
  name.
- **FTEMDL-14.7** Textures may be in another file, `NAMEt.mdl`. The animations of a group may be too, and the group has the
  file's name. When that file is missing, the console says "Unable to load" and the name. FTE stops the whole program when
  the sequence is shown. In ours all numbers of its bones are 0.
- **FTEMDL-14.8** The weights of actions are whole numbers. So is what is left of the chance, with its fraction dropped.
