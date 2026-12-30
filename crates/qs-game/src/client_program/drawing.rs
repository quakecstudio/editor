// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_screen.c, GLSCR_UpdateScreen
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_screen.c, SCR_DrawTwoDimensional
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/sbar.c, Sbar_Draw, Sbar_DrawScoreboard

//! What of a frame the client's program draws, and what it leaves to the client (CSM-33).

use std::collections::BTreeSet;

use qs_client::{Client, DrawnParts, Hud, KeyDest, Scene, ScreenPic};
use qs_render::{DrawnView, MapCallback, PaintFrame, PaintRequest};
use qs_sim::client_program::{Asked, Connection, Cover, HudFunction, Screen};

use super::LevelProgram;

/// Who draws a part of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrawnBy {
    #[default]
    Client,
    Program,
}

impl DrawnBy {
    /// The program, when it says that it has drawn the part.
    const fn told(drawn: Option<bool>) -> Self {
        match drawn {
            Some(true) => Self::Program,
            Some(false) | None => Self::Client,
        }
    }
}

/// What a program has drawn of a frame, and what it asks for beside that.
#[derive(Debug, Default)]
pub(crate) struct ProgramDrawing {
    /// The whole view, with the status bar and the scoreboard.
    pub(crate) view: DrawnBy,
    bar: DrawnBy,
    scores: DrawnBy,
    pub(crate) asked: Asked,
}

impl ProgramDrawing {
    /// Takes what the program has drawn itself out of `hud`, the client's own (CSM-33.3).
    pub(crate) fn take_from(&self, hud: &mut Hud) {
        match self.view {
            DrawnBy::Client => {}
            DrawnBy::Program => {
                hud.bar.clear();
                hud.overlay.clear();
                hud.crosshair = None;
                hud.screen.retain(|pic| match pic {
                    ScreenPic::Fps(_) | ScreenPic::FrameRate(..) | ScreenPic::Loading => true,
                    ScreenPic::Net
                    | ScreenPic::Turtle
                    | ScreenPic::Pause
                    | ScreenPic::Clock(..)
                    | ScreenPic::DevStats(_) => false,
                });
            }
        }
        match self.bar {
            DrawnBy::Client => {}
            DrawnBy::Program => hud.bar.clear(),
        }
        match self.scores {
            DrawnBy::Client => {}
            DrawnBy::Program => hud.overlay.clear(),
        }
    }
}

impl LevelProgram {
    /// Has the program draw a frame on a screen of `pixels`, while the keys go to `dest`. `None`
    /// without a program (CSM-33.2).
    ///
    /// The client's own view of the frame must have been worked out before.
    pub(crate) fn draw(
        &mut self,
        client: &mut Client,
        pixels: [f32; 2],
        dest: KeyDest,
    ) -> Option<ProgramDrawing> {
        self.show(client);
        self.frame.screen = Screen::of(pixels, &self.settings);
        self.devices.follow(&self.settings);
        self.running.as_ref()?;
        self.frame.connection = Connection::Active;
        self.frame.covers = match dest {
            KeyDest::Game => BTreeSet::new(),
            KeyDest::Console => BTreeSet::from([Cover::Console]),
            KeyDest::Menu => BTreeSet::from([Cover::Menu]),
        };
        let mut drawing = ProgramDrawing::default();
        let view = self.call(|program, progs, lent| Ok(program.draw_view(progs, lent)?));
        drawing.view = DrawnBy::told(view);
        match drawing.view {
            DrawnBy::Program => client.leave_to_program(Vec::new()),
            DrawnBy::Client => {
                let own =
                    self.call(|program, progs, lent| Ok(program.follow_entities(progs, lent)?));
                client.leave_to_program(own.unwrap_or_default());
                let scores = client.shown_scores();
                let mut draw = |function| {
                    DrawnBy::told(self.call(|program, progs, lent| {
                        Ok(program.draw_hud(progs, lent, (function, scores))?)
                    }))
                };
                drawing.bar = draw(HudFunction::Bar);
                // `Sbar_DrawScoreboard`: "if (Key_Dest_Has(~kdm_game)) return;".
                drawing.scores = match dest {
                    KeyDest::Game => draw(HudFunction::Scores),
                    KeyDest::Console | KeyDest::Menu => DrawnBy::Client,
                };
            }
        }
        if let Some(running) = &mut self.running {
            drawing.asked = running.program.take_asked();
        }
        self.devices.follow(&self.settings);
        Some(drawing)
    }

    /// What `drawing` shows of the frame that `callback` is of, with the engine's own things in
    /// `scene`. `parts` is what each scene of the program shows.
    pub(crate) fn paint(
        &self,
        drawing: Option<&ProgramDrawing>,
        (callback, scene): (&MapCallback, &Scene),
        parts: &[DrawnParts],
    ) -> PaintFrame {
        let view = match drawing.map_or(DrawnBy::Client, |drawing| drawing.view) {
            DrawnBy::Client => DrawnView::Client(&callback.view, scene.view.angles),
            DrawnBy::Program => DrawnView::Program,
        };
        self.devices.paint(&PaintRequest {
            drawings: drawing.map_or(&[], |drawing| &drawing.asked.drawings),
            screen: &self.frame.screen,
            time: self.frame.now,
            view,
            scene,
            parts,
        })
    }

    /// Takes in what `drawing` says of later frames, when nobody sees its own.
    pub(crate) fn pass_over(&self, drawing: &ProgramDrawing) {
        self.devices.pass_over(&drawing.asked.drawings);
    }
}
