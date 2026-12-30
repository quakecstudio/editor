// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, ParseFrameInfo, Mod_ParseModelEvents, Mod_InsertEvent, Mesh_HandleFramegroupsFile

//! The files beside a model that say what its animations are (FTEMDL-5): `NAME.framegroups` and
//! `NAME.events`.

use core::ops::Range;

use qs_bytes::atof::atof;
use qs_bytes::integer::{strtoll, strtoull};
use qs_bytes::json::Json;

use super::messages::Severity;
use super::reading::{Loader, Words, atoi};
use super::{AliasModel, Animation, Message, ModelEvent, Repeats, int_as_float, shortened};
use crate::mdl::make::single;

/// `MAX_FRAMEINFO_POSES`: the most poses that are listed one by one.
const MOST_LISTED: usize = 256;
/// The rate of a group that does not have one, and of one whose rate is not over 0.
const USUAL_RATE: f64 = 20.0;
const STOPPED_RATE: f32 = 10.0;

/// Which poses of a model an animation is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Chosen {
    Run { first: i32, count: i32 },
    Listed(Vec<u32>),
}

/// `frameinfo_t`: an animation as a `.framegroups` file has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    pub(super) chosen: Chosen,
    pub(super) name: Vec<u8>,
    pub(super) repeats: Repeats,
    pub(super) rate: f32,
    pub(super) action: i32,
    pub(super) action_weight: f32,
    pub(super) events: Vec<ModelEvent>,
}

impl Group {
    /// The animation, of `poses`.
    pub(super) fn into_animation(self, poses: Vec<usize>) -> Animation {
        Animation {
            name: self.name,
            poses,
            repeats: self.repeats,
            rate: self.rate,
            action: self.action,
            action_weight: self.action_weight,
            events: self.events,
            ..Animation::default()
        }
    }

    /// Its first pose, and how many it has. A list of poses counts from the first of the model.
    pub(super) fn run(&self) -> (i32, i32) {
        match &self.chosen {
            Chosen::Run { first, count } => (*first, *count),
            Chosen::Listed(poses) => (0, i32::try_from(poses.len()).unwrap_or(i32::MAX)),
        }
    }

    /// Whether its poses are listed one by one.
    pub(super) const fn is_listed(&self) -> bool {
        matches!(self.chosen, Chosen::Listed(_))
    }

    /// Its poses, of a model that has `count`. One that the model does not have is not among them.
    pub(super) fn poses_of(&self, count: usize) -> Vec<usize> {
        match &self.chosen {
            Chosen::Run { .. } => self.run_within(count).collect(),
            Chosen::Listed(poses) => poses
                .iter()
                .filter_map(|pose| usize::try_from(*pose).ok())
                .filter(|pose| *pose < count)
                .collect(),
        }
    }

    /// The run of its poses in a model that has `count`: those past the last are not taken.
    pub(super) fn run_within(&self, count: usize) -> Range<usize> {
        let (first, wanted) = self.run();
        let first = usize::try_from(first)
            .unwrap_or(0)
            .min(count.saturating_sub(1));
        let wanted = usize::try_from(wanted).unwrap_or(0);
        first..first.saturating_add(wanted).min(count)
    }

    /// A group of the `framegroups` of a JSON file.
    fn from_json(json: &Json, usual_name: Vec<u8>) -> Self {
        let integer = |name: &str, otherwise: i32| {
            let value = json.child(name.as_bytes()).and_then(Json::integer);
            value.map_or(otherwise, low_bits)
        };
        let number = |name: &str, otherwise: f64| {
            let value = json.child(name.as_bytes());
            single(value.map_or(otherwise, Json::number))
        };
        let listed: Vec<u32> = json
            .child(b"poses")
            .into_iter()
            .flat_map(|poses| &poses.children)
            .take(MOST_LISTED)
            .map(|pose| low_bits_unsigned(pose.unsigned().unwrap_or(0)))
            .collect();
        let rate = number("fps", USUAL_RATE);
        let rate = if rate <= 0.0 { STOPPED_RATE } else { rate };
        let mut animation = Animation::default();
        for event in json
            .child(b"events")
            .into_iter()
            .flat_map(|all| &all.children)
        {
            let value = |name: &[u8]| event.child(name).map(Json::number);
            let pose = value(b"pose").unwrap_or(0.0) / f64::from(rate);
            animation.add_event(ModelEvent {
                time: single(value(b"timestamp").unwrap_or(pose)),
                code: event
                    .child(b"code")
                    .and_then(Json::integer)
                    .map_or(0, low_bits),
                data: event.child(b"value").map_or_default(Json::text),
            });
        }
        let is_looped = json.child(b"loop").and_then(Json::unsigned).unwrap_or(0) != 0;
        Self {
            chosen: if listed.is_empty() {
                Chosen::Run {
                    first: integer("firstpose", 0),
                    count: integer("numposes", 1),
                }
            } else {
                Chosen::Listed(listed)
            },
            name: shortened(&json.child(b"name").map_or(usual_name, Json::text)),
            repeats: Repeats::from(is_looped),
            rate,
            action: integer("action", -1),
            action_weight: number("actionweight", 0.0),
            events: animation.events,
        }
    }

    /// A line of a file that is no JSON: `first count rate loop [name [action [weight]]]`. `None`
    /// for one without poses or a rate. `n` is how many groups are before it.
    fn from_line(line: &[u8], n: usize) -> Option<Self> {
        let mut words = Words::new(line);
        let first = words.word();
        let listed: Vec<u32> = if first.contains(&b',') {
            first
                .split(|byte| *byte == b',')
                .take_while(|pose| !pose.is_empty())
                .take(MOST_LISTED)
                .map(|pose| atoi(pose).cast_unsigned())
                .collect()
        } else {
            Vec::new()
        };
        let count = words.int();
        let rate = words.float();
        let looped = words.word();
        let is_looped = matches!(looped.as_slice(), b"true" | b"yes" | b"on") || atoi(&looped) != 0;
        let name = words
            .next()
            .unwrap_or_else(|| format!("groupified_{n}_anim").into_bytes());
        let action = words.next().map_or(-1, |word| atoi(&word));
        let action_weight = words.next().map_or(0, |word| atoi(&word));
        let has_poses = !listed.is_empty() || count != 0;
        (has_poses && rate != 0.0).then(|| Self {
            chosen: if listed.is_empty() {
                Chosen::Run {
                    first: atoi(&first),
                    count,
                }
            } else {
                Chosen::Listed(listed)
            },
            name: shortened(&name),
            repeats: Repeats::from(is_looped),
            rate,
            action,
            action_weight: int_as_float(action_weight),
            events: Vec::new(),
        })
    }
}

/// What a `.framegroups` file has.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Groups {
    pub(super) groups: Vec<Group>,
    /// The model's flags, when the file has them.
    pub(super) flags: Option<u32>,
}

impl Loader<'_> {
    /// `ParseFrameInfo`: the animations of `NAME.framegroups`, empty when there is no such file.
    pub(super) fn framegroups(&self) -> Groups {
        let Some(file) = self.file_beside(".framegroups") else {
            return Groups::default();
        };
        if let Some(json) = Json::parse(&file) {
            let groups = json.child(b"framegroups").into_iter();
            return Groups {
                groups: groups
                    .flat_map(|groups| &groups.children)
                    .enumerate()
                    .map(|(n, group)| {
                        let name = format!("{}.framegroups[{n}]", self.name);
                        Group::from_json(group, name.into_bytes())
                    })
                    .collect(),
                flags: json
                    .child(b"modelflags")
                    .and_then(Json::unsigned)
                    .map(low_bits_unsigned),
            };
        }
        let mut groups = Vec::new();
        for line in lines(&file) {
            groups.extend(Group::from_line(line, groups.len()));
        }
        Groups {
            groups,
            flags: None,
        }
    }

    /// `Mod_ParseModelEvents`: adds the events of `NAME.events`, whose lines are
    /// `animation pose code data`.
    pub(super) fn read_events(&mut self, model: &mut AliasModel) {
        let Some(file) = self.file_beside(".events") else {
            return;
        };
        for line in lines(&file) {
            let mut words = Words::new(line);
            let (animation, _) = strtoull(&words.word());
            let pose = single(atof(&words.word()));
            let (code, _) = strtoll(&words.word());
            let data = words.word();
            let animation = usize::try_from(low_bits_unsigned(animation)).ok();
            let animation = animation.and_then(|n| model.animations.get_mut(n));
            match animation {
                Some(animation) => {
                    let time = pose / animation.rate;
                    animation.add_event(ModelEvent {
                        time,
                        code: low_bits(code),
                        data,
                    });
                }
                None => self.say(Message::new(
                    Severity::Plain,
                    "Mod_InsertEvent: invalid frame index",
                )),
            }
        }
    }

    /// `Mesh_HandleFramegroupsFile`: puts the animations of a `.framegroups` file in place of the
    /// model's own. A pose is counted through all of the model's animations. An animation ends at
    /// a pose that the model does not have.
    pub(super) fn regroup(&self, model: &mut AliasModel) {
        let Groups { groups, flags } = self.framegroups();
        if groups.is_empty() {
            return;
        }
        model.flags = flags.unwrap_or(model.flags);
        let own: Vec<usize> = model
            .animations
            .iter()
            .flat_map(|animation| animation.poses.iter().copied())
            .collect();
        let numbered = |pose: u32| own.get(usize::try_from(pose).ok()?).copied();
        model.animations = groups
            .into_iter()
            .map(|group| {
                let poses = match &group.chosen {
                    Chosen::Listed(poses) => {
                        poses.iter().map_while(|pose| numbered(*pose)).collect()
                    }
                    Chosen::Run { first, count } => {
                        let first = first.cast_unsigned();
                        (0..count.cast_unsigned())
                            .map_while(|n| numbered(first.wrapping_add(n)))
                            .collect()
                    }
                };
                group.into_animation(poses)
            })
            .collect();
    }
}

/// The lines of a file, up to a 0 or an empty rest.
fn lines(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    let text = file.split(|byte| *byte == 0).next().unwrap_or_default();
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    text.split(|byte| *byte == b'\n')
        .filter(move |_| !text.is_empty())
}

/// The low half of a number, which is what C keeps of it in an `int`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEMDL-5.3: C stores a `qintptr_t` in an `int`, which keeps its low 32 bits"
)]
const fn low_bits(number: i64) -> i32 {
    number as i32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "spec FTEMDL-5.3: C stores a `quintptr_t` in an `unsigned int`, which keeps its low 32 bits"
)]
const fn low_bits_unsigned(number: u64) -> u32 {
    number as u32
}
