// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_screen.c, SCR_UpdateScreen

//! What QuakeWorld's status bar reads of the client each frame (QW-16): its players, the
//! serverinfo's `teamplay`, `cl_sbar` and `cl_hudswap`, and which of `SCR_UpdateScreen`'s
//! branches the keys and the intermission take.

use super::{QuakeWorld, Role};
use crate::client::intermission::{INTERMISSION_FINALE, INTERMISSION_LEVEL_END};
use crate::client::{Client, GameState, Score};
use crate::console::KeyDest;
use crate::hud::{BarPlayer, HudSwap, Placed, QuakeWorldBar, Sbar};
use crate::view::ViewSize;

impl QuakeWorld {
    /// `scores` with each spectator's row blank, as the frags list leaves it out (QW-16.5).
    pub(in crate::client) fn playing(&self, scores: &[Score]) -> Vec<Score> {
        self.players
            .iter()
            .zip(scores)
            .map(|(player, score)| match player.role() {
                Role::Player => score.clone(),
                Role::Spectator => Score::default(),
            })
            .collect()
    }

    /// `cl.players` as the bar reads them, with the frags and names of `scores`
    /// (`CL_ProcessUserInfo`, QW-14.4): the colours the `atoi` of `topcolor` and
    /// `bottomcolor`, a spectator one whose `*spectator` is not empty.
    fn bar_players(&self, scores: &[Score]) -> Vec<BarPlayer> {
        self.players
            .iter()
            .zip(scores)
            .map(|(player, score)| {
                let info = &player.userinfo;
                BarPlayer {
                    name: score.name.clone(),
                    frags: score.frags,
                    colors: [b"topcolor".as_slice(), b"bottomcolor"]
                        .map(|key| qs_sim::atoi(&info.value_for_key(key))),
                    ping: player.ping,
                    pl: player.pl,
                    entertime: player.entertime,
                    role: player.role(),
                    team: info.value_for_key(b"team"),
                }
            })
            .collect()
    }
}

impl Client {
    /// QuakeWorld's `Sbar_*` for the branch of `SCR_UpdateScreen` this frame takes (QW-16.10):
    /// the level's end's overlay, the finale's, or `Sbar_Draw`; with the layout `cl_sbar` and
    /// the view size give, the bar's items and the overlay's. A `pings` request the overlay
    /// made goes on the reliable message. `None` for a client of Quake's protocol.
    pub(in crate::client) fn quakeworld_bar(
        &mut self,
        screen: [i32; 2],
        dest: KeyDest,
    ) -> Option<(Sbar, Vec<Placed>, Vec<Placed>)> {
        let qw = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?;
        let viewsize = self.settings.view.viewsize;
        let sbar = Sbar::of(qw.settings.sbar, viewsize);
        let players = qw.bar_players(&self.level.scores);
        let lines = if self.level.intermission == 0 {
            ViewSize::Playing(viewsize)
        } else {
            ViewSize::Intermission(viewsize)
        }
        .bar_lines();
        let bar = QuakeWorldBar {
            time: self.clock.time,
            realtime: qw.connection.realtime,
            stats: &self.player.stats,
            item_gettime: &self.player.item_gettime,
            faceanimtime: self.view.faceanimtime,
            players: &players,
            playernum: qw.playernum,
            role: qw.role,
            autocam: qw.cam.bar(),
            teamplay: qs_sim::atoi(&qw.serverinfo.value_for_key(b"teamplay")),
            intermission: self.level.intermission,
            completed_time: qw.completed_time,
            showscores: self.screen.showscores,
            showteamscores: self.screen.showteamscores,
            lines,
            sbar,
            hudswap: HudSwap::of(qw.settings.hudswap),
            screen,
        };
        let mut board = qw.board;
        let (items, overlay) = match (dest, self.level.intermission) {
            (KeyDest::Game, INTERMISSION_LEVEL_END) => {
                (Vec::new(), bar.intermission_overlay(&mut board))
            }
            (KeyDest::Game, INTERMISSION_FINALE) => (Vec::new(), QuakeWorldBar::finale_overlay()),
            _ => (bar.status_bar(&mut board), Vec::new()),
        };
        // "`MSG_WriteByte (&cls.netchan.message, clc_stringcmd); SZ_Print
        // (&cls.netchan.message, "pings");`"
        if let Some(pings) = board.take_pings() {
            qw.forward(pings);
        }
        qw.board = board;
        Some((sbar, items, overlay))
    }
}
