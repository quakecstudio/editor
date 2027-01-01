// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, search_close, search_enumerate, PF_search_begin
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/fs.c, FS_WhichPackForLocation, FS_EnumerateFilesEach, COM_EnumerateFilesPackage
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_sys_unix.c, Sys_EnumerateFiles2

//! The searches for files that a program has open (FTEBI-12).

use std::collections::BTreeSet;

use super::files::clean_path;
use crate::engine_state::wildcmp;
use crate::system::{GameFile, Holder, System};

/// How a package is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackageName {
    /// `WP_FULLPATH`: with its game folder.
    Full,
    /// The pack's file name alone. A folder has none.
    File,
}

impl PackageName {
    /// `FS_WhichPackForLocation`.
    #[must_use]
    pub(crate) fn of(self, package: &[u8]) -> Option<&[u8]> {
        match self {
            Self::Full => Some(package),
            Self::File => {
                let slash = package.iter().position(|byte| *byte == b'/')?;
                let file = package.get(slash.saturating_add(1)..)?;
                (!file.contains(&b'/')).then_some(file)
            }
        }
    }
}

/// `search_begin`'s flags, `QCSEARCH_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flags(i32);

impl Flags {
    const FULL_PACKAGE: i32 = 2;
    const DUPLICATES: i32 = 4;
    const FORCE: i32 = 8;
    const MANY_PATTERNS: i32 = 16;
    const SORTED: i32 = 32;

    #[must_use]
    pub(crate) const fn from_parm(number: i32) -> Self {
        Self(number)
    }

    const fn has(self, flag: i32) -> bool {
        self.0 & flag != 0
    }

    const fn package_name(self) -> PackageName {
        if self.has(Self::FULL_PACKAGE) {
            PackageName::Full
        } else {
            PackageName::File
        }
    }
}

/// One search and what it found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Search {
    pub(crate) pattern: Vec<u8>,
    pub(crate) found: Vec<GameFile>,
    /// How `search_getpackagename` names a package.
    pub(crate) names: PackageName,
}

impl Search {
    /// `PF_search_begin`: the files whose paths match; `None` for a pattern that is refused.
    #[must_use]
    pub(crate) fn begin(
        system: &dyn System,
        pattern: &[u8],
        flags: Flags,
        package: Option<&[u8]>,
    ) -> Option<Self> {
        let is_refused = pattern.is_empty()
            || pattern.starts_with(b"..")
            || matches!(pattern, [b'/' | b'\\', ..])
            || (!flags.has(Flags::MANY_PATTERNS) && pattern.contains(&b':'));
        if is_refused {
            return None;
        }
        let names = flags.package_name();
        let patterns: Vec<Vec<u8>> = pattern
            .split(|byte| *byte == b':')
            .filter_map(clean_path)
            .collect();
        let mut files = system.files();
        if let Some(package) = package {
            files.retain(|file| names.of(&file.package) == Some(package));
            if files.is_empty() && flags.has(Flags::FORCE) && names == PackageName::Full {
                files = system.other_package(package);
            }
        }
        let mut found = Vec::new();
        // The engine asks each package for each pattern.
        for package in files.chunk_by(|a, b| a.package == b.package) {
            for pattern in &patterns {
                let matching = package.iter().filter(|file| file.matches(pattern));
                found.extend(matching.cloned());
            }
        }
        if !flags.has(Flags::DUPLICATES) {
            let mut seen = BTreeSet::new();
            found.retain(|file| seen.insert(file.name.to_ascii_lowercase()));
        }
        if flags.has(Flags::SORTED) {
            found.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Some(Self {
            pattern: pattern.to_vec(),
            found,
            names,
        })
    }
}

impl GameFile {
    /// Whether the file's path matches `pattern` (FTEBI-12.2).
    fn matches(&self, pattern: &[u8]) -> bool {
        match self.holder {
            Holder::Pack => wildcmp(pattern, &self.name),
            Holder::Folder => {
                let name = self.name.strip_suffix(b"/").unwrap_or(&self.name);
                let mut parts = name.split(|byte| *byte == b'/');
                let mut wanted = pattern.split(|byte| *byte == b'/');
                loop {
                    match (wanted.next(), parts.next()) {
                        (None, None) => return true,
                        (Some(wanted), Some(part))
                            if !part.starts_with(b".") && wildcmp(wanted, part) => {}
                        _ => return false,
                    }
                }
            }
        }
    }
}

/// The searches a program has open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Searches(Vec<Option<Search>>);

impl Searches {
    /// The handle of `search`, from 0 on.
    pub(crate) fn open(&mut self, search: Search) -> usize {
        let free = self.0.iter().position(Option::is_none);
        let number = free.unwrap_or(self.0.len());
        match self.0.get_mut(number) {
            Some(slot) => *slot = Some(search),
            None => self.0.push(Some(search)),
        }
        number
    }

    /// The search `handle`.
    #[must_use]
    pub(crate) fn get(&self, handle: i32) -> Option<&Search> {
        self.0.get(usize::try_from(handle).ok()?)?.as_ref()
    }

    /// Ends the search `handle`.
    pub(crate) fn close(&mut self, handle: i32) -> Option<Search> {
        self.0.get_mut(usize::try_from(handle).ok()?)?.take()
    }

    /// Every search that is open.
    pub(crate) fn into_open(self) -> impl Iterator<Item = Search> {
        self.0.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests;
