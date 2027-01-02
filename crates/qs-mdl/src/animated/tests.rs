// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the models that FTEQW reads. The files are of `docs/spec/vectors/fte-server/models/`,
//! which `make.py` writes.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failure is the assertion failing"
)]

use std::fs;
use std::path::PathBuf;

use qs_units::Axis;

use super::*;

/// How far apart two numbers may be that a format rounds.
const CLOSE: f32 = 0.002;
/// How many bones and poses the models have.
const BONES: usize = 3;
const POSES: usize = 4;
/// The corners of the solid that every file has.
const PLACES: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [8.0, 0.0, 0.0],
    [0.0, 8.0, 0.0],
    [0.0, 0.0, 16.0],
];

fn file(name: &str) -> Option<Vec<u8>> {
    let folder =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec/vectors/fte-server/models");
    fs::read(folder.join(name.strip_prefix("models/")?)).ok()
}

/// Reads a model's file as FTE does, and what is printed of it.
fn loaded(name: &str) -> (AnimatedModel, Vec<String>) {
    let name = format!("models/{name}");
    let loaded = AnimatedModel::read(&name, &file(&name).unwrap(), &file)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let printed = loaded.messages.iter().map(|message| message.line(&name));
    let printed = printed.map(|line| String::from_utf8(line).unwrap());
    (loaded.model, printed.collect())
}

fn alias(name: &str) -> AliasModel {
    match loaded(name).0 {
        AnimatedModel::Alias(model) => model,
        AnimatedModel::HalfLife(_) => panic!("{name} is no Half-Life model"),
    }
}

/// Where the vertices of a model's first surface are in its first pose.
fn places(model: &AliasModel) -> Vec<Vec3> {
    let vertices = model.vertices_shown(&model.surfaces[0], None).unwrap();
    vertices.into_iter().map(|vertex| vertex.place).collect()
}

/// The state of an entity that shows an animation at a time.
fn showing(animation: i32, time: f32) -> FrameState<'static> {
    let mut state = FrameState::default();
    state.regular.blends[0] = Blend {
        animation,
        time,
        weight: 1.0,
    };
    state
}

fn is_near(a: &BoneMatrix, b: &BoneMatrix) -> bool {
    let pairs = a.0.iter().flatten().zip(b.0.iter().flatten());
    pairs.into_iter().all(|(a, b)| (a - b).abs() < CLOSE)
}

// spec FTEMDL-11.1: a bone's place and turn in each pose, as `make.py` has them.
#[test]
fn an_iqm_model_has_its_poses() {
    let model = alias("bones.iqm");
    // The poses, and the base pose after them.
    assert_eq!(model.poses.len(), POSES + 1);
    let bones: Vec<_> = (model.skeleton.0.iter())
        .map(|bone| (bone.name.as_slice(), bone.parent))
        .collect();
    assert_eq!(
        bones,
        [
            (b"root".as_slice(), None),
            (b"arm", Some(0)),
            (b"hand", Some(1))
        ]
    );
    for (n, pose) in (0_u8..).zip(&model.poses[..POSES]) {
        let n = f32::from(n);
        let wanted = [
            (Vec3::new(n, 0.0, 4.0), Axis::Z, 30.0),
            (Vec3::new(6.0 + n, 0.0, -n), Axis::Y, 45.0),
            (Vec3::new(5.0 + n, 1.0, -2.0 * n), Axis::X, 60.0),
        ];
        assert_eq!(pose.len(), BONES);
        for (bone, (place, axis, degrees)) in pose.iter().zip(wanted) {
            let half = ((degrees + 20.0 * n) / 2.0).to_radians();
            let mut turn = Vec3::ZERO;
            turn[axis] = half.sin();
            let [x, y, z] = turn.get();
            let wanted = BoneMatrix::turned(place, [x, y, z, half.cos()], Vec3::splat(1.0));
            assert!(is_near(bone, &wanted), "{bone:?} for {wanted:?}");
        }
    }
}

// spec FTEMDL-1.3, FTEMDL-4.5: vertices that bones pull are where the file's solid is when the
// bones are in the base pose, and so are those that no bones pull.
#[test]
fn the_base_pose_has_the_solid() {
    for name in ["bones.iqm", "solid.iqm"] {
        let model = alias(name);
        let surface = &model.surfaces[0];
        let vertices = model.vertices_shown(surface, None).unwrap();
        let places: Vec<_> = vertices.iter().map(|vertex| vertex.place).collect();
        assert_eq!(places.len(), PLACES.len(), "{name}");
        for (place, wanted) in places.iter().zip(PLACES) {
            let apart = (*place - Vec3::from(wanted)).length();
            assert!(apart < CLOSE, "{name}: {place:?} for {wanted:?}");
        }
        assert_eq!(surface.texture_places.len(), PLACES.len(), "{name}");
        assert_eq!(surface.triangles.len(), PLACES.len(), "{name}");
        assert_eq!(surface.skins.len(), 1, "{name}");
    }
}

// spec FTEBI-46.5: what nothing can move is an IQM without bones.
#[test]
fn only_a_model_without_bones_is_fixed() {
    assert_eq!(alias("solid.iqm").build, Build::Fixed);
    for name in ["bones.iqm", "quake.mdl"] {
        assert_eq!(alias(name).build, Build::Moving, "{name}");
    }
}

// spec FTEBI-46.3: without bones a model shows one whole pose; what bones move is in its base pose
// when nothing is shown.
#[test]
fn a_model_shows_a_pose() {
    let quake = alias("quake.mdl");
    let surface = &quake.surfaces[0];
    let first =
        |state: Option<&FrameState<'_>>| quake.vertices_shown(surface, state).unwrap()[0].place;
    let Vertices::Posed(poses) = &surface.vertices else {
        panic!("it has no bones");
    };
    // The fourth animation is a group of two poses, from the fourth on.
    let rate = quake.animations[3].rate;
    assert_eq!(first(None), poses[0][0].place);
    assert_eq!(first(Some(&showing(3, 0.9 / rate))), poses[3][0].place);
    assert_eq!(first(Some(&showing(3, 1.1 / rate))), poses[4][0].place);
    let bones = alias("bones.iqm");
    let places = |state: Option<&FrameState<'_>>| {
        let places = bones.vertices_shown(&bones.surfaces[0], state);
        places.unwrap()
    };
    assert_ne!(places(Some(&showing(1, 0.0))), places(None));
}

// spec FTEMDL-2.5: bones that show nothing leave the vertices alone, and what a program placed is
// shown in place of an animation.
#[test]
fn bones_that_a_program_places() {
    let model = alias("bones.iqm");
    assert_eq!(model.bone_place(0, &FrameState::default()), None);
    let bones = vec![quarter(Vec3::ZERO); BONES];
    let mut state = showing(1, 0.0);
    state.placed = Some(PlacedBones {
        bones: &bones,
        space: BoneSpace::Absolute,
    });
    let place = model.bone_place(2, &state).unwrap();
    assert!(is_near(&place, &bones[2]));
    state.placed = Some(PlacedBones {
        bones: &bones,
        space: BoneSpace::Relative,
    });
    // Three quarters of a turn.
    let [forward, ..] = model.bone_place(2, &state).unwrap().columns();
    assert!((forward - Vec3::new(0.0, -1.0, 0.0)).length() < CLOSE);
}

/// Reads a model whose files are changed: each of `files` is in place of the one of its name.
fn read_with(name: &str, files: &[(&str, Vec<u8>)]) -> Result<Loaded, String> {
    let open = |name: &str| {
        let changed = files.iter().find(|(other, _)| *other == name);
        changed
            .map(|(_, bytes)| bytes.clone())
            .or_else(|| file(name))
    };
    AnimatedModel::read(name, &open(name).unwrap(), &open).map_err(|error| line(&error.line(name)))
}

fn line(line: &[u8]) -> String {
    String::from_utf8(line.to_vec()).unwrap()
}

fn alias_with(name: &str, files: &[(&str, Vec<u8>)]) -> (AliasModel, Vec<String>) {
    let loaded = read_with(name, files).unwrap();
    let printed = loaded.messages.iter().map(|message| message.line(name));
    let printed = printed.map(|printed| line(&printed)).collect();
    match loaded.model {
        AnimatedModel::Alias(model) => (model, printed),
        AnimatedModel::HalfLife(_) => panic!("{name} is no Half-Life model"),
    }
}

/// A model of `models/` with the numbers at some places changed.
fn patched(name: &str, numbers: &[(usize, [u8; 4])]) -> Vec<u8> {
    let mut bytes = file(name).unwrap();
    for (at, number) in numbers {
        bytes[*at..][..4].copy_from_slice(number);
    }
    bytes
}

/// Asserts that a model with one number changed is refused, and what is printed.
fn refused(name: &str, at: usize, number: [u8; 4], printed: &str) {
    let found = read_with(name, &[(name, patched(name, &[(at, number)]))]);
    let found = found.map(|loaded| loaded.messages);
    assert!(
        found.as_ref().is_err_and(|error| error.contains(printed)),
        "{name}: {found:?} for {printed:?}"
    );
}

/// The turn of a quarter about z, at a place.
fn quarter(place: Vec3) -> BoneMatrix {
    let half = core::f32::consts::FRAC_1_SQRT_2;
    BoneMatrix::turned(place, [0.0, 0.0, half, half], Vec3::splat(1.0))
}

// spec FTEMDL-1.1, FTEMDL-1.2: a bone is told from its carrier, and a chain of them from the model.
#[test]
fn a_bone_moves_with_the_one_that_carries_it() {
    let skeleton = Skeleton(vec![Bone::new(b"a", -1, 0), Bone::new(b"b", 0, 1)]);
    let relative = [
        quarter(Vec3::new(1.0, 0.0, 0.0)),
        quarter(Vec3::new(2.0, 0.0, 0.0)),
    ];
    let absolute = skeleton.absolute(&relative, BoneSpace::Relative);
    // Two along the carrier's x, which looks along the model's y.
    assert!((absolute[1].place() - Vec3::new(1.0, 2.0, 0.0)).length() < CLOSE);
    let [forward, ..] = absolute[1].columns();
    assert!((forward - Vec3::new(-1.0, 0.0, 0.0)).length() < CLOSE);
    let again = skeleton.relative(&absolute, BoneSpace::Absolute);
    assert!(is_near(&again[1], &relative[1]));
    // A bone cannot be carried by itself or by one after it.
    assert_eq!(Bone::new(b"c", 2, 2).parent, None);
}

// spec FTEMDL-1.4: the fourth part is told from three.
#[test]
fn a_turn_of_three_numbers_is_whole() {
    let half = core::f32::consts::FRAC_1_SQRT_2;
    let turn = Vec3::new(0.0, 0.0, -half);
    let three = BoneMatrix::turned_by_three(Vec3::ZERO, turn, Vec3::splat(1.0));
    assert!(is_near(&three, &quarter(Vec3::ZERO)));
    let long = BoneMatrix::turned_by_three(Vec3::ZERO, turn * 2.0, Vec3::splat(1.0));
    let none = BoneMatrix::turned(Vec3::ZERO, [0.0, 0.0, -2.0 * half, 0.0], Vec3::splat(1.0));
    assert_eq!(long, none);
}

// spec FTEMDL-1.5: the parts of a column that are divided count in the measure of the next.
#[test]
fn the_inverse_measures_a_column_that_it_has_changed() {
    let turned = quarter(Vec3::new(3.0, 4.0, 5.0));
    assert!(is_near(
        &turned.inverse().times(&turned),
        &BoneMatrix::IDENTITY
    ));
    let large = BoneMatrix::from_columns(
        [
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ],
        Vec3::ZERO,
    );
    // The first part is 1 / 2, so the second is 1 / (1 / 4 + 1).
    let [[x, y, ..], ..] = large.inverse().0;
    assert_eq!([x, y], [0.5, 1.0 / 1.25]);
}

/// Where the root is along x when a model shows some animations.
fn root_of(model: &AliasModel, blends: &[(i32, f32, f32)]) -> f32 {
    let mut state = FrameState::default();
    for (blend, (animation, time, weight)) in state.regular.blends.iter_mut().zip(blends) {
        *blend = Blend {
            animation: *animation,
            time: *time,
            weight: *weight,
        };
    }
    model.bone_place(0, &state).unwrap().place().get()[0]
}

// spec FTEMDL-2.2, FTEMDL-2.3: the root is one further along x in each pose, so where it is tells
// which poses show.
#[test]
fn animations_are_blended_by_time_and_weight() {
    let model = alias("bones.iqm");
    let near = |found: f32, wanted: f32| assert!((found - wanted).abs() < CLOSE, "{found}");
    near(root_of(&model, &[(0, 0.05, 1.0)]), 0.5);
    // A time before the start is a place in the round before.
    near(root_of(&model, &[(0, -0.1, 1.0)]), 2.0);
    // The second starts at pose 2 and stays at its last.
    near(root_of(&model, &[(1, -5.0, 1.0)]), 2.0);
    near(root_of(&model, &[(1, 5.0, 1.0)]), 3.0);
    near(root_of(&model, &[(0, 0.0, 0.25), (1, 0.0, 0.75)]), 1.5);
    // One that the model does not have is its first.
    near(root_of(&model, &[(9, 0.1, 1.0)]), 1.0);
    let mut mixed = model;
    mixed.animations[1].space = BoneSpace::Absolute;
    // Only the first is told as the first is, and it stands for both.
    near(root_of(&mixed, &[(0, 0.1, 0.25), (1, 0.0, 0.75)]), 1.0);
}

// spec FTEMDL-2.4: each group of bones shows its own animation.
#[test]
fn the_first_bones_show_another_animation() {
    let model = alias("bones.iqm");
    let mut state = showing(0, 0.0);
    state.base.blends[0] = Blend {
        animation: 1,
        time: 0.2,
        weight: 1.0,
    };
    state.base_bones = 1;
    let shown = model.blended(&state, 0..BONES);
    assert_eq!(shown.len(), BONES);
    assert!(is_near(&shown[0].1, &model.poses[3][0]));
    assert!(is_near(&shown[1].1, &model.poses[0][1]));
    // A range has the bones of both groups that are in it.
    assert_eq!(model.blended(&state, 1..2).len(), 1);
}

// spec FTEMDL-3.1: names are told apart by their exact letters, and keep 63 bytes.
#[test]
fn names_are_found_by_their_letters() {
    let model = AnimatedModel::Alias(alias("bones.iqm"));
    assert_eq!(model.animation_named(b"wave"), Some(1));
    assert_eq!(model.animation_named(b"Wave"), None);
    assert_eq!(model.tag_named(b"hand", 0), Some(2));
    assert_eq!(model.tag_named(b"root", 1), None);
    let long = [b'x'; 80];
    assert_eq!(shortened(&long).len(), 63);
}

/// A `.framegroups` file of three animations, two of them with the action 7.
const ACTIONS: &[u8] = b"0 1 1 0 a 7 1\n1 1 1 0 b 7 3\n2 1 1 0 c 8 1\n";

// spec FTEMDL-3.3, FTEMDL-14.8: which of the animations with an action it is goes by their weights.
#[test]
fn an_action_is_drawn_by_weight() {
    let files = [("models/bones.iqm.framegroups", ACTIONS.to_vec())];
    let model = AnimatedModel::Alias(alias_with("models/bones.iqm", &files).0);
    let drawn = [0.0, 0.25, 0.26, 1.0].map(|chance| model.animation_for_action(7, chance));
    assert_eq!(drawn, [Some(0), Some(0), Some(1), Some(1)]);
    assert_eq!(model.animation_for_action(8, 0.5), Some(2));
    assert_eq!(model.animation_for_action(9, 0.5), None);

    let (AnimatedModel::HalfLife(mut life), _) = loaded("life.mdl") else {
        panic!("life.mdl is a Half-Life model");
    };
    // `aim` and `aim4` have the weights 1 and 3.
    let aim = life.info(1).unwrap().action;
    let drawn = [0.0, 0.49, 0.5, 1.0].map(|chance| life.sequence_for_action(aim, chance));
    assert_eq!(drawn, [Some(1), Some(1), Some(2), Some(2)]);
    life.sequences.clear();
    assert_eq!(life.sequence_for_action(aim, 0.0), None);
}

// spec FTEMDL-3.4: events are kept by time, and those of one time in the order of the file.
#[test]
fn events_are_in_the_order_of_their_times() {
    let events = b"1 2 1 late\n1 1 2 early\n1 1 3 \"early too\"\n".to_vec();
    let files = [("models/bones.iqm.events", events)];
    let (model, printed) = alias_with("models/bones.iqm", &files);
    assert_eq!(printed, Vec::<String>::new());
    let codes: Vec<_> = (model.animations[1].events.iter())
        .map(|event| event.code)
        .collect();
    // The model has an event of its own, 7.
    assert_eq!(codes, [2, 3, 7, 1]);
    assert_eq!(model.animations[1].events[0].time, 0.2);
}

// spec FTEMDL-3.7: a number under 0 is the first event, but none in a Half-Life model.
#[test]
fn an_event_before_the_first() {
    let model = loaded("bones.iqm").0;
    assert_eq!(model.event(0, -1), model.event(0, 0));
    assert!(model.event(0, 0).is_some());
    let life = loaded("life.mdl").0;
    assert!(life.event(0, 0).is_some());
    assert_eq!(life.event(0, -1), None);
}

// spec FTEMDL-4.1: the first bytes tell the format, whatever the name is.
#[test]
fn a_file_of_no_known_format_is_refused() {
    let found = read_with(
        "models/a.mdl",
        &[("models/a.mdl", b"what is this".to_vec())],
    );
    let printed = "^&E0Unrecognised model format what\n".to_owned();
    assert_eq!(found, Err(printed));
    let iqm = file("models/bones.iqm").unwrap();
    let (model, _) = alias_with("models/a.mdl", &[("models/a.mdl", iqm)]);
    assert_eq!(model.skeleton.0.len(), BONES);
}

// spec FTEMDL-4.2: every file cut short is refused, wherever it ends.
#[test]
fn a_file_that_is_cut_short_is_refused() {
    for name in ["quake.mdl", "bones.iqm", "solid.iqm"] {
        let name = format!("models/{name}");
        let bytes = file(&name).unwrap();
        for end in 0..bytes.len() {
            let found = read_with(&name, &[(&name, bytes[..end].to_vec())]);
            assert!(found.is_err(), "{name} up to {end}");
        }
    }
    // The last bytes of a Half-Life model are its last part's record.
    let bytes = file("models/life.mdl").unwrap();
    for end in 0..bytes.len() - 4 {
        let cut = [("models/life.mdl", bytes[..end].to_vec())];
        assert!(read_with("models/life.mdl", &cut).is_err(), "up to {end}");
    }
}

// spec FTEMDL-4.4: what is between words.
#[test]
fn words_are_divided_by_blanks_and_comments() {
    let text = b"one//two\n three /* four */ \"five six\"\xa0seven \"eight".as_slice();
    let words: Vec<_> = reading::Words::new(text).collect();
    let wanted: [&[u8]; 5] = [b"one//two", b"three", b"five six", b"seven", b"eight"];
    assert_eq!(words, wanted);
}

// spec FTEMDL-5.3: a number keeps its low half.
#[test]
fn a_big_number_keeps_its_low_half() {
    let groups = br#"{"modelflags":4294967304,"framegroups":[{"firstpose":4294967297,"action":4294967301}]}"#;
    let files = [("models/quake.mdl.framegroups", groups.to_vec())];
    let (model, _) = alias_with("models/quake.mdl", &files);
    assert_eq!((model.flags, model.animations.len()), (8, 1));
    let only = &model.animations[0];
    assert_eq!((only.poses.as_slice(), only.action), ([1].as_slice(), 5));
    assert_eq!(only.rate, 20.0);
}

// spec FTEMDL-6.1: the version tells what a file is.
#[test]
fn quakes_versions() {
    let name = "models/quake.mdl";
    refused(
        name,
        4,
        7_i32.to_le_bytes(),
        "wrong version number (7 should be 6)",
    );
    // The same file with a second set of bytes after each pose's first.
    let plain = file(name).unwrap();
    let (header, body) = plain.split_at(84);
    let mut fine = b"MD16".to_vec();
    fine.extend_from_slice(&header[4..]);
    let before_frames = 4 + 64 + 4 * 12 + 4 * 16;
    fine.extend_from_slice(&body[..before_frames]);
    let frame = 4 + 8 + 16 + 4 * 4;
    let first = &body[before_frames..before_frames + frame];
    fine.extend_from_slice(first);
    fine.extend_from_slice(&[128, 0, 0, 0].repeat(4));
    fine[68..72].copy_from_slice(&1_i32.to_le_bytes());
    let (model, _) = alias_with("models/fine.mdl", &[("models/fine.mdl", fine)]);
    let usual = places(&alias("quake.mdl"))[0];
    let finer = places(&model)[0];
    // Half of a part, whose size is 0.5.
    assert_eq!(finer - usual, Vec3::new(0.25, 0.0, 0.0));
}

/// A model of Quake's test: no flags or size in its header, and no names in its frames.
#[test]
fn a_model_of_quakes_test() {
    let plain = file("models/quake.mdl").unwrap();
    let before_frames = 84 + 4 + 64 + 4 * 12 + 4 * 16;
    let mut old = [&plain[..76], &plain[84..before_frames + 12]].concat();
    old.extend_from_slice(&plain[before_frames + 28..before_frames + 44]);
    old[4..8].copy_from_slice(&3_i32.to_le_bytes());
    old[68..72].copy_from_slice(&1_i32.to_le_bytes());
    let (model, _) = alias_with("models/old.mdl", &[("models/old.mdl", old)]);
    assert_eq!(model.animations.len(), 1);
    // spec FTEMDL-6.3: it has no name.
    assert_eq!(model.animations[0].name, b"");
    let first = &places(&alias("quake.mdl"))[..4];
    assert_eq!(places(&model), first);
}

// spec FTEMDL-6.4, FTEMDL-6.1: the middle of a dot, and the back half of a vertex on the seam.
#[test]
fn a_place_on_the_picture_is_the_middle_of_a_dot() {
    let model = alias("quake.mdl");
    assert_eq!(model.surfaces[0].texture_places[0], [0.0625, 0.0625]);
    // The first vertex on the seam and the first triangle on the back.
    let seam = 84 + 4 + 64;
    let sides = seam + 4 * 12;
    let numbers = [(seam, 1_i32.to_le_bytes()), (sides, [0; 4])];
    let name = "models/quake.mdl";
    let (model, _) = alias_with(name, &[(name, patched(name, &numbers))]);
    let surface = &model.surfaces[0];
    assert_eq!(surface.triangles[0], [4, 1, 2]);
    assert_eq!(surface.triangles[1], [0, 1, 3]);
    assert_eq!(surface.texture_places[4], [0.5625, 0.0625]);
}

// spec FTEMDL-6.5: each count of the header that must not be 0.
#[test]
fn a_header_without_what_a_model_needs() {
    for at in [48, 52, 56, 60, 64, 68] {
        let number = if at == 60 { 2 } else { 0_i32 };
        let printed = "^&C0Model models/quake.mdl has an invalid quantity";
        refused("models/quake.mdl", at, number.to_le_bytes(), printed);
    }
}

// spec FTEMDL-11.2: the base pose, of an animation past the last pose and of a model without any.
#[test]
fn an_iqm_model_without_animations() {
    const ANIMATIONS: usize = 84;
    let name = "models/bones.iqm";
    let none = patched(name, &[(ANIMATIONS, [0; 4])]);
    let (model, _) = alias_with(name, &[(name, none)]);
    assert_eq!(model.animations.len(), 1);
    assert_eq!(model.animations[0].name, b"base");
    assert_eq!(model.animations[0].space, BoneSpace::Absolute);
    let place = model.bone_place(2, &showing(0, 0.0)).unwrap();
    assert!(is_near(&place, &model.poses[POSES][2]));

    let groups = [(
        "models/bones.iqm.framegroups",
        b"4 1 5 0 late\n1 2 5 0 two\n".to_vec(),
    )];
    let (model, _) = alias_with(name, &groups);
    assert_eq!(model.animations.len(), 2);
    assert_eq!(model.animations[0].space, BoneSpace::Absolute);
    assert_eq!(model.animations[1].poses, [1, 2]);
}

// spec FTEMDL-11.3: weights of a file that are not 1 together.
#[test]
fn iqm_weights_are_made_whole() {
    let name = "models/bones.iqm";
    let bytes = file(name).unwrap();
    // The bones of the third vertex, then its weights.
    let weights = bytes.windows(4).position(|part| part == [64, 191, 0, 0]);
    let third = weights.unwrap();
    let numbers = [(third - 8, [0; 4]), (third, [0, 51, 0, 51])];
    let (model, _) = alias_with(name, &[(name, patched(name, &numbers))]);
    let Vertices::OnBones(vertices) = &model.surfaces[0].vertices else {
        panic!("bones.iqm has bones");
    };
    assert_eq!(vertices[0].weights, [1.0, 0.0, 0.0, 0.0]);
    assert!((vertices[2].weights[0] - 0.5).abs() < CLOSE);
    assert!((vertices[2].weights[1] - 0.5).abs() < CLOSE);
    assert_eq!(vertices[2].weights[2..], [0.0, 0.0]);
    assert_eq!(vertices[2].bones[0], 1);
}

// spec FTEMDL-11.4: what FTE adds to the format.
#[test]
fn iqm_parts_of_fte() {
    let model = alias("bones.iqm");
    let surface = &model.surfaces[0];
    assert_eq!((surface.contents, surface.id.number()), (0x0200_0000, 9));
    assert_eq!((surface.set, surface.choice), (Some(1), 2));
    let codes: Vec<_> = (model.animations[0].events.iter())
        .map(|event| (event.code, event.data.as_slice()))
        .collect();
    assert_eq!(codes, [(1, b"clap".as_slice()), (5004, b"footstep")]);
}

// spec FTEMDL-11.5: why a file is refused.
#[test]
fn iqm_files_that_are_refused() {
    let name = "models/bones.iqm";
    let number = |number: i32| number.to_le_bytes();
    refused(name, 16, number(3), "unsupported IQM version");
    refused(name, 20, number(5), "size (5 != ");
    refused(name, 44, number(0), "missing vertex array data");
    refused(name, 44, number(2), "animated IQM lacks bone weights");
    refused(name, 68, number(257), "257 joints, max supported is 256");
    refused(name, 68, number(2), "mismatched joints (2 vs 3)");
    refused(name, 68, number(0), "mesh IQM has no joints");
    refused(name, 76, number(0), "animated IQM has no poses");
    // A wrong count of moving parts leaves the base pose.
    let (model, printed) = alias_with(name, &[(name, patched(name, &[(96, number(1))]))]);
    assert!(printed[0].contains("Incorrect number of framechannels found"));
    assert_eq!(model.poses.len(), 1);
}

fn half_life(files: &[(&str, Vec<u8>)]) -> (HalfLifeModel, Vec<String>) {
    let name = "models/life.mdl";
    let loaded = read_with(name, files).unwrap();
    let printed = loaded.messages.iter().map(|one| line(&one.line(name)));
    let printed = printed.collect();
    match loaded.model {
        AnimatedModel::HalfLife(model) => (model, printed),
        AnimatedModel::Alias(_) => panic!("{name} is a Half-Life model"),
    }
}

// spec FTEMDL-14.1: how many bones and controllers a model may have.
#[test]
fn a_half_life_model_with_too_many_bones() {
    let name = "models/life.mdl";
    refused(name, 140, 257_i32.to_le_bytes(), "too many bones 257");
    refused(name, 148, 6_i32.to_le_bytes(), "too many controllers 6");
}

// spec FTEMDL-14.5: the arm turns with the controller, up to the end of its range.
#[test]
fn a_half_life_controller_turns_a_bone() {
    let (model, _) = half_life(&[]);
    let arm = |number: f32| {
        let mut state = showing(1, 0.0);
        state.controllers[0] = number;
        let [forward, ..] = model.relations(&state)[1].columns();
        forward
    };
    let angle = arm(0.0).dot(arm(30.0)).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(angle > 1.0, "{angle}");
    assert_eq!(arm(30.0), arm(50.0));
    assert_eq!(arm(-30.0), arm(-50.0));
    assert_ne!(arm(10.0), arm(20.0));
    // The root has no controller.
    let mut state = showing(1, 0.0);
    let root = model.relations(&state)[0];
    state.controllers[0] = 30.0;
    assert_eq!(model.relations(&state)[0], root);
}

// spec FTEMDL-14.7: textures and animations in files of their own.
#[test]
fn the_other_files_of_a_half_life_model() {
    const GROUPS_AT: usize = 176;
    let name = "models/life.mdl";
    let bytes = file(name).unwrap();
    let place = |at: usize| {
        let number = i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        usize::try_from(number).unwrap()
    };
    let textures = GROUPS_AT + 4;
    let bare = patched(name, &[(textures, [0; 4])]);
    let files = [(name, bare), ("models/lifet.mdl", bytes.clone())];
    let (model, _) = half_life(&files);
    assert_eq!(model.textures.len(), 1);
    assert_eq!(model.textures[0].name, b"skin.bmp");
    assert_eq!(half_life(&files[..1]).0.textures.len(), 0);

    let group = place(GROUPS_AT) + 32;
    let mut outside = bytes.clone();
    outside[group..group + 16].copy_from_slice(b"models/life01.md");
    let (model, printed) = half_life(&[(name, outside)]);
    assert_eq!(printed, ["^&C0Unable to load models/life01.md\n"]);
    assert_eq!(
        model.relations(&showing(0, 0.0)),
        [BoneMatrix::default(); 3]
    );
}

// spec FTEBI-46.4: a surface is told by the last part of its name, 15 letters at most.
#[test]
fn a_surface_that_is_struck_has_a_short_name() {
    let struck = |name: &[u8]| Surface::new(name, 0).struck_name;
    assert_eq!(
        struck(b"walls\\old/a_name_of_more_than_that"),
        b"a_name_of_more_"
    );
    assert_eq!(struck(b"walls/old\\metal"), b"metal");
    assert_eq!(struck(b""), b"");
}

// spec FTEMDL-11.2: a rate that is not over 0 is 10, in the file beside the model too
#[test]
fn an_iqm_animation_has_a_rate() {
    for rate in ["-5", "-0.5"] {
        let groups = format!("0 2 {rate} 1 walk\n").into_bytes();
        let files = [("models/bones.iqm.framegroups", groups)];
        let (model, _) = alias_with("models/bones.iqm", &files);
        assert_eq!(model.animations[0].rate, 10.0);
    }
}

// spec FTEMDL-5.2: a file without animations gives a model its flags too
#[test]
fn flags_without_animations() {
    let files = [(
        "models/quake.mdl.framegroups",
        br#"{"modelflags":4}"#.to_vec(),
    )];
    let (model, _) = alias_with("models/quake.mdl", &files);
    let (plain, _) = alias_with("models/quake.mdl", &[]);
    assert_eq!(model.flags, 4);
    assert_ne!(plain.flags, 4);
    assert_eq!(model.animations.len(), plain.animations.len());
}

// spec FTEMDL-4.6: a small file cannot ask for all the memory there is
#[test]
fn poses_have_a_limit() {
    const FRAMES: usize = 92;
    let too_many = 1_500_000_i32.to_le_bytes();
    refused("models/bones.iqm", FRAMES, too_many, " has too many poses");

    // Each line lists 256 poses, and the last of them one pose more than there is room for.
    const LINES: usize = 16_384;
    let line = format!("{} 0 10 0 a\n", ["0"; 256].join(","));
    let mut groups = line.repeat(LINES - 1);
    groups.push_str("0,0 0 10 0 two\n");
    groups.push_str(&line);
    let files = [("models/quake.mdl.framegroups", groups.into_bytes())];
    let (model, _) = alias_with("models/quake.mdl", &files);
    assert_eq!(model.animations.len(), LINES + 1);
    let last = model.animations.iter().rev().take(3);
    let listed: Vec<_> = last.map(|animation| animation.poses.len()).collect();
    assert_eq!(listed, [254, 2, 256]);
}

// spec FTEMDL-11.6: a model without normals gets them from its triangles alone
#[test]
fn an_iqm_model_without_normals() {
    const ARRAYS: usize = 44;
    const RECORD: usize = 20;
    const NORMAL: u32 = 2;
    const CUSTOM: u32 = 16;
    let name = "models/solid.iqm";
    let bytes = file(name).unwrap();
    let number = |at: usize| u32::from_le_bytes(bytes[at..][..4].try_into().unwrap());
    let small = |at: usize| usize::try_from(number(at)).unwrap();
    let (count, first) = (small(ARRAYS), small(ARRAYS + 8));
    let normals = (0..count)
        .map(|n| first + n * RECORD)
        .find(|at| number(*at) == NORMAL);
    let changed = normals.map_or_else(
        || bytes.clone(),
        |at| patched(name, &[(at, CUSTOM.to_le_bytes())]),
    );
    let (model, _) = alias_with(name, &[(name, changed)]);
    let surface = &model.surfaces[0];
    let Vertices::OnBones(vertices) = &surface.vertices else {
        panic!("an IQM model has such vertices");
    };
    let mut sums = vec![Vec3::ZERO; vertices.len()];
    for triangle in &surface.triangles {
        let [a, b, c] = triangle.map(|corner| vertices[corner].vertex.place);
        for corner in triangle {
            sums[*corner] += (c - a).cross(b - a);
        }
    }
    for (vertex, sum) in vertices.iter().zip(sums) {
        let (wanted, _) = sum.normalize();
        let off = vertex.vertex.normal - wanted;
        assert!(
            off.dot(off) < CLOSE * CLOSE,
            "{:?} {wanted:?}",
            vertex.vertex.normal
        );
    }
}
