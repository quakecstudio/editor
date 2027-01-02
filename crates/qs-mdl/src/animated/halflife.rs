// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, Mod_LoadHLModel, HLMDL_FrameForAction, HLMDL_GetModelEvent, HLMDL_GetBoneParent, HLMDL_GetBoneName, HLMDL_GetAttachment, HLMDL_FrameInfoForNum

//! Half-Life's models (FTEMDL-14). Their animations stay as the file has them, and the bones of a
//! pose are worked out each time.

mod mesh;
mod pose;

use qs_units::{Bounds, Vec3};

pub use mesh::{HalfLifeMesh, HalfLifeTexture, TextureFlags};
use pose::Tracks;
pub use pose::turn_between;

use super::bones::{BoneMatrix, BoneSpace, MAX_BONES};
use super::messages::{Message, ModelError, Severity};
use super::reading::{Bytes, Loader, bytes_at, file_name, record, without_extension};
use super::{AnimationInfo, FrameState, MAX_CONTROLLERS, ModelEvent, Repeats, int_as_float, whole};

/// The version of every file.
const VERSION: i32 = 10;
/// Where the header's version is, and the first of its lists: after it are `name`, `filesize`,
/// five vectors and `flags`.
const VERSION_AT: usize = 4;
const LISTS_AT: usize = 140;
/// The size of `char name[32]` and of a name of 64.
const SHORT_NAME: usize = 32;
const LONG_NAME: usize = 64;
/// The sizes of the file's records.
const BONE: usize = 112;
const CONTROLLER: usize = 24;
const HITBOX: usize = 32;
const SEQUENCE: usize = 176;
const EVENT: usize = 76;
const GROUP: usize = 104;
const ATTACHMENT: usize = 88;
/// What is in a sequence between the fields that are read.
const BEFORE_BLENDS: usize = 60;
const BEFORE_GROUP: usize = 28;
/// How many numbers move a bone: a place and three angles.
const PARTS: usize = 6;
/// The first bytes of a file of animations.
const ANIMATIONS: &[u8] = b"IDSQ";
/// What a place without a name is called.
const UNNAMED: &[u8] = b"Unnamed Attachment";

/// A part of the header: how many records, and where they are.
#[derive(Clone, Copy)]
struct List {
    count: usize,
    at: usize,
}

impl List {
    fn read(file: &mut Bytes<'_>) -> Result<Self, ModelError> {
        Ok(Self {
            count: file.size()?,
            at: file.size()?,
        })
    }

    /// Reads each record, of `size` bytes.
    fn each<T>(
        self,
        bytes: &[u8],
        size: usize,
        mut one: impl FnMut(&mut Bytes<'_>) -> Result<T, ModelError>,
    ) -> Result<Vec<T>, ModelError> {
        (0..self.count)
            .map(|n| one(&mut bytes_at(bytes, record(self.at, n, size))))
            .collect()
    }
}

/// `hlmdl_header_t`.
struct Header {
    bones: List,
    controllers: List,
    hitboxes: List,
    sequences: List,
    groups: List,
    textures: List,
    /// How many textures a skin has, how many skins there are, and where they are.
    skin_size: usize,
    skins: List,
    parts: List,
    attachments: List,
}

impl Header {
    fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        let file = &mut bytes_at(bytes, LISTS_AT);
        let (bones, controllers) = (List::read(file)?, List::read(file)?);
        let (hitboxes, sequences) = (List::read(file)?, List::read(file)?);
        let (groups, textures) = (List::read(file)?, List::read(file)?);
        let _external = file.int()?;
        let (skin_size, skins) = (file.size()?, List::read(file)?);
        Ok(Self {
            bones,
            controllers,
            hitboxes,
            sequences,
            groups,
            textures,
            skin_size,
            skins,
            parts: List::read(file)?,
            attachments: List::read(file)?,
        })
    }
}

/// `hlmdl_bone_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct HalfLifeBone {
    pub name: Vec<u8>,
    pub parent: Option<usize>,
    /// The controller that is added to each part, by its place in the model's list.
    controllers: [i32; PARTS],
    /// Where the bone is before an animation moves it.
    values: [f32; PARTS],
    scales: [f32; PARTS],
}

/// The file of each group of animations and where the group starts in it; `None` for one whose file
/// is missing.
type GroupPlaces = Vec<Option<[usize; 2]>>;

/// `hlmdl_attachment_t`: a place that another model is held at.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: Vec<u8>,
    bone: usize,
    place: Vec3,
}

/// `hlmdl_bonecontroller_t`: how a number that a program gives turns or moves a bone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Controller {
    kind: i32,
    range: [f32; 2],
    /// Which of the entity's numbers it is.
    number: usize,
}

/// `hlmdl_hitbox_t`: the box around a bone, which a shot may hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitbox {
    pub bone: usize,
    /// What a program is told that it hit.
    pub body: i32,
    pub bounds: Bounds,
}

/// `hlmdl_sequencelist_t`: an animation.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    pub name: Vec<u8>,
    /// Poses in a second.
    rate: f32,
    repeats: Repeats,
    action: i32,
    action_weight: i32,
    events: Vec<ModelEvent>,
    poses: i32,
    /// How many ways of aiming it has.
    blends: i32,
    /// Where what moves its bones is.
    tracks: Option<Tracks>,
}

/// A Half-Life model.
#[derive(Clone, Debug, PartialEq)]
pub struct HalfLifeModel {
    pub bones: Vec<HalfLifeBone>,
    pub attachments: Vec<Attachment>,
    pub sequences: Vec<Sequence>,
    pub hitboxes: Vec<Hitbox>,
    pub meshes: Vec<HalfLifeMesh>,
    pub textures: Vec<HalfLifeTexture>,
    /// Which texture each mesh's place in a skin stands for, for each skin.
    pub skins: Vec<Vec<usize>>,
    controllers: Vec<Controller>,
    /// The model's file, then those of its animations.
    files: Vec<Vec<u8>>,
}

impl Loader<'_> {
    pub(super) fn read_half_life(&mut self, bytes: &[u8]) -> Result<HalfLifeModel, ModelError> {
        let version = bytes_at(bytes, VERSION_AT).int()?;
        if version != VERSION {
            return Err(ModelError::error_about(
                "Cannot load halflife model {} - unknown version {?}",
                version.to_string(),
            ));
        }
        let header = Header::read(bytes)?;
        if header.controllers.count > MAX_CONTROLLERS {
            return Err(ModelError::error_about(
                "Cannot load model {} - too many controllers {?}",
                header.controllers.count.to_string(),
            ));
        }
        if header.bones.count > MAX_BONES {
            return Err(ModelError::error_about(
                "Cannot load model {} - too many bones {?}",
                header.bones.count.to_string(),
            ));
        }
        let mut n = 0;
        let bones = header.bones.each(bytes, BONE, |file| {
            let bone = HalfLifeBone::read(file, n)?;
            n = n.saturating_add(1);
            Ok(bone)
        })?;
        let (files, animations) = self.animation_files(bytes, header.groups)?;
        let sequences = header.sequences.each(bytes, SEQUENCE, |file| {
            Sequence::read(file, bytes, &animations)
        })?;

        // A model without textures has them in another file, `NAMEt.mdl`.
        let outside = if header.textures.count == 0 {
            self.file(&[without_extension(self.name), "t.mdl"].concat())
        } else {
            None
        };
        let outside = outside.filter(|file| {
            bytes_at(file, VERSION_AT)
                .int()
                .is_ok_and(|version| version == VERSION)
        });
        let picture_file = outside.as_deref().unwrap_or(bytes);
        let pictures = Header::read(picture_file)?;
        Ok(HalfLifeModel {
            attachments: header.attachments.each(bytes, ATTACHMENT, |file| {
                let (name, _unknown) = (file.name(SHORT_NAME)?, file.int()?);
                Ok(Attachment {
                    name: if name.is_empty() {
                        UNNAMED.to_vec()
                    } else {
                        name
                    },
                    bone: file.size()?,
                    place: file.vector()?,
                })
            })?,
            hitboxes: header.hitboxes.each(bytes, HITBOX, |file| {
                Ok(Hitbox {
                    bone: file.size()?,
                    body: file.int()?,
                    bounds: Bounds::new(file.vector()?, file.vector()?),
                })
            })?,
            controllers: header.controllers.each(bytes, CONTROLLER, |file| {
                let (_name, kind) = (file.int()?, file.int()?);
                let range = [file.float()?, file.float()?];
                let _unknown = file.int()?;
                Ok(Controller {
                    kind,
                    range,
                    number: file.size()?,
                })
            })?,
            meshes: mesh::read_meshes(bytes, header.parts, bones.len())?,
            textures: mesh::read_textures(picture_file, pictures.textures)?,
            skins: mesh::read_skins(picture_file, pictures.skin_size, pictures.skins)?,
            bones,
            sequences,
            files,
        })
    }

    /// The files that have the animations, and for each group of them which of the files it is in
    /// and where it starts. FTE stops the game when it shows an animation whose file is missing.
    fn animation_files(
        &mut self,
        bytes: &[u8],
        groups: List,
    ) -> Result<(Vec<Vec<u8>>, GroupPlaces), ModelError> {
        let mut files = vec![bytes.to_vec()];
        let groups = groups.each(bytes, GROUP, |file| {
            let _label = file.name(SHORT_NAME)?;
            let name = file.name(LONG_NAME)?;
            let _cache = file.int()?;
            Ok((name, file.size()?))
        })?;
        let mut found = Vec::new();
        for (name, at) in groups {
            if name.is_empty() {
                found.push(Some([0, at]));
                continue;
            }
            let file = self.file(&file_name(&name)).filter(|file| {
                let version = bytes_at(file, VERSION_AT).int();
                file.starts_with(ANIMATIONS) && version.is_ok_and(|version| version == VERSION)
            });
            found.push(file.map(|file| {
                files.push(file);
                [files.len().saturating_sub(1), 0]
            }));
            if found.last() == Some(&None) {
                self.say(Message::new(Severity::Error, "Unable to load {?}").about(name));
            }
        }
        Ok((files, found))
    }
}

impl HalfLifeBone {
    fn read(file: &mut Bytes<'_>, n: usize) -> Result<Self, ModelError> {
        let name = file.name(SHORT_NAME)?;
        let (parent, _unknown) = (file.int()?, file.int()?);
        let mut bone = Self {
            name,
            parent: usize::try_from(parent).ok().filter(|parent| *parent < n),
            controllers: [0; PARTS],
            values: [0.0; PARTS],
            scales: [0.0; PARTS],
        };
        for controller in &mut bone.controllers {
            *controller = file.int()?;
        }
        for number in bone.values.iter_mut().chain(&mut bone.scales) {
            *number = file.float()?;
        }
        Ok(bone)
    }
}

impl Sequence {
    fn read(
        file: &mut Bytes<'_>,
        bytes: &[u8],
        groups: &[Option<[usize; 2]>],
    ) -> Result<Self, ModelError> {
        let name = file.name(SHORT_NAME)?;
        let rate = file.float()?;
        let is_looped = file.int()? != 0;
        let (action, action_weight) = (file.int()?, file.int()?);
        let events = List::read(file)?;
        let poses = file.int()?;
        file.take(BEFORE_BLENDS)?;
        let (blends, at) = (file.int()?, file.size()?);
        file.take(BEFORE_GROUP)?;
        let group = groups.get(file.size()?).copied().flatten();
        Ok(Self {
            name,
            rate,
            repeats: Repeats::from(is_looped),
            action,
            action_weight,
            events: events.each(bytes, EVENT, |file| {
                let (pose, code, _unknown) = (file.int()?, file.int()?, file.int()?);
                Ok(ModelEvent {
                    time: int_as_float(pose) / rate,
                    code,
                    data: file.name(LONG_NAME)?,
                })
            })?,
            poses,
            blends,
            tracks: group.map(|[file, start]| Tracks {
                file,
                at: start.saturating_add(at),
            }),
        })
    }
}

impl HalfLifeModel {
    /// A sequence. A number that is none of the model's is its first.
    fn sequence(&self, n: i32) -> Option<&Sequence> {
        let known = usize::try_from(n).ok().and_then(|n| self.sequences.get(n));
        known.or_else(|| self.sequences.first())
    }

    /// An attachment. They are counted after the bones.
    fn attachment(&self, tag: usize) -> Option<&Attachment> {
        self.attachments.get(tag.checked_sub(self.bones.len())?)
    }

    /// `HLMDL_GetBoneParent`.
    pub(super) fn parent(&self, bone: usize) -> Option<usize> {
        match self.bones.get(bone) {
            Some(bone) => bone.parent,
            None => Some(self.attachment(bone)?.bone),
        }
    }

    /// `HLMDL_GetBoneName`.
    pub(super) fn bone_name(&self, bone: usize) -> Option<&[u8]> {
        match self.bones.get(bone) {
            Some(bone) => Some(&bone.name),
            None => Some(&self.attachment(bone)?.name),
        }
    }

    /// The part of `Mod_GetTag` for these models: a bone or an attachment, told from the model.
    pub(super) fn tag_place(&self, tag: usize, state: &FrameState<'_>) -> Option<BoneMatrix> {
        let shown;
        let bones = match state.placed {
            Some(placed) => {
                let place = placed.bones.get(tag)?;
                if placed.space == BoneSpace::Absolute {
                    return Some(*place);
                }
                placed.bones
            }
            None => {
                shown = self.relations(state);
                shown.as_slice()
            }
        };
        let matrix = |bone: usize| bones.get(bone).copied();
        let parent = |bone: usize| self.bones.get(bone)?.parent;
        if tag < bones.len() {
            return Some(super::chained(BoneMatrix::IDENTITY, tag, matrix, parent));
        }
        let attachment = self.attachment(tag)?;
        let place = BoneMatrix::from_columns(BoneMatrix::IDENTITY.columns(), attachment.place);
        Some(super::chained(place, attachment.bone, matrix, parent))
    }

    /// `HLMDL_FrameForAction`. The weights are whole numbers, and so is what is left of `chance`.
    pub(super) fn sequence_for_action(&self, action: i32, chance: f32) -> Option<usize> {
        let with = || {
            let all = self.sequences.iter().enumerate();
            all.filter(|(_, sequence)| sequence.action == action)
        };
        let total = with().fold(0_i32, |sum, (_, known)| {
            sum.wrapping_add(known.action_weight)
        });
        let mut left = whole(int_as_float(total) * chance);
        for (n, sequence) in with() {
            if left <= sequence.action_weight {
                return Some(n);
            }
            left = left.wrapping_sub(sequence.action_weight);
        }
        None
    }

    /// `HLMDL_GetModelEvent`.
    pub(super) fn event(&self, sequence: i32, n: i32) -> Option<ModelEvent> {
        let sequence = self.sequences.get(usize::try_from(sequence).ok()?)?;
        sequence.events.get(usize::try_from(n).ok()?).cloned()
    }

    /// `HLMDL_FrameInfoForNum`. The last pose of an animation is its first again, so it takes no
    /// time.
    pub(super) fn info(&self, n: i32) -> Option<AnimationInfo<'_>> {
        let sequence = self.sequence(n)?;
        Some(AnimationInfo {
            name: &sequence.name,
            poses: usize::try_from(sequence.poses).unwrap_or_default(),
            duration: int_as_float(sequence.poses.wrapping_sub(1)) / sequence.rate,
            repeats: sequence.repeats,
            action: sequence.action,
        })
    }
}
