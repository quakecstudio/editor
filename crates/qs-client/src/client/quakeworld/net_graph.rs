// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_ngraph.c, R_LineGraph, R_NetGraph

//! GLQuakeWorld's net graph (`docs/spec/quakeworld.md`, QW-17): the latency of the last 256
//! packets above the status bar, and the packet loss.

use super::QuakeWorld;
use super::send::{CHOKED, DROPPED, INVALID_DELTA, timing_index};
use crate::client::{Client, GameState};
use crate::hud::{Anchor, CHAR_SIZE, HUD_SBAR_HEIGHT, HudItem, NET_GRAPH_SIZE, Placed};
use crate::menu::text_box;

/// The graph's columns, "`NET_TIMINGS`".
const GRAPH_WIDTH: usize = NET_GRAPH_SIZE[0];
/// The graph's rows, "`NET_GRAPHHEIGHT`".
const GRAPH_HEIGHT: usize = NET_GRAPH_SIZE[1];
/// `packet_latency`'s marks, each with the colour `R_LineGraph` gives it: a choked packet's
/// "`0x6f; // yellow`", a dropped one's "`0x4f; // red`", an invalid delta's "`0xd0; //
/// blue`".
const MARKS: [(i32, u8); 3] = [(CHOKED, 0x6f), (DROPPED, 0x4f), (INVALID_DELTA, 0xd0)];
/// "`color = 0xfe; // white`": a latency's colour.
const LATENCY_COLOR: u8 = 0xfe;
/// `0xff`, the palette's transparent index.
const TRANSPARENT: u8 = 0xff;
/// `vid.width - 320`: the width `M_DrawTransPic` centres the menu's 320 in.
const MENU_WIDTH: i32 = 320;
/// "`NET_TIMINGS/8, NET_GRAPHHEIGHT/8 + 1`": the box's characters across and its lines.
const BOX: (i32, i32) = (32, 5);
/// "`Draw_String(8, y, st)`" and the texture's "`x = 8`".
const GRAPH_X: i32 = 8;

impl QuakeWorld {
    /// `R_NetGraph`'s texels (QW-17.2): `CL_CalcNet` taken again, then each column of
    /// `R_LineGraph` from the packets' latencies, the newest at the right; with the packet
    /// loss in percent.
    fn net_graph(&mut self) -> (u8, Vec<u8>) {
        let lost = self.calc_net();
        let mut texels = vec![TRANSPARENT; GRAPH_WIDTH.saturating_mul(GRAPH_HEIGHT)];
        let outgoing = self.connection.netchan.outgoing();
        for a in 0..GRAPH_WIDTH {
            let sequence = outgoing.wrapping_sub(u32::try_from(a).unwrap_or(0));
            let latency = self
                .connection
                .packet_latency
                .get(timing_index(sequence))
                .copied()
                .unwrap_or(0);
            let column = GRAPH_WIDTH.saturating_sub(1).saturating_sub(a);
            line_graph(&mut texels, column, latency);
        }
        (lost, texels)
    }
}

/// `R_LineGraph (x, h)`: column `x` of `texels`, every other row of its `h` from the bottom in
/// its mark's colour, the rest transparent, "`if (h>s) h = s;`".
fn line_graph(texels: &mut [u8], x: usize, h: i32) {
    let color = MARKS
        .iter()
        .find(|(mark, _)| *mark == h)
        .map_or(LATENCY_COLOR, |(_, color)| *color);
    let h = usize::try_from(h).unwrap_or(0).min(GRAPH_HEIGHT);
    for i in 0..GRAPH_HEIGHT {
        let row = GRAPH_HEIGHT.saturating_sub(i).saturating_sub(1);
        let at = row.saturating_mul(GRAPH_WIDTH).saturating_add(x);
        if let Some(texel) = texels.get_mut(at) {
            // "`if (i & 1) ... = 0xff; else ... = (byte)color;`"
            *texel = if i < h && i & 1 == 0 {
                color
            } else {
                TRANSPARENT
            };
        }
    }
}

impl Client {
    /// `if (r_netgraph.value) R_NetGraph ();` (QW-17.1, QW-17.3): the box, the loss and the
    /// graph above the status bar's `lines`; nothing with `r_netgraph` 0 or for Quake's
    /// protocol.
    pub(in crate::client) fn quakeworld_net_graph(
        &mut self,
        [width, height]: [i32; 2],
        lines: i32,
    ) -> Vec<Placed> {
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Vec::new();
        };
        // QW-17.1: "`if (r_netgraph.value)`".
        if qw.settings.netgraph == 0.0 {
            return Vec::new();
        }
        let (lost, texels) = qw.net_graph();
        let graph_height = i32::try_from(GRAPH_HEIGHT).unwrap_or(0);
        // "`y = vid.height - sb_lines - 24 - NET_GRAPHHEIGHT - 1;`"
        let y = height
            .saturating_sub(lines)
            .saturating_sub(HUD_SBAR_HEIGHT)
            .saturating_sub(graph_height)
            .saturating_sub(1);
        let mut out = Vec::new();
        // "`x = -((vid.width - 320)>>1);`", which `M_DrawTransPic` adds back.
        let x = width.saturating_sub(MENU_WIDTH).checked_shr(1).unwrap_or(0);
        text_box(&mut out, x.saturating_neg(), y, BOX.0, BOX.1);
        let y = y.saturating_add(CHAR_SIZE);
        let text = format!("{lost:3}% packet loss");
        let mut cx = GRAPH_X;
        for ch in text.bytes() {
            out.push(Placed {
                anchor: Anchor::Screen,
                item: HudItem::Char { x: cx, y, ch },
            });
            cx = cx.saturating_add(CHAR_SIZE);
        }
        out.push(Placed {
            anchor: Anchor::Screen,
            item: HudItem::NetGraph {
                x: GRAPH_X,
                y: y.saturating_add(CHAR_SIZE),
                texels,
            },
        });
        out
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "test code: a failed index is a failed test; the graph's numbers are small"
    )]

    use super::{GRAPH_HEIGHT, GRAPH_WIDTH, TRANSPARENT, line_graph};

    /// Column `x` of `texels` from the bottom row up.
    fn column(texels: &[u8], x: usize) -> Vec<u8> {
        (0..GRAPH_HEIGHT)
            .rev()
            .map(|row| texels[row * GRAPH_WIDTH + x])
            .collect()
    }

    // spec QW-17.2: a column is every other row of its height from the bottom in its mark's
    // colour, choked yellow, dropped red, an invalid delta blue and a latency white, held to
    // 32 rows, the rest transparent; nothing for 0 or less
    #[test]
    fn a_column_is_every_other_row_of_its_height() {
        let mut texels = vec![0; GRAPH_WIDTH * GRAPH_HEIGHT];
        line_graph(&mut texels, 3, 5);
        let mut expected = vec![TRANSPARENT; GRAPH_HEIGHT];
        for i in [0, 2, 4] {
            expected[i] = 0xfe;
        }
        assert_eq!(column(&texels, 3), expected);
        assert_eq!(
            column(&texels, 4),
            vec![0; GRAPH_HEIGHT],
            "other columns untouched"
        );
        for (h, color) in [(10000, 0x6f), (9999, 0x4f), (9998, 0xd0), (33, 0xfe)] {
            line_graph(&mut texels, 7, h);
            let drawn = column(&texels, 7);
            assert!(
                drawn
                    .iter()
                    .enumerate()
                    .all(|(i, &t)| t == if i % 2 == 0 { color } else { TRANSPARENT }),
                "{h}: {drawn:?}"
            );
        }
        for h in [0, -4] {
            line_graph(&mut texels, 7, h);
            assert_eq!(column(&texels, 7), vec![TRANSPARENT; GRAPH_HEIGHT], "{h}");
        }
        line_graph(&mut texels, 9, 1);
        assert_eq!(column(&texels, 9)[..2], [0xfe, TRANSPARENT]);
        line_graph(&mut texels, 9, 32);
        assert_eq!(column(&texels, 9)[31], TRANSPARENT);
        assert_eq!(column(&texels, 9)[30], 0xfe);
    }
}
