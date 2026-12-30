// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! `svc_stufftext`: the console commands a server sends, which the client runs itself or hands to
//! the host.

use qs_sim::{ParseRules, Words, next_line, tokenize};

use crate::client::Client;
use crate::client::event::Event;
use crate::models::Models;
use crate::view::Dialect;

impl Client {
    /// `Cbuf_AddText` of the text a message stuffed, run as `Cbuf_Execute` runs it (CLIENT-1.8):
    /// each line given to [`Self::run_stuffed_line`] with the `dialect` of the reader that read
    /// it. The client's program hears each command first.
    pub(super) fn run_stuffed_text(
        &mut self,
        text: &[u8],
        dialect: Dialect,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let text = self.left_by_program(text, models);
        let mut rest = text.as_ref();
        while !rest.is_empty() {
            let (line, next) = next_line(rest);
            rest = next;
            self.run_stuffed_line(line, &tokenize(line, ParseRules::Quake), dialect, events);
        }
    }

    /// One line of stuffed text, of `words`, that no QuakeWorld command of the client's runs
    /// (QW-14.2): `bf`, the client's `V_BonusFlash_f`, flashes the view (VIEW-4.2); any other
    /// command goes to the host as the local player's stuffed text, for its console (CLIENT-1.8,
    /// QW-15.10). Hexen II's `dialect` adds `df` and `wf`. A line with no word runs nothing.
    ///
    /// The dialect is the reader's, not [`Self::dialect`]: Hexen II's reader holds the
    /// client's Hexen II state apart while it reads.
    pub(super) fn run_stuffed_line(
        &mut self,
        line: &[u8],
        words: &Words,
        dialect: Dialect,
        events: &mut Vec<Event>,
    ) {
        // H2-25.12: Hexen II's `V_Init` adds "`df`" and "`wf`".
        let hexen2_flashes = match dialect {
            Dialect::Hexen2 => true,
            Dialect::Quake | Dialect::QuakeWorld => false,
        };
        match words.argv.first().map(Vec::as_slice) {
            None => {}
            Some(b"bf") => self.view.bonus_flash(),
            Some(b"df") if hexen2_flashes => self.view.dark_flash(),
            Some(b"wf") if hexen2_flashes => self.view.white_flash(),
            Some(_) => {
                let mut line = line.to_vec();
                line.push(b'\n');
                events.push(Event::StuffText(line));
            }
        }
    }
}
