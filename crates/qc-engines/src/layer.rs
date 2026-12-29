// SPDX-License-Identifier: GPL-3.0-or-later

//! The lists of builtins that an engine's own list is made of: what it adds, over what it is built on.

use qc_builtins::table::BUILTINS;

use super::{Builtin, BuiltinKey, games, tables};

/// One part of an engine's table (ENGT-3.14, ENGT-3.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layer {
    /// id's vanilla table, `qc-builtins` (BUILTIN-5).
    Vanilla,
    /// The rerelease `defs.qc`.
    Rerelease,
    /// FTEQW's `fteextensions.qc`, server QuakeC.
    Fteqw,
    /// FTEQW's `fteextensions.qc`, client QuakeC.
    FteqwCsqc,
    /// FTEQW's `fteextensions.qc`, menu QuakeC.
    FteqwMenuqc,
    /// DarkPlaces' `dpextensions.qc`.
    DarkPlaces,
    /// DarkPlaces' `csprogsdefs.qc`, client QuakeC.
    DarkPlacesCsqc,
    /// DarkPlaces' `menudefs.qc`, menu QuakeC.
    DarkPlacesMenuqc,
    /// QuakeSpasm's `pr_builtin` array.
    QuakeSpasm,
    /// QuakeSpasm's names for the rerelease's `#0:ex_` builtins.
    QuakeSpasmRerelease,
    /// Ironwail's `pr_builtindefs`, server QuakeC.
    Ironwail,
    /// Ironwail's `pr_builtindefs`, client QuakeC.
    IronwailCsqc,
    /// vkQuake's `pr_ssqcbuiltins` array.
    VkQuake,
    /// vkQuake's `pr_csqcbuiltins` array.
    VkQuakeCsqc,
    /// vkQuake's `extensionbuiltins`, server QuakeC.
    VkQuakeExt,
    /// vkQuake's `extensionbuiltins`, client QuakeC.
    VkQuakeExtCsqc,
    /// QuakeWorld's `pr_builtin` (QW-3.2).
    QuakeWorld,
    /// Hexen II's `pr_builtin` (H2-4.1).
    Hexen2,
}

/// id's builtin as a table entry.
impl From<&qc_builtins::Builtin> for Builtin {
    fn from(b: &qc_builtins::Builtin) -> Self {
        Self {
            key: BuiltinKey::Number(b.number.get()),
            name: b.name,
            signature: b.prototype,
            extensions: &[],
        }
    }
}

impl Layer {
    /// The generated table of a layer; empty for [`Layer::Vanilla`], [`Layer::QuakeWorld`]
    /// and [`Layer::Hexen2`], which are not generated.
    const fn generated(self) -> &'static [Builtin] {
        match self {
            Self::Vanilla | Self::QuakeWorld | Self::Hexen2 => &[],
            Self::Rerelease => tables::RERELEASE_SSQC_BUILTINS,
            Self::Fteqw => tables::FTEQW_SSQC_BUILTINS,
            Self::FteqwCsqc => tables::FTEQW_CSQC_BUILTINS,
            Self::FteqwMenuqc => tables::FTEQW_MENUQC_BUILTINS,
            Self::DarkPlaces => tables::DARKPLACES_SSQC_BUILTINS,
            Self::DarkPlacesCsqc => tables::DARKPLACES_CLIENT_CSQC_BUILTINS,
            Self::DarkPlacesMenuqc => tables::DARKPLACES_MENU_MENUQC_BUILTINS,
            Self::QuakeSpasm => tables::QUAKESPASM_SSQC_BUILTINS,
            Self::QuakeSpasmRerelease => tables::QUAKESPASM_RERELEASE_SSQC_BUILTINS,
            Self::Ironwail => tables::IRONWAIL_SSQC_BUILTINS,
            Self::IronwailCsqc => tables::IRONWAIL_CSQC_BUILTINS,
            Self::VkQuake => tables::VKQUAKE_SSQC_BUILTINS,
            Self::VkQuakeCsqc => tables::VKQUAKE_CSQC_BUILTINS,
            Self::VkQuakeExt => tables::VKQUAKE_EXT_SSQC_BUILTINS,
            Self::VkQuakeExtCsqc => tables::VKQUAKE_EXT_CSQC_BUILTINS,
        }
    }

    /// The layer's builtins, in source order.
    pub(super) fn builtins(self) -> Vec<Builtin> {
        match self {
            Self::Vanilla => BUILTINS.iter().map(Builtin::from).collect(),
            Self::QuakeWorld => games::QUAKEWORLD_BUILTINS.clone(),
            Self::Hexen2 => games::HEXEN2_BUILTINS.clone(),
            Self::Rerelease
            | Self::Fteqw
            | Self::FteqwCsqc
            | Self::FteqwMenuqc
            | Self::DarkPlaces
            | Self::DarkPlacesCsqc
            | Self::DarkPlacesMenuqc
            | Self::QuakeSpasm
            | Self::QuakeSpasmRerelease
            | Self::Ironwail
            | Self::IronwailCsqc
            | Self::VkQuake
            | Self::VkQuakeCsqc
            | Self::VkQuakeExt
            | Self::VkQuakeExtCsqc => self.generated().to_vec(),
        }
    }

    /// The layer's entry for `key`.
    pub(super) fn find(self, key: BuiltinKey) -> Option<Builtin> {
        match (self, key) {
            (Self::Vanilla, BuiltinKey::Number(n)) => qc_builtins::BuiltinNumber::new(n)
                .builtin()
                .map(Builtin::from),
            (Self::Vanilla, BuiltinKey::Name(_)) => None,
            (Self::QuakeWorld, _) => games::QUAKEWORLD_BUILTINS
                .iter()
                .find(|b| b.key == key)
                .copied(),
            (Self::Hexen2, _) => games::HEXEN2_BUILTINS
                .iter()
                .find(|b| b.key == key)
                .copied(),
            (
                Self::Rerelease
                | Self::Fteqw
                | Self::FteqwCsqc
                | Self::FteqwMenuqc
                | Self::DarkPlaces
                | Self::DarkPlacesCsqc
                | Self::DarkPlacesMenuqc
                | Self::QuakeSpasm
                | Self::QuakeSpasmRerelease
                | Self::Ironwail
                | Self::IronwailCsqc
                | Self::VkQuake
                | Self::VkQuakeCsqc
                | Self::VkQuakeExt
                | Self::VkQuakeExtCsqc,
                _,
            ) => self.generated().iter().find(|b| b.key == key).copied(),
        }
    }

    /// The layer's entry for the engine name `name` (ENGT-4.17); id's table names none.
    pub(super) fn find_named(self, name: &str) -> Option<Builtin> {
        self.generated()
            .iter()
            .find(|b| matches!(b.key, BuiltinKey::Name(n) if n == name))
            .copied()
    }
}
