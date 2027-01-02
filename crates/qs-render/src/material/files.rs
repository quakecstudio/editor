// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_DoReload, Shader_MakeCache, Shader_LocateSource, Shader_ParseShader, R_LoadShader
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_CleanUpPath

//! Where the script of a material is (FTEMAT-2).

use std::collections::HashMap;
use std::rc::Rc;

use super::reader::Dialect;
use super::words::{Comma, Within, Words};
use super::{Material, Setting, Usual, without_arguments};

/// Reads a file of the game by its name.
pub(crate) type ReadFile<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// The game's files of materials.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialFiles {
    files: Vec<(Rc<[u8]>, Dialect)>,
    /// By name in small letters, which file has the material, and where in it.
    places: HashMap<String, (usize, usize)>,
    /// The text of each setting, by its name in small letters.
    settings: HashMap<String, String>,
}

impl MaterialFiles {
    /// Where the files are, and how they end, in the order that FTE reads them. Of two materials
    /// of one name the first counts.
    pub const FOLDERS: [(&str, &str, Dialect); 4] = [
        ("materials", ".mtr", Dialect::Doom3),
        ("shaders", ".shader", Dialect::Quake3),
        ("scripts", ".shader", Dialect::Quake3),
        ("scripts", ".rscript", Dialect::Quake3),
    ];
    /// The name of a material that has none.
    const UNNAMED: &str = "gfx/unspecified";

    /// Takes in a file of materials.
    pub fn add(&mut self, text: Vec<u8>, dialect: Dialect) {
        let file = self.files.len();
        let mut words = Words::new(&text, 0);
        loop {
            let name = words.next(Within::TheText, Comma::Ends);
            if name.is_empty() {
                break;
            }
            let name = clean_path(&name).to_ascii_lowercase();
            let at = words.at();
            self.places.entry(name).or_insert((file, at));
            if !words.skip_material() {
                break;
            }
        }
        self.files.push((text.into(), dialect));
    }

    /// Takes in what the scripts may ask of the game's settings.
    pub fn follow_settings<'a>(&mut self, settings: impl IntoIterator<Item = (&'a str, &'a str)>) {
        let settings = settings.into_iter();
        self.settings = settings
            .map(|(name, text)| (name.to_ascii_lowercase(), text.to_owned()))
            .collect();
    }

    /// `R_LoadShader`: the material `name`, which is drawn as `usual` when no file says how.
    #[must_use]
    pub(crate) fn material(&self, name: &str, usual: Usual<'_>, read: ReadFile<'_>) -> Material {
        let setting: Setting<'_> = &|name| self.settings.get(&name.to_ascii_lowercase()).cloned();
        let name = if name.is_empty() { Self::UNNAMED } else { name };
        let full = clean_path(name);
        let clean = without_arguments(&full);
        let short = without_extension(clean);
        let find = |file: &str| self.parse(&full, file, (read, setting));
        find(clean)
            .or_else(|| (short != clean).then(|| find(short)).flatten())
            .or_else(|| match usual {
                // A game may have its own way to draw what no script says.
                Usual::Skin => find("defaultskin"),
                Usual::Script(_) => None,
            })
            .unwrap_or_else(|| usual.material(&full, setting))
    }

    /// `Shader_ParseShader`: the material `full` by the script of the name `found`: from a file of
    /// its own, or from one of the others.
    fn parse(
        &self,
        full: &str,
        found: &str,
        (read, setting): (ReadFile<'_>, Setting<'_>),
    ) -> Option<Material> {
        if !found.contains(':') {
            let own = match found.get(without_extension(found).len()..) {
                Some("") => read(&format!("{found}.mat")),
                Some(".mat") => read(found),
                _ => None,
            };
            if let Some(text) = own {
                let mut words = Words::new(&text, 0);
                let mut opens = || words.next(Within::TheText, Comma::Belongs).starts_with('{');
                if opens() || opens() {
                    return Some(Material::read(full, (words, Dialect::Quake3), setting));
                }
                tracing::warn!(file = found, "the file does not appear to contain a shader");
            }
        }
        let &(file, at) = self.places.get(&found.to_ascii_lowercase())?;
        let (text, dialect) = self.files.get(file)?;
        let mut words = Words::new(text, at);
        words
            .next(Within::TheText, Comma::Ends)
            .starts_with('{')
            .then(|| Material::read(full, (words, *dialect), setting))
    }
}

/// `COM_StripExtension`: `name` before the dot of its last part, and before the dot before a `.gz`
/// or `.xz`.
pub(crate) fn without_extension(name: &str) -> &str {
    let part = name.rfind('/').map_or(0, |slash| slash.saturating_add(1));
    let mut short = name;
    while let Some((before, extension)) = short.rsplit_once('.')
        && before.len() >= part
    {
        short = before;
        if !matches!(extension, "gz" | "xz") {
            break;
        }
    }
    short
}

/// `COM_CleanUpPath`: `name` with `/` between its parts, without `..` and without a `/` before it.
fn clean_path(name: &str) -> String {
    let mut path = name.replace('\\', "/");
    while let Some(dots) = path.find("..") {
        let after = path.split_off(dots);
        if let Some(slash) = path.rfind('/') {
            path.truncate(slash);
        }
        path.push_str(after.get("..".len()..).unwrap_or(""));
    }
    path.trim_start_matches('/').to_owned()
}
