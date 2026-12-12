// SPDX-License-Identifier: GPL-3.0-or-later

//! The builtin tables of QuakeWorld's and Hexen II's engines (ENGT-3.14), from their spec
//! statements: QuakeWorld's `pr_builtin` (QW-3.1, QW-3.2) and Hexen II's (H2-4.1). Each is a
//! positional C table, so an entry of its own is named by the C function or the name the spec
//! gives it, with no prototype (ENGT-2.14); an entry id's table also has keeps id's name and
//! prototype.

use std::ops::RangeInclusive;
use std::sync::LazyLock;

use qc_builtins::table::BUILTINS;

use crate::{Builtin, BuiltinKey};

/// An entry of a positional C table: its number and name, with no prototype.
const fn entry(number: u32, name: &'static str) -> Builtin {
    Builtin {
        key: BuiltinKey::Number(number),
        name,
        signature: "",
        extensions: &[],
    }
}

/// id's entry QuakeWorld's table does not keep: #48, `particle`, a `PF_Fixme` there (QW-3.2).
const QW_DROPPED: u32 = 48;

/// QuakeWorld's entries after id's 79, `PF_logfrag`, `PF_infokey`, `PF_stof` and
/// `PF_multicast` (QW-3.2), by the names QW-3.3 gives them.
const QW_OWN: [Builtin; 4] = [
    entry(79, "logfrag"),
    entry(80, "infokey"),
    entry(81, "stof"),
    entry(82, "multicast"),
];

/// The numbers at which Hexen II keeps id's builtin, under id's name (H2-4.1).
const H2_KEPT: [RangeInclusive<u32>; 8] = [
    1..=4,
    6..=32,
    34..=41,
    43..=49,
    51..=59,
    67..=70,
    72..=74,
    77..=78,
];

/// Hexen II's own entries, by number and the name H2-4.1 gives each.
const H2_OWN: [Builtin; 42] = [
    entry(5, "lightstylestatic"),
    entry(33, "tracearea"),
    entry(42, "particle2"),
    entry(50, "vhlen"),
    entry(60, "dprintf"),
    entry(61, "Cos"),
    entry(62, "Sin"),
    entry(63, "AdvanceFrame"),
    entry(64, "dprintv"),
    entry(65, "RewindFrame"),
    entry(66, "setclass"),
    entry(71, "lightstylevalue"),
    entry(75, "precache_model2"),
    entry(76, "precache_sound2"),
    entry(79, "plaque_draw"),
    entry(80, "rain_go"),
    entry(81, "particleexplosion"),
    entry(82, "movestep"),
    entry(83, "advanceweaponframe"),
    entry(84, "sqrt"),
    entry(85, "particle3"),
    entry(86, "particle4"),
    entry(87, "setpuzzlemodel"),
    entry(88, "starteffect"),
    entry(89, "endeffect"),
    entry(90, "precache_puzzle_model"),
    entry(91, "concatv"),
    entry(92, "GetString"),
    entry(93, "SpawnTemp"),
    entry(94, "v_factor"),
    entry(95, "v_factorrange"),
    entry(96, "precache_sound3"),
    entry(97, "precache_model3"),
    entry(98, "precache_file"),
    entry(99, "matchAngleToSlope"),
    entry(100, "updateInfoPlaque"),
    entry(101, "precache_sound4"),
    entry(102, "precache_model4"),
    entry(103, "precache_file"),
    entry(104, "doWhiteFlash"),
    entry(105, "UpdateSoundPos"),
    entry(106, "StopSound"),
];

/// QuakeWorld's server QuakeC table, in number order: id's but #48, then its own (QW-3.2).
pub(crate) static QUAKEWORLD_BUILTINS: LazyLock<Vec<Builtin>> = LazyLock::new(|| {
    BUILTINS
        .iter()
        .filter(|builtin| builtin.number.get() != QW_DROPPED)
        .map(Builtin::from)
        .chain(QW_OWN)
        .collect()
});

/// Hexen II's server QuakeC table, in number order: id's where it keeps them and its own
/// (H2-4.1); its `PF_Fixme` slots, 0, 39 and 107 to 113, are no entry.
pub(crate) static HEXEN2_BUILTINS: LazyLock<Vec<Builtin>> = LazyLock::new(|| {
    let mut table: Vec<Builtin> = BUILTINS
        .iter()
        .filter(|builtin| {
            H2_KEPT
                .iter()
                .any(|kept| kept.contains(&builtin.number.get()))
        })
        .map(Builtin::from)
        .chain(H2_OWN)
        .collect();
    table.sort_by_key(|builtin| match builtin.key {
        BuiltinKey::Number(number) => number,
        BuiltinKey::Name(_) => u32::MAX,
    });
    table
});
