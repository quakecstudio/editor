// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Flags, PackageName, Search};
use crate::system::{GameFile, Holder, Refused, System};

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
    assert_eq!(found("a*:b*", 16, None), ["a.txt", "b.txt"]);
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
