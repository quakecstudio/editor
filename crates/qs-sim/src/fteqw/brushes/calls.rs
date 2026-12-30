// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_heightmap.c, validateqcpointer, PF_patch_getcp, PF_patch_evaluate, PF_patch_getmesh, PF_brush_get, PF_brush_create, PF_patch_create, PF_brush_delete, PF_brush_selected, PF_brush_calcfacepoints, PF_brush_getfacepoints, PF_brush_findinvolume

//! The builtins that a program adds, changes and looks at brushes with (FTEBI-45.1 to
//! FTEBI-45.8).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::{FteError, Function};
use qc_vm::RunError;
use qs_units::{Bounds, Vec3};

use super::patches::{Grid, POINT_NUMBERS, Patch, PatchPoint, Pieces, place_of};
use super::telling::Change;
use super::{
    AddedBrushes, Brush, BrushId, Face, FacePlane, Form, LONGEST_NAME, LeftOut, NotClosed,
    Selection, corners_of,
};
use crate::builtins::{PARM3, PARM4, PARM5, PARM6};
use crate::fteqw::ModelIndex;
use crate::fteqw::animations::ModelFile;
use crate::fteqw::contents::Contents;
use crate::fteqw::map::MapCall;

/// The bytes of a number, and the numbers of a place.
const WORD: usize = 4;
const PLACE: usize = 3;
/// The numbers of a `brushface_t` and of a `patchinfo_t`.
const FACE_NUMBERS: usize = 13;
const INFO_NUMBERS: usize = 9;
/// The most things that an array of a program may have.
const MOST_THINGS: u32 = 0x10000;
/// The most corners of a face that `brush_calcfacepoints` works out.
const MOST_CALCULATED: usize = 256;
/// `r_subdivisions` as FTEQW has it before a player sets it.
const COARSENESS: f32 = 2.0;

type Word = [u8; WORD];

/// Why a builtin of these ends before it is done.
enum Stopped {
    /// `PR_BIError`, which has told what is wrong.
    Refused,
    Failed(RunError),
}

impl From<RunError> for Stopped {
    fn from(error: RunError) -> Self {
        Self::Failed(error)
    }
}

/// Whether a program has to give an array.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    Needed,
    Optional,
}

/// An array that a program has given: the parameter that points at it, how many things are in
/// it, and the numbers that each has.
#[derive(Clone, Copy)]
struct Asked {
    parameter: u16,
    count: i32,
    numbers: usize,
    need: Need,
}

/// Where an array is in the program's memory.
#[derive(Clone, Copy)]
struct Room(u32);

/// `qcpatchinfo_t`: what a patch is, beside its points.
struct PatchInfo {
    texture: i32,
    contents: i32,
    size: [i32; 2],
    pieces: [i32; 2],
    rest: [Word; PLACE],
}

impl PatchInfo {
    const NONE: Self = Self {
        texture: 0,
        contents: 0,
        size: [0; 2],
        pieces: [0; 2],
        rest: [[0; WORD]; PLACE],
    };

    fn read(words: [Word; INFO_NUMBERS]) -> Self {
        let [texture, contents, width, height, across, down, x, y, z] = words;
        Self {
            texture: i32::from_le_bytes(texture),
            contents: i32::from_le_bytes(contents),
            size: [width, height].map(i32::from_le_bytes),
            pieces: [across, down].map(i32::from_le_bytes),
            rest: [x, y, z],
        }
    }

    fn words(&self) -> [Word; INFO_NUMBERS] {
        let [width, height] = self.size.map(i32::to_le_bytes);
        let [across, down] = self.pieces.map(i32::to_le_bytes);
        let [x, y, z] = self.rest;
        [
            self.texture.to_le_bytes(),
            self.contents.to_le_bytes(),
            width,
            height,
            across,
            down,
            x,
            y,
            z,
        ]
    }

    /// `subdiv`: the pieces as a patch keeps them, in 16 bits.
    fn pieces(&self) -> Pieces {
        Pieces(self.pieces.map(|count| {
            let [low, high, ..] = count.to_le_bytes();
            i16::from_le_bytes([low, high])
        }))
    }

    /// How many points a patch of this size has, as the call that reads them counts.
    const fn count(&self) -> i32 {
        let [width, height] = self.size;
        width.wrapping_mul(height)
    }

    /// The points of this size; `None` when a side is too long.
    fn grid(&self, points: Vec<PatchPoint>) -> Option<Grid> {
        let [width, height] = self.size.map(u16::try_from);
        Some(Grid {
            width: width.ok()?,
            height: height.ok()?,
            points,
        })
    }
}

/// A face as a program has it, with its texture's name still where the program keeps it.
struct FaceRecord {
    texture: i32,
    plane: FacePlane,
    axes: [(Vec3, f32); 2],
}

impl FaceRecord {
    fn read(words: &[Word; FACE_NUMBERS]) -> Self {
        let &[texture, ref numbers @ ..] = words;
        let [x, y, z, dist, sx, sy, sz, across, tx, ty, tz, down] = numbers.map(f32::from_le_bytes);
        Self {
            texture: i32::from_le_bytes(texture),
            plane: FacePlane {
                normal: Vec3::new(x, y, z),
                dist,
            },
            axes: [
                (Vec3::new(sx, sy, sz), across),
                (Vec3::new(tx, ty, tz), down),
            ],
        }
    }
}

impl Face {
    /// Its words, with its texture's name at `texture`.
    fn words(&self, texture: i32) -> Vec<Word> {
        let mut words = vec![texture.to_le_bytes()];
        words.extend(self.numbers().map(f32::to_le_bytes));
        words
    }
}

/// The words of places.
fn words_of_places(places: &[Vec3]) -> Vec<Word> {
    let numbers = places.iter().flat_map(|place| place.get());
    numbers.map(f32::to_le_bytes).collect()
}

/// The words of points of a patch.
fn words_of_points(points: &[PatchPoint]) -> Vec<Word> {
    points
        .iter()
        .flatten()
        .copied()
        .map(f32::to_le_bytes)
        .collect()
}

/// A count as a program has it.
fn whole_count(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// The first `most` of `all`, a program's count.
fn first_of<T>(all: &[T], most: i32) -> &[T] {
    let most = usize::try_from(most).unwrap_or(usize::MAX);
    all.get(..most).unwrap_or(all)
}

impl Brush {
    /// The corners of the square of a patch, or of the face, of number `face`, from 0 on.
    fn face_corners(&self, face: usize) -> Option<Vec<Vec3>> {
        let patch = match &self.form {
            Form::Faces(faces) => return faces.get(face).map(|face| face.corners.clone()),
            Form::Patch(patch) => patch,
        };
        let width = usize::from(patch.points.width);
        let squares = width.saturating_sub(1);
        let column = face.checked_rem(squares)?;
        let row = face.checked_div(squares)?;
        if row >= usize::from(patch.points.height).saturating_sub(1) {
            return None;
        }
        let corner = |right: usize, down: usize| {
            let row = row.checked_add(down)?.checked_mul(width)?;
            let place = row.checked_add(column)?.checked_add(right)?;
            patch.points.points.get(place).map(place_of)
        };
        [(0, 0), (1, 0), (1, 1), (0, 1)]
            .into_iter()
            .map(|(right, down)| corner(right, down))
            .collect()
    }

    /// Whether some of its box is inside every one of the planes.
    fn is_within(&self, planes: &[FacePlane]) -> bool {
        let sides = self
            .bounds
            .mins()
            .get()
            .into_iter()
            .zip(self.bounds.maxs().get());
        let sides: Vec<(f32, f32)> = sides.collect();
        planes.iter().all(|plane| {
            let mut nearest = plane.normal.get();
            for (part, (least, most)) in nearest.iter_mut().zip(&sides) {
                *part = if *part < 0.0 { *most } else { *least };
            }
            plane.dist - Vec3::from_array(nearest).dot(plane.normal) > 0.0
        })
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers a call of one of the builtins for brushes; `None` for any other.
    pub(in crate::fteqw) fn brush(&mut self, function: Function) -> Option<Result<(), RunError>> {
        let done = match function {
            // FTE's own server edits no ground of heights.
            Function::TerrainEdit => self.give(0.0).map_err(Stopped::from),
            Function::BrushGet => self.brush_get(),
            Function::BrushCreate => self.brush_create(),
            Function::BrushDelete => self.brush_delete(),
            Function::BrushSelected => self.brush_selected(),
            Function::BrushGetfacepoints => self.brush_getfacepoints(),
            Function::BrushCalcfacepoints => self.brush_calcfacepoints(),
            Function::BrushFindinvolume => self.brush_findinvolume(),
            Function::PatchGetcp => self.patch_getcp(),
            Function::PatchGetmesh => self.patch_getmesh(),
            Function::PatchCreate => self.patch_create(),
            Function::PatchEvaluate => self.patch_evaluate(),
            _ => return None,
        };
        Some(match done {
            Ok(()) | Err(Stopped::Refused) => Ok(()),
            Err(Stopped::Failed(error)) => Err(error),
        })
    }

    /// `validateqcpointer` (FTEBI-45.1): where an array of the program's is; `None` when it may
    /// give none and gives none.
    fn room(&mut self, asked: Asked) -> Result<Option<Room>, Stopped> {
        let pointer = self.whole(asked.parameter)?;
        let count = asked.count.cast_unsigned();
        if count > MOST_THINGS {
            self.refuse_with(FteError::BrushCount(count))?;
            return Err(Stopped::Refused);
        }
        if pointer == 0 {
            return match asked.need {
                Need::Optional => Ok(None),
                Need::Needed => {
                    self.refuse("brush: null qc pointer\n")?;
                    Err(Stopped::Refused)
                }
            };
        }
        let size = usize::try_from(count)
            .unwrap_or(usize::MAX)
            .saturating_mul(asked.numbers)
            .saturating_mul(WORD);
        let place = pointer.cast_unsigned();
        let view = self.context.machine_view();
        if view.read_memory(place, size).is_none() {
            self.refuse("brush: invalid qc pointer\n")?;
            return Err(Stopped::Refused);
        }
        Ok(Some(Room(place)))
    }

    /// The things in an array, each of `N` numbers.
    fn things<const N: usize>(&mut self, room: Room, count: i32) -> Vec<[Word; N]> {
        let count = usize::try_from(count).unwrap_or(0);
        let size = count.saturating_mul(N).saturating_mul(WORD);
        let bytes = self.context.machine_view().read_memory(room.0, size);
        let bytes = bytes.unwrap_or_default();
        let (words, _) = bytes.as_chunks::<WORD>();
        let (things, _) = words.as_chunks::<N>();
        things.to_vec()
    }

    fn put(&mut self, room: Option<Room>, words: &[Word]) {
        if let Some(Room(place)) = room {
            // `room` has seen that the memory is there.
            let _written = self
                .context
                .machine()
                .write_memory(place, words.as_flattened());
        }
    }

    /// The model that parameter 0 names, when brushes may be added to it.
    fn brush_model(&mut self) -> Result<Option<ModelIndex>, RunError> {
        let asked = self.int_of(0)?;
        let file = self.world().model_file(asked)?;
        match file {
            Some(ModelFile::Brush) => {}
            Some(ModelFile::Nothing | ModelFile::Sprite(_) | ModelFile::Animated(..)) | None => {
                return Ok(None);
            }
        }
        let index = usize::try_from(asked).ok();
        let names = self.server.builtins.engine();
        let names = names.precache_names(Precache::Model);
        // FTE adds none to a model that has no entities of its own, as a part of a map has not.
        let is_part = |index: &usize| names.get(*index).is_some_and(|name| name.starts_with('*'));
        Ok(index.filter(|index| !is_part(index)).map(ModelIndex::new))
    }

    /// The brushes that have been added to the model that parameter 0 names.
    fn added_brushes(&mut self) -> Result<Option<&AddedBrushes>, RunError> {
        let model = self.brush_model()?;
        Ok(model.and_then(|model| self.server.fteqw.brushes.get(&model)))
    }

    /// The brush that parameters 0 and 1 name.
    fn brush_named(&mut self) -> Result<Option<Brush>, RunError> {
        let id = self.whole(1).map(BrushId::of_program)?;
        Ok(self
            .added_brushes()?
            .and_then(|added| added.get(id))
            .cloned())
    }

    /// A texture's name, as much of it as a brush keeps.
    fn texture_named(&mut self, name: i32) -> Vec<u8> {
        let mut name = self.call().text_of(name);
        name.truncate(LONGEST_NAME);
        name
    }

    fn new_text(&mut self, text: &[u8]) -> i32 {
        self.call().engine().strings.set_temp(text.to_vec())
    }

    /// `PF_brush_get` (FTEBI-45.4).
    fn brush_get(&mut self) -> Result<(), Stopped> {
        let most = self.whole(PARM3)?;
        let faces_at = self.room(Asked {
            parameter: 2,
            count: most,
            numbers: FACE_NUMBERS,
            need: Need::Optional,
        })?;
        let contents_at = self.room(Asked {
            parameter: PARM4,
            count: 1,
            numbers: 1,
            need: Need::Optional,
        })?;
        self.put(contents_at, &[[0; WORD]]);
        let Some(Brush {
            contents,
            form: Form::Faces(faces),
            ..
        }) = self.brush_named()?
        else {
            return Ok(self.give_int(0)?);
        };
        self.put(contents_at, &[contents.bits().to_le_bytes()]);
        if faces_at.is_none() {
            return Ok(self.give_int(whole_count(faces.len()))?);
        }
        let given = first_of(&faces, most);
        let mut words = Vec::with_capacity(given.len().saturating_mul(FACE_NUMBERS));
        for face in given {
            let texture = self.new_text(&face.texture);
            words.extend(face.words(texture));
        }
        self.put(faces_at, &words);
        Ok(self.give_int(whole_count(given.len()))?)
    }

    /// The faces that a program has made.
    fn faces_at(&mut self, room: Room, count: i32) -> Vec<Face> {
        let records = self.things::<FACE_NUMBERS>(room, count);
        let faces = records.iter().map(|words| {
            let FaceRecord {
                texture,
                plane,
                axes,
            } = FaceRecord::read(words);
            Face {
                texture: self.texture_named(texture),
                plane,
                axes,
                corners: Vec::new(),
            }
        });
        faces.collect()
    }

    /// Takes away the brush that a new one is in place of, and tells the clients.
    fn replace(&mut self, model: ModelIndex, old: BrushId) -> Result<(), RunError> {
        let added = self.server.fteqw.brushes.entry(model).or_default();
        if old.number() != 0 && added.remove(old).is_some() {
            self.world().tell_of_brush(model, &Change::Deleted(old))?;
        }
        Ok(())
    }

    /// Tells the clients of a new brush, and the program its number.
    fn give_brush(&mut self, model: ModelIndex, brush: Option<&Brush>) -> Result<(), RunError> {
        let Some(brush) = brush else {
            return self.give_int(0);
        };
        self.world().tell_of_brush(model, &Change::Added(brush))?;
        self.give_int(brush.id.number())
    }

    /// `PF_brush_create` (FTEBI-45.2).
    fn brush_create(&mut self) -> Result<(), Stopped> {
        let count = self.whole(2)?;
        let faces_at = self.room(Asked {
            parameter: 1,
            count,
            numbers: FACE_NUMBERS,
            need: if count == 0 {
                Need::Optional
            } else {
                Need::Needed
            },
        })?;
        let contents = Contents::from_bits(self.whole(PARM3)?);
        let old = if self.call().argc() > PARM4 {
            self.whole(PARM4)?
        } else {
            0
        };
        let Some(model) = self.brush_model()? else {
            return Ok(self.give_int(0)?);
        };
        self.replace(model, BrushId::of_program(old))?;
        let Some(faces_at) = faces_at.filter(|_| count != 0) else {
            return Ok(self.give_int(0)?);
        };
        let faces = self.faces_at(faces_at, count);
        let mut told = Vec::new();
        let added = self.server.fteqw.brushes.entry(model).or_default();
        let brush = match added.insert(contents, faces, &mut told) {
            Ok(brush) => Some(brush.clone()),
            Err(NotClosed) => None,
        };
        for line in told.into_iter().map(LeftOut::line) {
            self.call().developer_print(line);
        }
        Ok(self.give_brush(model, brush.as_ref())?)
    }

    /// `PF_patch_create` (FTEBI-45.8).
    fn patch_create(&mut self) -> Result<(), Stopped> {
        let old = self.whole(1)?;
        let mut words = [[0; WORD]; INFO_NUMBERS];
        let slots = [PARM3, PARM4, PARM5]
            .map(|n| self.read(|call| call.call().vector(n)))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        for (word, part) in words.iter_mut().zip(slots.into_iter().flatten()) {
            *word = part.to_le_bytes();
        }
        let info = PatchInfo::read(words);
        let count = info.count();
        let points_at = self.room(Asked {
            parameter: 2,
            count,
            numbers: POINT_NUMBERS,
            need: Need::Needed,
        })?;
        let Some(model) = self.brush_model()? else {
            return Ok(self.give_int(0)?);
        };
        self.replace(model, BrushId::of_program(old))?;
        let points = points_at.map_or_default(|room| self.points(room, count));
        let is_wide = info.size.iter().all(|side| *side > 1);
        let Some(points) = info.grid(points).filter(|_| is_wide) else {
            return Ok(self.give_int(0)?);
        };
        let places: Vec<Vec3> = points.points.iter().map(place_of).collect();
        let Some(bounds) = Bounds::around(&places) else {
            return Ok(self.give_int(0)?);
        };
        let pieces = info.pieces();
        let coarseness = self.coarseness();
        let mesh = if pieces == Pieces([0; 2]) {
            None
        } else {
            points.mesh(pieces, coarseness)
        };
        let patch = Form::Patch(Patch {
            texture: self.texture_named(info.texture),
            points,
            pieces,
            mesh,
        });
        let added = self.server.fteqw.brushes.entry(model).or_default();
        let brush = added
            .add(Contents::from_bits(info.contents), bounds, patch)
            .clone();
        Ok(self.give_brush(model, Some(&brush))?)
    }

    fn coarseness(&mut self) -> f32 {
        self.world().setting_named("r_subdivisions", COARSENESS)
    }

    fn points(&mut self, room: Room, count: i32) -> Vec<PatchPoint> {
        let points = self.things::<POINT_NUMBERS>(room, count);
        let points = points.into_iter();
        points.map(|point| point.map(f32::from_le_bytes)).collect()
    }

    /// `PF_brush_delete` (FTEBI-45.3).
    fn brush_delete(&mut self) -> Result<(), Stopped> {
        let id = self.whole(1).map(BrushId::of_program)?;
        let Some(model) = self.brush_model()? else {
            return Ok(());
        };
        let Some(added) = self.server.fteqw.brushes.get_mut(&model) else {
            return Ok(());
        };
        let _was_there = added.remove(id);
        Ok(self.world().tell_of_brush(model, &Change::Deleted(id))?)
    }

    /// `PF_brush_selected` (FTEBI-45.7).
    fn brush_selected(&mut self) -> Result<(), Stopped> {
        let id = self.whole(1).map(BrushId::of_program)?;
        let state = self.int_of(PARM3)?;
        let model = self.brush_model()?;
        let added = model.and_then(|model| self.server.fteqw.brushes.get_mut(&model));
        let list = added.map_or_default(|added| added.list.as_mut_slice());
        let Some(brush) = list.iter_mut().find(|brush| brush.id == id) else {
            return Ok(self.give(0.0)?);
        };
        let was = brush.selection;
        if state >= 0 {
            brush.selection = if state & 1 == 0 {
                Selection::Plain
            } else {
                Selection::Selected
            };
        }
        Ok(self.give(match was {
            Selection::Plain => 0.0,
            Selection::Selected => 1.0,
        })?)
    }

    /// `PF_brush_calcfacepoints` (FTEBI-45.5).
    fn brush_calcfacepoints(&mut self) -> Result<(), Stopped> {
        let face = self.whole(0)?;
        let count = self.whole(2)?;
        let faces_at = self.room(Asked {
            parameter: 1,
            count,
            numbers: FACE_NUMBERS,
            need: Need::Needed,
        })?;
        let most = self.whole(PARM4)?;
        let corners_at = self.room(Asked {
            parameter: PARM3,
            count: most,
            numbers: PLACE,
            need: Need::Needed,
        })?;
        let records = faces_at.map_or_default(|room| self.things::<FACE_NUMBERS>(room, count));
        let planes: Vec<FacePlane> = records
            .iter()
            .map(|words| FaceRecord::read(words).plane)
            .collect();
        let number = usize::try_from(face).ok().and_then(|n| n.checked_sub(1));
        // A face whose plane an earlier one has is left out of a brush.
        let is_first = |n: &usize| {
            let plane = planes.get(*n);
            plane.is_some() && planes.iter().position(|other| Some(other) == plane) == Some(*n)
        };
        let Some(number) = number.filter(is_first) else {
            return Ok(self.give_int(0)?);
        };
        let mut corners = corners_of(&planes, number);
        if corners.len() > MOST_CALCULATED {
            corners.clear();
        }
        self.put(corners_at, &words_of_places(first_of(&corners, most)));
        Ok(self.give_int(whole_count(corners.len()))?)
    }

    /// `PF_brush_getfacepoints` (FTEBI-45.6).
    fn brush_getfacepoints(&mut self) -> Result<(), Stopped> {
        let face = self.whole(2)?.cast_unsigned();
        let most = self.whole(PARM4)?;
        let corners_at = self.room(Asked {
            parameter: PARM3,
            count: most,
            numbers: PLACE,
            need: Need::Needed,
        })?;
        let Some(brush) = self.brush_named()? else {
            return Ok(self.give_int(0)?);
        };
        let (mins, maxs) = (brush.bounds.mins(), brush.bounds.maxs());
        let corners = match (face.checked_sub(1), most) {
            (None, 1) => vec![mins + (maxs - mins) * crate::HALF],
            (None, _) => vec![mins, maxs],
            (Some(face), _) => usize::try_from(face)
                .ok()
                .and_then(|face| brush.face_corners(face))
                .unwrap_or_default(),
        };
        let given = first_of(&corners, most);
        self.put(corners_at, &words_of_places(given));
        Ok(self.give_int(whole_count(given.len()))?)
    }

    /// `PF_brush_findinvolume` (FTEBI-45.7).
    fn brush_findinvolume(&mut self) -> Result<(), Stopped> {
        let count = self.whole(PARM3)?;
        let array = |parameter, count, numbers, need| Asked {
            parameter,
            count,
            numbers,
            need,
        };
        let normals_at = self.room(array(1, count, PLACE, Need::Needed))?;
        let distances_at = self.room(array(2, count, 1, Need::Needed))?;
        let most = self.whole(PARM6)?;
        let ids_at = self.room(array(PARM4, most, 1, Need::Needed))?;
        let faces_at = self.room(array(PARM5, most, 1, Need::Optional))?;
        let normals = normals_at.map_or_default(|room| self.things::<PLACE>(room, count));
        let distances = distances_at.map_or_default(|room| self.things::<1>(room, count));
        let planes: Vec<FacePlane> = normals
            .into_iter()
            .zip(distances)
            .map(|(normal, [dist])| FacePlane {
                normal: Vec3::from_array(normal.map(f32::from_le_bytes)),
                dist: f32::from_le_bytes(dist),
            })
            .collect();
        let found: Vec<Word> = self.added_brushes()?.map_or_default(|added| {
            let found = added.list.iter().filter(|brush| brush.is_within(&planes));
            found.map(|brush| brush.id.number().to_le_bytes()).collect()
        });
        let given = first_of(&found, most);
        self.put(ids_at, given);
        self.put(faces_at, &vec![[0; WORD]; given.len()]);
        Ok(self.give_int(whole_count(given.len()))?)
    }

    /// The patch that parameters 0 and 1 name, with what it is filled with.
    fn patch_named(&mut self) -> Result<Option<(Patch, Contents)>, RunError> {
        Ok(match self.brush_named()? {
            Some(Brush {
                form: Form::Patch(patch),
                contents,
                ..
            }) => Some((patch, contents)),
            _ => None,
        })
    }

    /// `PF_patch_getcp` and `PF_patch_getmesh`: gives the program the points that `of` takes from
    /// a patch, and how they are cut.
    fn give_patch(&mut self, of: impl FnOnce(Patch) -> (Grid, [i32; 2])) -> Result<(), Stopped> {
        let most = self.whole(PARM3)?;
        let points_at = self.room(Asked {
            parameter: 2,
            count: most,
            numbers: POINT_NUMBERS,
            need: Need::Optional,
        })?;
        let info_at = self.room(Asked {
            parameter: PARM4,
            count: 1,
            numbers: INFO_NUMBERS,
            need: Need::Optional,
        })?;
        self.put(info_at, &PatchInfo::NONE.words());
        let Some((patch, contents)) = self.patch_named()? else {
            return Ok(self.give_int(0)?);
        };
        if info_at.is_some() {
            let texture = self.new_text(&patch.texture);
            let (points, pieces) = of(patch);
            let info = PatchInfo {
                texture,
                contents: contents.bits(),
                size: [points.width, points.height].map(i32::from),
                pieces,
                ..PatchInfo::NONE
            };
            self.put(info_at, &info.words());
            return self.give_points(points_at, &points, most);
        }
        let (points, _) = of(patch);
        self.give_points(points_at, &points, most)
    }

    fn give_points(&mut self, room: Option<Room>, points: &Grid, most: i32) -> Result<(), Stopped> {
        let given = match room {
            Some(_) => first_of(&points.points, most),
            None => &points.points,
        };
        self.put(room, &words_of_points(given));
        Ok(self.give_int(whole_count(given.len()))?)
    }

    fn patch_getcp(&mut self) -> Result<(), Stopped> {
        self.give_patch(|patch| {
            let Pieces(pieces) = patch.pieces;
            (patch.points, pieces.map(i32::from))
        })
    }

    fn patch_getmesh(&mut self) -> Result<(), Stopped> {
        self.give_patch(|patch| (patch.mesh.unwrap_or_default(), [0; 2]))
    }

    /// `PF_patch_evaluate` (FTEBI-45.8).
    fn patch_evaluate(&mut self) -> Result<(), Stopped> {
        let info_at = self.room(Asked {
            parameter: PARM3,
            count: 1,
            numbers: INFO_NUMBERS,
            need: Need::Needed,
        })?;
        let most = self.whole(2)?;
        let corners_at = self.room(Asked {
            parameter: 1,
            count: most,
            numbers: POINT_NUMBERS,
            need: Need::Optional,
        })?;
        let words = info_at.map_or_default(|room| self.things::<INFO_NUMBERS>(room, 1));
        let words = words.first().copied().unwrap_or_default();
        let mut info = PatchInfo::read(words);
        let count = info.count();
        let points_at = self.room(Asked {
            parameter: 0,
            count,
            numbers: POINT_NUMBERS,
            need: Need::Needed,
        })?;
        let points = points_at.map_or_default(|room| self.points(room, count));
        let coarseness = self.coarseness();
        let grid = info.grid(points);
        let mesh = grid.and_then(|grid| grid.mesh(info.pieces(), coarseness));
        let mesh_size = mesh.as_ref().map(|mesh| [mesh.width, mesh.height]);
        info.size = mesh_size.unwrap_or_default().map(i32::from);
        info.pieces = [0; 2];
        let mut given = most;
        if let (Some(mesh), Some(_)) = (&mesh, corners_at) {
            let corners = first_of(&mesh.points, most);
            self.put(corners_at, &words_of_points(corners));
            given = whole_count(corners.len());
        }
        self.put(info_at, &info.words());
        Ok(self.give_int(given)?)
    }
}
