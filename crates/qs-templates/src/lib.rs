// SPDX-License-Identifier: GPL-3.0-or-later

//! New-project templates (P4-17, QA-12, LIC-5): a starter mod that builds and plays at once,
//! made from id's own QuakeC, fetched under its GPLv2 terms rather than shipped.
//!
//! - [`Template::Id1`]: id's QuakeC 1.01, `qcc/v101qc` of `id-Software/Quake-Tools` at
//!   `c0d1b91c74eb654365ac7755bc837e497caaca73`, in the vanilla dialect for the original game.
//! - [`Template::Rerelease`]: the rerelease's base-campaign QuakeC, `quakec` of
//!   `id-Software/quake-rerelease-qc` at `634eefab09a77eb7b5f5ca7078ba3d8784a91142`, in the
//!   FTEQCC dialect for the rerelease.
//! - [`Template::Hipnotic`], [`Template::Rogue`], [`Template::Mg1`], [`Template::Mg3`] and
//!   [`Template::Ctf`]: the QuakeC of the rerelease's add-ons, `quakec_hipnotic`,
//!   `quakec_rogue`, `quakec_mg1`, `quakec_mg3` and `quakec_ctf` of the same repository and
//!   commit, each a mod built on that add-on: its `quakec.toml` names the add-on's directory
//!   as its `base` (PRJ-2.13), so it is played over the add-on's maps, models and sounds.
//!
//! Each file is fetched by that commit ([`GitHub`]) or read from a local copy ([`Folder`]) and
//! checked against its SHA-256 before it is written. The project then gets what makes it ours
//! to build and test:
//!
//! - `quakec.toml` with the template's dialect and target, and its base when it has one;
//! - `.gitignore` excluding `build/`, where the build output and the run roots go (ADR-0008);
//! - `COPYING`, the GPLv2 text both upstreams carry, and `NOTICE.md`, saying where the code
//!   came from, under what terms, and what was added;
//! - a sample test: `tests.qc`, added to `progs.src`, with a `test_` function, and
//!   `tests/start.scenario`, which `project.test` runs (P4-26, `docs/spec/qc-tests.md`).

mod files;

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use qs_commands::{Command, Outcome, RegisterError, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// The id of the command that makes a new project from a template.
pub const NEW_PROJECT: &str = "project.new";

/// The GPLv2 text both upstreams carry (`qcc/COPYING`, `COPYING.txt`), the same bytes.
const COPYING: &str = include_str!("COPYING-GPL-2.0.txt");

/// The sample unit test, added to `progs.src` (QCT-1.1, QCT-2.2).
const TESTS_QC: &str = "// SPDX-License-Identifier: GPL-3.0-or-later\n\
// A sample unit test (docs/spec/qc-tests.md): a function named test_ that takes no\n\
// parameters passes when it returns and fails when it calls error. `quakec-ide test` and\n\
// the IDE's project.test run it.\n\
\n\
void() test_anglemod_wraps =\n\
{\n\
\tif (anglemod (370) != 10)\n\
\t\terror (\"anglemod (370) is not 10\");\n\
\tif (anglemod (-90) != 270)\n\
\t\terror (\"anglemod (-90) is not 270\");\n\
};\n";

/// The sample unit test of a starter whose code has no `anglemod`, Capture the Flag's: the
/// engine's own `rint`, which every starter declares.
const TESTS_QC_RINT: &str = "// SPDX-License-Identifier: GPL-3.0-or-later\n\
// A sample unit test (docs/spec/qc-tests.md): a function named test_ that takes no\n\
// parameters passes when it returns and fails when it calls error. `quakec-ide test` and\n\
// the IDE's project.test run it.\n\
\n\
void() test_rint_rounds =\n\
{\n\
\tif (rint (1.6) != 2)\n\
\t\terror (\"rint (1.6) is not 2\");\n\
\tif (rint (-1.6) != -2)\n\
\t\terror (\"rint (-1.6) is not -2\");\n\
};\n";

/// FTEQCC's pragma that collects every prototype in a first pass (FTE-1.2, FTEF-12.18), and
/// the line of a `progs.src` it goes before.
const AUTOPROTO: &[u8] = b"#pragma autoproto\n\n";
/// The line that starts the list of a `progs.src` of the form the preprocessor reads.
const INCLUDE_LIST: &[u8] = b"#includelist";

/// The sample scenario test (QCT-3, SCN-1): the player enters the start map with full health.
const START_SCENARIO: &str = "# A sample scenario test (docs/spec/scenario.md), played on the \
game's start map\n\
# when a game is found.\n\
map start\n\
frames 4\n\
expect field player classname == \"player\"\n\
expect field player health == 100\n";

/// The project file's keys for the files a mod ships beside its programs, as comments: the
/// mod's name in the engines' Mods menu (PRJ-2.15) and its actions in their key setup menu
/// (PRJ-2.16), written to `descript.ion` and `bindlist.lst` once uncommented (MODF-3.4).
const MOD_FILES_EXAMPLE: &str = "\n\
# The mod's name in the engines' Mods menu, written to build/<mod>/descript.ion:\n\
# title = \"My Mod\"   (in [project] above)\n\
#\n\
# One of the mod's actions in the engines' key setup menu, written to\n\
# build/<mod>/bindlist.lst; an impulse (1 to 255) or a console command:\n\
# [[action]]\n\
# label = \"Grappling hook\"\n\
# impulse = 22\n";

/// The sample scenario test of a mod built on an add-on (QCT-3, SCN-1): the player enters the
/// add-on's start map alive, at whatever health the add-on starts it with.
const ADD_ON_START_SCENARIO: &str = "# A sample scenario test (docs/spec/scenario.md), played \
on the start map of the\n\
# add-on this mod is built on (quakec.toml, base) when a game with it is found.\n\
map start\n\
frames 4\n\
expect field player classname == \"player\"\n\
expect field player health > 0\n";

/// A starter project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Template {
    /// id's QuakeC 1.01, for the original game.
    Id1,
    /// The rerelease's QuakeC, for Quake's 2021 rerelease.
    Rerelease,
    /// The rerelease's QuakeC of Scourge of Armagon, a mod built on `hipnotic`.
    Hipnotic,
    /// The rerelease's QuakeC of Dissolution of Eternity, a mod built on `rogue`.
    Rogue,
    /// The rerelease's QuakeC of Dimension of the Machine, a mod built on `mg1`.
    Mg1,
    /// The rerelease's QuakeC of Dawn of the Machine, a mod built on `mg3`.
    Mg3,
    /// The rerelease's QuakeC of Capture the Flag, a mod built on `ctf`.
    Ctf,
    /// An empty QuakeWorld project: `quakec.toml` naming the game and a `progs.src` that
    /// writes `qwprogs.dat`, with no code of anyone's (PRJ-2.24).
    QuakeWorld,
    /// An empty Hexen II project: `quakec.toml` naming the game and a `progs.src` that writes
    /// `progs.dat`, with no code of anyone's (PRJ-2.24).
    Hexen2,
}

/// The repository of the rerelease's QuakeC.
const RERELEASE_REPOSITORY: &str = "id-Software/quake-rerelease-qc";
/// The commit of it every rerelease template is fetched at.
const RERELEASE_COMMIT: &str = "634eefab09a77eb7b5f5ca7078ba3d8784a91142";

/// Whether a starter's code is compiled with prototypes collected first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ForwardReferences {
    /// Every name is declared before it is used.
    None,
    /// Names are used before they are declared: `#pragma autoproto` (FTE-1.2).
    Autoprototyped,
}

/// Where a template's files come from.
#[derive(Clone, Copy, Debug)]
pub struct Upstream {
    /// The GitHub repository, `owner/name`.
    pub repository: &'static str,
    /// The commit.
    pub commit: &'static str,
    /// The directory of the QuakeC in it.
    pub directory: &'static str,
}

impl Template {
    /// Every template.
    pub const ALL: [Self; 9] = [
        Self::Id1,
        Self::Rerelease,
        Self::Hipnotic,
        Self::Rogue,
        Self::Mg1,
        Self::Mg3,
        Self::Ctf,
        Self::QuakeWorld,
        Self::Hexen2,
    ];

    /// Where its files come from; none for an empty project.
    #[must_use]
    pub const fn upstream(self) -> Option<Upstream> {
        match self {
            Self::Id1 => Some(Upstream {
                repository: "id-Software/Quake-Tools",
                commit: "c0d1b91c74eb654365ac7755bc837e497caaca73",
                directory: "qcc/v101qc",
            }),
            Self::Rerelease => Some(Self::rerelease_directory("quakec")),
            Self::Hipnotic => Some(Self::rerelease_directory("quakec_hipnotic")),
            Self::Rogue => Some(Self::rerelease_directory("quakec_rogue")),
            Self::Mg1 => Some(Self::rerelease_directory("quakec_mg1")),
            Self::Mg3 => Some(Self::rerelease_directory("quakec_mg3")),
            Self::Ctf => Some(Self::rerelease_directory("quakec_ctf")),
            Self::QuakeWorld | Self::Hexen2 => None,
        }
    }

    /// The game its `quakec.toml` names (PRJ-2.24).
    #[must_use]
    pub const fn game(self) -> &'static str {
        match self {
            Self::Id1
            | Self::Rerelease
            | Self::Hipnotic
            | Self::Rogue
            | Self::Mg1
            | Self::Mg3
            | Self::Ctf => "quake",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// `directory` of the rerelease's QuakeC at its pinned commit.
    const fn rerelease_directory(directory: &'static str) -> Upstream {
        Upstream {
            repository: RERELEASE_REPOSITORY,
            commit: RERELEASE_COMMIT,
            directory,
        }
    }

    /// The add-on of the game its mod is built on, the `base` of its `quakec.toml`
    /// (PRJ-2.13): the add-on's directory in the rerelease's install; none for the two
    /// built on the game alone.
    #[must_use]
    pub const fn base(self) -> Option<&'static str> {
        match self {
            Self::Id1 | Self::Rerelease | Self::QuakeWorld | Self::Hexen2 => None,
            Self::Hipnotic => Some("hipnotic"),
            Self::Rogue => Some("rogue"),
            Self::Mg1 => Some("mg1"),
            Self::Mg3 => Some("mg3"),
            Self::Ctf => Some("ctf"),
        }
    }

    /// Its files below [`Upstream::directory`], with their SHA-256.
    #[must_use]
    pub const fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Id1 => files::ID1,
            Self::Rerelease => files::RERELEASE,
            Self::Hipnotic => files::HIPNOTIC,
            Self::Rogue => files::ROGUE,
            Self::Mg1 => files::MG1,
            Self::Mg3 => files::MG3,
            Self::Ctf => files::CTF,
            Self::QuakeWorld | Self::Hexen2 => &[],
        }
    }

    /// The `quakec.toml` lines it begins with after its name: its base, dialect and target
    /// when it has them, and its game (PRJ-2.24).
    fn project_lines(self) -> String {
        let base = self
            .base()
            .map_or_else(String::new, |base| format!("base = \"{base}\"\n"));
        let dialect_and_target = match self {
            Self::Id1 => "dialect = \"vanilla\"\ntarget = \"quake\"\n",
            Self::Rerelease | Self::Hipnotic | Self::Rogue | Self::Mg1 | Self::Mg3 | Self::Ctf => {
                "dialect = \"fteqcc\"\ntarget = \"rerelease\"\n"
            }
            Self::QuakeWorld => "",
            // H2-1.1: Hexen II's engine loads a program built in its own format, whose header
            // carries Hexen II's CRC (FTE-24.6), as FTEQCC's `-Thexen2` writes it.
            Self::Hexen2 => "dialect = \"fteqcc\"\n",
        };
        format!("{base}{dialect_and_target}game = \"{}\"\n", self.game())
    }

    /// The `quakec.toml` lines of its module after its source: Hexen II's format for the empty
    /// Hexen II project (FTE-24.4), nothing for the others.
    const fn module_lines(self) -> &'static str {
        match self {
            Self::Hexen2 => "options = [\"-Thexen2\"]\n",
            Self::Id1
            | Self::Rerelease
            | Self::Hipnotic
            | Self::Rogue
            | Self::Mg1
            | Self::Mg3
            | Self::Ctf
            | Self::QuakeWorld => "",
        }
    }

    /// The sample tests, `tests.qc` and `tests/start.scenario`: `anglemod`, which every
    /// starter's `ai.qc` has but Capture the Flag, which has no monsters, `rint` there; and full
    /// health on the game's own start map, alive on an add-on's, which starts the player as it
    /// likes. None for an empty project, which has no code to test.
    const fn sample_tests(self) -> Option<(&'static str, &'static str)> {
        let scenario = match self.base() {
            None => START_SCENARIO,
            Some(_) => ADD_ON_START_SCENARIO,
        };
        match self {
            Self::Id1 | Self::Rerelease | Self::Hipnotic | Self::Rogue | Self::Mg1 | Self::Mg3 => {
                Some((TESTS_QC, scenario))
            }
            Self::Ctf => Some((TESTS_QC_RINT, scenario)),
            Self::QuakeWorld | Self::Hexen2 => None,
        }
    }

    /// Whether the code names functions and constants before it declares them, so that FTEQCC
    /// compiles it only with `-Fautoproto` (FTE-1.2): Dawn of the Machine's does.
    const fn forward_references(self) -> ForwardReferences {
        match self {
            Self::Id1
            | Self::Rerelease
            | Self::Hipnotic
            | Self::Rogue
            | Self::Mg1
            | Self::Ctf
            | Self::QuakeWorld
            | Self::Hexen2 => ForwardReferences::None,
            Self::Mg3 => ForwardReferences::Autoprototyped,
        }
    }

    /// `progs.src` with what a project needs in place of the upstream's compiler options: for
    /// code with forward references, `#pragma autoproto` before its list, since a project has
    /// no command line to give `-Fautoproto` on.
    fn with_pragmas(self, progs_src: &[u8]) -> Vec<u8> {
        let list = progs_src
            .windows(INCLUDE_LIST.len())
            .position(|window| window == INCLUDE_LIST);
        match (self.forward_references(), list) {
            (ForwardReferences::Autoprototyped, Some(at)) => {
                let (before, rest) = progs_src.split_at(at);
                [before, AUTOPROTO, rest].concat()
            }
            (ForwardReferences::Autoprototyped, None) => [AUTOPROTO, progs_src].concat(),
            (ForwardReferences::None, _) => progs_src.to_vec(),
        }
    }

    /// What the notice calls the code.
    const fn title(self) -> &'static str {
        match self {
            Self::Id1 => "id Software's QuakeC 1.01",
            Self::Rerelease => "id Software's QuakeC for the Quake rerelease (base campaign)",
            Self::Hipnotic => "id Software's QuakeC for the Quake rerelease (Scourge of Armagon)",
            Self::Rogue => "id Software's QuakeC for the Quake rerelease (Dissolution of Eternity)",
            Self::Mg1 => "id Software's QuakeC for the Quake rerelease (Dimension of the Machine)",
            Self::Mg3 => "id Software's QuakeC for the Quake rerelease (Dawn of the Machine)",
            Self::Ctf => "id Software's QuakeC for the Quake rerelease (Capture the Flag)",
            Self::QuakeWorld => "an empty QuakeWorld project",
            Self::Hexen2 => "an empty Hexen II project",
        }
    }

    /// Makes a project of this template in `dir`, which must be new or empty, with files from
    /// `fetch`.
    ///
    /// # Errors
    ///
    /// [`TemplateError`] when the directory is not empty or cannot name a mod, a file cannot be
    /// fetched or is not the pinned one, or a file cannot be written.
    pub fn create(self, dir: &Path, fetch: &dyn Fetch) -> Result<Created, TemplateError> {
        self.make(self.files(), dir, fetch)
    }

    /// [`Template::create`] with the files of `table` in place of the template's own.
    fn make(
        self,
        table: &[(&str, &str)],
        dir: &Path,
        fetch: &dyn Fetch,
    ) -> Result<Created, TemplateError> {
        let name = dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty() && !name.contains([':', '\\', '/']))
            // PRJ-2.13: the directory names the mod, which is not the add-on it is built on.
            .filter(|name| {
                !self
                    .base()
                    .is_some_and(|base| name.eq_ignore_ascii_case(base))
            })
            .ok_or_else(|| TemplateError::BadName(dir.to_path_buf()))?
            .to_owned();
        if dir.exists() {
            let mut entries = std::fs::read_dir(dir)
                .map_err(|error| TemplateError::Write(dir.to_path_buf(), error))?;
            if entries.next().is_some() {
                return Err(TemplateError::NotEmpty(dir.to_path_buf()));
            }
        }
        // Everything is fetched and checked before anything is written.
        let mut fetched = Vec::new();
        for (path, sha256) in table {
            let bytes = fetch.get(self, path).map_err(TemplateError::Fetch)?;
            let found = hex(&Sha256::digest(&bytes));
            if found != *sha256 {
                return Err(TemplateError::Checksum {
                    path: (*path).to_owned(),
                    found,
                });
            }
            fetched.push(((*path).to_owned(), bytes));
        }
        let mut files = Vec::new();
        for (path, mut bytes) in fetched {
            if path == "progs.src" {
                bytes = self.with_pragmas(&bytes);
                if self.sample_tests().is_some() {
                    bytes = with_tests(&bytes);
                }
            }
            write(dir, &path, &bytes, &mut files)?;
        }
        if let Some(output) = self.empty_output() {
            write(
                dir,
                "progs.src",
                format!("{output}\n").as_bytes(),
                &mut files,
            )?;
        }
        let toml = format!(
            "[project]\nname = \"{name}\"\n{lines}\n\
             [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n{module}{MOD_FILES_EXAMPLE}",
            lines = self.project_lines(),
            module = self.module_lines()
        );
        write(dir, "quakec.toml", toml.as_bytes(), &mut files)?;
        write(
            dir,
            ".gitignore",
            b"# The build output and the run roots (ADR-0008).\nbuild/\n",
            &mut files,
        )?;
        if let Some((tests_qc, scenario)) = self.sample_tests() {
            write(dir, "tests.qc", tests_qc.as_bytes(), &mut files)?;
            write(dir, "tests/start.scenario", scenario.as_bytes(), &mut files)?;
        }
        if let Some(notice) = self.notice() {
            write(dir, "COPYING", COPYING.as_bytes(), &mut files)?;
            write(dir, "NOTICE.md", notice.as_bytes(), &mut files)?;
        }
        Ok(Created {
            path: dir.to_path_buf(),
            name,
            files,
        })
    }

    /// An empty project's `progs.src`'s one line, the program it writes: the file its game's
    /// server loads first (QW-1.1, H2-1); none for a starter, whose upstream has its own.
    const fn empty_output(self) -> Option<&'static str> {
        match self {
            Self::QuakeWorld => Some("qwprogs.dat"),
            Self::Hexen2 => Some("progs.dat"),
            Self::Id1
            | Self::Rerelease
            | Self::Hipnotic
            | Self::Rogue
            | Self::Mg1
            | Self::Mg3
            | Self::Ctf => None,
        }
    }

    /// The notice: where the code came from, its terms, and what the template added; none for
    /// an empty project, which holds no one else's code.
    fn notice(self) -> Option<String> {
        let upstream = self.upstream()?;
        Some(format!(
            "# Notice\n\n\
             This mod starts from {title}, copyright (C) 1996-1997 Id Software, Inc., from\n\
             `{directory}` of https://github.com/{repository} at commit `{commit}`.\n\n\
             id Software released that code under the GNU General Public License version 2, whose\n\
             text is in `COPYING`; each file's header grants version 2 or any later version. This\n\
             mod is distributed under the same terms.\n\n\
             QuakeC Studio added `quakec.toml`, `.gitignore`, `tests.qc` (listed last in\n\
             `progs.src`) and `tests/start.scenario`, and this notice.{pragma}\n",
            pragma = match self.forward_references() {
                ForwardReferences::None => "",
                ForwardReferences::Autoprototyped =>
                    " It also added `#pragma\nautoproto` to `progs.src`, in place of the \
                     `-Fautoproto` option the code is compiled with.",
            },
            title = self.title(),
            directory = upstream.directory,
            repository = upstream.repository,
            commit = upstream.commit,
        ))
    }
}

/// Reads one file of a template's upstream directory.
pub trait Fetch: Send + Sync {
    /// The bytes of `path`, below the upstream directory of `template`.
    ///
    /// # Errors
    ///
    /// [`FetchError`] when the file could not be read.
    fn get(&self, template: Template, path: &str) -> Result<Vec<u8>, FetchError>;
}

/// Why a template's file could not be fetched.
#[derive(Debug)]
pub enum FetchError {
    /// The request for the file's address failed, or its answer could not be read.
    Request {
        /// The address.
        url: String,
        /// Why.
        error: ureq::Error,
    },
    /// No local copy of the template's code was given.
    NoCopy(Template),
    /// A file of the local copy could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Request { url, error } => write!(f, "{url}: {error}"),
            Self::NoCopy(template) => {
                write!(f, "no local copy of the {template:?} QuakeC was given")
            }
            Self::Read { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for FetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Request { error, .. } => Some(error),
            Self::Read { error, .. } => Some(error),
            Self::NoCopy(_) => None,
        }
    }
}

/// The files at their pinned commits on GitHub, over HTTPS.
pub struct GitHub {
    agent: ureq::Agent,
}

impl GitHub {
    /// A client whose requests may take a minute.
    #[must_use]
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_mins(1)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for GitHub {
    fn default() -> Self {
        Self::new()
    }
}

impl Fetch for GitHub {
    fn get(&self, template: Template, path: &str) -> Result<Vec<u8>, FetchError> {
        let upstream = template.upstream().ok_or(FetchError::NoCopy(template))?;
        let url = format!(
            "https://raw.githubusercontent.com/{}/{}/{}/{path}",
            upstream.repository, upstream.commit, upstream.directory
        );
        let mut response = self
            .agent
            .get(&url)
            .call()
            .map_err(|error| FetchError::Request {
                url: url.clone(),
                error,
            })?;
        response
            .body_mut()
            .read_to_vec()
            .map_err(|error| FetchError::Request { url, error })
    }
}

/// A local copy of each upstream directory, as `cargo xtask corpus fetch` writes it: the
/// template's files under the folder given for it.
pub struct Folder {
    copies: Vec<(Template, PathBuf)>,
}

impl Folder {
    /// The copies of id1's and the rerelease's base-campaign QuakeC, where there are any.
    #[must_use]
    pub fn new(id1: Option<PathBuf>, rerelease: Option<PathBuf>) -> Self {
        let id1 = id1.map(|folder| (Template::Id1, folder));
        let rerelease = rerelease.map(|folder| (Template::Rerelease, folder));
        Self {
            copies: id1.into_iter().chain(rerelease).collect(),
        }
    }

    /// The copy of one template's upstream directory at `folder`, and of no other.
    #[must_use]
    pub fn of(template: Template, folder: PathBuf) -> Self {
        Self {
            copies: vec![(template, folder)],
        }
    }
}

impl Fetch for Folder {
    fn get(&self, template: Template, path: &str) -> Result<Vec<u8>, FetchError> {
        let (_, folder) = self
            .copies
            .iter()
            .find(|(copied, _)| *copied == template)
            .ok_or(FetchError::NoCopy(template))?;
        let path = folder.join(path);
        std::fs::read(&path).map_err(|error| FetchError::Read { path, error })
    }
}

/// Why a project was not made.
#[derive(Debug)]
pub enum TemplateError {
    /// The directory exists and is not empty.
    NotEmpty(PathBuf),
    /// The directory's name cannot be a mod name (PRJ-2.3), or is the name of the add-on the
    /// starter is built on, which a mod's name may not be (PRJ-2.13).
    BadName(PathBuf),
    /// A file could not be fetched.
    Fetch(FetchError),
    /// A fetched file is not the one pinned.
    Checksum {
        /// The file.
        path: String,
        /// Its SHA-256, as fetched.
        found: String,
    },
    /// A file could not be written.
    Write(PathBuf, std::io::Error),
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotEmpty(dir) => write!(f, "{} is not empty", dir.display()),
            Self::BadName(dir) => write!(
                f,
                "{} cannot name a mod: it must be a single folder name, and not that of the \
                 add-on the starter is built on",
                dir.display()
            ),
            Self::Fetch(why) => write!(f, "a template file could not be fetched: {why}"),
            Self::Checksum { path, found } => {
                write!(f, "{path} is not the pinned file: its SHA-256 is {found}")
            }
            Self::Write(path, error) => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for TemplateError {}

/// What `create` made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Created {
    /// The project's directory.
    pub path: PathBuf,
    /// The mod name, its directory's name.
    pub name: String,
    /// The files written, relative to the directory.
    pub files: Vec<String>,
}

/// The list that ends a `progs.src` of the form the preprocessor reads (PRJ-4): the files
/// between `#includelist` and it are the program's.
const END_LIST: &[u8] = b"#endlist";

/// `progs.src` with `tests.qc` listed last: before the `#endlist` that ends its list when it
/// has one, else as a line of its own after the others.
fn with_tests(progs_src: &[u8]) -> Vec<u8> {
    let ends = progs_src
        .windows(END_LIST.len())
        .rposition(|window| window == END_LIST);
    let (listed, rest) = ends.map_or((progs_src, &[][..]), |at| progs_src.split_at(at));
    let mut out = listed.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    if rest.is_empty() {
        out.extend_from_slice(b"\ntests.qc\n");
    } else {
        out.extend_from_slice(b"tests.qc\n\n");
        out.extend_from_slice(rest);
    }
    out
}

/// Writes `bytes` to `path` below `dir`, making its folders, and records it.
fn write(
    dir: &Path,
    path: &str,
    bytes: &[u8],
    files: &mut Vec<String>,
) -> Result<(), TemplateError> {
    let file = dir.join(path);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| TemplateError::Write(folder.to_path_buf(), error))?;
    }
    std::fs::write(&file, bytes).map_err(|error| TemplateError::Write(file.clone(), error))?;
    files.push(path.to_owned());
    Ok(())
}

/// `bytes` as lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut joined, byte| {
        _ = write!(joined, "{byte:02x}");
        joined
    })
}

/// The parameters of `project.new`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewProjectParams {
    /// The starter: `id1` for the original game, `rerelease` for the 2021 rerelease, or one
    /// of the rerelease's add-ons to build on, `hipnotic`, `rogue`, `mg1`, `mg3` or `ctf`.
    pub template: Template,
    /// The new project's directory, which must be new or empty; its name is the mod's.
    pub path: PathBuf,
}

/// `project.new`: makes a project from a template.
struct NewProject {
    fetch: Arc<dyn Fetch>,
}

impl<C: 'static> Command<C> for NewProject {
    const ID: &'static str = NEW_PROJECT;
    const SUMMARY: &'static str = "Makes a new project from a starter template, or an empty \
        QuakeWorld or Hexen II project. The templates are id's QuakeC 1.01, the rerelease's and \
        those of the rerelease's add-ons. One has quakec.toml, a sample test and the GPLv2 \
        notices, and builds and plays at once. An empty project plays once its progs.src lists the \
        game's system definitions first: QuakeWorld's defs.qc, Hexen II's global.hc and entity.hc.";
    type Params = NewProjectParams;
    type Output = Created;
    type Error = TemplateError;

    fn run(
        &self,
        _context: &mut C,
        params: NewProjectParams,
    ) -> Result<Outcome<Created, C>, TemplateError> {
        let created = params.template.create(&params.path, self.fetch.as_ref())?;
        Ok(Outcome::outside_history(created))
    }
}

/// Registers `project.new`, its files read through `fetch`.
///
/// # Errors
///
/// [`RegisterError`] when the id is taken.
pub fn register<C: 'static>(
    registry: &mut Registry<C>,
    fetch: Arc<dyn Fetch>,
) -> Result<(), RegisterError> {
    registry.register(NewProject { fetch })
}
