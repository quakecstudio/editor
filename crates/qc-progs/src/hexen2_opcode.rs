// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: common/pr_comp.h, OP_MULSTORE_F, OP_CASERANGE
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_exec.c, pr_opnames

//! Hexen II's opcodes past id's: `OP_MULSTORE_F` (66) to `OP_CASERANGE` (104) of uHexen2's
//! `common/pr_comp.h`, which a program of Hexen II's may store (H2-3.1). What each does is in
//! `docs/spec/hexen2.md`, H2-3.

macro_rules! hexen2_opcodes {
    ($($name:ident = $number:literal, $text:literal;)*) => {
        /// An opcode Hexen II's engine executes and id's does not, numbered as in uHexen2's
        /// `OP_` enum (H2-3.1).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Hexen2Opcode {
            $(
                #[doc = concat!("`", $text, "`, opcode ", stringify!($number), ".")]
                $name = $number,
            )*
        }

        impl Hexen2Opcode {
            /// Every Hexen II opcode, in number order.
            pub const ALL: [Self; 39] = [$(Self::$name,)*];

            /// The opcode with this number, or `None` outside 66 to 104 (H2-3.1).
            #[must_use]
            pub const fn from_number(number: u32) -> Option<Self> {
                match number {
                    $($number => Some(Self::$name),)*
                    _ => None,
                }
            }

            /// The number a statement stores for this opcode (H2-3.1).
            #[must_use]
            pub const fn number(self) -> u16 {
                match self {
                    $(Self::$name => $number,)*
                }
            }

            /// Its name in uHexen2's `pr_opnames`, `OP_` prefix and all, as its errors print
            /// it (H2-3.10).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$name => $text,)*
                }
            }
        }
    };
}

hexen2_opcodes! {
    MulstoreF = 66, "OP_MULSTORE_F";
    MulstoreV = 67, "OP_MULSTORE_V";
    MulstorepF = 68, "OP_MULSTOREP_F";
    MulstorepV = 69, "OP_MULSTOREP_V";
    DivstoreF = 70, "OP_DIVSTORE_F";
    DivstorepF = 71, "OP_DIVSTOREP_F";
    AddstoreF = 72, "OP_ADDSTORE_F";
    AddstoreV = 73, "OP_ADDSTORE_V";
    AddstorepF = 74, "OP_ADDSTOREP_F";
    AddstorepV = 75, "OP_ADDSTOREP_V";
    SubstoreF = 76, "OP_SUBSTORE_F";
    SubstoreV = 77, "OP_SUBSTORE_V";
    SubstorepF = 78, "OP_SUBSTOREP_F";
    SubstorepV = 79, "OP_SUBSTOREP_V";
    FetchGblF = 80, "OP_FETCH_GBL_F";
    FetchGblV = 81, "OP_FETCH_GBL_V";
    FetchGblS = 82, "OP_FETCH_GBL_S";
    FetchGblE = 83, "OP_FETCH_GBL_E";
    FetchGblFnc = 84, "OP_FETCH_GBL_FNC";
    Cstate = 85, "OP_CSTATE";
    Cwstate = 86, "OP_CWSTATE";
    Thinktime = 87, "OP_THINKTIME";
    Bitset = 88, "OP_BITSET";
    Bitsetp = 89, "OP_BITSETP";
    Bitclr = 90, "OP_BITCLR";
    Bitclrp = 91, "OP_BITCLRP";
    Rand0 = 92, "OP_RAND0";
    Rand1 = 93, "OP_RAND1";
    Rand2 = 94, "OP_RAND2";
    Randv0 = 95, "OP_RANDV0";
    Randv1 = 96, "OP_RANDV1";
    Randv2 = 97, "OP_RANDV2";
    SwitchF = 98, "OP_SWITCH_F";
    SwitchV = 99, "OP_SWITCH_V";
    SwitchS = 100, "OP_SWITCH_S";
    SwitchE = 101, "OP_SWITCH_E";
    SwitchFnc = 102, "OP_SWITCH_FNC";
    Case = 103, "OP_CASE";
    Caserange = 104, "OP_CASERANGE";
}
