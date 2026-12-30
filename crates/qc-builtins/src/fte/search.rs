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

use super::buffers::wildcmp;
use super::files::clean_path;
use super::system::{GameFile, Holder, System};

/// How a package is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageName {
    /// `WP_FULLPATH`: with its game folder.
    Full,
    /// The pack's file name alone. A folder has none.
    File,
}

impl PackageName {
    /// `FS_WhichPackForLocation`.
    #[must_use]
    pub fn of(self, package: &[u8]) -> Option<&[u8]> {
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
pub struct Flags(i32);

impl Flags {
    const FULL_PACKAGE: i32 = 2;
    const DUPLICATES: i32 = 4;
    const FORCE: i32 = 8;
    const MANY_PATTERNS: i32 = 16;
    const SORTED: i32 = 32;

    #[must_use]
    pub const fn from_parm(number: i32) -> Self {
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
pub struct Search {
    pub found: Vec<GameFile>,
    /// How `search_getpackagename` names a package.
    pub names: PackageName,
}

impl Search {
    /// `PF_search_begin`: the files whose paths match; `None` for a pattern that is refused.
    #[must_use]
    pub fn begin(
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
        Some(Self { found, names })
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
pub struct Searches(Vec<Option<Search>>);

impl Searches {
    /// The handle of `search`, from 0 on.
    pub fn open(&mut self, search: Search) -> usize {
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
    pub fn get(&self, handle: i32) -> Option<&Search> {
        self.0.get(usize::try_from(handle).ok()?)?.as_ref()
    }

    /// Ends the search `handle`.
    pub fn close(&mut self, handle: i32) -> Option<Search> {
        self.0.get_mut(usize::try_from(handle).ok()?)?.take()
    }
}

#[cfg(test)]
mod tests {
    use super::{Flags, PackageName, Search};
    use crate::fte::system::{GameFile, Holder, Refused, System};
    use crate::fte::time::written;

    /// A folder and two packs, and a folder that the engine does not search.
    struct Packs;

    fn listed(package: &str, names: &[&str]) -> Vec<GameFile> {
        let holder = if package.contains('/') {
            Holder::Pack
        } else {
            Holder::Folder
        };
        let file = |name: &&str| GameFile {
            name: name.as_bytes().to_vec(),
            package: package.as_bytes().to_vec(),
            holder,
            size: 1,
            modified: None,
        };
        names.iter().map(file).collect()
    }

    impl System for Packs {
        fn files(&self) -> Vec<GameFile> {
            [
                listed("mod", &["b.txt", ".git/a.txt", "a.txt"]),
                listed("mod/pak0.pak", &["A.txt", ".git/a.txt"]),
                listed("mod/pak0.pak/in.pak", &["c.txt"]),
            ]
            .concat()
        }

        fn read(&self, _: &[u8]) -> Option<Vec<u8>> {
            None
        }

        fn read_listed(&self, _: &GameFile) -> Option<Vec<u8>> {
            None
        }

        fn other_package(&self, package: &[u8]) -> Vec<GameFile> {
            assert_eq!(package, b"other");
            listed("other", &["d.txt"])
        }

        fn write(&self, _: &[u8], _: &[u8]) -> Result<(), Refused> {
            Err(Refused)
        }

        fn remove(&self, _: &[u8]) -> Result<(), Refused> {
            Err(Refused)
        }

        fn rename(&self, _: &[u8], _: &[u8]) -> Result<(), Refused> {
            Err(Refused)
        }
    }

    fn found(pattern: &str, flags: i32, package: Option<&str>) -> Vec<String> {
        let flags = Flags::from_parm(flags);
        let package = package.map(str::as_bytes);
        let search = Search::begin(&Packs, pattern.as_bytes(), flags, package);
        let files = search.map_or_default(|search| search.found);
        files
            .iter()
            .map(|file| String::from_utf8_lossy(&file.name).into_owned())
            .collect()
    }

    // spec FTEBI-12.2: hidden names in a folder, and the engine's order
    // spec FTEBI-12.3: duplicates, whose letters may differ
    #[test]
    fn a_search_goes_through_the_packages() {
        assert_eq!(found("*.txt", 0, None), ["b.txt", "a.txt", "c.txt"]);
        assert_eq!(
            found("*.txt", 4, None),
            ["b.txt", "a.txt", "A.txt", "c.txt"]
        );
        assert_eq!(found("*.txt", 32, None), ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(found("*/a.txt", 0, None), [".git/a.txt"]);
        assert_eq!(
            found("b.txt:a.txt", 16, None),
            ["b.txt", "a.txt", "A.txt"][..2]
        );
    }

    // spec FTEBI-12.5: one package, by its name or its path
    #[test]
    fn a_search_of_one_package() {
        assert_eq!(found("*.txt", 0, Some("pak0.pak")), ["A.txt"]);
        assert_eq!(found("*.txt", 0, Some("mod")), Vec::<String>::new());
        assert_eq!(found("*.txt", 2, Some("mod")), ["b.txt", "a.txt"]);
        assert_eq!(found("*.txt", 2, Some("mod/pak0.pak")), ["A.txt"]);
        assert_eq!(found("*.txt", 2, Some("other")), Vec::<String>::new());
        assert_eq!(found("*.txt", 2 + 8, Some("other")), ["d.txt"]);
        assert_eq!(found("*.txt", 8, Some("other")), Vec::<String>::new());
    }

    // spec FTEBI-11.8: how a package is named
    #[test]
    fn a_package_is_named() {
        assert_eq!(PackageName::File.of(b"mod/a.pak"), Some(&b"a.pak"[..]));
        assert_eq!(PackageName::File.of(b"mod"), None);
        assert_eq!(PackageName::File.of(b"mod/a.pak/b.pak"), None);
        assert_eq!(PackageName::Full.of(b"mod"), Some(&b"mod"[..]));
    }

    // spec FTEBI-12.4: a local time
    #[test]
    fn when_a_file_was_written() {
        assert_eq!(written(1_706_745_599, 0), b"2024-01-31 23:59:59");
        assert_eq!(written(1_706_745_599, -3600), b"2024-01-31 22:59:59");
        assert_eq!(written(i64::MAX, 0), b"1970-01-01 00:00:00");
    }
}
