// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_skelobj.c, skel_copy_toabs, bonemat_fromqcvectors, bonemat_fromentity, bonemat_toqcvectors, bonematident_toqcvectors, skel_create, skel_get, skel_lookup, PF_skel_mmap, PF_skel_ragedit, PF_skel_create, PF_skel_build, PF_skel_build_ptr, PF_skel_get_numbones, PF_skel_get_bonename, PF_skel_get_boneparent, PF_skel_find_bone, PF_skel_get_bonerel, PF_skel_get_boneabs, PF_skel_set_bone_world, PF_skel_set_bone, PF_skel_premul_bone, PF_skel_postmul_bone, PF_skel_premul_bones, PF_skel_copybones, PF_skel_delete, PF_gettaginfo, PF_gettagindex, skel_gettaginfo_args
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, cs_getframestate, PF_rotatevectorsbytag
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SVPR_Get_FrameState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, MP_Read_FrameState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_setattachment

//! The skeletons that a program places the bones of itself, and where the bones and tags of a
//! model are (FTEBI-44).

use core::ops::Range;

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{Function, ProgramKind};
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_mdl::animated::{
    AnimatedModel, Blend, BoneMatrix, BoneSpace, FRAME_BLENDS, FrameState, MAX_BONES,
    MAX_CONTROLLERS, PlacedBones, Places, Region,
};
use qs_units::Vec3;

use super::animations::ModelFile;
use super::client_program::Flavour;
use super::map::MapCall;
use crate::builtins::{PARM3, PARM4, PARM5, PARM6};
use crate::player::angle_vectors;
use crate::server::ServerCall;

/// `MAX_SKEL_OBJECTS`.
const MOST_SKELETONS: usize = 1024;
/// The size of a number in the program's memory, and of a bone.
const WORD: usize = 4;
const BONE: usize = BoneMatrix::LENGTH * WORD;
/// The size of a `skelblend_t`, in words.
const BLEND_WORDS: usize = 24;
/// How many entities, each held at a tag of the next, are gone through.
const LONGEST_CHAIN: usize = 10;

/// Whether the number of a skeleton is one that the program may use.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Use {
    Used,
    /// The program has deleted it, at this time of the server.
    Deleted(f64),
}

/// `skelobject_t`: a skeleton of a program's own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Skeleton {
    is_used: Use,
    /// The number of its model, 0 for none.
    model: i32,
    space: BoneSpace,
    count: usize,
    /// Where its bones are in the program's memory.
    address: u32,
}

/// The rows of a bone's matrix.
const BONE_ROWS: usize = 3;

/// The skeletons, whose numbers start at 1.
#[derive(Clone, Debug, Default)]
pub(super) struct Skeletons(Vec<Skeleton>);

/// The number of a skeleton as a program has it, 0 for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SkeletonId(i32);

impl SkeletonId {
    fn place(self) -> Option<usize> {
        usize::try_from(self.0).ok()?.checked_sub(1)
    }
}

impl Skeletons {
    /// `skel_get`: a skeleton that is in use.
    fn get(&self, id: SkeletonId) -> Option<Skeleton> {
        let skeleton = self.0.get(id.place()?)?;
        (skeleton.is_used == Use::Used).then_some(*skeleton)
    }

    fn set(&mut self, id: SkeletonId, skeleton: Skeleton) {
        if let Some(kept) = id.place().and_then(|place| self.0.get_mut(place)) {
            *kept = skeleton;
        }
    }
}

/// What an entity shows, `framestate_t`, with the bones that its skeleton has.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    state: FrameState<'static>,
    placed: Option<(Vec<BoneMatrix>, BoneSpace)>,
}

impl Shown {
    pub(super) const fn new(
        state: FrameState<'static>,
        placed: Option<(Vec<BoneMatrix>, BoneSpace)>,
    ) -> Self {
        Self { state, placed }
    }

    /// Animations, and no bones that a program placed.
    #[must_use]
    pub const fn of(state: FrameState<'static>) -> Self {
        Self::new(state, None)
    }

    /// The animations, and the bones that the program placed itself.
    #[must_use]
    pub fn state(&self) -> FrameState<'_> {
        let placed = self.placed.as_ref();
        FrameState {
            placed: placed.map(|(bones, space)| PlacedBones {
                bones,
                space: *space,
            }),
            ..self.state
        }
    }
}

/// `skelblend_t`: what `skel_build_ptr` adds to a skeleton.
struct BlendRecord {
    model: i32,
    skeleton: SkeletonId,
    first: i32,
    last: i32,
    /// What is left of what the bones were.
    kept: f32,
    blends: [Blend; FRAME_BLENDS],
    aim: [f32; 2],
    controllers: [f32; MAX_CONTROLLERS],
}

impl BlendRecord {
    fn read(bytes: &[u8]) -> Self {
        let mut words = words_of(bytes).map(|word| Slot::from_bits(u32::from_le_bytes(word)));
        let mut next = || words.next().unwrap_or(Slot::ZERO);
        let (model, skeleton) = (next().as_i32(), SkeletonId(next().as_i32()));
        let (first, last, kept) = (next().as_i32(), next().as_i32(), next().as_f32());
        let mut blends = [Blend::default(); FRAME_BLENDS];
        for blend in &mut blends {
            blend.weight = next().as_f32();
        }
        for blend in &mut blends {
            blend.animation = next().as_i32();
        }
        for blend in &mut blends {
            blend.time = next().as_f32();
        }
        Self {
            model,
            skeleton,
            first,
            last,
            kept,
            blends,
            aim: [next().as_f32(), next().as_f32()],
            controllers: core::array::from_fn(|_| next().as_f32()),
        }
    }
}

/// The bones that a program names by the first and the last, each from 1 on and 0 for the end that
/// it does not say, of `count`.
fn bone_range(first: i32, last: i32, count: usize) -> Range<usize> {
    let end = usize::try_from(last.wrapping_sub(1)).map_or(count, |last| last.min(count));
    let start = usize::try_from(first.wrapping_sub(1)).unwrap_or(0);
    start.min(end)..end
}

/// The words that bytes of the program's memory are.
fn words_of(bytes: &[u8]) -> impl Iterator<Item = [u8; WORD]> {
    let (words, _) = bytes.as_chunks();
    words.iter().copied()
}

/// `bonemat_fromqcvectors`: a bone from the three directions that QuakeC has, whose second is to
/// the right.
fn bone_of([forward, right, up]: [Vec3; 3], place: Vec3) -> BoneMatrix {
    BoneMatrix::from_columns([forward, -right, up], place)
}

impl ServerCall<'_, '_, '_> {
    /// The bones of a skeleton, from the program's memory.
    fn bones(&self, skeleton: &Skeleton) -> Vec<BoneMatrix> {
        let size = skeleton.count.saturating_mul(BONE);
        let machine = self.vm.machine_view();
        let bytes = machine.read_memory(skeleton.address, size);
        let bytes = bytes.unwrap_or_default();
        let numbers: Vec<f32> = words_of(&bytes).map(f32::from_le_bytes).collect();
        let (rows, _) = numbers.as_chunks::<WORD>();
        let (bones, _) = rows.as_chunks::<BONE_ROWS>();
        bones.iter().copied().map(BoneMatrix).collect()
    }

    fn set_bones(&mut self, skeleton: &Skeleton, bones: &[BoneMatrix]) {
        let numbers = bones.iter().flat_map(|bone| bone.0).flatten();
        let bytes: Vec<u8> = numbers.flat_map(f32::to_le_bytes).collect();
        // The program may have freed the memory itself.
        let _written = self.vm.machine().write_memory(skeleton.address, &bytes);
    }

    /// Changes some bones of a skeleton.
    fn change_bones(
        &mut self,
        skeleton: &Skeleton,
        range: Range<usize>,
        mut change: impl FnMut(usize, &mut BoneMatrix),
    ) {
        let mut bones = self.bones(skeleton);
        for (n, bone) in bones
            .iter_mut()
            .enumerate()
            .take(range.end)
            .skip(range.start)
        {
            change(n, bone);
        }
        self.set_bones(skeleton, &bones);
    }

    /// `skel_create`: a skeleton of `count` bones (FTEBI-44.2).
    fn new_skeleton(&mut self, count: usize) -> Option<SkeletonId> {
        if count == 0 || count > MAX_BONES {
            return None;
        }
        let now = self.server.fteqw.time;
        let skeletons = &mut self.server.fteqw.skeletons.0;
        let free = skeletons.iter().position(|skeleton| {
            let is_free = matches!(skeleton.is_used, Use::Deleted(at) if at < now);
            is_free && skeleton.count == count
        });
        if let Some(free) = free {
            if let Some(skeleton) = skeletons.get_mut(free) {
                skeleton.is_used = Use::Used;
            }
            return i32::try_from(free.saturating_add(1)).ok().map(SkeletonId);
        }
        if skeletons.len() >= MOST_SKELETONS {
            return None;
        }
        let size = u32::try_from(count.saturating_mul(BONE)).ok()?;
        let address = self.vm.machine().allocate(size)?;
        let skeletons = &mut self.server.fteqw.skeletons.0;
        skeletons.push(Skeleton {
            is_used: Use::Used,
            model: 0,
            space: BoneSpace::Relative,
            count,
            address,
        });
        i32::try_from(skeletons.len()).ok().map(SkeletonId)
    }

    /// The model that a skeleton was made for, when it has animations.
    fn model_of(&mut self, skeleton: &Skeleton) -> Result<Option<ModelFile>, RunError> {
        self.model_file(skeleton.model)
    }

    /// What entity `n` shows (FTEBI-44.4, CSM-18.9).
    pub(super) fn frame_state(&self, n: usize) -> Shown {
        let id = SkeletonId(float_to_int(self.extra(n, "skeletonindex")));
        let skeleton = self.server.fteqw.skeletons.get(id);
        Shown {
            state: match self.server.builtins.engine().fte.numbers.kind() {
                ProgramKind::Server(_) => self.server_state(n),
                ProgramKind::Client => self.client_state(n),
                ProgramKind::Menu => self.menu_state(n),
            },
            placed: skeleton.map(|skeleton| (self.bones(&skeleton), skeleton.space)),
        }
    }

    /// `cs_getframestate`: up to four animations at a time, and two for the first bones.
    fn client_state(&self, n: usize) -> FrameState<'static> {
        /// The names of an animation, of how much of it shows and of its time.
        type Names = [&'static str; 3];
        const REGULAR: [Names; FRAME_BLENDS] = [
            ["frame", "", "frame1time"],
            ["frame2", "lerpfrac", "frame2time"],
            ["frame3", "lerpfrac3", "frame3time"],
            ["frame4", "lerpfrac4", "frame4time"],
        ];
        const BASE: [Names; 2] = [
            ["baseframe", "", "baseframe1time"],
            ["baseframe2", "baselerpfrac", "baseframe2time"],
        ];
        const CONTROLLERS: [&str; MAX_CONTROLLERS] = [
            "bonecontrol1",
            "bonecontrol2",
            "bonecontrol3",
            "bonecontrol4",
            "bonecontrol5",
        ];
        /// `CSQCRF_FRAMETIMESARESTARTTIMES`.
        const TIMES_ARE_STARTS: i32 = 1 << 6;
        let now = self.global("time").as_f32();
        let are_starts = float_to_int(self.extra(n, "renderflags")) & TIMES_ARE_STARTS != 0;
        let is_darkplaces = self.server.fteqw.client.as_ref();
        let is_darkplaces = is_darkplaces.is_some_and(|side| match side.flavour {
            Flavour::DarkPlaces => true,
            Flavour::Fte => false,
        });
        let aim = ["subblendfrac", "subblend2frac"].map(|name| self.extra(n, name));
        let region = |names: &[Names], start: Option<f32>| {
            let mut region = Region {
                aim,
                ..Region::default()
            };
            let mut first = 1.0;
            for (blend, [animation, weight, time]) in region.blends.iter_mut().zip(names) {
                let time = self.extra(n, time);
                *blend = Blend {
                    animation: float_to_int(self.extra(n, animation)),
                    time: start.map_or(time, |start| start - time),
                    weight: if weight.is_empty() {
                        0.0
                    } else {
                        self.extra(n, weight)
                    },
                };
                first -= blend.weight;
            }
            let [regular, ..] = &mut region.blends;
            regular.weight = first;
            region
        };
        let base_bones = float_to_int(self.extra(n, "basebone"));
        FrameState {
            base: if base_bones == 0 {
                Region {
                    aim,
                    ..Region::default()
                }
            } else {
                region(&BASE, are_starts.then_some(now))
            },
            base_bones: base_bones.saturating_sub(1).max(0),
            regular: region(&REGULAR, (are_starts || is_darkplaces).then_some(now)),
            controllers: CONTROLLERS.map(|name| self.extra(n, name)),
            placed: None,
        }
    }

    /// `MP_Read_FrameState`: two animations at a time (CSM-31.14).
    fn menu_state(&self, n: usize) -> FrameState<'static> {
        let second = self.extra(n, "lerpfrac");
        let blend = |animation, time, weight| Blend {
            animation: float_to_int(self.extra(n, animation)),
            time: self.extra(n, time),
            weight,
        };
        let mut state = FrameState::default();
        let [regular, other, ..] = &mut state.regular.blends;
        *regular = blend("frame", "frame1time", 1.0 - second);
        *other = blend("frame2", "frame2time", second);
        state
    }

    /// `SVPR_Get_FrameState`.
    fn server_state(&self, n: usize) -> FrameState<'static> {
        let time = self.extra(n, "frame1time");
        let one = |animation: f32| Blend {
            animation: float_to_int(animation),
            time,
            weight: 1.0,
        };
        let mut state = FrameState::default();
        let [regular, ..] = &mut state.regular.blends;
        *regular = one(self.float(n, "frame"));
        let [base, ..] = &mut state.base.blends;
        *base = one(self.extra(n, "baseframe"));
        state.base_bones = float_to_int(self.extra(n, "basebone"));
        state
    }

    /// `skel_gettaginfo_args`: where `place` is, which is held at a tag, and the last of the
    /// entities that hold it.
    pub(super) fn place_at_tag(
        &mut self,
        mut place: BoneMatrix,
        (mut holder, mut tag): (i32, i32),
    ) -> Result<(BoneMatrix, usize), RunError> {
        let mut n = 0;
        for _ in 0..LONGEST_CHAIN {
            if holder == 0 {
                break;
            }
            n = self.edict_of(holder);
            let held = self.tag_of(n, tag)?;
            place = self.entity_place(n)?.times(&held.times(&place));
            holder = self.extra_raw(n, "tag_entity");
            tag = float_to_int(self.extra(n, "tag_index"));
        }
        Ok((place, n))
    }

    /// `bonemat_fromentity`: where an entity is and how it is turned. A model that is not of the
    /// map has its pitch the other way, as `r_meshpitch` says.
    fn entity_place(&mut self, n: usize) -> Result<BoneMatrix, RunError> {
        let index = float_to_int(self.float(n, "modelindex"));
        let is_mesh = match self.model_file(index)? {
            None => true,
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) => false,
            Some(ModelFile::Animated(model, _)) => matches!(*model, AnimatedModel::Alias(_)),
        };
        let [mut pitch, yaw, mut roll] = self.vector(n, "angles").get();
        if is_mesh {
            pitch *= self.setting_named("r_meshpitch", -1.0);
            roll *= self.setting_named("r_meshroll", 1.0);
        }
        let (forward, right, up) = angle_vectors([pitch, yaw, roll]);
        Ok(bone_of([forward, right, up], self.vector(n, "origin")))
    }

    /// Where tag `tag`, from 1 on, of an entity's model is in the model: the model's own place
    /// when it has no such tag.
    fn tag_of(&mut self, n: usize, tag: i32) -> Result<BoneMatrix, RunError> {
        let place = self.tag_known(n, tag)?;
        Ok(place.unwrap_or(BoneMatrix::IDENTITY))
    }

    /// The same, `None` when the model has no such tag.
    fn tag_known(&mut self, n: usize, tag: i32) -> Result<Option<BoneMatrix>, RunError> {
        let index = float_to_int(self.float(n, "modelindex"));
        let model = self.model_file(index)?;
        let shown = self.frame_state(n);
        Ok(model.and_then(|model| model.tag_place(tag, &shown.state())))
    }

    /// Gives a program's `v_forward`, `v_right` and `v_up` the directions of a bone, or the map's
    /// own when there is none.
    fn tell_directions(&mut self, bone: Option<&BoneMatrix>) {
        let map = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let [forward, right, up] = bone.map_or(map, |bone| {
            let [forward, left, up] = bone.columns();
            [forward, -left, up]
        });
        self.set_global_vector("v_forward", forward);
        self.set_global_vector("v_right", right);
        self.set_global_vector("v_up", up);
    }

    /// `v_forward`, `v_right` and `v_up`.
    pub(super) fn directions(&self) -> [Vec3; 3] {
        ["v_forward", "v_right", "v_up"].map(|name| self.global_vector(name))
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about skeletons and tags.
    pub(super) fn skeleton(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::SkelCreate => self.skel_create(),
            Function::SkelBuild => self.skel_build(),
            Function::SkelBuildPtr => self.skel_build_ptr(),
            Function::SkelGetNumbones => self.skel_get_numbones(),
            Function::SkelGetBonename => self.skel_get_bonename(),
            Function::SkelGetBoneparent => self.skel_get_boneparent(),
            Function::SkelFindBone => self.skel_find_bone(),
            Function::SkelGetBonerel => self.skel_get_bonerel(),
            Function::SkelGetBoneabs => self.skel_get_boneabs(),
            Function::SkelSetBone => self.skel_set_bone(),
            Function::SkelSetBoneWorld => self.skel_set_bone_world(),
            Function::SkelPremulBone => self.skel_turn_bone(|turn, bone| turn.times(bone)),
            Function::SkelPostmulBone => self.skel_turn_bone(|turn, bone| bone.times(turn)),
            Function::SkelPremulBones => self.skel_premul_bones(),
            Function::SkelCopybones => self.skel_copybones(),
            Function::SkelDelete => self.skel_delete(),
            Function::SkelMmap => self.skel_mmap(),
            Function::SkelRagedit => self.skel_ragedit(),
            Function::Gettaginfo => self.gettaginfo(),
            Function::Gettagindex => self.gettagindex(),
            Function::Rotatevectorsbytag => self.rotatevectorsbytag(),
            Function::Setattachment => self.setattachment(),
            _ => return None,
        })
    }

    fn skeleton_id(&mut self, n: u16) -> Result<SkeletonId, RunError> {
        self.int_of(n).map(SkeletonId)
    }

    /// The skeleton that a parameter names.
    fn skeleton_of(&mut self, n: u16) -> Result<Option<Skeleton>, RunError> {
        let id = self.skeleton_id(n)?;
        Ok(self.server.fteqw.skeletons.get(id))
    }

    /// The model of the skeleton that is parameter 0.
    fn skeleton_model(&mut self) -> Result<Option<ModelFile>, RunError> {
        match self.skeleton_of(0)? {
            Some(skeleton) => self.world().model_of(&skeleton),
            None => Ok(None),
        }
    }

    /// The number of a bone or tag, from 1 on, 0 for none.
    fn give_bone(&mut self, bone: Option<usize>) -> Result<(), RunError> {
        let number = bone.and_then(|bone| i32::try_from(bone).ok());
        self.give(number.map_or(0.0, |bone| int_to_float(bone.saturating_add(1))))
    }

    /// Gives a bone's place, and its directions in the program's globals.
    fn give_place_of(&mut self, bone: Option<&BoneMatrix>) -> Result<(), RunError> {
        self.world().tell_directions(bone);
        let place = bone.map_or(Vec3::ZERO, BoneMatrix::place).get();
        self.read(|call| call.call().return_vector(place))
    }

    /// The directions that a call gives from parameter `first` on, or the globals'.
    fn directions(&mut self, first: u16) -> Result<[Vec3; 3], RunError> {
        let last = first.saturating_add(2);
        if self.call().argc() > last {
            Ok([
                self.point(first)?,
                self.point(first.saturating_add(1))?,
                self.point(last)?,
            ])
        } else {
            Ok(self.world().directions())
        }
    }

    /// `PF_skel_create` (FTEBI-44.1).
    fn skel_create(&mut self) -> Result<(), RunError> {
        let index = self.int_of(0)?;
        let kind = self.optional(1)?.map_or(0, float_to_int);
        let (space, places) = match kind {
            0 => (BoneSpace::Relative, Places::Bones),
            _ => (BoneSpace::Absolute, Places::Tags),
        };
        let model = self.world().model_file(index)?;
        let count = model.as_ref().and_then(ModelFile::animated);
        let count = count.map_or(0, |model| model.bone_count(places));
        let Some(id) = self.world().new_skeleton(count) else {
            return self.give(0.0);
        };
        let skeletons = &mut self.server.fteqw.skeletons;
        if let Some(skeleton) = skeletons.get(id) {
            skeletons.set(
                id,
                Skeleton {
                    model: index,
                    space,
                    ..skeleton
                },
            );
        }
        self.give(int_to_float(id.0))
    }

    /// Whether a skeleton can be built on, which one whose bones are told from the model is only
    /// when all of them are built anew. It is told from the bones' parents from then on.
    fn is_built(
        &mut self,
        id: SkeletonId,
        skeleton: &mut Skeleton,
        range: &Range<usize>,
        kept: f32,
    ) -> bool {
        match skeleton.space {
            BoneSpace::Relative => {}
            BoneSpace::Absolute if *range != (0..skeleton.count) || kept != 0.0 => {
                self.call().print(b"skel_build on non-relative skeleton\n");
                return false;
            }
            BoneSpace::Absolute => skeleton.space = BoneSpace::Relative,
        }
        self.server.fteqw.skeletons.set(id, *skeleton);
        true
    }

    /// `PF_skel_build` (FTEBI-44.3).
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-44.3: a bone that keeps nothing and gets all is the new one"
    )]
    fn skel_build(&mut self) -> Result<(), RunError> {
        let (mut id, n) = (self.skeleton_id(0)?, self.entity(1)?);
        let (index, kept) = (self.int_of(2)?, self.number_of(PARM3)?);
        let (first, last) = (self.int_of(PARM4)?, self.int_of(PARM5)?);
        let added = self.optional(PARM6)?.unwrap_or(1.0 - kept);
        let Some(file) = self.world().model_file(index)? else {
            return self.give(0.0);
        };
        let state = self.world().frame_state(n).state;
        if id.0 == 0 {
            let count = file.animated();
            let count = count.map_or(0, |model| model.bone_count(Places::Bones));
            let Some(new) = self.world().new_skeleton(count) else {
                return self.give(0.0);
            };
            id = new;
        }
        let Some(mut skeleton) = self.server.fteqw.skeletons.get(id) else {
            return self.give(0.0);
        };
        let range = bone_range(first, last, skeleton.count);
        if !self.is_built(id, &mut skeleton, &range, kept) {
            return self.give(0.0);
        }
        let shown = if added == 0.0 && kept == 0.0 {
            Vec::new()
        } else {
            file.relations(&state, &range)
        };
        let is_replaced = kept == 0.0 && added == 1.0;
        self.world().change_bones(&skeleton, range, |n, bone| {
            let new = shown.iter().find(|(of, _)| *of == n).map(|(_, bone)| bone);
            match new {
                Some(new) if is_replaced => *bone = *new,
                None if is_replaced => {}
                _ => {
                    let new = new.copied().unwrap_or_default();
                    *bone = combined(bone, kept, &new, added);
                }
            }
        });
        self.give(int_to_float(id.0))
    }

    /// `PF_skel_build_ptr` (FTEBI-44.5).
    fn skel_build_ptr(&mut self) -> Result<(), RunError> {
        let id = self.skeleton_id(0)?;
        let (count, pointer, size) = (self.whole(1)?, self.whole(2)?, self.whole(PARM3)?);
        let least = BLEND_WORDS.saturating_mul(WORD);
        if self.server.fteqw.skeletons.get(id).is_none()
            || usize::try_from(size).unwrap_or(0) < least
        {
            return self.give(0.0);
        }
        let mut at = pointer.cast_unsigned();
        for _ in 0..count {
            let machine = self.context.machine_view();
            let Some(bytes) = machine.read_memory(at, least) else {
                return self.refuse("skel_build_ptr: invalid pointer\n");
            };
            if !self.add_blend(id, &BlendRecord::read(&bytes))? {
                return self.give(0.0);
            }
            at = at.wrapping_add(size.cast_unsigned());
        }
        self.give(int_to_float(id.0))
    }

    /// One blend of `skel_build_ptr`; false when it ends the call.
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-44.5: a record that keeps all of what the bones were"
    )]
    fn add_blend(&mut self, id: SkeletonId, blend: &BlendRecord) -> Result<bool, RunError> {
        let adds = blend.blends.iter().any(|blend| blend.weight != 0.0);
        if blend.kept == 1.0 && !adds {
            return Ok(true);
        }
        let skeletons = &self.server.fteqw.skeletons;
        let Some(mut skeleton) = skeletons.get(id) else {
            return Ok(false);
        };
        let source = skeletons.get(blend.skeleton);
        if blend.skeleton.0 != 0 && source.is_none() {
            return Ok(true);
        }
        let index = match source {
            Some(source) => source.model,
            None if blend.model != 0 => blend.model,
            None => skeleton.model,
        };
        let Some(file) = self.world().model_file(index)? else {
            return Ok(true);
        };
        let own = file.animated();
        let own = own.map_or(0, |model| model.bone_count(Places::Bones));
        let count = source.map_or(own, |source| source.count);
        if count == 0 {
            return Ok(true);
        }
        // FTE does not look whether the skeleton has as many bones as the model.
        let range = bone_range(blend.first, blend.last, count.min(skeleton.count));
        if !self.is_built(id, &mut skeleton, &range, blend.kept) {
            return Ok(false);
        }
        let mut state = FrameState::default();
        state.regular.blends = blend.blends;
        state.regular.aim = blend.aim;
        state.controllers = blend.controllers;
        if !adds {
            // FTEBI-44.5: one that keeps nothing and adds nothing clears its first bone alone.
            let range = if blend.kept == 0.0 {
                range.start..range.start.saturating_add(1)
            } else {
                range
            };
            let kept = blend.kept;
            let scale = |_, bone: &mut BoneMatrix| *bone = scaled(bone, kept);
            self.world().change_bones(&skeleton, range, scale);
            return Ok(true);
        }
        let shown = file.relations(&state, &range);
        self.world().change_bones(&skeleton, range, |n, bone| {
            let new = shown.iter().find(|(of, _)| *of == n).map(|(_, bone)| bone);
            match new {
                Some(new) if blend.kept == 0.0 => *bone = *new,
                None if blend.kept == 0.0 => {}
                _ => *bone = combined(bone, blend.kept, &new.copied().unwrap_or_default(), 1.0),
            }
        });
        Ok(true)
    }

    fn skel_get_numbones(&mut self) -> Result<(), RunError> {
        let count = self.skeleton_of(0)?.map_or(0, |skeleton| skeleton.count);
        self.give(int_to_float(i32::try_from(count).unwrap_or(0)))
    }

    /// Parameter 1 as the place of a bone in the list.
    fn bone_asked(&mut self) -> Result<Option<usize>, RunError> {
        let bone = usize::try_from(self.int_of(1)?).ok();
        Ok(bone.and_then(|bone| bone.checked_sub(1)))
    }

    /// `PF_skel_get_bonename`.
    fn skel_get_bonename(&mut self) -> Result<(), RunError> {
        let (model, bone) = (self.skeleton_model()?, self.bone_asked()?);
        let name = model.as_ref().and_then(ModelFile::animated);
        let name = name.and_then(|model| Some(model.bone_name(bone?)?.to_vec()));
        match name {
            Some(name) => self.give_text(name),
            None => self.give_int(0),
        }
    }

    /// `PF_skel_get_boneparent`.
    fn skel_get_boneparent(&mut self) -> Result<(), RunError> {
        let (model, bone) = (self.skeleton_model()?, self.bone_asked()?);
        let model = model.as_ref().and_then(ModelFile::animated);
        self.give_bone(model.and_then(|model| model.bone_parent(bone?)))
    }

    /// `PF_skel_find_bone`.
    fn skel_find_bone(&mut self) -> Result<(), RunError> {
        let (model, name) = (self.skeleton_model()?, self.text(1)?);
        let model = model.as_ref().and_then(ModelFile::animated);
        self.give_bone(model.and_then(|model| model.tag_named(&name, 0)))
    }

    /// The skeleton that is parameter 0, its bones, its model, and which bone parameter 1 is.
    fn bone_of_skeleton(&mut self) -> Result<Option<FoundBone>, RunError> {
        let (skeleton, bone) = (self.skeleton_of(0)?, self.bone_asked()?);
        let (Some(skeleton), Some(bone)) = (skeleton, bone) else {
            return Ok(None);
        };
        if bone >= skeleton.count {
            return Ok(None);
        }
        let mut world = self.world();
        Ok(Some(FoundBone {
            bones: world.bones(&skeleton),
            model: world.model_of(&skeleton)?,
            space: skeleton.space,
            bone,
        }))
    }

    /// `PF_skel_get_bonerel`: a bone told from its parent.
    fn skel_get_bonerel(&mut self) -> Result<(), RunError> {
        let place = self.bone_of_skeleton()?.map(|found| {
            let own = found.matrix(found.bone);
            let parent = match found.space {
                BoneSpace::Relative => None,
                BoneSpace::Absolute => found.parent(found.bone),
            };
            // FTE reads what is before the first bone for the parent of one that has none.
            // It multiplies the two the wrong way round (FTEBI-44.6), as ours does.
            parent.map_or(own, |parent| own.times(&found.matrix(parent).inverse()))
        });
        self.give_place_of(place.as_ref())
    }

    /// `PF_skel_get_boneabs`: a bone told from the model.
    fn skel_get_boneabs(&mut self) -> Result<(), RunError> {
        let place = self.bone_of_skeleton()?.map(|found| match found.space {
            BoneSpace::Absolute => found.matrix(found.bone),
            BoneSpace::Relative => {
                let mut place = BoneMatrix::IDENTITY;
                let mut next = Some(found.bone);
                while let Some(bone) = next {
                    place = found.matrix(bone).times(&place);
                    next = found.parent(bone).filter(|parent| *parent < bone);
                }
                place
            }
        });
        self.give_place_of(place.as_ref())
    }

    /// `PF_skel_set_bone`.
    fn skel_set_bone(&mut self) -> Result<(), RunError> {
        let new = bone_of(self.directions(PARM3)?, self.point(2)?);
        self.change_bone(|_| new)
    }

    /// Changes the bone that is parameter 1 of the skeleton that is parameter 0.
    fn change_bone(&mut self, change: impl Fn(&BoneMatrix) -> BoneMatrix) -> Result<(), RunError> {
        let (skeleton, bone) = (self.skeleton_of(0)?, self.bone_asked()?);
        if let (Some(skeleton), Some(bone)) = (skeleton, bone) {
            let one = bone..bone.saturating_add(1);
            let change = |_, bone: &mut BoneMatrix| *bone = change(bone);
            self.world().change_bones(&skeleton, one, change);
        }
        Ok(())
    }

    /// `PF_skel_premul_bone` and `PF_skel_postmul_bone`.
    fn skel_turn_bone(
        &mut self,
        turned: fn(&BoneMatrix, &BoneMatrix) -> BoneMatrix,
    ) -> Result<(), RunError> {
        let turn = bone_of(self.directions(PARM3)?, self.point(2)?);
        self.change_bone(|bone| turned(&turn, bone))
    }

    /// `PF_skel_premul_bones`.
    fn skel_premul_bones(&mut self) -> Result<(), RunError> {
        let turn = bone_of(self.directions(PARM4)?, self.point(PARM3)?);
        let (first, last) = (self.int_of(1)?, self.int_of(2)?);
        if let Some(skeleton) = self.skeleton_of(0)? {
            let range = bone_range(first, last, skeleton.count);
            let change = |_, bone: &mut BoneMatrix| *bone = turn.times(bone);
            self.world().change_bones(&skeleton, range, change);
        }
        Ok(())
    }

    /// `PF_skel_set_bone_world` (FTEBI-44.10): puts a bone at a place of the map.
    fn skel_set_bone_world(&mut self) -> Result<(), RunError> {
        let (n, bone) = (self.entity(0)?, self.bone_asked()?);
        let directions = if self.call().argc() == PARM4 {
            let [pitch, yaw, roll] = self.point(PARM3)?.get();
            let pitch = pitch * self.world().setting_named("r_meshpitch", -1.0);
            let (forward, right, up) = angle_vectors([pitch, yaw, roll]);
            [forward, right, up]
        } else {
            self.directions(PARM3)?
        };
        let place = bone_of(directions, self.point(2)?);
        let mut world = self.world();
        let id = SkeletonId(float_to_int(world.extra(n, "skeletonindex")));
        let (Some(skeleton), Some(bone)) = (world.server.fteqw.skeletons.get(id), bone) else {
            return Ok(());
        };
        if bone >= skeleton.count {
            return Ok(());
        }
        let parent = match skeleton.space {
            BoneSpace::Absolute => None,
            BoneSpace::Relative => {
                let model = world.model_of(&skeleton)?;
                let parent = model.as_ref().and_then(ModelFile::animated);
                let parent = parent.and_then(|model| model.bone_parent(bone));
                let shown = world.frame_state(n);
                parent.and_then(|parent| {
                    let model = model.as_ref()?.animated()?;
                    model.tag_place(parent, &shown.state())
                })
            }
        };
        let entity = world.entity_place(n)?;
        let parent = parent.map_or(entity, |parent| entity.times(&parent));
        let new = parent.inverse().times(&place);
        let one = bone..bone.saturating_add(1);
        world.change_bones(&skeleton, one, |_, bone| *bone = new);
        Ok(())
    }

    /// `PF_skel_copybones` (FTEBI-44.8).
    fn skel_copybones(&mut self) -> Result<(), RunError> {
        let id = self.skeleton_id(0)?;
        let (to, from) = (self.skeleton_of(0)?, self.skeleton_of(1)?);
        let (first, last) = (self.int_of(2)?, self.int_of(PARM3)?);
        let (Some(to), Some(from)) = (to, from) else {
            return Ok(());
        };
        let range = bone_range(first, last, to.count);
        let range = range.start..range.end.min(from.count);
        let mut world = self.world();
        let source = world.bones(&from);
        match (from.space, to.space) {
            (BoneSpace::Relative, BoneSpace::Absolute) => {
                let model = world.model_of(&from)?;
                let model = model.as_ref().and_then(ModelFile::animated);
                let Some(model) = model else {
                    return Ok(());
                };
                let mut bones = world.bones(&to);
                for n in range.start..range.end.min(model.bone_count(Places::Bones)) {
                    let own = source.get(n).copied().unwrap_or_default();
                    let parent = model.bone_parent(n);
                    let parent = parent.and_then(|parent| bones.get(parent));
                    let place = parent.map_or(own, |parent| parent.times(&own));
                    if let Some(bone) = bones.get_mut(n) {
                        *bone = place;
                    }
                }
                world.set_bones(&to, &bones);
                world.server.fteqw.skeletons.set(id, to);
            }
            // FTE leaves the bones as they are.
            (BoneSpace::Absolute, BoneSpace::Relative) => {}
            (BoneSpace::Relative, BoneSpace::Relative)
            | (BoneSpace::Absolute, BoneSpace::Absolute) => {
                world.change_bones(&to, range, |n, bone| {
                    *bone = source.get(n).copied().unwrap_or(*bone);
                });
            }
        }
        Ok(())
    }

    /// `PF_skel_delete` (FTEBI-44.2).
    fn skel_delete(&mut self) -> Result<(), RunError> {
        let id = self.skeleton_id(0)?;
        let now = self.server.fteqw.time;
        let skeletons = &mut self.server.fteqw.skeletons;
        if let Some(skeleton) = skeletons.get(id) {
            skeletons.set(
                id,
                Skeleton {
                    is_used: Use::Deleted(now),
                    model: 0,
                    ..skeleton
                },
            );
        }
        Ok(())
    }

    /// `PF_skel_mmap`: where a skeleton's bones are in the program's memory.
    fn skel_mmap(&mut self) -> Result<(), RunError> {
        let address = self.skeleton_of(0)?.map_or(0, |skeleton| skeleton.address);
        self.give_int(address.cast_signed())
    }

    /// `PF_skel_ragedit` of a server without a rigid body engine (FTEBI-44.12).
    fn skel_ragedit(&mut self) -> Result<(), RunError> {
        let (n, parent) = (self.entity(0)?, self.skeleton_of(2)?);
        if parent.is_none_or(|parent| parent.space == BoneSpace::Relative) {
            let id = SkeletonId(float_to_int(self.world().extra(n, "skeletonindex")));
            let said: &[u8] = match self.server.fteqw.skeletons.get(id) {
                Some(_) => b"PF_skel_ragedit: rigid body system not enabled\n",
                None => b"PF_skel_ragedit: invalid skeletal object\n",
            };
            self.call().developer_print(said);
        }
        self.give(0.0)
    }

    /// `PF_gettaginfo` (FTEBI-44.9): where a tag of an entity is in the map, through the entities
    /// that it is held by.
    fn gettaginfo(&mut self) -> Result<(), RunError> {
        let (mut n, mut tag) = (self.entity(0)?, self.int_of(1)?);
        let mut world = self.world();
        let own = world.tag_of(n, tag)?;
        let mut place = world.entity_place(n)?.times(&own);
        for _ in 0..LONGEST_CHAIN {
            let holder = world.extra_raw(n, "tag_entity");
            if holder == 0 {
                break;
            }
            n = world.edict_of(holder);
            // FTE looks for the same number in the first holder, and not for `tag_index`.
            let held = world.tag_of(n, tag)?;
            place = world.entity_place(n)?.times(&held.times(&place));
            tag = float_to_int(world.extra(n, "tag_index"));
        }
        self.give_place_of(Some(&place))
    }

    /// `PF_rotatevectorsbytag` (CSM-18.10): turns the program's directions as a tag of the entity
    /// is turned, and gives where the tag is.
    fn rotatevectorsbytag(&mut self) -> Result<(), RunError> {
        let (n, tag) = (self.entity(0)?, self.int_of(1)?);
        let mut world = self.world();
        let mut origin = world.vector(n, "origin");
        if let Some(BoneMatrix(rows)) = world.tag_known(n, tag)? {
            let scale = world.extra(n, "scale");
            let scale = if scale == 0.0 { 1.0 } else { scale };
            let [forward, right, up] = world.directions();
            let axes = [forward, -right, up];
            let [forward, left, up] = rows.map(|[x, y, z, _]| {
                let shares = axes.into_iter().zip([x, y, z]);
                shares.fold(Vec3::ZERO, |sum, (axis, share)| {
                    sum + axis * (share * scale)
                })
            });
            for (axis, [_, _, _, away]) in axes.into_iter().zip(rows) {
                origin += axis * (away * scale);
            }
            world.set_global_vector("v_forward", forward);
            world.set_global_vector("v_right", -left);
            world.set_global_vector("v_up", up);
        }
        self.read(|call| call.call().return_vector(origin.get()))
    }

    /// `PF_gettagindex`.
    fn gettagindex(&mut self) -> Result<(), RunError> {
        let (n, name) = (self.entity(0)?, self.text(1)?);
        if name.is_empty() {
            return self.give(0.0);
        }
        let mut world = self.world();
        let index = float_to_int(world.float(n, "modelindex"));
        let model = world.model_file(index)?;
        let model = model.as_ref().and_then(ModelFile::animated);
        self.give_bone(model.and_then(|model| model.tag_named(&name, 0)))
    }

    /// `PF_setattachment` (FTEBI-44.11): has an entity held at a tag of another.
    fn setattachment(&mut self) -> Result<(), RunError> {
        let (held, holder, name) = (self.entity(0)?, self.entity(1)?, self.text(2)?);
        let mut world = self.world();
        let mut tag = 0;
        if holder != 0 && !name.is_empty() {
            let index = float_to_int(world.float(holder, "modelindex"));
            let model = world.model_file(index)?;
            let found = model.as_ref().and_then(ModelFile::animated);
            let found = found.and_then(|model| model.tag_named(&name, 0));
            tag = found
                .and_then(|tag| i32::try_from(tag).ok()?.checked_add(1))
                .unwrap_or(0);
            if tag == 0 {
                let name = String::from_utf8_lossy(&name);
                let asked =
                    format!("setattachment(edict {held}, edict {holder}, string \"{name}\")");
                let said = match model {
                    Some(_) => {
                        let names = world
                            .server
                            .builtins
                            .engine()
                            .precache_names(Precache::Model);
                        let file = usize::try_from(index)
                            .ok()
                            .and_then(|index| names.get(index));
                        let file = file.map_or("", String::as_str);
                        format!(
                            "{asked}: tried to find tag named \"{name}\" on entity {holder} \
                             (model \"{file}\") but could not find it\n"
                        )
                    }
                    None => format!("{asked}: Couldn't load model\n"),
                };
                world.con_dprintf(said.as_bytes())?;
            }
        }
        let holder = self.whole(1)?;
        let mut world = self.world();
        world.set_extra_slot(held, "tag_entity", Slot::from_i32(holder));
        world.set_extra(held, "tag_index", int_to_float(tag));
        Ok(())
    }
}

/// A bone of a skeleton, with the others.
struct FoundBone {
    bones: Vec<BoneMatrix>,
    model: Option<ModelFile>,
    space: BoneSpace,
    bone: usize,
}

impl FoundBone {
    fn matrix(&self, bone: usize) -> BoneMatrix {
        self.bones.get(bone).copied().unwrap_or_default()
    }

    fn parent(&self, bone: usize) -> Option<usize> {
        let model = self.model.as_ref()?.animated()?;
        model.bone_parent(bone)
    }
}

/// A part of a bone's matrix: every number is 0, and not -0, when nothing of it is left.
fn scaled(bone: &BoneMatrix, part: f32) -> BoneMatrix {
    if part == 0.0 {
        BoneMatrix::default()
    } else {
        bone.weighed(part)
    }
}

/// A part of a bone's matrix and a part of another's.
fn combined(bone: &BoneMatrix, kept: f32, new: &BoneMatrix, added: f32) -> BoneMatrix {
    let new = scaled(new, added);
    if kept == 0.0 {
        new
    } else {
        scaled(bone, kept).plus(&new)
    }
}
