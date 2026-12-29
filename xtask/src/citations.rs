// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask citations`: every upstream file, function and line of C this repository cites is
//! in the pinned source.
//!
//! The sources are fetched by commit, only their source files, into the cache of the test assets
//! (`upstreams/`), where they stay to be read. Then five rules are checked, in the comments of
//! every Rust file and in every document:
//!
//! - **C1**: a `Ported from` header line names a commit `docs/porting.md` pins, a file of it, and
//!   functions that file defines.
//! - **C2**: names in backticks after a file in backticks (`` `pr_edict.c`, `ED_NewString` ``) are
//!   in that file.
//! - **C3**: a name in backticks spelled as an upstream's (`` `SV_LinkEdict` ``) is in some source.
//! - **C4**: C in backticks that reads through a pointer (`` `ed->free = false;` ``) is in some
//!   source as it is written, each statement of it, white space aside. `...` stands for what a
//!   quotation leaves out.
//! - **C5**: every backtick has its pair. One without would hide what follows it from the rules
//!   above.
//!
//! A name that passes may still be cited in the wrong place: reading the source is what proves a
//! claim, and the differential suites are what prove the behaviour.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{PoisonError, RwLock};
use std::thread;

use crate::corpus::asset_cache;
use crate::exec::{Exec, System};
use crate::{Report, repo};

mod c;
mod prose;
#[cfg(test)]
mod tests;

use prose::{Asks, Cited, Prose};

/// The document whose tables pin the sources.
const DOC: &str = "docs/porting.md";
/// The headings of the tables: the upstreams ported from, and the sources only read.
const HEADINGS: [&str; 2] = ["## Upstreams", "## Sources read, never ported"];
/// Upstreams with no C to check a citation against.
const NOT_C: [&str; 1] = ["zed-industries/zed"];
/// The files fetched, as `git sparse-checkout` matches them.
const PATTERNS: [&str; 18] = [
    "*.c", "*.h", "*.C", "*.H", "*.cc", "*.hh", "*.cpp", "*.hpp", "*.m", "*.S", "*.s", "*.inc",
    "*.qc", "*.q1", "*.q2", "*.glsl", "*.vert", "*.frag",
];
/// What is not read: the cached specifications, whose names are their own, and the statements
/// generated from the documents, which are.
const UNREAD: [&str; 2] = ["specs/", "docs/spec/requirements.tsv"];
/// Names the documents say the pinned source lacks: naming one is no mistake, and one that is
/// found after all fails.
const ABSENT: [&str; 2] = ["QCC_PR_LexOctal", "QCC_PR_PrintNextLine"];

/// A source at the commit a table pins.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pin {
    /// `owner/repo`.
    repo: String,
    commit: String,
}

/// One file of a source, or a C or QuakeC file of this repository.
struct Source {
    /// The source it is in; `None` for this repository's.
    pin: Option<Pin>,
    /// Its path from the root of its repository.
    path: String,
    text: String,
}

impl Source {
    /// Whether `cited`, a path or the end of one, names the file.
    fn is(&self, cited: &str) -> bool {
        self.path
            .strip_suffix(cited)
            .is_some_and(|before| before.is_empty() || before.ends_with('/'))
    }
}

/// `cargo xtask citations`.
pub(crate) fn run(root: &Path) -> Result<Report, String> {
    let cache = asset_cache().ok_or("no cache directory: set QS_TEST_ASSETS or HOME")?;
    let pins = pins(&repo::read(root, DOC)?)?;
    let folders = fetch(&pins, &cache.join("upstreams"), &System)?;
    let files = repo::files(root)?;
    let mut sources = Vec::new();
    for (pin, folder) in &folders {
        read_folder(pin, folder, folder, &mut sources)?;
    }
    for path in files.iter().filter(|path| c::is_source(path)) {
        sources.push(Source {
            pin: None,
            path: path.clone(),
            text: repo::read(root, path)?,
        });
    }
    let mut texts = Vec::new();
    for path in files {
        if !UNREAD.iter().any(|unread| path.starts_with(unread))
            && let Some(prose) = Prose::of(&path, || repo::read(root, &path))?
        {
            texts.push(prose);
        }
    }
    let mut report = check(&texts, &sources, &pins);
    report.passed.push(format!(
        "the sources are in {}",
        cache.join("upstreams").display()
    ));
    Ok(report)
}

/// The sources the tables of `doc` pin, each once.
fn pins(doc: &str) -> Result<BTreeSet<Pin>, String> {
    let mut pins = BTreeSet::new();
    for heading in HEADINGS {
        let mut rows = 0_usize;
        let section = doc
            .lines()
            .skip_while(|line| line.trim_end() != heading)
            .skip(1)
            .take_while(|line| !line.starts_with('#'));
        for line in section.filter(|line| line.starts_with('|')) {
            let mut cells = line.trim_matches('|').split('|');
            let (Some(first), Some(second)) = (cells.next(), cells.next()) else {
                continue;
            };
            let repo = prose::backticked(first).find(|t| t.contains('/') && !t.ends_with('/'));
            let commit = prose::backticked(second).find(|t| prose::is_commit(t));
            let (Some(repo), Some(commit)) = (repo, commit) else {
                continue;
            };
            rows = rows.saturating_add(1);
            if !NOT_C.contains(&repo) {
                pins.insert(Pin {
                    repo: repo.to_owned(),
                    commit: commit.to_owned(),
                });
            }
        }
        if rows == 0 {
            return Err(format!("{DOC} pins no source under {heading:?}"));
        }
    }
    Ok(pins)
}

/// The folder of each source under `cache`, fetched when it is not there. Git names a commit by
/// the hash of what it holds, so a source fetched by its commit is the one pinned.
fn fetch<'p>(
    pins: &'p BTreeSet<Pin>,
    cache: &Path,
    exec: &dyn Exec,
) -> Result<Vec<(&'p Pin, PathBuf)>, String> {
    let folders: Vec<(&Pin, PathBuf)> = pins
        .iter()
        .map(|pin| (pin, cache.join(&pin.repo).join(&pin.commit)))
        .collect();
    thread::scope(|scope| {
        let mut running = Vec::new();
        for (pin, folder) in folders.iter().filter(|(_, folder)| !folder.is_dir()) {
            running.push(scope.spawn(move || fetch_one(pin, folder, exec)));
        }
        for thread in running {
            thread
                .join()
                .map_err(|_| "a fetch did not finish".to_owned())??;
        }
        Ok::<(), String>(())
    })?;
    Ok(folders)
}

/// Fetches the source files of `pin` into `folder`, which is there only once they all are.
fn fetch_one(pin: &Pin, folder: &Path, exec: &dyn Exec) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
    let partial = folder.with_extension(format!("partial-{}", std::process::id()));
    fs::create_dir_all(&partial).map_err(failed)?;
    let url = format!("https://github.com/{}", pin.repo);
    let mut sparse = vec!["sparse-checkout", "set", "--no-cone"];
    sparse.extend(PATTERNS);
    let steps: [&[&str]; 5] = [
        &["init", "-q"],
        &["remote", "add", "origin", &url],
        &sparse,
        &[
            "fetch",
            "-q",
            "--depth",
            "1",
            "--filter=blob:none",
            "origin",
            &pin.commit,
        ],
        &[
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "-q",
            "FETCH_HEAD",
        ],
    ];
    for step in steps {
        let mut command = Command::new("git");
        command.arg("-C").arg(&partial).args(step);
        let output = exec
            .output(&mut command)
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "{url} at {}: git {}: {}",
                pin.commit,
                step.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }
    fs::rename(&partial, folder).map_err(failed)
}

/// Reads every source file under `folder`, whose repository's root is `root`.
fn read_folder(
    pin: &Pin,
    root: &Path,
    folder: &Path,
    sources: &mut Vec<Source>,
) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let path = entry.path();
        let kind = entry.file_type().map_err(failed)?;
        if kind.is_dir() {
            if entry.file_name() != ".git" {
                read_folder(pin, root, &path, sources)?;
            }
            continue;
        }
        let name = path
            .strip_prefix(root)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .to_string_lossy()
            .replace('\\', "/");
        if kind.is_file() && c::is_source(&name) {
            sources.push(Source {
                pin: Some(pin.clone()),
                path: name,
                text: String::from_utf8_lossy(&fs::read(&path).map_err(failed)?).into_owned(),
            });
        }
    }
    Ok(())
}

/// The files each word the citations use is in, by their place in the sources.
struct Words<'t> {
    files: HashMap<&'t str, BTreeSet<usize>>,
    /// The starts of names (`` `Mod_Load*` ``) some source has a name for.
    starts: BTreeSet<&'t str>,
}

impl<'t> Words<'t> {
    /// Reads every source for the words of `cited`, on as many threads as the machine has.
    fn read(cited: &[Cited<'t>], sources: &[Source]) -> Self {
        let mut wanted: HashMap<&str, BTreeSet<usize>> = HashMap::new();
        let mut starts: BTreeSet<&str> = BTreeSet::new();
        for cited in cited {
            for word in cited.words() {
                match word.strip_suffix('*') {
                    Some(start) => _ = starts.insert(start),
                    None => _ = wanted.entry(word).or_default(),
                }
            }
        }
        let threads = threads();
        let (wanted_words, wanted_starts) = (&wanted, &starts);
        let mut found = Vec::new();
        thread::scope(|scope| {
            // Each thread takes every so many-th file, so that a large source is shared by all.
            let running: Vec<_> = (0..threads)
                .map(|first| {
                    let share = sources.iter().enumerate().skip(first).step_by(threads);
                    scope.spawn(move || {
                        let mut words: Vec<(&str, usize)> = Vec::new();
                        let mut begun: BTreeSet<&str> = BTreeSet::new();
                        for (at, source) in share {
                            let in_file: HashSet<&str> = c::words(&source.text).collect();
                            for word in in_file {
                                if let Some((word, _)) = wanted_words.get_key_value(word) {
                                    words.push((*word, at));
                                }
                                if source.pin.is_none() {
                                    continue;
                                }
                                begun.extend(
                                    wanted_starts
                                        .iter()
                                        .filter(|start| word.starts_with(**start)),
                                );
                            }
                        }
                        (words, begun)
                    })
                })
                .collect();
            for thread in running {
                found.extend(thread.join());
            }
        });
        let mut starts = BTreeSet::new();
        for (words, begun) in found {
            for (word, at) in words {
                wanted.entry(word).or_default().insert(at);
            }
            starts.extend(begun);
        }
        Self {
            files: wanted,
            starts,
        }
    }

    /// Whether some pinned file has the name, or a name that starts as it does. A name of this
    /// repository's own C is no upstream's.
    fn known(&self, name: &str, sources: &[Source]) -> bool {
        let pinned = |at: &usize| sources.get(*at).is_some_and(|source| source.pin.is_some());
        name.strip_suffix('*').map_or_else(
            || {
                self.files
                    .get(name)
                    .is_some_and(|files| files.iter().any(pinned))
            },
            |start| self.starts.contains(start),
        )
    }

    /// The files that have every one of `words`.
    fn having_all<'w>(&self, words: impl Iterator<Item = &'w str>) -> BTreeSet<usize> {
        let mut all: Option<BTreeSet<usize>> = None;
        for word in words {
            let Some(files) = self.files.get(word) else {
                return BTreeSet::new();
            };
            all = Some(match all {
                Some(all) => all.intersection(files).copied().collect(),
                None => files.clone(),
            });
        }
        all.unwrap_or_default()
    }
}

/// Checks the citations of `texts` against `sources`, those of the sources `pins` names.
fn check(texts: &[Prose], sources: &[Source], pins: &BTreeSet<Pin>) -> Report {
    let mut cited = Vec::new();
    for text in texts {
        text.cited(&mut cited);
    }
    let words = Words::read(&cited, sources);
    let quoted = quoted(&cited, &words, sources);
    let named = by_name(sources);
    let mut report = Report::default();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for cited in &cited {
        let problem = match cited {
            Cited::Ported {
                repo,
                commit,
                path,
                functions,
                ..
            } => ported(repo, commit, path, functions, &named, pins),
            Cited::InFile {
                file, name, asks, ..
            } => in_file(file, name, *asks, &named),
            Cited::Unpaired { .. } => Some("a backtick has no pair".to_owned()),
            Cited::Name { name, .. } => match (ABSENT.contains(name), words.known(name, sources)) {
                (false, false) => Some(format!("`{name}` is in no pinned source")),
                (true, true) => Some(format!("`{name}` is in a source after all")),
                (false, true) | (true, false) => None,
            },
            Cited::Quote { statements, .. } => statements
                .iter()
                .find(|statement| !quoted.contains(*statement))
                .map(|statement| format!("no pinned source has `{}`", statement.trim())),
        };
        let rule = cited.rule();
        match problem {
            Some(problem) => report
                .problems
                .push(format!("{}: {rule}: {problem}", cited.place())),
            None => {
                let count = counts.entry(rule).or_default();
                *count = count.saturating_add(1);
            }
        }
    }
    for (rule, count) in counts {
        report.passed.push(format!(
            "{rule}: {count} citations are in the pinned sources"
        ));
    }
    report
}

/// The statements quoted in `cited` that some source has, comments in the source aside.
fn quoted<'t>(cited: &[Cited<'t>], words: &Words<'t>, sources: &[Source]) -> HashSet<&'t str> {
    let mut statements: BTreeSet<&str> = BTreeSet::new();
    for cited in cited {
        if let Cited::Quote {
            statements: quote, ..
        } = cited
        {
            statements.extend(quote);
        }
    }
    let mut wanted: BTreeMap<usize, Vec<(&str, String)>> = BTreeMap::new();
    for statement in statements {
        for at in words.having_all(c::words(statement)) {
            wanted
                .entry(at)
                .or_default()
                .push((statement, c::squeeze(statement)));
        }
    }
    let threads = threads();
    let found = RwLock::new(HashSet::new());
    thread::scope(|scope| {
        for first in 0..threads {
            let share = wanted.iter().skip(first).step_by(threads);
            let found = &found;
            scope.spawn(move || {
                for (at, statements) in share {
                    let known = found.read().unwrap_or_else(PoisonError::into_inner).clone();
                    let left: Vec<_> = statements
                        .iter()
                        .filter(|(statement, _)| !known.contains(statement))
                        .collect();
                    if left.is_empty() {
                        continue;
                    }
                    let text = sources.get(*at).map_or("", |source| &source.text);
                    let texts = [c::squeeze(text), c::squeeze(&c::without_comments(text))];
                    let here = left
                        .iter()
                        .filter(|(_, squeezed)| texts.iter().any(|text| text.contains(squeezed)))
                        .map(|(statement, _)| *statement);
                    found
                        .write()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend(here);
                }
            });
        }
    });
    found.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// The sources by the last part of their paths.
type ByName<'s> = HashMap<&'s str, Vec<&'s Source>>;

fn by_name(sources: &[Source]) -> ByName<'_> {
    let mut named = ByName::new();
    for source in sources {
        named
            .entry(file_name(&source.path))
            .or_default()
            .push(source);
    }
    named
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// How many threads read the sources: as many as the machine runs at once.
fn threads() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// What is wrong with a `Ported from` line, if anything (C1).
fn ported(
    repo: &str,
    commit: &str,
    path: &str,
    functions: &[&str],
    named: &ByName<'_>,
    pins: &BTreeSet<Pin>,
) -> Option<String> {
    if NOT_C.contains(&repo) {
        return None;
    }
    if !pins
        .iter()
        .any(|pin| pin.repo == repo && pin.commit == commit)
    {
        return Some(format!("{DOC} does not pin {repo} at {commit}"));
    }
    let file = named
        .get(file_name(path))
        .into_iter()
        .flatten()
        .find(|source| {
            source.path == path
                && source
                    .pin
                    .as_ref()
                    .is_some_and(|pin| pin.repo == repo && pin.commit == commit)
        });
    let Some(file) = file else {
        return Some(format!("{repo} has no {path}"));
    };
    let missing: Vec<&str> = functions
        .iter()
        .copied()
        .filter(|name| !c::defines(&file.path, &file.text, name))
        .collect();
    (!missing.is_empty()).then(|| format!("{path} does not define {}", missing.join(", ")))
}

/// What is wrong with the name `name` cited after the file `file`, if anything (C2).
fn in_file(file: &str, name: &str, asks: Asks, named: &ByName<'_>) -> Option<String> {
    let mut files = named
        .get(file_name(file))
        .into_iter()
        .flatten()
        .filter(|source| source.is(file))
        .peekable();
    if files.peek().is_none() {
        // A document may name a file of QuakeC of its own making, or of a mod's.
        let quakec = file.ends_with(".qc") || file.ends_with(".inc");
        return (!quakec && !file.eq_ignore_ascii_case("makefile"))
            .then(|| format!("no pinned source has a file `{file}`"));
    }
    let start = name.strip_suffix('*');
    files
        .all(|source| {
            !start.map_or_else(
                || match asks {
                    Asks::Definition => c::defines(&source.path, &source.text, name),
                    Asks::Mention => c::words(&source.text).any(|word| word == name),
                },
                |start| c::words(&source.text).any(|word| word.starts_with(start)),
            )
        })
        .then(|| match asks {
            Asks::Definition => format!("`{file}` does not define `{name}`"),
            Asks::Mention => format!("`{file}` has no `{name}`"),
        })
}
