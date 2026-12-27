// SPDX-License-Identifier: GPL-3.0-or-later

//! The player played by a bot's mind that looks for the level's exit (`docs/spec/agent-play.md`,
//! AGPLAY-6). It is the mind of a bot that is in the level to leave it (BOT-4.25), in the player's own
//! slot: it knows what it has seen, and fights the foes that it meets.
//!
//! Implements AGPLAY-6.

use qc_progs::{Game as GameKind, Progs};
#[cfg(test)]
use qs_bots::Mind;
use qs_bridge::{ErrorCode, Id, RpcError, ViewTurn};
use qs_client::Client;
use serde_json::Value;

use super::goto::WalkEnd;
use super::{Advance, AdvanceEnd, Course, frames_asked};
use crate::game::{Game, STEP_FRAME};

impl Game {
    /// The mind that plays the player, once it has.
    #[cfg(test)]
    pub(crate) const fn player_mind(&self) -> Option<&Mind> {
        self.agent.mind.as_ref()
    }

    /// `find_exit` (AGPLAY-6.1): the player looks for the level's exit for the frames asked for.
    pub(in crate::game) fn ask_find_exit(
        &mut self,
        id: &Id,
        params: &Value,
    ) -> Result<(), RpcError> {
        self.require_playable()?;
        let asked = frames_asked(params)?;
        match self.world.game() {
            GameKind::Quake | GameKind::Hexen2 => {}
            GameKind::QuakeWorld => {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "find_exit plays Quake and Hexen II: QuakeWorld's levels are left by no exit",
                ));
            }
        }
        self.require_areas()?;
        self.pause_to_play();
        self.agent.advance = Some(Advance {
            id: id.clone(),
            asked,
            ran: 0,
            checked: 0,
            until: Vec::new(),
            course: Course::FindExit,
        });
        if let Some(mind) = &mut self.agent.mind {
            mind.begins_search();
        }
        self.with_progs(Self::steer_to_exit).map(|_| ())
    }

    /// After a frame that the client has read (AGPLAY-6.2): how the search ended, or `None` with the
    /// player's next move made.
    pub(super) fn find_exit_frame(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        ran: u32,
        asked: u32,
    ) -> Option<AdvanceEnd> {
        if let Some(stop) = self.stopped_playing(client) {
            return Some(AdvanceEnd::Stopped(stop));
        }
        if self.agent.levels != self.agent.seen.levels {
            return Some(AdvanceEnd::Walked(WalkEnd::LevelChange));
        }
        if ran >= asked {
            return Some(AdvanceEnd::Done);
        }
        self.steer_to_exit(progs).map(AdvanceEnd::Walked)
    }

    /// The player's next move from its mind (AGPLAY-6.3), or the end that it has no way out from where it is.
    fn steer_to_exit(&mut self, progs: &Progs<'_>) -> Option<WalkEnd> {
        self.with_mind(progs, |_, _, _| ())?;
        let mut mind = self.agent.mind.take()?;
        let command = self
            .bots
            .command(&mut mind, &mut self.world, progs, STEP_FRAME);
        let has_no_way_on = mind.has_no_way_on();
        self.agent.mind = Some(mind);
        match command {
            Ok(Some(command)) => {
                let [pitch, yaw, _] = command.angles;
                self.agent.turn = Some(ViewTurn::To([pitch, yaw]));
                self.agent.steers = Some(command);
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "the player's move was not made"),
        }
        has_no_way_on.then_some(WalkEnd::NoRoute)
    }
}
