// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_ReadFromServer
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_refrag.c, R_AddEfrags

//! The developer's counts, `devstats` (VIEW-7.10).

use crate::client::{CLIENT_SIGNONS, Client};
use crate::devstats::{DevStat, DevStats};
use crate::models::ModelKind;
use qs_sim::ServerCounts;
use qs_units::{Bounds, Vec3};

/// What the client counts, and the warnings the counts gave.
#[derive(Clone, Debug, Default)]
pub(super) struct Counts {
    /// QuakeSpasm's `dev_stats` and `dev_peakstats` (VIEW-7.10).
    pub(super) stats: DevStats,
    /// The warnings the counts gave since the last frame's events (VIEW-7.13).
    pub(super) warnings: Vec<Vec<u8>>,
}

impl Counts {
    /// `CL_ClearState`'s: the counts start again, and the warnings wait for the next events.
    pub(super) fn cleared(self) -> Self {
        Self {
            warnings: self.warnings,
            ..Self::default()
        }
    }
}

/// `R_CheckEfrags`: "`if (cls.signon < 2) return; //don't spam when still parsing signon
/// packet full of static ents`" (VIEW-7.12).
const EFRAG_SIGNON: i32 = 2;

/// A count as C's `int` holds it, the largest for one past it (VIEW-7.10).
fn count_of(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

impl Client {
    /// `CL_ReadFromServer`'s devstats once the temporary entities are built (VIEW-7.10): the
    /// visible entities, the `tempents` temporary ones, the beams alive and the lights alive,
    /// in its order; then, once the signon has reached 2, the static entities' efrags, as
    /// `R_CheckEfrags` takes them (VIEW-7.12).
    pub(super) fn count_frame(&mut self, tempents: usize) {
        let time = self.clock.time;
        let beams = self.beams.iter().filter(|beam| beam.is_alive(time)).count();
        let dlights = self
            .lights
            .slots
            .iter()
            .filter(|l| l.die >= time && l.radius != 0.0)
            .count();
        let limits = self.limits;
        for (stat, value, max) in [
            (
                DevStat::Visedicts,
                self.drawn.entities.len(),
                limits.visedicts,
            ),
            (DevStat::Tempents, tempents, limits.temp_entities),
            (DevStat::Beams, beams, limits.beams),
            (DevStat::Dlights, dlights, limits.dlights),
        ] {
            self.record(stat, count_of(value), count_of(max));
        }
        if self.signon >= EFRAG_SIGNON {
            let efrags = self.efrags();
            self.record(DevStat::Efrags, efrags, 0);
        }
    }

    /// Takes count `stat`, keeping the warning it gives (VIEW-7.10, VIEW-7.13).
    pub(super) fn record(&mut self, stat: DevStat, value: i32, max: i32) {
        self.counts
            .warnings
            .extend(self.counts.stats.record(stat, value, max));
    }

    /// The efrags the static entities take, found when not yet known (VIEW-7.12).
    pub(super) fn efrags(&mut self) -> i32 {
        if let Some(efrags) = self.level.efrags {
            return efrags;
        }
        let Some(world) = self.level.world.as_ref() else {
            return 0;
        };
        let mut total: usize = 0;
        for ent in &self.statics {
            // `R_AddEfrags`: "`if (!ent->model) return;`".
            let Some(info) = self.level.models.get(ent.model).and_then(Option::as_ref) else {
                continue;
            };
            let bounds = match info.kind {
                ModelKind::Brush => {
                    let Some(brush) = u16::try_from(ent.model)
                        .ok()
                        .and_then(|m| world.model(f32::from(m)))
                    else {
                        continue;
                    };
                    brush.bounds
                }
                ModelKind::Alias { .. } | ModelKind::Sprite { .. } | ModelKind::Animated { .. } => {
                    info.bounds
                }
            };
            let (mins, maxs) = (bounds.mins(), bounds.maxs());
            // "`VectorMA (ent->origin, scalefactor, entmodel->mins, r_emins);`", the same
            // sums as `VectorAdd` when the scale is 1.
            let scale = ent.scale.decode();
            let corner = |bound: Vec3| ent.origin.scaled_add(scale, bound);
            total = total.saturating_add(world.efrags(Bounds::new(corner(mins), corner(maxs))));
        }
        let efrags = count_of(total);
        self.level.efrags = Some(efrags);
        efrags
    }

    /// The server's counts of its last frame (VIEW-7.11): its edicts in use, which
    /// QuakeSpasm takes "`if (cls.signon == SIGNONS)`", then each datagram's size.
    pub fn record_server(&mut self, counts: &ServerCounts) {
        if let Some(edicts) = counts.edicts
            && self.signon == CLIENT_SIGNONS
        {
            self.record(DevStat::Edicts, edicts, counts.max_edicts);
        }
        for packet in &counts.packets {
            self.record(DevStat::Packet, packet.size, packet.max);
        }
    }

    /// QuakeSpasm's `dev_stats` and `dev_peakstats` (VIEW-7.10).
    #[must_use]
    pub const fn dev_stats(&self) -> DevStats {
        self.counts.stats
    }
}
