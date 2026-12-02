// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask corpus fetch <pack>`: a released map pack (L-96), downloaded by SHA-256 into
//! `<cache>/downloads/<sha256>.zip` and kept there whole, never extracted: `cargo xtask
//! pack-corpus` reads it in place. Its license files, the manifest's `members`, are checked
//! in the archive before it is used. A pack is fetched only when named, never by a fetch of
//! the whole corpus, since packs are hundreds of megabytes to gigabytes each.

use std::fs::File;
use std::path::{Path, PathBuf};

use qs_vfs::zip::{Zip, ZipError};

use super::assets::fetch_archive;
use super::manifest::{Entry, Manifest};
use crate::download::Net;
use crate::oracles::sha256::hex_digest;

impl Manifest {
    /// The pack called `id`, refused when it is unknown or marked `never`.
    pub(crate) fn usable_pack(&self, id: &str) -> Result<&Entry, String> {
        let e = self
            .pack
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("pack {id}: no such pack in the manifest"))?;
        if !e.usable() {
            return Err(format!(
                "pack {id}: use = never, so it is never fetched ({})",
                e.reason
            ));
        }
        Ok(e)
    }

    /// Downloads pack `id` unless the cache has it, checks its pinned members, and returns the
    /// archive's path.
    pub(crate) fn fetch_pack(
        &self,
        id: &str,
        dest: &Path,
        net: &dyn Net,
    ) -> Result<PathBuf, String> {
        let e = self.usable_pack(id)?;
        let archive = fetch_archive(e, dest, net).map_err(|x| format!("pack {id}: {x}"))?;
        let mut zip = File::open(&archive)
            .map_err(ZipError::from)
            .and_then(Zip::open)
            .map_err(|x| format!("pack {id}: {}: {x}", archive.display()))?;
        for (name, want) in &e.members {
            let data = zip
                .read(name)
                .map_err(|x| format!("pack {id}: {name}: {x}"))?
                .ok_or_else(|| format!("pack {id}: no member {name}"))?;
            let got = hex_digest(&data);
            if got != *want {
                return Err(format!(
                    "pack {id}: {name}: sha256 {got}, manifest says {want}"
                ));
            }
        }
        Ok(archive)
    }
}

#[cfg(test)]
mod tests;
