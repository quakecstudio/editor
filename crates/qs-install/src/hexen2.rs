// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding and checking a Hexen II install (H2-9): `data1` in place of `id1`, Raven's paks
//! known by the sizes and MD5 checksums uHexen2's `quakefs.c` records beside its `pakdata`
//! tables, and the edition they make.

use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

use qs_vfs::{EntryKind, Hexen2Edition, HostFs, find_entry};

use crate::known::{self, FileStatus, KnownFile};
use crate::{CheckedFile, Edition, Install, Validation};

/// Hexen II's Steam app id, from its store page, `store.steampowered.com/app/9060`.
pub const STEAM_HEXEN2_APP_ID: u32 = 9060;

/// GOG's product id for Hexen II, as its installer names `goggame-1798886022.info`.
pub const GOG_HEXEN2_ID: &str = "1798886022";

/// The paks a Hexen II game directory may hold, `pak0.pak` to `pak9.pak` (H2-8.2).
pub(crate) const H2_PAK_NAMES: [&str; 10] = [
    "pak0.pak", "pak1.pak", "pak2.pak", "pak3.pak", "pak4.pak", "pak5.pak", "pak6.pak", "pak7.pak",
    "pak8.pak", "pak9.pak",
];

/// The 1.11 `data1/pak0.pak`'s checksum.
pub(crate) const REGISTERED_PAK0_MD5: &str = "c9675191e75dd25a3b9ed81ee7e05eff";
/// The 1.11 `data1/pak1.pak`'s checksum.
pub(crate) const REGISTERED_PAK1_MD5: &str = "c2ac5b0640773eed9ebe1cda2eca2ad0";
/// The OEM 1.10 `data1/pak0.pak`'s checksum.
pub(crate) const OEM_PAK0_MD5: &str = "8c9c6118117baca7b9349d477403fcc0";
/// The OEM 1.10 `data1/pak2.pak`'s checksum.
pub(crate) const OEM_PAK2_MD5: &str = "99e0054861e94f66fc8e0e29416859c9";
/// The 1.11 demo's `data1/pak0.pak`'s checksum.
pub(crate) const DEMO_PAK0_MD5: &str = "8e598d82bf53436ed7a0e133aa4b9f09";

/// The first of `pak0.pak` to `pak9.pak` in `dir` that `fs` lists, matched as FS-3.7
/// matches names: what makes a folder a Hexen II game directory (H2-9.1).
pub(crate) fn first_pak<F: HostFs + ?Sized>(fs: &F, dir: &Path) -> Option<PathBuf> {
    let entries = fs.read_dir(dir).ok()?;
    H2_PAK_NAMES.iter().find_map(|name| {
        find_entry(entries.clone(), name, EntryKind::File).map(|entry| dir.join(entry.name))
    })
}

/// The paks, by checksum, that make one edition (H2-9.4): `pak0.pak`, and `pak1.pak` or
/// `pak2.pak` when the edition has one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditionPaks {
    pub(crate) edition: Hexen2Edition,
    pub(crate) pak0: &'static str,
    pub(crate) pak1: Option<&'static str>,
    pub(crate) pak2: Option<&'static str>,
}

impl EditionPaks {
    /// Whether the checksums found, `None` for a pak missing or not known, make it.
    fn made_by(&self, found: [Option<&str>; 3]) -> bool {
        let [pak0, pak1, pak2] = found;
        let needs =
            |want: Option<&str>, have: Option<&str>| want.is_none_or(|want| have == Some(want));
        pak0 == Some(self.pak0) && needs(self.pak1, pak1) && needs(self.pak2, pak2)
    }
}

/// Raven's editions, in the order H2-8.7 tries them.
pub(crate) const H2_EDITIONS: [EditionPaks; 3] = [
    EditionPaks {
        edition: Hexen2Edition::Registered,
        pak0: REGISTERED_PAK0_MD5,
        pak1: Some(REGISTERED_PAK1_MD5),
        pak2: None,
    },
    EditionPaks {
        edition: Hexen2Edition::Oem,
        pak0: OEM_PAK0_MD5,
        pak1: None,
        pak2: Some(OEM_PAK2_MD5),
    },
    EditionPaks {
        edition: Hexen2Edition::Demo,
        pak0: DEMO_PAK0_MD5,
        pak1: None,
        pak2: None,
    },
];

impl Install {
    /// [`Install::validate`] for Hexen II (H2-9.4): `data1`'s `pak0.pak`, `pak1.pak` and
    /// `pak2.pak` and each game directory's first pak identified against `table`, and the
    /// first of `editions` they make.
    pub(crate) fn validate_hexen2<F: HostFs + ?Sized>(
        &self,
        fs: &F,
        table: &[KnownFile],
        editions: &[EditionPaks],
    ) -> Validation {
        let mut validation = Validation::default();
        let Some(base) = &self.original else {
            return validation;
        };
        let pak2 = fs.read_dir(&base.id1).ok().and_then(|entries| {
            find_entry(entries, "pak2.pak", EntryKind::File).map(|entry| base.id1.join(entry.name))
        });
        let mut md5 = |path: &Path| -> Option<&'static str> {
            let status = known::identify_with(fs, path, table);
            validation.files.push(CheckedFile {
                path: path.to_path_buf(),
                status,
            });
            match status {
                FileStatus::Known(known) => Some(known.md5),
                FileStatus::Unrecognised { .. } | FileStatus::Unusable(_) => None,
            }
        };
        let pak0 = md5(&base.pak0);
        let pak1 = base.pak1.as_deref().and_then(&mut md5);
        let pak2 = pak2.as_deref().and_then(&mut md5);
        for pak0 in base.game_dirs.iter().filter_map(|dir| dir.pak0.as_ref()) {
            md5(pak0);
        }
        let edition = editions
            .iter()
            .find(|paks| paks.made_by([pak0, pak1, pak2]))
            .map(|paks| Edition::Hexen2(paks.edition));
        validation.editions.extend(edition);
        validation
    }
}
