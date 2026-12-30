// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cvar, PF_cl_cprint, PF_cs_makevectors, PF_cs_remove, PF_cs_removeinstant, PF_cs_getentitytoken, PF_cs_break, PF_cs_OpenPortal

//! The builtins that a client's program has in common with the server's, where the client's own
//! answer another way (CSM-10).

use qc_builtins::fte::Function;
use qc_builtins::fte::value::EntityWords;
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qs_bytes::cursor::Cursor;

use super::side::Flavour;
use crate::angle_vectors;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// What the console colours a warning with, `CON_WARNING`.
pub(super) const WARNING: &str = "^&E0";

impl MapCall<'_, '_, '_> {
    /// Answers builtin `number`, which is `function`, when it is one that only a client has or that
    /// a client answers in its own way.
    pub(in crate::fteqw) fn client_answer(
        &mut self,
        function: Function,
        number: u32,
    ) -> Option<Result<(), RunError>> {
        if let Some(done) = self.clients_own(function, number) {
            return Some(done);
        }
        if let Some(done) = self.menus_own(function) {
            return Some(done);
        }
        if let Some(done) = self.players(function) {
            return Some(done);
        }
        if let Some(done) = self.moves(function) {
            return Some(done);
        }
        if let Some(done) = self.client_moving(function) {
            return Some(done);
        }
        if let Some(done) = self.client_models(function) {
            return Some(done);
        }
        if let Some(done) = self.client_skins(function) {
            return Some(done);
        }
        if let Some(done) = self.client_sounds(function) {
            return Some(done);
        }
        if let Some(done) = self.client_effects(function) {
            return Some(done);
        }
        if let Some(done) = self.client_lights(function) {
            return Some(done);
        }
        if let Some(done) = self.client_view(function) {
            return Some(done);
        }
        if let Some(done) = self.client_scene(function) {
            return Some(done);
        }
        if let Some(done) = self.client_polygons(function) {
            return Some(done);
        }
        if let Some(done) = self.pictures(function) {
            return Some(done);
        }
        if let Some(done) = self.texts(function) {
            return Some(done);
        }
        if let Some(done) = self.dynamic_lights(function) {
            return Some(done);
        }
        if let Some(done) = self.client_input(function) {
            return Some(done);
        }
        if let Some(done) = self.computer(function) {
            return Some(done);
        }
        if let Some(done) = self.server_browser(function) {
            return Some(done);
        }
        if let Some(done) = self.videos(function) {
            return Some(done);
        }
        if let Some(done) = self.consoles(function) {
            return Some(done);
        }
        if let Some(done) = self.client_entities(function) {
            return Some(done);
        }
        self.message(function)
    }

    /// Answers builtin `number`, which is `function`, as a client does; `None` when it does what
    /// the server does, or is another group's.
    fn clients_own(&mut self, function: Function, number: u32) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::NoCSQC => self.read(|call| call.call().makes_no_sense(number)),
            Function::Cvar => return self.screen_setting(),
            Function::ClCprint => self.cprint(),
            Function::CsMakevectors => self.makevectors(),
            Function::CsRemove => self.remove("Unable to remove the world.\n"),
            Function::CsRemoveinstant => self.remove("Unable to remove the world. Try godmode.\n"),
            Function::CsGetentitytoken => self.getentitytoken(),
            Function::CsBreak => {
                self.call().warn("break statement\n");
                Ok(())
            }
            // No map of Quake's or Half-Life's has areas.
            Function::CsOpenPortal => Ok(()),
            _ => return None,
        })
    }

    /// `PF_cvar` of a setting that tells the size of the screen (CSM-10.2).
    fn screen_setting(&mut self) -> Option<Result<(), RunError>> {
        let name = match self.text(0) {
            Ok(name) => name,
            Err(error) => return Some(Err(error)),
        };
        let mut world = self.world();
        let side = world.side();
        let [width, height] = side.frame.screen.size;
        let (value, warning) = match name.as_slice() {
            b"vid_conwidth" => (
                width,
                "vid_conwidth - use (vector)getviewprop(VF_SCREENVSIZE)",
            ),
            b"vid_conheight" => (
                height,
                "vid_conheight - use (vector)getviewprop(VF_SCREENVSIZE)",
            ),
            _ => return None,
        };
        match side.flavour {
            Flavour::Fte => world.deprecate(warning),
            Flavour::DarkPlaces => {}
        }
        Some(self.give(value))
    }

    fn cprint(&mut self) -> Result<(), RunError> {
        let text = self.text_from(0)?;
        let mut world = self.world();
        let side = world.side();
        if let Some(seat) = side.seat {
            side.asked.centre.push((seat, text));
        }
        Ok(())
    }

    fn makevectors(&mut self) -> Result<(), RunError> {
        const AXES: [&str; 3] = ["v_forward", "v_right", "v_up"];
        let angles = self.point(0)?.get();
        let mut world = self.world();
        let has_all = AXES
            .into_iter()
            .all(|name| world.named_global(name).is_some());
        if !has_all {
            return Err(self.run_failure(
                "PF_makevectors: one of v_forward, v_right or v_up was not defined\n",
            ));
        }
        let (forward, right, up) = angle_vectors(angles);
        for (name, axis) in AXES.into_iter().zip([forward, right, up]) {
            world.set_named_global(name, axis.get().map(Slot::from_f32));
        }
        Ok(())
    }

    /// `PF_cs_remove`, and `PF_cs_removeinstant`, which says something else of the world.
    pub(super) fn remove(&mut self, of_world: &str) -> Result<(), RunError> {
        let entity = EdictNumber::new(self.entity(0)?);
        if self.call().is_free(entity) {
            self.world().deprecate("Tried removing free entity");
            return Ok(());
        }
        if entity == EdictNumber::WORLD {
            self.call().warn(of_world);
            return Ok(());
        }
        if self.call().is_read_only(entity) {
            let number = entity.index();
            self.call().warn(&format!("Entity {number} is readonly.\n"));
            return Ok(());
        }
        let now = self.server.builtins.engine().fte.entity_clock;
        self.server.collision.unlink(entity.index());
        self.call().free_entity(entity, now.unwrap_or(0.0));
        Ok(())
    }

    /// `PF_cs_getentitytoken`: with a text, starts reading it (the map's own when it is empty);
    /// without one, gives its next word (CSM-10.5).
    fn getentitytoken(&mut self) -> Result<(), RunError> {
        if self.call().argc() > 0 {
            let text = self.text(0)?;
            let mut world = self.world();
            let side = world.side();
            let text = if text.is_empty() {
                side.map_text.clone()
            } else {
                text
            };
            side.words = Some((text, 0));
            return self.give_int(0);
        }
        let mut world = self.world();
        let words = &mut world.side().words;
        let next = words.as_mut().and_then(|(text, at)| {
            let mut cursor = Cursor { text, at: *at };
            let word = cursor.next_word();
            *at = cursor.at;
            word
        });
        match next {
            Some(word) => self.give_text(word),
            None => {
                *words = None;
                self.give_int(0)
            }
        }
    }
}

/// `cl_csqc_nodeprecate`: a setting that keeps the warnings off the console.
const QUIET: &str = "cl_csqc_nodeprecate";

impl ServerCall<'_, '_, '_> {
    /// `csqc_deprecated`: says that the program does what it should no longer do. Only the first
    /// time is said (CSM-10.1).
    pub(super) fn deprecate(&mut self, what: &str) {
        let warned = &mut self.side().warned;
        *warned = warned.saturating_add(1);
        if *warned == 1 && !self.is_on(QUIET) {
            let text = format!("{WARNING}csqc deprecation warning: {what}\n");
            self.server.builtins.engine_mut().fte.print(text.as_bytes());
        }
    }

    /// Says how many warnings were not printed, as the program ends.
    pub(super) fn count_deprecated(&mut self) {
        let more = self.side().warned.saturating_sub(1);
        if more > 0 && !self.is_on(QUIET) {
            let text = format!("total {more} csqc deprecation warnings suppressed\n");
            self.server.builtins.engine_mut().fte.print(text.as_bytes());
        }
    }
}
