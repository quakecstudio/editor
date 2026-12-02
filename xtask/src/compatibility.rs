// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask compatibility [--out <file>]`: the compatibility list, `docs/compatibility.md`
//! (P4-21, COMP-9), from the conformance suite.
//!
//! For each codebase of `corpus/manifest.toml` that may be used, fetched into the corpus cache
//! (`cargo xtask corpus fetch`):
//!
//! - **Build:** each module compiled with `qc-codegen`, as `codegen-corpus` compiles it, in the
//!   dialect the codebase's `quakec.toml` declares, or with none the vanilla dialect for id's
//!   1.01 and the FTEQCC dialect for every other codebase: `ok` with its statement count, or its
//!   first problem.
//! - **Behaviour:** whether the nightly compiler differential (`compiler-diff --full`) holds it to
//!   DIFF-12.5's bar against the reference compiler, from the lists it compares; otherwise what
//!   `corpus/compatibility.toml` records.
//! - **Issues:** the issues `corpus/compatibility.toml` links.
//!
//! Then each map pack of the manifest (L-96): what `cargo xtask pack-corpus --write` recorded in
//! `corpus/packs.toml` of the files it read, or why the pack is not fetched.
//!
//! The release workflow (`release.yml`) runs it on every release tag and attaches the list.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use qc_project::Dialect;
use serde::Deserialize;

use crate::codegen_corpus;
use crate::compiler_diff;
use crate::corpus::manifest::Manifest;
use crate::differential::asset_root;
use crate::pack_corpus::{PackRecord, RECORD, Record};

/// The list, relative to the workspace root.
const LIST: &str = "docs/compatibility.md";

/// `cargo xtask compatibility [--out <file>]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// Where to write the list; `docs/compatibility.md` by default.
    #[arg(long)]
    out: Option<PathBuf>,
}

/// `corpus/compatibility.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gaps {
    #[serde(default)]
    gap: Vec<Gap>,
    #[serde(default)]
    engine: Vec<EngineNote>,
}

/// An engine that does other than id's on purpose, which the preview host does not follow
/// (ADR-0005), from the spike that found it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineNote {
    /// The engine and its release.
    engine: String,
    /// What it does.
    behaviour: String,
    /// What id's engine does, with the statement qs-sim follows.
    id: String,
    /// The document that found it, a file under `docs/`, where the list is written.
    source: String,
}

/// What the list says of one codebase beyond what it measures.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gap {
    codebase: String,
    behaviour: String,
    #[serde(default)]
    issues: Vec<u32>,
}

/// One codebase's row.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    id: String,
    name: String,
    license: String,
    build: Build,
    behaviour: String,
    issues: Vec<u32>,
}

/// How a codebase builds with `qc-codegen`.
#[derive(Debug, PartialEq, Eq)]
enum Build {
    /// Not in the corpus cache.
    NotFetched,
    /// Fetched, but not a project the IDE opens on its own, and why.
    NotAProject(String),
    /// Each module, with its statement count or its first problem.
    Modules(Vec<codegen_corpus::ModuleBuild>),
}

impl Build {
    /// The cell of the list's Build column.
    fn cell(&self) -> String {
        match self {
            Self::NotFetched => "not fetched".to_owned(),
            Self::NotAProject(why) => format!("not opened on its own: {}", escape(why)),
            Self::Modules(modules) if modules.is_empty() => "no module".to_owned(),
            Self::Modules(modules) => modules
                .iter()
                .map(|(name, result)| match result {
                    Ok(statements) => format!("`{name}`: compiles, {statements} statements"),
                    Err(problem) => format!("`{name}`: does not compile: {}", escape(problem)),
                })
                .collect::<Vec<_>>()
                .join("<br>"),
        }
    }

    /// Whether every module compiled.
    fn ok(&self) -> bool {
        matches!(self, Self::Modules(modules)
            if !modules.is_empty() && modules.iter().all(|(_, result)| result.is_ok()))
    }
}

/// Writes the list; true when every fetched codebase's modules were read.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let manifest = Manifest::load(&root.join("corpus/manifest.toml"))?;
    let gaps_path = root.join("corpus/compatibility.toml");
    let gaps: Gaps = toml::from_str(
        &fs::read_to_string(&gaps_path).map_err(|e| format!("{}: {e}", gaps_path.display()))?,
    )
    .map_err(|e| format!("{}: {e}", gaps_path.display()))?;
    // The notes' links are relative to `docs/`, where the list is written.
    for note in &gaps.engine {
        if !note.source.starts_with("docs/") || !root.join(&note.source).is_file() {
            return Err(format!(
                "corpus/compatibility.toml: {} is not a file under docs/",
                note.source
            ));
        }
    }
    let cache = asset_root()?;
    let codebases = cache.join("codebase");
    let compared = compiler_diff::nightly_codebases();
    let mut by_id: BTreeMap<&str, &Gap> = BTreeMap::new();
    for gap in &gaps.gap {
        if !manifest.codebase.iter().any(|c| c.id == gap.codebase) {
            return Err(format!(
                "corpus/compatibility.toml: {} is not a codebase of the manifest",
                gap.codebase
            ));
        }
        by_id.insert(gap.codebase.as_str(), gap);
    }
    let mut rows = Vec::new();
    for entry in manifest.codebase.iter().filter(|c| c.use_ != "never") {
        // A codebase built inside a tree of others (FreeCS in a Nuclide SDK) opens there.
        let in_tree = manifest.tree.iter().find_map(|tree| {
            tree.dirs
                .iter()
                .find(|(_, codebase)| **codebase == entry.id)
                .map(|(sub, _)| cache.join("tree").join(&tree.id).join(sub))
        });
        let dir = in_tree.unwrap_or_else(|| codebases.join(&entry.id));
        println!("compatibility: {}", entry.id);
        let build = if dir.is_dir() {
            let dialect = if entry.id == "id-1.01" {
                Dialect::Vanilla
            } else {
                Dialect::Fteqcc
            };
            match codegen_corpus::compile_codebase(&dir, dialect) {
                Ok(modules) => Build::Modules(
                    modules
                        .into_iter()
                        .map(|(name, result)| {
                            let why = |w: String| relative(&relative(&w, &dir), &cache);
                            (name, result.map_err(why))
                        })
                        .collect(),
                ),
                Err(why) => Build::NotAProject(why.rsplit(": ").next().unwrap_or(&why).to_owned()),
            }
        } else {
            Build::NotFetched
        };
        let gap = by_id.get(entry.id.as_str());
        let behaviour = match gap {
            Some(gap) => gap.behaviour.clone(),
            None if compared.contains(&entry.id.as_str()) => {
                "Matches the reference compiler's program in the nightly differential, at DIFF-12.5's bar."
                    .to_owned()
            }
            None => "Not compared yet.".to_owned(),
        };
        rows.push(Row {
            id: entry.id.clone(),
            name: entry._name.clone(),
            license: entry.license.clone(),
            build,
            behaviour,
            issues: gap.map_or_default(|g| g.issues.clone()),
        });
    }
    let record = Record::load(&root.join(RECORD))?;
    let packs = pack_rows(&manifest, &record);
    let out = args.out.clone().unwrap_or_else(|| root.join(LIST));
    fs::write(&out, render(&rows, &gaps.engine, &packs))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let built = rows.iter().filter(|row| row.build.ok()).count();
    let fetched = rows
        .iter()
        .filter(|row| row.build != Build::NotFetched)
        .count();
    println!(
        "compatibility: wrote {}: {built} of {fetched} fetched codebases compile, {} not fetched",
        out.display(),
        rows.len().saturating_sub(fetched)
    );
    Ok(true)
}

/// A map pack's row.
#[derive(Debug, PartialEq)]
struct PackRow {
    id: String,
    name: String,
    license: String,
    read: PackRead,
}

/// What is known of a pack's files.
#[derive(Debug, PartialEq)]
enum PackRead {
    /// Its terms keep it out of the corpus, for this reason.
    NotFetched(String),
    /// It may be fetched, and `corpus/packs.toml` has no record of it.
    NotRecorded,
    /// What `pack-corpus` read.
    Recorded(PackRecord),
}

impl PackRead {
    /// The Read cell and the Findings cell.
    fn cells(&self) -> (String, String) {
        match self {
            Self::NotFetched(reason) => ("not fetched".to_owned(), escape(reason)),
            Self::NotRecorded => (
                "not read yet: `cargo xtask pack-corpus --write`".to_owned(),
                String::new(),
            ),
            Self::Recorded(found) => {
                let read: Vec<String> = found
                    .read
                    .iter()
                    .map(|(kind, count)| format!("{}/{} {kind}", count.read, count.files))
                    .collect();
                // Files with the same finding share a line, in the order first found.
                let mut grouped: Vec<(&str, Vec<String>)> = Vec::new();
                for f in &found.finding {
                    let file = format!("`{}`", escape(&f.file));
                    match grouped.iter_mut().find(|(why, _)| *why == f.finding) {
                        Some((_, files)) => files.push(file),
                        None => grouped.push((&f.finding, vec![file])),
                    }
                }
                let findings: Vec<String> = grouped
                    .into_iter()
                    .map(|(why, files)| format!("{}: {}", files.join(", "), escape(why)))
                    .collect();
                (read.join(", "), findings.join("<br>"))
            }
        }
    }
}

/// A row for each map pack of `manifest`, with what `record` holds of it.
fn pack_rows(manifest: &Manifest, record: &Record) -> Vec<PackRow> {
    manifest
        .pack
        .iter()
        .map(|e| PackRow {
            id: e.id.clone(),
            name: e._name.clone(),
            license: e.license.clone(),
            read: if !e.usable() {
                PackRead::NotFetched(e.reason.clone())
            } else {
                record.of(&e.id).map_or(PackRead::NotRecorded, |found| {
                    PackRead::Recorded(found.clone())
                })
            },
        })
        .collect()
}

/// The list's text: the codebases' table, the engines that differ from id's, then the map
/// packs.
fn render(rows: &[Row], engines: &[EngineNote], packs: &[PackRow]) -> String {
    let mut text = String::from(
        "# Compatibility\n\n\
         <!-- Generated by `cargo xtask compatibility` from the conformance corpus; do not edit by hand. -->\n\n\
         The QuakeC codebases of the conformance corpus (`corpus/manifest.toml`), and how each fares\n\
         with QuakeC Studio's compiler (COMP-9). **Build** is each module compiled with `qc-codegen`,\n\
         in the dialect the codebase's `quakec.toml` declares, or with none id's 1.01 in the\n\
         vanilla dialect and every other codebase in the FTEQCC dialect. **Behaviour**\n\
         is whether the nightly compiler differential runs our program and the reference compiler's\n\
         (id's qcc for 1.01, the pinned FTEQCC otherwise) on the same calls in the VM and finds them\n\
         the same, with at least 90% of the statements reached (DIFF-12.5). The release workflow\n\
         regenerates this list on every release; `corpus/compatibility.toml` records the known gaps.\n\n\
         | Codebase | License | Build | Behaviour | Issues |\n\
         | --- | --- | --- | --- | --- |\n",
    );
    for row in rows {
        let issues = if row.issues.is_empty() {
            String::new()
        } else {
            row.issues
                .iter()
                .map(|n| format!("[#{n}](https://github.com/quakecstudio/editor/issues/{n})"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        _ = writeln!(
            text,
            "| {} (`{}`) | {} | {} | {} | {} |",
            escape(&row.name),
            row.id,
            row.license,
            row.build.cell(),
            escape(&row.behaviour),
            issues
        );
    }
    if !engines.is_empty() {
        text.push_str(
            "\n## Engines that differ from id's\n\n\
             The preview host follows id's engine (ADR-0005). These engines do otherwise on \
             purpose, so a mod\n\
             that relies on one of them behaves differently in the preview than in that engine. \
             `corpus/compatibility.toml`\n\
             records them, each from the document that found it.\n\n\
             | Engine | What it does | What id's engine does | Found in |\n\
             | --- | --- | --- | --- |\n",
        );
        for note in engines {
            _ = writeln!(
                text,
                "| {} | {} | {} | [{}]({}) |",
                escape(&note.engine),
                escape(&note.behaviour),
                escape(&note.id),
                note.source,
                note.source.trim_start_matches("docs/")
            );
        }
    }
    if !packs.is_empty() {
        text.push_str(
            "\n## Map packs\n\n\
             Released map packs whose maps and models engines raised their limits for \
             (`corpus/manifest.toml`, L-96),\n\
             read by `cargo xtask pack-corpus` with this project's readers: `qs-bsp`, `qs-mdl` \
             (an alias model past id's\n\
             own limits, MDL-1.10), `qs-wad` and the preview host's picture decoders, loose in \
             the archive and in its\n\
             pak files. **Read** counts the files of each kind that read. **Findings** lists \
             each file that does not\n\
             read with the reader's error, and each one that reads but that an engine does \
             not load: the limit it\n\
             refuses past (ENGT-5.8, ENGT-5.13) or the format it does not read. \
             `corpus/packs.toml` records the last run.\n\n\
             | Pack | License | Read | Findings |\n\
             | --- | --- | --- | --- |\n",
        );
        for pack in packs {
            let (read, findings) = pack.read.cells();
            _ = writeln!(
                text,
                "| {} (`{}`) | {} | {read} | {findings} |",
                escape(&pack.name),
                pack.id,
                pack.license,
            );
        }
    }
    text
}

/// `problem` with the paths under `dir` written relative to it, so the list is the same
/// wherever the corpus cache is: a codebase's own files relative to it, and a file of another
/// codebase of its tree relative to the cache (`tree/freecs-tree/src/...`).
fn relative(problem: &str, dir: &Path) -> String {
    let prefix = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);
    problem.replace(&prefix, "")
}

/// `text` safe in a table cell: `|` escaped and line breaks as spaces.
fn escape(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use super::*;
    use crate::corpus::manifest::Entry;
    use crate::pack_corpus::{Count, Finding};

    // No spec statement: P4-21, COMP-9: each row says how the codebase builds, how it behaves
    // and its issues, a cell's `|` escaped
    #[test]
    fn the_list_has_a_row_per_codebase() {
        let rows = [
            Row {
                id: "copper".to_owned(),
                name: "Copper".to_owned(),
                license: "GPL-2.0-or-later".to_owned(),
                build: Build::Modules(vec![
                    ("progs".to_owned(), Ok(1200)),
                    ("csprogs".to_owned(), Err("a.qc:3 E0001 x | y".to_owned())),
                ]),
                behaviour: "Matches.".to_owned(),
                issues: vec![193],
            },
            Row {
                id: "nzp".to_owned(),
                name: "NZP".to_owned(),
                license: "GPL-2.0-only".to_owned(),
                build: Build::NotFetched,
                behaviour: "Not compared yet.".to_owned(),
                issues: Vec::new(),
            },
        ];
        let notes = [EngineNote {
            engine: "vkQuake 1.37.0".to_owned(),
            behaviour: "a | b".to_owned(),
            id: "c".to_owned(),
            source: "docs/spikes/s.md".to_owned(),
        }];
        assert!(!render(&rows, &[], &[]).contains("## Engines"));
        assert!(!render(&rows, &[], &[]).contains("## Map packs"));
        let text = render(&rows, &notes, &[]);
        assert!(
            text.contains("| vkQuake 1.37.0 | a \\| b | c | [docs/spikes/s.md](spikes/s.md) |"),
            "{text}"
        );
        assert!(
            text.contains(
                "| Copper (`copper`) | GPL-2.0-or-later | `progs`: compiles, 1200 statements<br>\
             `csprogs`: does not compile: a.qc:3 E0001 x \\| y | Matches. | \
             [#193](https://github.com/quakecstudio/editor/issues/193) |"
            ),
            "{text}"
        );
        assert!(
            text.contains("| NZP (`nzp`) | GPL-2.0-only | not fetched | Not compared yet. |  |")
        );
        assert!(!rows[0].build.ok() && !rows[1].build.ok());
        assert!(Build::Modules(vec![("progs".to_owned(), Ok(1))]).ok());
        assert!(!Build::Modules(Vec::new()).ok());
    }

    // No spec statement: L-96: each map pack is a row: what was read of it, each file that does
    // not read or that an engine does not load; or why it is not fetched; or that it has no
    // record yet
    #[test]
    fn the_list_has_a_row_per_pack() {
        let mut found = PackRecord {
            id: "jam".to_owned(),
            ..PackRecord::default()
        };
        found
            .read
            .insert("bsp".to_owned(), Count { files: 2, read: 2 });
        found
            .read
            .insert("mdl".to_owned(), Count { files: 3, read: 2 });
        found.finding = vec![
            Finding {
                file: "maps/a.bsp".to_owned(),
                finding: "Vanilla does not load it: BSP2, which it does not read".to_owned(),
            },
            Finding {
                file: "pak|0.pak:progs/b.mdl".to_owned(),
                finding: "x | y".to_owned(),
            },
            Finding {
                file: "maps/c.bsp".to_owned(),
                finding: "Vanilla does not load it: BSP2, which it does not read".to_owned(),
            },
        ];
        let manifest = Manifest {
            pack: vec![
                Entry {
                    id: "jam".to_owned(),
                    _name: "Jam".to_owned(),
                    license: "LicenseRef-jam".to_owned(),
                    use_: "fetch-at-test".to_owned(),
                    ..Entry::default()
                },
                Entry {
                    id: "new".to_owned(),
                    _name: "New".to_owned(),
                    license: "LicenseRef-new".to_owned(),
                    use_: "fetch-at-test".to_owned(),
                    ..Entry::default()
                },
                Entry {
                    id: "closed".to_owned(),
                    _name: "Closed".to_owned(),
                    license: "LicenseRef-closed".to_owned(),
                    use_: "never".to_owned(),
                    reason: "Its readme forbids it.".to_owned(),
                    ..Entry::default()
                },
            ],
            ..Manifest::default()
        };
        let record = Record {
            pack: vec![found.clone()],
        };
        let packs = pack_rows(&manifest, &record);
        assert_eq!(packs[0].read, PackRead::Recorded(found));
        assert_eq!(packs[1].read, PackRead::NotRecorded);
        let text = render(&[], &[], &packs);
        assert!(
            text.contains(
                "| Jam (`jam`) | LicenseRef-jam | 2/2 bsp, 2/3 mdl | `maps/a.bsp`, `maps/c.bsp`: \
                 Vanilla does not load it: BSP2, which it does not read<br>\
                 `pak\\|0.pak:progs/b.mdl`: x \\| y |"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "| New (`new`) | LicenseRef-new | not read yet: \
                 `cargo xtask pack-corpus --write` |  |"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "| Closed (`closed`) | LicenseRef-closed | not fetched | Its readme forbids it. |"
            ),
            "{text}"
        );
    }

    // No spec statement: L-96: corpus/packs.toml records only packs of the manifest that may be
    // fetched, and reads as the record pack-corpus writes
    #[test]
    fn the_pack_record_names_usable_packs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let manifest = Manifest::load(&root.join("corpus/manifest.toml")).unwrap();
        let record = Record::load(&root.join(RECORD)).unwrap();
        for found in &record.pack {
            assert!(
                manifest.pack.iter().any(|e| e.id == found.id && e.usable()),
                "{}",
                found.id
            );
        }
    }

    // No spec statement: P4-21: every codebase corpus/compatibility.toml names is one of the
    // manifest's, so a gap is never recorded against a codebase the list does not show; and every
    // engine note's source is a file under docs/, which its link is relative to
    #[test]
    fn every_gap_names_a_codebase_of_the_manifest() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let manifest = Manifest::load(&root.join("corpus/manifest.toml")).unwrap();
        let gaps: Gaps =
            toml::from_str(&fs::read_to_string(root.join("corpus/compatibility.toml")).unwrap())
                .unwrap();
        assert!(!gaps.gap.is_empty());
        for note in &gaps.engine {
            assert!(
                note.source.starts_with("docs/") && root.join(&note.source).is_file(),
                "{}",
                note.source
            );
        }
        for gap in &gaps.gap {
            assert!(
                manifest
                    .codebase
                    .iter()
                    .any(|c| c.id == gap.codebase && c.use_ != "never"),
                "{}",
                gap.codebase
            );
        }
    }

    // No spec statement: P4-21: a problem's path is relative to its codebase, so the list does
    // not depend on where the corpus cache is
    #[test]
    fn problems_name_paths_within_the_codebase() {
        let dir = Path::new("/cache/codebase/alkaline");
        // The compiler writes the path as the OS joins it, `\` on Windows.
        let problem = format!("{}:281 E0331 x", dir.join("weapons.qc").display());
        assert_eq!(relative(&problem, dir), "weapons.qc:281 E0331 x");
        assert_eq!(relative("no path", dir), "no path");
    }

    #[test]
    fn other_arguments_are_a_usage_error() {
        for bad in [&["--out"][..], &["extra"]] {
            assert!(crate::parse_cli::<Args, _>(bad).is_err(), "{bad:?}");
        }
    }
}
