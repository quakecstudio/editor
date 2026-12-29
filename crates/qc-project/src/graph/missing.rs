// SPDX-License-Identifier: GPL-3.0-or-later

//! What a module whose source cannot be opened reads instead.

use std::path::Path;

use qc_preproc::Loader;

/// What a module whose source cannot be opened reads instead (PRJ-4.16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissingSource {
    /// Nothing: the source that cannot be opened is the module's error.
    #[default]
    Nothing,
    /// FTEQCC's `-Facc` with no source (`QCC_FindQCFiles`): a list whose output is
    /// `progs.dat` and whose files are the `.qc` files of the source's directory, in the
    /// order of their names ignoring case.
    QcFiles,
}

/// The output `QCC_FindQCFiles` writes first in the list it makes (`strcat(qccmsrc,
/// "progs.dat\n")`).
const FOUND_OUTPUT: &[u8] = b"progs.dat";

/// The extension `QCC_FindQCFiles` lists (`FindFirstFile("*.qc", &fd)`).
const QC_EXTENSION: &[u8] = b".qc";

impl MissingSource {
    /// The text read instead of the source in `dir`, or why there is none: FTEQCC's error when
    /// the directory has no `.qc` file, else `None` for the open error itself.
    pub(super) fn instead<L: Loader>(
        self,
        loader: &mut L,
        dir: &Path,
    ) -> Result<Vec<u8>, Option<String>> {
        if self == Self::Nothing {
            return Err(None);
        }
        // `FindFirstFile` matches the pattern ignoring case; `stricmp` orders the names, and
        // two that differ only in case, which Windows cannot hold, keep the order of their bytes.
        let mut names: Vec<Vec<u8>> = loader
            .file_names(dir)
            .into_iter()
            .map(|name| name.as_encoded_bytes().to_vec())
            .filter(|name| {
                name.len() > QC_EXTENSION.len()
                    && name
                        .get(name.len().saturating_sub(QC_EXTENSION.len())..)
                        .is_some_and(|tail| tail.eq_ignore_ascii_case(QC_EXTENSION))
            })
            .collect();
        if names.is_empty() {
            return Err(Some("Couldn't find any qc files.".to_owned()));
        }
        names.sort_by(|a, b| {
            a.to_ascii_lowercase()
                .cmp(&b.to_ascii_lowercase())
                .then_with(|| a.cmp(b))
        });
        let mut text = FOUND_OUTPUT.to_vec();
        text.push(b'\n');
        for name in names {
            text.extend_from_slice(&name);
            text.push(b'\n');
        }
        Ok(text)
    }
}
