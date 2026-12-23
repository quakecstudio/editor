// SPDX-License-Identifier: GPL-3.0-or-later

//! The preview host's game run by a benchmark, in its process and with no window (TEST-13): what
//! `qs-bench` measures the memory of.

use std::path::Path;

use qs_bots::Graph;
use qs_render::{GpuHeld, Offscreen};
use serde_json::json;

use crate::args::Args;
use crate::error::Error;
use crate::headless::{DEPTH, Headless, Pass};
use crate::load::{ClientLink, Startup};
use crate::screenshot::Drawer;
use crate::window::FRAME;

/// Whether a benchmark's game is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// It is not, and needs no GPU.
    No,
    /// Offscreen, by [`BenchGame::draw`].
    Offscreen,
}

/// A game loaded as the headless host loads it, whose frames the benchmark runs.
pub struct BenchGame {
    args: Args,
    world: Headless,
    drawer: Option<Drawer>,
    /// The seconds its frames have taken of game time.
    realtime: f64,
}

impl BenchGame {
    /// Loads the first level `args` name, its player connected and the bots `args` ask for in.
    ///
    /// # Errors
    ///
    /// Why the level could not load, or that there is no GPU device to draw on.
    pub fn load(args: &Args, drawn: Drawn) -> Result<Self, Error> {
        let args = Args {
            nosound: true,
            ..args.clone()
        };
        let drawer = match drawn {
            Drawn::No => None,
            Drawn::Offscreen => Some(Drawer::new(
                Offscreen::new(DEPTH).map_err(|error| Error::Draw(error.to_string()))?,
            )),
        };
        let mut world = Headless::new(args.first_map(Startup::Bare)?, drawer.as_ref());
        world.seat_players(Vec::new(), ClientLink::Connected);
        for line in args.bot_lines() {
            world.game.world_mut().console(&line);
        }
        Ok(Self {
            args,
            world,
            drawer,
            realtime: 0.0,
        })
    }

    /// Runs `count` host frames, as fast as they run. A bots' graph being made is waited for before
    /// each, so the same frames run whatever the speed of its thread.
    ///
    /// # Errors
    ///
    /// That the game quit.
    pub fn frames(&mut self, count: u32) -> Result<(), Error> {
        for _ in 0..count {
            self.world.game.wait_for_bot_graph();
            self.realtime += FRAME;
            let (world, drawer) = (&mut self.world, &mut self.drawer);
            match self.args.host_frame(world, drawer, self.realtime) {
                Pass::Ran => {}
                Pass::Quit => return Err(Error::Load("the game quit".to_owned())),
            }
            // As the window's host does with no bridge: nobody takes what the frame tells the IDE.
            drop(self.world.game.take_events());
        }
        Ok(())
    }

    /// Reloads the progs at `path` over the running map, as the bridge's `reload` does.
    ///
    /// # Errors
    ///
    /// Why it could not be loaded.
    pub fn reload(&mut self, path: &Path) -> Result<(), Error> {
        self.world
            .game
            .reload(&json!({ "progs": path }))
            .map(drop)
            .map_err(|error| Error::Load(error.message))
    }

    /// Changes the level to `map` as `changelevel` does, its players and bots with it, on the next
    /// frame.
    pub fn change_level(&mut self, map: &str) {
        self.world
            .game
            .world_mut()
            .console(&format!("changelevel {map}\n"));
    }

    /// The map that runs.
    #[must_use]
    pub fn map(&self) -> &str {
        self.world.game.world().map()
    }

    /// A copy of the bots' graph of the map, for a benchmark that proves that it would see one kept.
    #[must_use]
    pub fn bot_graph(&self) -> Option<Graph> {
        self.world.game.bot_graph_made().cloned()
    }

    /// Draws the client's view, for a game drawn offscreen.
    ///
    /// # Errors
    ///
    /// Why the frame could not be drawn.
    pub fn draw(&mut self) -> Result<(), Error> {
        self.drawer
            .as_mut()
            .map_or(Ok(()), |drawer| self.world.draw(drawer).map(drop))
    }

    /// The GPU resources held once what was dropped is freed; `None` for a game that is not drawn.
    ///
    /// # Errors
    ///
    /// That the device was lost.
    pub fn gpu_held(&self) -> Result<Option<GpuHeld>, Error> {
        let Some(drawer) = &self.drawer else {
            return Ok(None);
        };
        drawer.finish()?;
        drawer.free_dropped()?;
        Ok(Some(drawer.offscreen().held()))
    }
}
