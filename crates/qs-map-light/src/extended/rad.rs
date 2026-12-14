// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/entities.cc, ParseLightsFile, ParseEntityLights
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, light_main, light_postinitialize

//! The surface lights files (LIGHT-16.6): `lights.rad`, `<map>.rad` and the file `-radlights`
//! names, each a template for surface lights that is not the map's.

use std::path::Path;

use qs_bsp::{Bsp, BspLoader};
use qs_map_bsp::Dialect;

use crate::extended::keys::{Dict, Value, World};
use crate::extended::parser::Parser;
use crate::{AXES, EntityText, Light, LightError, LightWarning};

/// The extension of a surface lights file written as entities.
const ENTITIES_EXTENSION: &str = "ent";
/// The extension of a map's own surface lights file, `<map>.rad` (LIGHT-16.6).
pub const RAD_EXTENSION: &str = "rad";
/// The surface lights file `light` reads for every map (LIGHT-16.6).
pub const LIGHTS_RAD: &str = "lights.rad";

/// A surface lights file `-radlights` or the worldspawn's `_radlights` names, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadFile<'a> {
    /// Its name, as given: `.ent` at its end makes it a file of entities.
    pub name: &'a str,
    /// Its text, none when it could not be read.
    pub text: Option<&'a [u8]>,
}

/// The surface lights files `light` reads besides the BSP, each a text or none when it is not
/// there (LIGHT-16.6). ericw-tools reads `lights.rad` from the directory it runs in and
/// `<map>.rad` beside the map; the caller finds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadFiles<'a> {
    /// `lights.rad`, read for every map but one whose own `.rad` is that name.
    pub lights: Option<&'a [u8]>,
    /// `<map>.rad`.
    pub map: Option<&'a [u8]>,
    /// The file [`Light::radlights`](crate::Light::radlights) names.
    pub named: Option<RadFile<'a>>,
}

impl RadFiles<'_> {
    /// `ParseLightsFile` of `lights.rad` then `<map>.rad`, which `light_main` reads before
    /// the BSP: the templates they give, added to `dicts`, and the warnings of their reading
    /// (LIGHT-16.6).
    ///
    /// # Errors
    ///
    /// [`LightError::RadColour`] for a line whose colour is not three numbers, and
    /// [`LightError::QuotedEof`].
    pub(crate) fn beside(
        self,
        dicts: &mut Vec<Dict>,
        warnings: &mut Vec<LightWarning>,
    ) -> Result<(), LightError> {
        for (text, of) in [
            (self.lights, EntityText::LightsRad),
            (self.map, EntityText::MapRad),
        ] {
            if let Some(text) = text {
                dicts.extend(Self::lines(text, of, warnings)?);
            }
        }
        Ok(())
    }

    /// `ParseLightsFile` of the named file, which `light_postinitialize` reads after the
    /// entities: as entities when its name ends in `.ent`, else as lines, and warned of when
    /// it could not be read (LIGHT-16.6).
    ///
    /// # Errors
    ///
    /// As [`RadFiles::beside`], and the errors of [`Parser::entities`] for a file of entities.
    pub(crate) fn named(
        self,
        dicts: &mut Vec<Dict>,
        warnings: &mut Vec<LightWarning>,
    ) -> Result<(), LightError> {
        let Some(named) = self.named else {
            return Ok(());
        };
        let of = EntityText::Radlights;
        match named.text {
            None => warnings.push(LightWarning::RadlightsUnreadable {
                name: named.name.to_owned(),
            }),
            Some(text)
                if Path::new(named.name)
                    .extension()
                    .is_some_and(|ext| ext == ENTITIES_EXTENSION) =>
            {
                dicts.extend(Parser::new(text, of).entities(warnings)?);
            }
            Some(text) => dicts.extend(Self::lines(text, of, warnings)?),
        }
        Ok(())
    }

    /// `ParseLightsFile`'s lines: on each line with a token, a template for the texture it
    /// names, whose `_color` is the three numbers after it, written as `{}` writes a
    /// `float`, and whose `light` is the token after them, none when there is none.
    fn lines(
        text: &[u8],
        of: EntityText,
        warnings: &mut Vec<LightWarning>,
    ) -> Result<Vec<Dict>, LightError> {
        let mut dicts = Vec::new();
        for line in text.split(|&b| b == b'\n') {
            let mut parser = Parser::new(line, of);
            let Some(texture) = parser.token(warnings)? else {
                continue;
            };
            let mut dict = Dict::default();
            dict.set(b"_surface", texture);
            let mut colour = [0.0_f32; AXES];
            for channel in &mut colour {
                let token = parser.token(warnings)?.unwrap_or_default();
                *channel = Value::number(&token).ok_or(LightError::RadColour { of })?;
            }
            let [r, g, b] = colour;
            dict.set(b"_color", format!("{r} {g} {b}").into_bytes());
            dict.set(b"light", parser.token(warnings)?.unwrap_or_default());
            dicts.push(dict);
        }
        Ok(dicts)
    }
}

impl Light {
    /// The name of the surface lights file `light_postinitialize` reads: the first of
    /// `-radlights`' names and the worldspawn's `_radlights`, in the order the set of them
    /// keeps (LIGHT-16.6). None in the id dialect, or with no name. The caller reads the file,
    /// as [`RadFile`], and gives it in [`Extras`](crate::Extras).
    ///
    /// # Errors
    ///
    /// [`LightError::Format`] for a BSP that cannot be read, and the errors reading its
    /// entities and the worldspawn's settings give.
    pub fn radlights(&self, bsp: &[u8]) -> Result<Option<String>, LightError> {
        if self.dialect == Dialect::Id {
            return Ok(None);
        }
        let read = Bsp::read_format(bsp, BspLoader::FitzQuake, self.game, &[])
            .map_err(|_| LightError::Format)?;
        let dicts =
            Parser::new(read.entity_lump, EntityText::EntityLump).entities(&mut Vec::new())?;
        let world = dicts.first().ok_or(LightError::NoWorldspawn)?;
        let (world, _) = World::read(world, &self.options).map_err(LightError::Option)?;
        Ok(world
            .light
            .radlights
            .get()
            .first()
            .map(|name| String::from_utf8_lossy(name).into_owned()))
    }
}

#[cfg(test)]
mod tests;
