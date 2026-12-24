// SPDX-License-Identifier: GPL-3.0-or-later

//! The player played by a bot's mind that looks for the level's exit (`docs/spec/agent-play.md`,
//! AGPLAY-6). It is the mind of a bot that is in the level to leave it (BOT-4.25), in the player's own
//! slot: it knows what it has seen, and fights the foes that it meets.
//!
//! Implements AGPLAY-6.

use qc_progs::{Game as GameKind, Progs};
use qs_bots::{Mind, Purpose};
use qs_bridge::{ErrorCode, Id, RpcError, ViewTurn};
use qs_client::Client;
use qs_sim::{BotSkill, ClientId};
use serde_json::Value;

use super::super::{Game, STEP_FRAME};
use super::goto::WalkEnd;
use super::{Advance, AdvanceEnd, Course, frames_asked};

/// The seed of the mind's random numbers, so that a level is played the same each time.
const SEED: u64 = 1996;

impl Game {
    /// The mind that looks for the level's exit, once it has.
    #[cfg(test)]
    pub(crate) const fn exit_finder(&self) -> Option<&Mind> {
        self.agent.finder.as_ref()
    }

    /// `find_exit` (AGPLAY-6.1): the player looks for the level's exit for the frames asked for.
    pub(in super::super) fn ask_find_exit(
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
        let refused = |why: String| RpcError::new(ErrorCode::InternalError, why);
        if self.bots.areas().is_none() {
            self.enter_level()
                .map_err(|error| refused(error.to_string()))?;
        }
        self.pause_to_play();
        self.agent.advance = Some(Advance {
            id: id.clone(),
            asked,
            ran: 0,
            checked: 0,
            until: Vec::new(),
            course: Course::FindExit,
        });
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
        let mut mind = self.agent.finder.take().unwrap_or_else(|| {
            let skill = BotSkill::from_setting(self.world.setting("skill").unwrap_or(0.0));
            Mind::new(ClientId::FIRST, skill, SEED).with_purpose(Purpose::Leave)
        });
        let command = self
            .bots
            .command(&mut mind, &mut self.world, progs, STEP_FRAME);
        let is_trapped = mind.is_trapped();
        self.agent.finder = Some(mind);
        match command {
            Ok(Some(command)) => {
                let [pitch, yaw, _] = command.angles;
                self.agent.turn = Some(ViewTurn::To([pitch, yaw]));
                self.agent.steers = Some(command);
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "the player's move was not made"),
        }
        is_trapped.then_some(WalkEnd::NoRoute)
    }
}
