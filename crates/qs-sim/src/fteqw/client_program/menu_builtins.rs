// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_menu_cvar, PF_isserver, PF_isdemo, PF_clientstate, PF_cl_setkeydest, PF_cl_getkeydest, PF_CL_precache_sound, PF_m_precache_model, PF_m_getmodelindex, PF_m_setmodel, PF_m_setcustomskin, PF_m_setorigin, PF_m_clearscene, CopyMenuEdictToEntity, PF_m_addentity, PF_m_addentity_lighting, PF_m_renderscene, PF_menu_cprint, PF_cl_changelevel, PF_m_clipboard_got, PF_m_clipboard_get
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cl_sprint, PF_cl_bprint, PF_cl_clientcount

//! The builtins of a menu's program that need the client: its state, the keys, and the models and
//! the scenes that a menu draws (CSM-31).

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::parse::{Escapes, Quotes, quoted};
use qc_builtins::fte::{FteError, Function};
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_bytes::unicode::{Decoded, utf8_decode};
use qs_units::Vec3;

use super::frame::{ClothesColor, Connection, Cover, Hosting, Playback};
use super::scene::{DrawnAs, DrawnEntity, Lighting, RENDER_FLAGS};
use super::side::Clipboard;
use super::view::Visibility;
use crate::angle_vectors;
use crate::builtins::PARM3;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// Where `setkeydest` sends the keys, and `getkeydest` says that they go.
const TO_GAME: i32 = 0;
const TO_MENU: i32 = 2;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that only a menu has; `None` when it is another's.
    pub(super) fn menus_own(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::MenuCvar => return self.size_setting(),
            Function::Isserver => self.isserver(),
            Function::Isdemo => {
                let is_demo = match self.world().side().frame.playback {
                    Playback::Live => 0.0,
                    Playback::Demo | Playback::MultiView => 1.0,
                };
                self.give(is_demo)
            }
            Function::Clientstate => self.clientstate(),
            Function::ClClientcount => self.clientcount(),
            Function::ClSprint => self.print_to_one(),
            Function::ClBprint => self.print_to_all(),
            Function::ClChangelevel => self.changemap(),
            Function::ClSetkeydest => self.setkeydest(),
            Function::ClGetkeydest => {
                let has_menu = self.world().side().frame.covers.contains(&Cover::Menu);
                self.give(int_to_float(if has_menu { TO_MENU } else { TO_GAME }))
            }
            Function::CLPrecacheSound => self.precache_menus_sound(),
            Function::MClipboardGet => self.clipboard_get(),
            Function::MenuCprint => {
                let text = self.text_from(0);
                text.map(|text| self.world().side().asked.centre.push((0, text)))
            }
            Function::MPrecacheModel => {
                let name = self.text(0);
                name.and_then(|name| self.menus_model(&name).map(|_| ()))
            }
            Function::MGetmodelindex => {
                let name = self.text(0);
                let number = name.and_then(|name| self.menus_model(&name));
                number.and_then(|number| self.give(int_to_float(number)))
            }
            Function::MSetmodel => self.set_menus_model(),
            Function::MSetorigin => self.set_menus_origin(),
            Function::MSetcustomskin => self.set_menus_skin(),
            Function::MClearscene => {
                self.world().clear_menus_scene();
                Ok(())
            }
            Function::MRenderscene => {
                self.world().render_scene();
                Ok(())
            }
            Function::MAddentity => self.add_menus_entity(None),
            Function::MAddentityLighting => self.add_lit_entity(),
            _ => return None,
        })
    }

    /// `PF_menu_cvar` of a setting that tells the size of the screen (CSM-31.1).
    fn size_setting(&mut self) -> Option<Result<(), RunError>> {
        let name = match self.text(0) {
            Ok(name) => name,
            Err(error) => return Some(Err(error)),
        };
        let screen = self.world().side().frame.screen;
        let ([width, height], [across, down]) = (screen.size, screen.pixels);
        let value = match name.as_slice() {
            b"vid_conwidth" => width,
            b"vid_conheight" => height,
            b"vid_pixwidth" => across,
            b"vid_pixheight" => down,
            _ => return None,
        };
        Some(self.give(value))
    }

    /// `PF_isserver`: half a server is one with a single player.
    fn isserver(&mut self) -> Result<(), RunError> {
        const ALONE: f32 = 0.5;
        let is_server = match self.world().side().frame.hosting {
            Hosting::Elsewhere => 0.0,
            Hosting::Alone => ALONE,
            Hosting::Shared => 1.0,
        };
        self.give(is_server)
    }

    /// `PF_clientstate`: `ca_disconnected` or `ca_connected` of NetQuake.
    fn clientstate(&mut self) -> Result<(), RunError> {
        const DISCONNECTED: f32 = 1.0;
        const CONNECTED: f32 = 2.0;
        let mut world = self.world();
        let frame = &world.side().frame;
        let is_away = match frame.hosting {
            Hosting::Elsewhere => frame.connection == Connection::None,
            Hosting::Alone | Hosting::Shared => false,
        };
        self.give(if is_away { DISCONNECTED } else { CONNECTED })
    }

    /// How many players the server that runs here has room for; `None` when none runs here.
    fn own_slots(&mut self) -> Option<usize> {
        let mut world = self.world();
        let frame = &world.side().frame;
        match frame.hosting {
            Hosting::Elsewhere => None,
            Hosting::Alone => Some(1),
            Hosting::Shared => Some(frame.players.len()),
        }
    }

    fn clientcount(&mut self) -> Result<(), RunError> {
        let slots = self.own_slots().unwrap_or(0);
        self.give(int_to_float(i32::try_from(slots).unwrap_or(i32::MAX)))
    }

    /// `PF_cl_sprint`: a text for one player of the server that runs here.
    fn print_to_one(&mut self) -> Result<(), RunError> {
        let place = usize::try_from(self.int_of(0)?).ok();
        let text = self.text_from(1)?;
        let slots = self.own_slots().unwrap_or(0);
        if let Some(place) = place.filter(|place| *place < slots) {
            let mut world = self.world();
            world.side().asked.to_players.push((Some(place), text));
        }
        Ok(())
    }

    fn print_to_all(&mut self) -> Result<(), RunError> {
        let text = self.text_from(0)?;
        if self.own_slots().is_some() {
            self.world().side().asked.to_players.push((None, text));
        }
        Ok(())
    }

    /// `PF_cl_changelevel`: not while the client is on another's server.
    fn changemap(&mut self) -> Result<(), RunError> {
        const ROOM: usize = 1024;
        let map = self.text(0)?;
        let mut world = self.world();
        let is_away = world.side().frame.connection == Connection::None;
        if is_away || self.own_slots().is_some() {
            let map = quoted(&map, ROOM, Quotes::Written, Escapes::None);
            let line = [b"changelevel ", &*map, b"\n"].concat();
            // A full command buffer drops the text, as FTEQW's does.
            let _kept = self.server.builtins.engine_mut().append_command(&line);
        }
        Ok(())
    }

    /// `PF_cl_setkeydest` (CSM-31.9).
    fn setkeydest(&mut self) -> Result<(), RunError> {
        let to = self.int_of(0)?;
        let mut world = self.world();
        let side = world.side();
        let covers = &mut side.frame.covers;
        match to {
            TO_GAME => {
                covers.remove(&Cover::Menu);
                side.has_menu = false;
            }
            TO_MENU => {
                side.has_menu = true;
                covers.remove(&Cover::Message);
                if covers.insert(Cover::Menu) {
                    covers.remove(&Cover::Console);
                }
            }
            _ => return self.refuse_with(FteError::KeyDestination(to)),
        }
        Ok(())
    }

    /// `PF_CL_precache_sound`: gives the name back, unless it is empty.
    fn precache_menus_sound(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        if name.is_empty() {
            return self.give_int(0);
        }
        self.world().side().asked.sounds.push(name);
        self.give_name()
    }

    /// `PF_m_clipboard_get`: tells the program of each character that was copied (CSM-31.10).
    fn clipboard_get(&mut self) -> Result<(), RunError> {
        const PASTE: f32 = 8.0;
        const BAD: u32 = 0xfffd;
        let kind = match self.int_of(0)? {
            0 => Clipboard::Copied,
            _ => Clipboard::Selected,
        };
        let mut world = self.world();
        let copied = world.side().devices.get().copied_text(kind);
        let copied = copied.unwrap_or_default();
        let mut rest = copied.as_slice();
        while rest.first().is_some_and(|byte| *byte != 0) {
            let (code, taken, decoded) = utf8_decode(rest);
            rest = rest.get(taken..).unwrap_or_default();
            let code = match decoded {
                Decoded::Good => code,
                _ => BAD,
            };
            let character = double_to_float(code.into());
            world.side().told_key = [0.0, character];
            let parms = [PASTE, 0.0, character, 0.0].map(Slot::from_f32);
            world.tell_program("Menu_InputEvent", parms)?;
            world.side().told_key = [0.0; 2];
        }
        Ok(())
    }

    /// `Mod_ForName`: the number of the model `name`, which gets one when it is first named; 0 for
    /// an empty name (CSM-31.11).
    fn menus_model(&mut self, name: &[u8]) -> Result<i32, RunError> {
        let name = String::from_utf8_lossy(name);
        if name.is_empty() {
            return Ok(0);
        }
        let engine = self.server.builtins.engine();
        let known = engine.precache_index(Precache::Model, &name);
        let next = engine.precache_names(Precache::Model).len().max(1);
        let number = known.unwrap_or(next);
        if known.is_none() {
            let game = self.world().game();
            self.server.learn(Precache::Model, number, &name, game);
        }
        let number = i32::try_from(number).unwrap_or(i32::MAX);
        // It is read now, so that what is wrong with it is said now.
        self.world().model_file(number)?;
        Ok(number)
    }

    /// `PF_m_setmodel`.
    fn set_menus_model(&mut self) -> Result<(), RunError> {
        let (n, name) = (self.entity(0)?, self.text(1)?);
        let text = Slot::from_i32(self.whole(1)?);
        let number = self.menus_model(&name)?;
        let mut world = self.world();
        world.set_extra_slots(n, "model", [text]);
        world.set_extra_slots(n, "modelindex", [Slot::from_f32(int_to_float(number))]);
        let look = world.look_of(number, &String::from_utf8_lossy(&name))?;
        for (field, corner) in [("mins", look.size.mins()), ("maxs", look.size.maxs())] {
            world.set_extra_slots(n, field, corner.get().map(Slot::from_f32));
        }
        Ok(())
    }

    /// `PF_m_setorigin`.
    fn set_menus_origin(&mut self) -> Result<(), RunError> {
        let (n, origin) = (self.entity(0)?, self.point(1)?);
        let mut world = self.world();
        world.set_extra_slots(n, "origin", origin.get().map(Slot::from_f32));
        Ok(())
    }

    /// `PF_m_setcustomskin` (CSM-31.12).
    fn set_menus_skin(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let (name, text) = (self.text(1)?, self.text_from(2)?);
        let mut world = self.world();
        let worn = float_to_int(world.extra(n, SKIN));
        if worn > 0 {
            world.side().skins.release_number(worn);
            world.set_extra_slots(n, SKIN, [Slot::ZERO]);
        }
        if name.is_empty() && text.is_empty() {
            return Ok(());
        }
        let skin = self.skin_of(&name, &text);
        let number = skin.map_or(0.0, |skin| skin.to_float());
        // Below 0 is a skin that does not go with the entity.
        let number = if text.is_empty() { -number } else { number };
        let mut world = self.world();
        world.set_extra_slots(n, SKIN, [Slot::from_f32(number)]);
        Ok(())
    }

    fn add_lit_entity(&mut self) -> Result<(), RunError> {
        let lighting = Lighting {
            direction: self.point(1)?,
            average: self.point(2)?,
            range: self.point(PARM3)?,
        };
        self.add_menus_entity(Some(lighting))
    }

    /// `PF_m_addentity`.
    fn add_menus_entity(&mut self, lighting: Option<Lighting>) -> Result<(), RunError> {
        let n = self.entity(0)?;
        if n == 0 || self.call().is_free(EdictNumber::new(n)) {
            let text = b"Tried drawing a free/removed/world entity\n";
            return self.world().con_printf(text);
        }
        let model = self.world().menus_text(n, "model");
        let number = self.menus_model(&model)?;
        let mut world = self.world();
        if world.model_file(number)?.is_some() {
            let model_name = String::from_utf8_lossy(&model).into_owned();
            let drawn = DrawnEntity {
                lighting,
                ..world.menus_drawn(n, (number, model_name))
            };
            world.add_own(drawn);
        }
        Ok(())
    }
}

/// The field with the number of an entity's own skin.
const SKIN: &str = "skinobject";

impl ServerCall<'_, '_, '_> {
    /// The text of entity `n`'s field `name`.
    fn menus_text(&self, n: usize, name: &str) -> Vec<u8> {
        self.string_text(self.extra_raw(n, name))
    }

    /// `PF_m_clearscene`: an empty scene without the map (CSM-31.13).
    fn clear_menus_scene(&mut self) {
        self.clear_scene();
        self.side().view.world = Visibility::Hidden;
    }

    /// `CopyMenuEdictToEntity`: how entity `n` is drawn with the model of this number and name
    /// (CSM-31.14).
    fn menus_drawn(&mut self, n: usize, (model, model_name): (i32, String)) -> DrawnEntity {
        /// `CSQCRF_DEPTHHACK` and `CSQCRF_ADDITIVE`.
        const KNOWN: [DrawnAs; 2] = [DrawnAs::NEAR, DrawnAs::ADDED];
        const WITH_COLORS: i32 = 1024;
        let origin = self.extra_vector(n, "origin");
        let angles = self.extra_vector(n, "angles").get();
        let (forward, right, up) = angle_vectors(angles);
        let render_flags = float_to_int(self.extra(n, "renderflags"));
        let drawn_as = RENDER_FLAGS
            .into_iter()
            .filter(|(bit, way)| render_flags & bit != 0 && KNOWN.contains(way))
            .fold(DrawnAs::default(), |ways, (_, way)| ways.with(way));
        let (shirt, trousers) = if float_to_int(self.extra(n, "colormap")) >= WITH_COLORS {
            let (_, shirt, trousers) = self.clothes_of(n);
            (shirt, trousers)
        } else {
            (ClothesColor::SHIRT, ClothesColor::TROUSERS)
        };
        let tint = self.extra_vector(n, "colormod");
        let alpha = self.extra(n, "alpha");
        let skin = float_to_int(self.extra(n, SKIN));
        DrawnEntity {
            // `keynum` is 0 for all of them.
            key: 0,
            model,
            model_name,
            origin,
            old_origin: Vec3::ZERO,
            angles,
            axes: [forward, -right, up],
            scale: 1.0,
            drawn_as,
            shown: self.frame_state(n),
            player: None,
            shirt,
            trousers,
            tint: (!tint.is_zero()).then_some(tint),
            alpha: if alpha == 0.0 { 1.0 } else { alpha },
            glow: Vec3::splat(1.0),
            draw_flags: 0,
            own_light: 0,
            skin: float_to_int(self.extra(n, "skin")),
            fatness: 0.0,
            shader: None,
            custom_skin: self.side().skins.numbered(skin.saturating_abs()),
            lighting: None,
        }
    }
}
