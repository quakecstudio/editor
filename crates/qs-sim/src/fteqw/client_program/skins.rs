// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_alias.c, Mod_ReadSkinFile, Mod_RegisterSkinFile, Mod_WipeSkin, Mod_LookupSkin, Mod_ParseComposeLine
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_setcustomskin, PF_cs_loadcustomskin, PF_cs_releasecustomskin, PF_cs_applycustomskin
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParseTokenOut

//! Skins that a client's program makes for its entities: which picture each part of a model has
//! (CSM-13).

use std::collections::BTreeMap;
use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_builtins::fte::value::EntityWords;
use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_bytes::atof::strtod;
use qs_bytes::cursor::Cursor;

use super::frame::ClothesColor;
use crate::fteqw::map::MapCall;
use crate::spawn::c_atoi;

/// `MAX_GEOMSETS`: how many parts of a model a skin can choose between.
const SETS: usize = 32;
/// The most pictures that one is put together from.
const LAYERS: usize = 64;
/// How many numbers say which part of a picture is taken, or how it is tinted.
const PART: usize = 4;
/// `Q1UNSPECIFIED`: a colour that is not set.
const NO_COLOR: u32 = 0x00ff_ffff;
/// `0xff000000`: the number has a red, a green and a blue.
const MIXED: u32 = 0xff00_0000;
const HEX: u32 = 16;

/// The bytes that are words of their own where a line starts, and in the rest of it.
const AT_START: &[u8] = b",";
const PUNCTUATION: &[u8] = b"(,{})(':;=!><&|+";

/// A picture that is drawn into another.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinLayer {
    /// The picture's name; empty when there is none.
    pub image: Vec<u8>,
    pub place: [f32; 2],
    /// A size below 0 is the picture's own.
    pub size: [f32; 2],
    /// The left, top, right and bottom of the part that is drawn, from 0 to 1.
    pub part: [f32; PART],
    /// Red, green, blue and how solid it is.
    pub tint: [f32; PART],
}

/// What a part of a model is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinPart {
    /// The name of the part; empty for every part.
    pub surface: Vec<u8>,
    pub shader: Vec<u8>,
    /// What the picture is put together from, when it is not the shader's own.
    pub layers: Vec<SkinLayer>,
}

/// `skinfile_t`: a skin that a program has made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinFile {
    pub name: Vec<u8>,
    pub parts: Vec<SkinPart>,
    /// Which of the alternatives each part of the model shows.
    pub sets: [u8; SETS],
    /// The name of a skin as QuakeWorld's players have.
    pub player_skin: Vec<u8>,
    pub trousers: Option<ClothesColor>,
    pub shirt: Option<ClothesColor>,
    /// The class that a Hexen II player's colours are for.
    pub class: Option<i32>,
}

/// What ended the last word that was read, `com_tokentype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Line,
    Word,
}

/// The text of a skin as it is read.
struct Words<'a> {
    text: Cursor<'a>,
    last: Ended,
}

impl Words<'_> {
    /// `COM_ParseToken`: the next word; a new line is one, and there is none at the end.
    fn next(&mut self, punctuation: &[u8]) -> Option<Vec<u8>> {
        self.last = Ended::Word;
        let text = &mut self.text;
        loop {
            match (text.peek(0), text.peek(1)) {
                (0, _) => return None,
                (b'\r', b'\n') => text.skip(1),
                (b'\n' | b'\r', _) => {
                    text.skip(1);
                    self.last = Ended::Line;
                    return Some(b"\n".to_vec());
                }
                (byte, _) if byte <= b' ' => text.skip(1),
                (b'/', b'/') => {
                    while !matches!(text.peek(0), 0 | b'\n') {
                        text.skip(1);
                    }
                }
                (b'/', b'*') => {
                    text.skip(2);
                    while text.peek(0) != 0 && (text.peek(0), text.peek(1)) != (b'*', b'/') {
                        text.skip(1);
                    }
                    text.skip(2);
                }
                _ => break,
            }
        }
        let mut word = Vec::new();
        match (text.peek(0), text.peek(1)) {
            (b'"', _) => {
                text.skip(1);
                loop {
                    match text.take() {
                        0 | b'"' => break,
                        byte => word.push(byte),
                    }
                }
            }
            (b'\\', b'"') => {
                text.skip(2);
                text.quoted_word(&mut word);
            }
            (byte, _) if punctuation.contains(&byte) => word.push(text.take()),
            _ => loop {
                word.push(text.take());
                let next = text.peek(0);
                if next <= b' ' || punctuation.contains(&next) {
                    break;
                }
            },
        }
        Some(word)
    }

    /// The next word of a line, empty at the end of the text.
    fn word(&mut self) -> Vec<u8> {
        self.next(PUNCTUATION).unwrap_or_default()
    }

    fn skip_blanks(&mut self) {
        while matches!(self.text.peek(0), b' ' | b'\t') {
            self.text.skip(1);
        }
    }

    /// A word that only a blank ends, as the parts of a picture are written.
    fn layer(&mut self) -> Vec<u8> {
        self.skip_blanks();
        let mut word = Vec::new();
        while self.text.peek(0) > b' ' {
            word.push(self.text.take());
        }
        word
    }

    /// Goes to the next line, unless the last word was the end of this one.
    fn end_line(&mut self) {
        if self.last == Ended::Line {
            return;
        }
        while !matches!(self.text.take(), 0 | b'\n') {}
    }
}

/// Numbers with a comma between them; one that is not written is 0.
fn numbers<const N: usize>(text: &mut &[u8]) -> [f32; N] {
    let mut read = [0.0; N];
    for (at, number) in read.iter_mut().enumerate() {
        if at > 0 {
            *text = text.strip_prefix(b",").unwrap_or(text);
        }
        let (value, taken) = strtod(text);
        *number = double_to_float(value);
        *text = text.get(taken..).unwrap_or_default();
    }
    read
}

impl SkinLayer {
    /// `Mod_ParseComposeLine` (CSM-13.2): `image@x,y:w,h$left,top,right,bottom?r,g,b,a`.
    fn read(word: &[u8]) -> Self {
        let is_end = |byte: &u8| matches!(byte, b'@' | b':' | b'?' | b'*');
        let named = word.iter().position(is_end).unwrap_or(word.len());
        let (image, mut rest) = word.split_at(named);
        let mut layer = Self {
            image: image.to_vec(),
            place: [0.0; 2],
            size: [-1.0; 2],
            part: [0.0, 0.0, 1.0, 1.0],
            tint: [1.0; PART],
        };
        while let Some((what, after)) = rest.split_first() {
            rest = after;
            match what {
                b'@' => layer.place = numbers(&mut rest),
                b':' => layer.size = numbers(&mut rest),
                b'$' => layer.part = numbers(&mut rest),
                b'?' => layer.tint = numbers(&mut rest),
                _ => break,
            }
        }
        layer
    }
}

impl SkinFile {
    /// `Mod_ReadSkinFile` (CSM-13.1): the skin `name` that `text` says.
    pub(super) fn read(name: &[u8], text: &[u8]) -> Self {
        let mut skin = Self {
            name: name.to_vec(),
            ..Self::default()
        };
        let mut words = Words {
            text: Cursor { text, at: 0 },
            last: Ended::Line,
        };
        while let Some(first) = words.next(AT_START) {
            skin.read_line(&first, &mut words);
            words.end_line();
        }
        skin
    }

    /// The line that starts with `first`.
    fn read_line(&mut self, first: &[u8], words: &mut Words<'_>) {
        match first {
            b"replace" => {
                let surface = words.word();
                if words.last != Ended::Line {
                    self.add_part(surface, words.word(), Vec::new());
                }
            }
            b"compose" => {
                let surface = words.word();
                if words.last == Ended::Line {
                    return;
                }
                let shader = words.word();
                let mut layers = Vec::new();
                while layers.len() < LAYERS {
                    words.skip_blanks();
                    if words.text.peek(0) != b'+' {
                        break;
                    }
                    words.text.skip(1);
                    layers.push(SkinLayer::read(&words.layer()));
                }
                self.add_part(surface, shader, layers);
            }
            b"geomset" | b"meshgroup" => {
                let set = c_atoi(&words.word());
                if words.last == Ended::Line {
                    return;
                }
                let [shown, ..] = c_atoi(&words.word()).to_le_bytes();
                let set = usize::try_from(set).ok();
                if let Some(set) = set.and_then(|set| self.sets.get_mut(set)) {
                    *set = shown;
                }
            }
            b"qwskin" => self.player_skin = words.word(),
            b"q1lower" => self.trousers = color(&words.word()),
            b"q1upper" => self.shirt = color(&words.word()),
            b"h2class" => self.class = Some(c_atoi(&words.word())),
            // Quake III's places for other models.
            _ if first.starts_with(b"tag_") => {}
            _ => {
                words.skip_blanks();
                if words.text.peek(0) == b',' {
                    words.text.skip(1);
                    self.add_part(first.to_vec(), words.word(), Vec::new());
                }
            }
        }
    }

    fn add_part(&mut self, surface: Vec<u8>, shader: Vec<u8>, layers: Vec<SkinLayer>) {
        self.parts.push(SkinPart {
            surface,
            shader,
            layers,
        });
    }
}

/// A colour of a player's clothes: `0x` and red, green and blue, or a row of the palette.
fn color(word: &[u8]) -> Option<ClothesColor> {
    let number = match word.strip_prefix(b"0x") {
        Some(digits) => {
            let digits = digits
                .iter()
                .map_while(|byte| char::from(*byte).to_digit(HEX));
            MIXED | digits.fold(0, |number: u32, digit| number.wrapping_mul(HEX) | digit)
        }
        None => c_atoi(word).cast_unsigned(),
    };
    if number == NO_COLOR {
        return None;
    }
    let [kind, red, green, blue] = number.to_be_bytes();
    Some(if kind == u8::MAX {
        ClothesColor::Mixed([red, green, blue])
    } else {
        ClothesColor::Row(blue)
    })
}

/// A skin's number, 1 for the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SkinId(usize);

impl SkinId {
    /// The skin of `number`, as a program has it; `None` for 0 and below.
    fn of(number: i32) -> Option<Self> {
        let number = usize::try_from(number).ok()?;
        number.checked_sub(1).map(|_| Self(number))
    }

    pub(super) fn to_float(self) -> f32 {
        int_to_float(i32::try_from(self.0).unwrap_or(0))
    }
}

/// `skinobject`: the skin that an entity has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Worn {
    /// It goes with the entity, when nothing else uses it.
    Counted(SkinId),
    /// The entity only shows it.
    Shown(SkinId),
}

#[derive(Clone, Debug)]
struct Kept {
    file: Rc<SkinFile>,
    uses: u32,
}

/// `registeredskins`: every skin there is, and which entities have one.
#[derive(Clone, Debug, Default)]
pub(in crate::fteqw) struct Skins {
    files: Vec<Option<Kept>>,
    worn: BTreeMap<EdictNumber, Worn>,
}

impl Skins {
    /// Keeps a skin under the first number that is free.
    pub(super) fn add(&mut self, file: SkinFile) -> SkinId {
        let kept = Some(Kept {
            file: Rc::new(file),
            uses: 1,
        });
        let free = self.files.iter().position(Option::is_none);
        let place = free.unwrap_or(self.files.len());
        match self.files.get_mut(place) {
            Some(slot) => *slot = kept,
            None => self.files.push(kept),
        }
        SkinId(place.saturating_add(1))
    }

    /// The skin that has this name already, which has one more use now.
    pub(super) fn reuse(&mut self, name: &[u8]) -> Option<SkinId> {
        let mut files = self.files.iter_mut().enumerate();
        files.find_map(|(place, kept)| {
            let kept = kept.as_mut().filter(|kept| kept.file.name == name)?;
            kept.uses = kept.uses.saturating_add(1);
            Some(SkinId(place.saturating_add(1)))
        })
    }

    /// `Mod_WipeSkin` (CSM-13.4): one use less, and the skin is gone after the last.
    fn release(&mut self, SkinId(number): SkinId) {
        let place = number.checked_sub(1);
        if let Some(slot) = place.and_then(|place| self.files.get_mut(place))
            && let Some(kept) = slot
        {
            kept.uses = kept.uses.saturating_sub(1);
            if kept.uses == 0 {
                *slot = None;
            }
        }
    }

    /// The entity has no skin any more.
    pub(in crate::fteqw) fn take_off(&mut self, entity: EdictNumber) {
        if let Some(Worn::Counted(skin)) = self.worn.remove(&entity) {
            self.release(skin);
        }
    }

    /// The skin that an entity shows.
    pub(super) fn of(&self, entity: EdictNumber) -> Option<Rc<SkinFile>> {
        let (Worn::Counted(skin) | Worn::Shown(skin)) = self.worn.get(&entity)?;
        self.file(*skin)
    }

    fn file(&self, SkinId(number): SkinId) -> Option<Rc<SkinFile>> {
        let kept = self.files.get(number.checked_sub(1)?)?.as_ref()?;
        Some(Rc::clone(&kept.file))
    }

    /// The skin that a program has the number `number` of.
    pub(super) fn numbered(&self, number: i32) -> Option<Rc<SkinFile>> {
        self.file(SkinId::of(number)?)
    }

    /// The same skin is used once less.
    pub(super) fn release_number(&mut self, number: i32) {
        if let Some(skin) = SkinId::of(number) {
            self.release(skin);
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about skins; `None` when it is another's.
    pub(super) fn client_skins(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsSetcustomskin => self.setcustomskin(),
            Function::CsLoadcustomskin => self.loadcustomskin(),
            Function::CsReleasecustomskin => self.releasecustomskin(),
            Function::CsApplycustomskin => self.applycustomskin(),
            _ => return None,
        })
    }

    /// The skin of a name and a text, or of the file of that name when there is no text.
    pub(super) fn skin_of(&mut self, name: &[u8], text: &[u8]) -> Option<SkinId> {
        if name.is_empty() && text.is_empty() {
            return None;
        }
        let mut world = self.world();
        if !text.is_empty() {
            return Some(world.side().skins.add(SkinFile::read(name, text)));
        }
        if let Some(known) = world.side().skins.reuse(name) {
            return Some(known);
        }
        let file = world.game_file(&String::from_utf8_lossy(name))?;
        Some(world.side().skins.add(SkinFile::read(name, &file)))
    }

    /// `PF_cs_setcustomskin` (CSM-13.3).
    fn setcustomskin(&mut self) -> Result<(), RunError> {
        let entity = EdictNumber::new(self.entity(0)?);
        let (name, text) = (self.text(1)?, self.text_from(2)?);
        self.world().side().skins.take_off(entity);
        if let Some(skin) = self.skin_of(&name, &text) {
            let worn = if name.is_empty() {
                Worn::Counted(skin)
            } else {
                Worn::Shown(skin)
            };
            self.world().side().skins.worn.insert(entity, worn);
        }
        Ok(())
    }

    /// `PF_cs_loadcustomskin`.
    fn loadcustomskin(&mut self) -> Result<(), RunError> {
        let (name, text) = (self.text(0)?, self.text_from(1)?);
        let skin = self.skin_of(&name, &text);
        self.give(skin.map_or(0.0, SkinId::to_float))
    }

    /// `PF_cs_releasecustomskin`.
    fn releasecustomskin(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        self.world().side().skins.release_number(number);
        Ok(())
    }

    /// `PF_cs_applycustomskin` (CSM-13.4).
    fn applycustomskin(&mut self) -> Result<(), RunError> {
        let (entity, number) = (self.entity(0)?, self.int_of(1)?);
        let entity = EdictNumber::new(entity);
        let skins = &mut self.world();
        let skins = &mut skins.side().skins;
        skins.take_off(entity);
        if let Some(skin) = SkinId::of(number.saturating_abs()) {
            skins.worn.insert(entity, Worn::Shown(skin));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec CSM-13.1: each kind of line, and the ones that are skipped
    #[test]
    fn a_skin_is_read_line_by_line() {
        let text = b"// a comment
tag_head,nothing
head, models/head.tga
replace \"left arm\" arm
meshgroup 3 2
geomset 32 1
geomset
nonsense
qwskin base
q1lower 0xff8001
q1upper 4
h2class 2
torso,last";
        let skin = SkinFile::read(b"a.skin", text);
        let parts: Vec<_> = skin
            .parts
            .iter()
            .map(|part| (&*part.surface, &*part.shader))
            .collect();
        assert_eq!(
            parts,
            [
                (b"head".as_slice(), b"models/head.tga".as_slice()),
                (b"left arm", b"arm"),
                (b"torso", b"last"),
            ]
        );
        let shown = skin
            .sets
            .iter()
            .enumerate()
            .filter(|(_, shown)| **shown != 0);
        assert_eq!(shown.collect::<Vec<_>>(), [(3, &2)]);
        assert_eq!(skin.player_skin, b"base");
        assert_eq!(skin.trousers, Some(ClothesColor::Mixed([0xff, 0x80, 1])));
        assert_eq!(skin.shirt, Some(ClothesColor::Row(4)));
        assert_eq!(skin.class, Some(2));
        assert_eq!(SkinFile::read(b"", b""), SkinFile::default());
    }

    // spec CSM-13.2: a layer's name, place, size, part and tint, each of which may be left out
    #[test]
    fn a_picture_is_put_together_from_layers() {
        let text =
            b"compose body made +skin +logo.tga@8,16:32,64$0,0,0.5,1?1,0,0,0.5 +odd$1,2\nhead,h";
        let skin = SkinFile::read(b"", text);
        let layers: Vec<_> = skin.parts.iter().map(|part| part.layers.clone()).collect();
        let whole = SkinLayer {
            image: b"skin".to_vec(),
            place: [0.0; 2],
            size: [-1.0; 2],
            part: [0.0, 0.0, 1.0, 1.0],
            tint: [1.0; 4],
        };
        let logo = SkinLayer {
            image: b"logo.tga".to_vec(),
            place: [8.0, 16.0],
            size: [32.0, 64.0],
            part: [0.0, 0.0, 0.5, 1.0],
            tint: [1.0, 0.0, 0.0, 0.5],
        };
        let odd = SkinLayer {
            image: b"odd$1,2".to_vec(),
            ..whole
        };
        assert_eq!(layers, [vec![whole, logo, odd], Vec::new()]);
        let many = [b"compose a b".to_vec(), b" +c".repeat(LAYERS + 1)].concat();
        let skin = SkinFile::read(b"", &many);
        assert_eq!(
            skin.parts.first().map(|part| part.layers.len()),
            Some(LAYERS)
        );
    }
}
