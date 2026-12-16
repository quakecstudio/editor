// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/host.c, Host_ServerFrame
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_ReadFromServer
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_WriteEntitiesToClient
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_refrag.c, R_CheckEfrags
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/console.c, Con_DWarning

//! QuakeSpasm's developer statistics (`docs/spec/engine/view.md`, VIEW-7.9 to VIEW-7.13):
//! `dev_stats` and `dev_peakstats`, each count of the frame and its largest since the level
//! began, and the `Con_DWarning` a count gives the first time it passes its standard limit.
//!
//! Implements VIEW-7.10, VIEW-7.11, VIEW-7.13.

/// One of the counts `SCR_DrawDevStats` lists, in its order (VIEW-7.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevStat {
    /// `dev_stats.edicts`: the server's edicts in use.
    Edicts,
    /// `dev_stats.packetsize`: the last datagram's size once its entities are written.
    Packet,
    /// `dev_stats.visedicts`: the frame's visible entities, the temporary ones among them.
    Visedicts,
    /// `dev_stats.efrags`: the efrags the static entities take.
    Efrags,
    /// `dev_stats.dlights`: the lights alive.
    Dlights,
    /// `dev_stats.beams`: the beams alive.
    Beams,
    /// `dev_stats.tempents`: the temporary entities.
    Tempents,
}

/// How many counts there are.
const STATS: usize = 7;
/// "`if (active > 600 && dev_peakstats.edicts <= 600)`" (VIEW-7.13).
const LIMIT_EDICTS: i32 = 600;
/// "`if (msg->cursize > 1024 && dev_peakstats.packetsize <= 1024)`" (VIEW-7.13).
const LIMIT_PACKET: i32 = 1024;
/// "`if (cl_numvisedicts > 256 && dev_peakstats.visedicts <= 256)`" (VIEW-7.13).
const LIMIT_VISEDICTS: i32 = 256;
/// "`if (cl.num_efrags > 640 && dev_peakstats.efrags <= 640)`" (VIEW-7.13).
const LIMIT_EFRAGS: i32 = 640;
/// "`if (num_dlights > 32 && dev_peakstats.dlights <= 32)`" (VIEW-7.13).
const LIMIT_DLIGHTS: i32 = 32;
/// "`if (num_beams > 24 && dev_peakstats.beams <= 24)`" (VIEW-7.13).
const LIMIT_BEAMS: i32 = 24;
/// "`if (num_temp_entities > 64 && dev_peakstats.tempents <= 64)`" (VIEW-7.13).
const LIMIT_TEMPENTS: i32 = 64;

impl DevStat {
    /// Every count, in `SCR_DrawDevStats`' order.
    pub const ALL: [Self; STATS] = [
        Self::Edicts,
        Self::Packet,
        Self::Visedicts,
        Self::Efrags,
        Self::Dlights,
        Self::Beams,
        Self::Tempents,
    ];

    /// Its row's label in `SCR_DrawDevStats`, nine characters before the `|` (VIEW-7.9).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Edicts => "Edicts   ",
            Self::Packet => "Packet   ",
            Self::Visedicts => "Visedicts",
            Self::Efrags => "Efrags   ",
            Self::Dlights => "Dlights  ",
            Self::Beams => "Beams    ",
            Self::Tempents => "Tempents ",
        }
    }

    /// The standard limit its warning names, id's engine's (VIEW-7.13).
    const fn standard_limit(self) -> i32 {
        match self {
            Self::Edicts => LIMIT_EDICTS,
            Self::Packet => LIMIT_PACKET,
            Self::Visedicts => LIMIT_VISEDICTS,
            Self::Efrags => LIMIT_EFRAGS,
            Self::Dlights => LIMIT_DLIGHTS,
            Self::Beams => LIMIT_BEAMS,
            Self::Tempents => LIMIT_TEMPENTS,
        }
    }

    /// The text of its `Con_DWarning` for `value` of at most `max`, each as QuakeSpasm words
    /// it (VIEW-7.13): "`\x02Warning: `" then the message.
    fn warning(self, value: i32, max: i32) -> Vec<u8> {
        let limit = self.standard_limit();
        let text = match self {
            Self::Edicts => {
                format!("{value} edicts exceeds standard limit of {limit} (max = {max}).\n")
            }
            Self::Packet => {
                format!("{value} byte packet exceeds standard limit of {limit} (max = {max}).\n")
            }
            Self::Visedicts => {
                format!("{value} visedicts exceeds standard limit of {limit} (max = {max}).\n")
            }
            Self::Efrags => format!("{value} efrags exceeds standard limit of {limit}.\n"),
            Self::Dlights => {
                format!("{value} dlights exceeded standard limit of {limit} (max = {max}).\n")
            }
            Self::Beams => {
                format!("{value} beams exceeded standard limit of {limit} (max = {max}).\n")
            }
            Self::Tempents => {
                format!("{value} tempentities exceeds standard limit of {limit} (max = {max}).\n")
            }
        };
        let mut out = WARNING.to_vec();
        out.extend_from_slice(text.as_bytes());
        out
    }
}

/// `Con_Warning`'s and `Con_DWarning`'s "`Con_SafePrintf ("\x02Warning: ");`": the 2 colours the
/// line.
const WARNING: &[u8] = b"\x02Warning: ";

/// "`if (nummodels >= 2048) Con_Warning (...);`" (CLIENT-8.3).
const QUAKESPASM_OLD_MODELS: usize = 2048;
/// "`else if (nummodels >= 256)`" and "`if (numsounds >= 256)`" (CLIENT-8.3).
const STANDARD_PRECACHES: usize = 256;

/// What `CL_ParseServerInfo` warns of a precache list (CLIENT-8.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrecacheWarning {
    /// `Con_Warning`, which always prints.
    Always(Vec<u8>),
    /// `Con_DWarning`, which prints with `developer` set.
    Developer(Vec<u8>),
}

impl PrecacheWarning {
    /// The warning for `count` models, entry 0 among them, in a list of `max`.
    pub(crate) fn models(count: usize, max: usize) -> Option<Self> {
        if count >= QUAKESPASM_OLD_MODELS {
            let limit = format!("models exceeds QS limit of {QUAKESPASM_OLD_MODELS}");
            return Some(Self::Always(Self::text(count, &limit, max)));
        }
        Self::standard(count, "models", max)
    }

    /// The warning for `count` sounds, entry 0 among them, in a list of `max`.
    pub(crate) fn sounds(count: usize, max: usize) -> Option<Self> {
        Self::standard(count, "sounds", max)
    }

    fn standard(count: usize, what: &str, max: usize) -> Option<Self> {
        let limit = format!("{what} exceeds standard limit of {STANDARD_PRECACHES}");
        (count >= STANDARD_PRECACHES).then(|| Self::Developer(Self::text(count, &limit, max)))
    }

    fn text(count: usize, limit: &str, max: usize) -> Vec<u8> {
        let mut out = WARNING.to_vec();
        out.extend(format!("{count} {limit} (max = {max}).\n").into_bytes());
        out
    }
}

/// Every count once, `devstats_t` (VIEW-7.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DevCounts {
    edicts: i32,
    packet: i32,
    visedicts: i32,
    efrags: i32,
    dlights: i32,
    beams: i32,
    tempents: i32,
}

impl DevCounts {
    /// Count `stat`.
    #[must_use]
    pub const fn get(&self, stat: DevStat) -> i32 {
        match stat {
            DevStat::Edicts => self.edicts,
            DevStat::Packet => self.packet,
            DevStat::Visedicts => self.visedicts,
            DevStat::Efrags => self.efrags,
            DevStat::Dlights => self.dlights,
            DevStat::Beams => self.beams,
            DevStat::Tempents => self.tempents,
        }
    }

    const fn slot(&mut self, stat: DevStat) -> &mut i32 {
        match stat {
            DevStat::Edicts => &mut self.edicts,
            DevStat::Packet => &mut self.packet,
            DevStat::Visedicts => &mut self.visedicts,
            DevStat::Efrags => &mut self.efrags,
            DevStat::Dlights => &mut self.dlights,
            DevStat::Beams => &mut self.beams,
            DevStat::Tempents => &mut self.tempents,
        }
    }
}

/// `dev_stats` and `dev_peakstats` (VIEW-7.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DevStats {
    /// `dev_stats`: each count as last taken.
    pub current: DevCounts,
    /// `dev_peakstats`: each count's largest since the level began.
    pub peak: DevCounts,
}

impl DevStats {
    /// Takes `stat` as `value`, of at most `max`, as each of QuakeSpasm's counts does:
    /// "`if (n > limit && dev_peakstats.n <= limit) Con_DWarning (...);`", then "`dev_stats.n
    /// = n;`" and "`dev_peakstats.n = q_max(n, dev_peakstats.n);`" (VIEW-7.10). The warning
    /// it gives, which prints only with `developer` set (VIEW-7.13).
    pub(crate) fn record(&mut self, stat: DevStat, value: i32, max: i32) -> Option<Vec<u8>> {
        let limit = stat.standard_limit();
        let peak = self.peak.get(stat);
        let warning = (value > limit && peak <= limit).then(|| stat.warning(value, max));
        *self.current.slot(stat) = value;
        *self.peak.slot(stat) = value.max(peak);
        warning
    }
}

#[cfg(test)]
mod tests {
    use super::{DevStat, DevStats};

    // spec CLIENT-8.3: 256 models or sounds give a developer's warning, 2048 models one that
    // always prints, and fewer none
    #[test]
    fn precaches_past_the_standard_limit_warn() {
        use super::PrecacheWarning;
        assert_eq!(PrecacheWarning::models(255, 4096), None);
        assert_eq!(PrecacheWarning::sounds(255, 2048), None);
        assert_eq!(
            PrecacheWarning::models(256, 4096),
            Some(PrecacheWarning::Developer(
                b"\x02Warning: 256 models exceeds standard limit of 256 (max = 4096).\n".to_vec()
            ))
        );
        assert_eq!(
            PrecacheWarning::models(2048, 4096),
            Some(PrecacheWarning::Always(
                b"\x02Warning: 2048 models exceeds QS limit of 2048 (max = 4096).\n".to_vec()
            ))
        );
        assert_eq!(
            PrecacheWarning::sounds(2048, 2048),
            Some(PrecacheWarning::Developer(
                b"\x02Warning: 2048 sounds exceeds standard limit of 256 (max = 2048).\n".to_vec()
            ))
        );
    }

    // spec VIEW-7.10: a count is kept as taken and its peak as the largest taken
    #[test]
    fn a_count_and_its_peak_are_kept() {
        let mut stats = DevStats::default();
        for stat in DevStat::ALL {
            assert_eq!(stats.record(stat, 5, 0), None);
            assert_eq!(stats.record(stat, 3, 0), None);
            assert_eq!(stats.current.get(stat), 3, "{stat:?}");
            assert_eq!(stats.peak.get(stat), 5, "{stat:?}");
        }
    }

    // spec VIEW-7.13: a count warns once when it first passes its standard limit, not at the
    // limit, and not again while its peak is past it
    #[test]
    fn a_count_warns_once_past_its_limit() {
        let cases = [
            (
                DevStat::Edicts,
                600,
                "601 edicts exceeds standard limit of 600 (max = 8).\n",
            ),
            (
                DevStat::Packet,
                1024,
                "1025 byte packet exceeds standard limit of 1024 (max = 8).\n",
            ),
            (
                DevStat::Visedicts,
                256,
                "257 visedicts exceeds standard limit of 256 (max = 8).\n",
            ),
            (
                DevStat::Efrags,
                640,
                "641 efrags exceeds standard limit of 640.\n",
            ),
            (
                DevStat::Dlights,
                32,
                "33 dlights exceeded standard limit of 32 (max = 8).\n",
            ),
            (
                DevStat::Beams,
                24,
                "25 beams exceeded standard limit of 24 (max = 8).\n",
            ),
            (
                DevStat::Tempents,
                64,
                "65 tempentities exceeds standard limit of 64 (max = 8).\n",
            ),
        ];
        for (stat, limit, text) in cases {
            let mut stats = DevStats::default();
            assert_eq!(stats.record(stat, limit, 8), None, "{stat:?} at its limit");
            let mut expected = b"\x02Warning: ".to_vec();
            expected.extend_from_slice(text.as_bytes());
            assert_eq!(stats.record(stat, limit + 1, 8), Some(expected), "{stat:?}");
            assert_eq!(stats.record(stat, limit + 2, 8), None, "{stat:?} again");
            assert_eq!(stats.record(stat, 0, 8), None);
            assert_eq!(stats.record(stat, limit + 1, 8), None, "{stat:?} peak kept");
        }
    }

    // spec VIEW-7.9: the rows' labels, nine characters each, in SCR_DrawDevStats' order
    #[test]
    fn the_rows_are_labelled_in_order() {
        let labels: Vec<&str> = DevStat::ALL.iter().map(|s| s.label()).collect();
        assert_eq!(
            labels,
            [
                "Edicts   ",
                "Packet   ",
                "Visedicts",
                "Efrags   ",
                "Dlights  ",
                "Beams    ",
                "Tempents "
            ]
        );
    }
}
