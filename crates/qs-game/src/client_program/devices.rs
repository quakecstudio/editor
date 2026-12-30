// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_DoReload

//! What the first player's client answers for its program, and the painter of what the program
//! draws, which has the pictures and the fonts that the program asks about (CSM-33.4).

use std::cell::RefCell;
use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_builtins::fte::funstring::Drawn;
use qs_render::{GameFiles, MaterialFiles, PaintFrame, PaintRequest, Painter, Palette};
use qs_sim::client_program::{Devices, Drawing, Font, Image};
use qs_vfs::{BaseFolders, LoadedFile, StdFs, Vfs};

use super::copy_settings;

/// The game's files, as the painter asks for them.
struct SearchPath(Rc<Vfs<StdFs>>);

impl GameFiles for SearchPath {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let found = self.0.load(name.as_bytes()).ok().flatten();
        found.map(LoadedFile::into_bytes)
    }

    fn depth(&self, name: &str) -> Option<usize> {
        self.0.depth(name.as_bytes(), BaseFolders::Counted)
    }

    fn system_font(&self, name: &str) -> Option<Vec<u8>> {
        let places = [
            format!("/usr/share/fonts/{name}"),
            format!("/usr/share/fonts/truetype/{name}.ttf"),
            format!("/usr/share/fonts/truetype/msttcorefonts/{name}.ttf"),
        ];
        let is_a_name = !name.contains("..");
        let mut places = places.iter().filter(|_| is_a_name);
        places.find_map(|place| std::fs::read(place).ok())
    }
}

/// The devices of the first player's client.
pub(super) struct HostDevices {
    painter: RefCell<Painter>,
}

impl HostDevices {
    /// The devices of the game on `search_path`, whose 8-bit pictures are in the colours of
    /// `palette`.
    pub(super) fn new(search_path: &Rc<Vfs<StdFs>>, palette: &Palette) -> Self {
        let files = Rc::new(SearchPath(Rc::clone(search_path)));
        let mut painter = Painter::new(files, palette.clone(), Cvars::default());
        let names = search_path.files();
        for (folder, extension, dialect) in MaterialFiles::FOLDERS {
            let scripts = names.iter().filter(|file| {
                let name = file.name().to_ascii_lowercase();
                let rest = name
                    .strip_prefix(folder.as_bytes())
                    .and_then(|rest| rest.strip_prefix(b"/"));
                rest.is_some_and(|rest| {
                    !rest.contains(&b'/') && rest.ends_with(extension.as_bytes())
                })
            });
            for script in scripts {
                if let Ok(Some(text)) = search_path.load(script.name()) {
                    painter.add_materials(text.into_bytes(), dialect);
                }
            }
        }
        Self {
            painter: RefCell::new(painter),
        }
    }

    /// Has the painter follow `settings`.
    pub(super) fn follow(&self, settings: &Cvars) {
        copy_settings(settings, self.painter.borrow_mut().settings_mut());
    }

    pub(super) fn paint(&self, request: &PaintRequest<'_>) -> PaintFrame {
        self.painter.borrow_mut().paint(request)
    }

    /// Takes in what `drawings` say of later frames, when nobody sees theirs.
    pub(super) fn pass_over(&self, drawings: &[Drawing]) {
        self.painter.borrow_mut().pass_over(drawings);
    }
}

impl Devices for HostDevices {
    fn picture_size(&self, name: &[u8]) -> Option<[i32; 2]> {
        self.painter.borrow_mut().picture_size(name)
    }

    fn has_shader(&self, name: &[u8]) -> bool {
        self.painter.borrow().knows(name)
    }

    fn image(&self, _name: &[u8], file: &[u8]) -> Option<Image> {
        self.painter.borrow().read_image(file)
    }

    fn glyph_width(&self, font: &Font, glyph: Drawn) -> i32 {
        self.painter.borrow_mut().glyph_width(font, glyph)
    }
}
