// SPDX-License-Identifier: GPL-3.0-or-later

//! The semantic tools the agent and MCP call as commands (P4-03): `project.symbols`, every
//! global definition of the open project, `engine.builtins`, an engine's builtin table, and
//! `project.compile`, the project built with a verdict and counts the agent can act on.

use qs_commands::params::ValueSource;
use std::path::PathBuf;

use qc_engines::{BuiltinKey, Engine};
use qc_project::ModuleKind;
use qs_commands::{Command, Outcome, Precondition, RegisterError, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::games::{GameName, GameSource};
use crate::search::{Query, SearchOptions};
use crate::{Gravity, HasWorkbench, Location, ModuleBuilt, WorkbenchError};

/// The id of the command that lists the open project's symbols.
pub const PROJECT_SYMBOLS: &str = "project.symbols";
/// The id of the command that lists an engine's builtins.
pub(crate) const ENGINE_BUILTINS: &str = "engine.builtins";
/// The id of the command that compiles the open project and says whether it is clean.
pub const COMPILE: &str = "project.compile";
/// The id of the command that chooses the module Play builds and runs.
pub const CHOOSE_MODULE: &str = "project.choose_module";
/// The id of the command that lists the open project's source files.
pub const PROJECT_FILES: &str = "project.files";
/// The id of the command that searches the open project's text.
pub const PROJECT_SEARCH: &str = "project.search";
/// The id of the command that describes the open project's modules.
pub const PROJECT_INFO: &str = "project.info";
/// The id of the command that lists the functions the project's server QuakeC defines.
pub const PROJECT_FUNCTIONS: &str = "project.functions";

/// The most matches `project.search` answers.
pub(crate) const SEARCH_LIMIT: usize = 200;

/// The parameters of `project.search`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSearchParams {
    /// The text to find.
    pub text: String,
    /// Whether case matters; it does not by default.
    #[serde(default)]
    pub case_sensitive: bool,
    /// Whether only whole words are found (P4-33).
    #[serde(default)]
    pub whole_word: bool,
    /// Whether the text is a regular expression (P4-33).
    #[serde(default)]
    pub regex: bool,
}

/// One match of the text searched for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchMatch {
    /// The file.
    pub path: PathBuf,
    /// The line, from 1.
    pub line: usize,
    /// The match's first byte in the file.
    pub start: usize,
    /// The byte after its last.
    pub end: usize,
    /// The line's text, without its line ending.
    pub text: String,
}

/// What `project.search` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchFound {
    /// The lines found, by file and line, at most `SEARCH_LIMIT`.
    pub matches: Vec<SearchMatch>,
    /// Whether there were more than these.
    pub truncated: bool,
}

/// A module's kind, as `project.info` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KindName {
    /// Server QuakeC, `progs.dat`.
    Ssqc,
    /// Client QuakeC, `csprogs.dat`.
    Csqc,
    /// Menu QuakeC, `menu.dat`.
    Menuqc,
}

impl From<ModuleKind> for KindName {
    fn from(kind: ModuleKind) -> Self {
        match kind {
            ModuleKind::Ssqc => Self::Ssqc,
            ModuleKind::Csqc => Self::Csqc,
            ModuleKind::Menuqc => Self::Menuqc,
        }
    }
}

/// A module's dialect, as `project.info` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DialectName {
    /// id's QuakeC, as id's `qcc` accepts it.
    Vanilla,
    /// FTEQCC's QuakeC.
    Fteqcc,
    /// GMQCC's QuakeC.
    Gmqcc,
    /// PreQCC's QuakeC, which Team Fortress 2.5 and 2.82 are built with.
    Preqcc,
}

impl DialectName {
    /// Every dialect, in the order the editor offers them.
    pub const ALL: [Self; 4] = [Self::Vanilla, Self::Fteqcc, Self::Gmqcc, Self::Preqcc];

    /// What the editor calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "id's QuakeC",
            Self::Fteqcc => "FTEQCC",
            Self::Gmqcc => "GMQCC",
            Self::Preqcc => "PreQCC",
        }
    }

    /// The project dialect it names.
    #[must_use]
    pub const fn dialect(self) -> qc_project::Dialect {
        match self {
            Self::Vanilla => qc_project::Dialect::Vanilla,
            Self::Fteqcc => qc_project::Dialect::Fteqcc,
            Self::Gmqcc => qc_project::Dialect::Gmqcc,
            Self::Preqcc => qc_project::Dialect::Preqcc,
        }
    }
}

impl From<qc_project::Dialect> for DialectName {
    fn from(dialect: qc_project::Dialect) -> Self {
        match dialect {
            qc_project::Dialect::Vanilla => Self::Vanilla,
            qc_project::Dialect::Fteqcc => Self::Fteqcc,
            qc_project::Dialect::Gmqcc => Self::Gmqcc,
            qc_project::Dialect::Preqcc => Self::Preqcc,
        }
    }
}

impl From<qc_syntax::Dialect> for DialectName {
    fn from(dialect: qc_syntax::Dialect) -> Self {
        match dialect {
            qc_syntax::Dialect::Vanilla => Self::Vanilla,
            qc_syntax::Dialect::Fteqcc => Self::Fteqcc,
            qc_syntax::Dialect::Gmqcc => Self::Gmqcc,
        }
    }
}

/// One module of the open project, as `project.info` describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct ModuleInfo {
    /// Its name (PRJ-2.4).
    pub name: String,
    /// What it is.
    pub kind: KindName,
    /// The dialect its project file names.
    pub dialect: DialectName,
    /// The dialect it is read in, when not that one: PreQCC's QuakeC is read as FTEQCC's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_as: Option<DialectName>,
    /// The id of the engine it targets (ENGT-3.5), which `engine.builtins` takes.
    pub engine: String,
    /// That engine's name.
    pub engine_name: String,
    /// Where its program is written.
    pub output: PathBuf,
    /// The game it plays (L-182).
    pub game: GameName,
    /// Where that game comes from: written in `quakec.toml`, or guessed (PRJ-3.15).
    pub game_from: GameSource,
}

/// What `project.info` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct ProjectInfo {
    /// The project's directory.
    pub root: PathBuf,
    /// Its modules, in the project file's order.
    pub modules: Vec<ModuleInfo>,
    /// The dialect it is read in when that is guessed, as for a project with no quakec.toml
    /// and no dialect given (PRJ-1.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guessed_dialect: Option<DialectName>,
}

impl<L: qc_project::Loader> crate::Workbench<L> {
    /// The open project's directory and modules, `None` with no project.
    pub(crate) fn project_info(&mut self) -> Option<ProjectInfo> {
        let root = self.root()?.to_path_buf();
        let modules = self
            .host
            .project_modules()
            .into_iter()
            .map(|module| ModuleInfo {
                name: module.name.to_owned(),
                kind: module.kind.into(),
                dialect: module.named_dialect.into(),
                read_as: Some(DialectName::from(module.dialect))
                    .filter(|read| *read != DialectName::from(module.named_dialect)),
                engine: module.engine.id().to_owned(),
                engine_name: module.engine.name().to_owned(),
                output: module.output.to_path_buf(),
                game: GameName::of(module.engine),
                game_from: module.game_source,
            })
            .collect();
        Some(ProjectInfo {
            root,
            modules,
            guessed_dialect: self.host.guessed_dialect().map(DialectName::from),
        })
    }

    /// Every source file the open project compiles, in path order.
    #[must_use]
    pub fn project_files(&self) -> Vec<PathBuf> {
        let mut files = self.host.files();
        files.sort();
        files
    }

    /// Every match of `options` in the project's files, their current text: the editor's
    /// unsaved text where it has one. Lines are counted by line feeds.
    pub fn search(&mut self, options: &SearchOptions) -> SearchFound {
        Query::of(options).map_or_else(
            |_| SearchFound {
                matches: Vec::new(),
                truncated: false,
            },
            |query| {
                let (matches, truncated) = self.search_with(&query, SEARCH_LIMIT);
                SearchFound { matches, truncated }
            },
        )
    }

    /// The functions the project's server modules define with a body, by name, each once: the
    /// ones a function field of the server's entities may hold. A builtin, which has no body,
    /// and a client or menu module's function are left out.
    pub(crate) fn server_functions(&mut self) -> Vec<FunctionFound> {
        let mut found: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for module in self.host.project_modules() {
            if module.kind != ModuleKind::Ssqc {
                continue;
            }
            let analysis = module.db.analyze_module(module.input);
            for (id, def) in analysis.index.definitions() {
                if def.kind != qc_sema::DefKind::Function || analysis.index.body(id).is_none() {
                    continue;
                }
                let file = module
                    .db
                    .file_path(def.location.file)
                    .and_then(|path| path.file_name())
                    .map_or_default(|name| name.to_string_lossy().into_owned());
                found.entry(def.name.clone()).or_insert(file);
            }
        }
        found
            .into_iter()
            .map(|(name, file)| FunctionFound { name, file })
            .collect()
    }

    /// The module Play builds and runs, when one was chosen (L-152).
    #[must_use]
    pub fn module(&self) -> Option<&str> {
        self.module.as_deref()
    }

    /// The module Play, `project.test`, `scenario.run`, `vm.run` and `project.export` play
    /// (PRJ-3.13): the one chosen, while the project has it, else the project's
    /// `default_module`; `None` when neither names one.
    #[must_use]
    pub fn played_module(&self) -> Option<String> {
        self.module
            .clone()
            .filter(|name| self.known_module(name).is_ok())
            .or_else(|| self.host.project_default_module().map(str::to_owned))
    }

    /// The names of the open project's modules, in the order declared.
    #[must_use]
    pub fn module_names(&self) -> Vec<String> {
        self.host.module_names().map(str::to_owned).collect()
    }

    /// Chooses `module` as the one Play builds and runs, or none (L-152).
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoProject`] with no project open, and
    /// [`WorkbenchError::UnknownModule`] when it has no module of that name.
    pub fn choose_module(&mut self, module: Option<String>) -> Result<(), WorkbenchError> {
        if self.root().is_none() {
            return Err(WorkbenchError::NoProject);
        }
        if let Some(name) = &module {
            self.known_module(name)?;
        }
        self.module = module;
        Ok(())
    }

    /// `Ok` when the open project has a module called `name`.
    pub(crate) fn known_module(&self, name: &str) -> Result<(), WorkbenchError> {
        let modules = self.module_names();
        if modules.iter().any(|module| module == name) {
            Ok(())
        } else {
            Err(WorkbenchError::UnknownModule {
                name: name.to_owned(),
                modules,
            })
        }
    }
}

/// `project.files`: the open project's files.
struct ProjectFiles;

impl<C: HasWorkbench + 'static> Command<C> for ProjectFiles {
    const ID: &'static str = PROJECT_FILES;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists every file of the open project, by path: the \
        sources it compiles, and its maps, tests, project files and other text files.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = qs_commands::NoParams;
    type Output = Vec<PathBuf>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        _params: qs_commands::NoParams,
    ) -> Result<Outcome<Vec<PathBuf>, C>, WorkbenchError> {
        let workbench = context.workbench();
        Ok(Outcome::unchanged(workbench.listed_files()))
    }
}

/// `project.info`: the open project's modules, with their dialects and engines.
struct ProjectInfoCommand;

impl<C: HasWorkbench + 'static> Command<C> for ProjectInfoCommand {
    const ID: &'static str = PROJECT_INFO;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Describes the open project: its directory and each module's \
        kind, dialect, target engine, output and game, and whether quakec.toml states that game \
        or it is guessed.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = qs_commands::NoParams;
    type Output = ProjectInfo;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        _params: qs_commands::NoParams,
    ) -> Result<Outcome<ProjectInfo, C>, WorkbenchError> {
        let info = context
            .workbench()
            .project_info()
            .ok_or(WorkbenchError::NoProject)?;
        Ok(Outcome::outside_history(info))
    }
}

/// `project.search`: the lines of the project that hold a text.
struct ProjectSearch;

impl<C: HasWorkbench + 'static> Command<C> for ProjectSearch {
    const ID: &'static str = PROJECT_SEARCH;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Finds every match of a text in the open project's files, \
        unsaved edits included, by file, line and byte range; matching case, whole words only \
        or as a regular expression.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = ProjectSearchParams;
    type Output = SearchFound;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: ProjectSearchParams,
    ) -> Result<Outcome<SearchFound, C>, WorkbenchError> {
        let workbench = context.workbench();
        let query = Query::of(&SearchOptions {
            text: params.text,
            case_sensitive: params.case_sensitive,
            whole_word: params.whole_word,
            regex: params.regex,
        })?;
        let (matches, truncated) = workbench.search_with(&query, SEARCH_LIMIT);
        Ok(Outcome::unchanged(SearchFound { matches, truncated }))
    }
}

/// What `project.compile` answers: whether the compile is clean, its counts, and each module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Compiled {
    /// Every module built, with no error (AGT-5's clean compile).
    pub clean: bool,
    /// The errors of every module.
    pub errors: usize,
    /// The warnings of every module.
    pub warnings: usize,
    /// Each module: where its program was written, whether it was, and its problems.
    #[schemars(skip)]
    pub modules: Vec<ModuleBuilt>,
}

impl Compiled {
    /// The verdict and counts of `modules`.
    fn of(modules: Vec<ModuleBuilt>) -> Self {
        let problems = || modules.iter().flat_map(|m| &m.problems);
        let errors = problems().filter(|p| p.gravity == Gravity::Error).count();
        let warnings = problems().count().saturating_sub(errors);
        Self {
            clean: errors == 0 && modules.iter().all(|m| m.built),
            errors,
            warnings,
            modules,
        }
    }
}

/// The parameters of `project.compile`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompileParams {
    /// The module to compile alone (L-152); every module when absent.
    #[serde(default)]
    pub module: Option<String>,
}

/// The parameters of `project.choose_module`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChooseModuleParams {
    /// The module Play builds and runs; the first that builds when absent.
    #[serde(default)]
    pub module: Option<String>,
}

/// `project.choose_module`: chooses the module Play builds and runs (L-152).
struct ChooseModuleCommand;

impl<C: HasWorkbench + 'static> Command<C> for ChooseModuleCommand {
    const ID: &'static str = CHOOSE_MODULE;
    const SUMMARY: &'static str = "Chooses the module of the open project that Play builds and \
        runs, or the first that builds when none is named.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = ChooseModuleParams;
    type Output = Option<String>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: ChooseModuleParams,
    ) -> Result<Outcome<Option<String>, C>, WorkbenchError> {
        let workbench = context.workbench();
        workbench.choose_module(params.module)?;
        Ok(Outcome::outside_history(
            workbench.module().map(str::to_owned),
        ))
    }
}

/// `project.compile`: builds the open project, or one module of it, as `project.build` does,
/// and says whether it is clean.
struct CompileCommand;

impl<C: HasWorkbench + 'static> Command<C> for CompileCommand {
    const ID: &'static str = COMPILE;
    const SUMMARY: &'static str = "Compiles the open project, or the module named, and says whether it is clean, with its \
         error counts.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = CompileParams;
    type Output = Compiled;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: CompileParams,
    ) -> Result<Outcome<Compiled, C>, WorkbenchError> {
        let modules = context.workbench().build_only(params.module.as_deref())?;
        Ok(Outcome::outside_history(Compiled::of(modules)))
    }
}

/// The parameters of `project.symbols`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectSymbolsParams {
    /// Only the symbols whose name contains this, without case; every one when absent.
    #[serde(default)]
    pub query: Option<String>,
}

/// One global definition of the project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct SymbolFound {
    /// Its name.
    pub name: String,
    /// What it is: a function, a global, a field and so on.
    pub kind: String,
    /// The file its name is first written in.
    pub path: String,
    /// Its line, from 1.
    pub line: u32,
    /// Its column, from 1.
    pub column: u32,
}

/// `project.symbols`: the open project's global definitions.
struct ProjectSymbols;

impl<C: HasWorkbench + 'static> Command<C> for ProjectSymbols {
    const ID: &'static str = PROJECT_SYMBOLS;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("query", ValueSource::Symbols)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the open project's global definitions, functions, \
        globals and fields, each with where its name is first written; a query keeps those \
        whose name contains it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = ProjectSymbolsParams;
    type Output = Vec<SymbolFound>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: ProjectSymbolsParams,
    ) -> Result<Outcome<Vec<SymbolFound>, C>, WorkbenchError> {
        let workbench = context.workbench();
        let query = params.query.map(|q| q.to_lowercase());
        // The symbols are copied out: reading each one's text borrows the workbench again.
        let mut symbols = Vec::new();
        symbols.extend(
            workbench
                .project_symbols()
                .iter()
                .filter(|s| {
                    query
                        .as_ref()
                        .is_none_or(|q| s.name.to_lowercase().contains(q.as_str()))
                })
                .cloned(),
        );
        let found = symbols
            .into_iter()
            .map(|symbol| {
                let text = workbench.text(&symbol.range.path).unwrap_or_default();
                let at = Location::of(&text, symbol.range.span.start);
                SymbolFound {
                    name: symbol.name,
                    kind: format!("{:?}", symbol.kind).to_lowercase(),
                    path: symbol.range.path.display().to_string(),
                    line: at.line(),
                    column: at.column(),
                }
            })
            .collect();
        Ok(Outcome::outside_history(found))
    }
}

/// The parameters of `engine.builtins`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EngineBuiltinsParams {
    /// The engine's id, such as `ironwail` (ENGT-3.13); the open project's when absent.
    #[serde(default)]
    pub engine: Option<String>,
    /// The module kind: `ssqc`, `csqc` or `menuqc`; `ssqc` when absent.
    #[serde(default)]
    pub kind: Option<String>,
}

/// One builtin of an engine's table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct BuiltinFound {
    /// Its number, when the engine looks it up by number.
    pub number: Option<u32>,
    /// Its engine name, when the engine looks it up by name (`#0:NAME`).
    pub engine_name: Option<String>,
    /// The QuakeC name its source declares it with.
    pub name: String,
    /// Its function type, such as `float(string s)`; empty when its source gives none.
    pub signature: String,
    /// The extensions it belongs to; empty for id's builtins.
    pub extensions: Vec<String>,
}

/// What `engine.builtins` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct EngineBuiltins {
    /// The engine's id.
    pub engine: String,
    /// Its builtins for the kind, in table order (ENGT-3.14, ENGT-3.11).
    pub builtins: Vec<BuiltinFound>,
}

/// Why `engine.builtins` could not answer.
#[derive(Debug)]
pub(crate) enum EngineBuiltinsError {
    /// No engine was named and no project is open.
    NoEngine,
    /// No engine has the id.
    UnknownEngine(String),
    /// The kind is not `ssqc`, `csqc` or `menuqc`.
    UnknownKind(String),
}

impl std::fmt::Display for EngineBuiltinsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoEngine => f.write_str("name an engine, or open a project"),
            Self::UnknownEngine(id) => write!(f, "no engine has the id {id}"),
            Self::UnknownKind(kind) => write!(f, "{kind} is not ssqc, csqc or menuqc"),
        }
    }
}

impl std::error::Error for EngineBuiltinsError {}

/// `engine.builtins`: an engine's builtin table for a module kind.
struct EngineBuiltinsCommand;

impl<C: HasWorkbench + 'static> Command<C> for EngineBuiltinsCommand {
    const ID: &'static str = ENGINE_BUILTINS;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists an engine's builtins for a module kind, each with its \
        number or engine name, QuakeC name, signature and extensions; the open project's \
        engine and server QuakeC when none is named.";
    type Params = EngineBuiltinsParams;
    type Output = EngineBuiltins;
    type Error = EngineBuiltinsError;

    fn run(
        &self,
        context: &mut C,
        params: EngineBuiltinsParams,
    ) -> Result<Outcome<EngineBuiltins, C>, EngineBuiltinsError> {
        let engine = match params.engine {
            Some(id) => Engine::ALL
                .into_iter()
                .find(|engine| engine.id() == id)
                .ok_or(EngineBuiltinsError::UnknownEngine(id))?,
            None => context
                .workbench()
                .engine()
                .ok_or(EngineBuiltinsError::NoEngine)?,
        };
        let kind = match params.kind.as_deref() {
            None | Some("ssqc") => ModuleKind::Ssqc,
            Some("csqc") => ModuleKind::Csqc,
            Some("menuqc") => ModuleKind::Menuqc,
            Some(other) => return Err(EngineBuiltinsError::UnknownKind(other.to_owned())),
        };
        Ok(Outcome::outside_history(builtins_of(engine, kind)))
    }
}

/// `engine`'s builtins for `kind`, as `engine.builtins` answers them.
fn builtins_of(engine: Engine, kind: ModuleKind) -> EngineBuiltins {
    let builtins = engine
        .builtins(kind)
        .into_iter()
        .map(|builtin| {
            let (number, engine_name) = match builtin.key {
                BuiltinKey::Number(n) => (Some(n), None),
                BuiltinKey::Name(name) => (None, Some(name.to_owned())),
            };
            BuiltinFound {
                number,
                engine_name,
                name: builtin.name.to_owned(),
                signature: builtin.signature.to_owned(),
                extensions: builtin.extensions.iter().map(|e| (*e).to_owned()).collect(),
            }
        })
        .collect();
    EngineBuiltins {
        engine: engine.id().to_owned(),
        builtins,
    }
}

/// A function the project's server QuakeC defines with a body (UI-24).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FunctionFound {
    /// Its name, as a function field of the running game is set to it.
    pub name: String,
    /// The name of the file its name is first declared in, as the Symbols panel gives it.
    pub file: String,
}

/// `project.functions`.
struct ProjectFunctions;

impl<C: HasWorkbench + 'static> Command<C> for ProjectFunctions {
    const ID: &'static str = PROJECT_FUNCTIONS;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the functions the open project's server QuakeC defines \
        with a body, each with its file: those a function field of the running game may hold.";
    type Params = qs_commands::NoParams;
    type Output = Vec<FunctionFound>;
    type Error = !;

    fn run(
        &self,
        context: &mut C,
        _: qs_commands::NoParams,
    ) -> Result<Outcome<Vec<FunctionFound>, C>, !> {
        Ok(Outcome::unchanged(context.workbench().server_functions()))
    }
}

/// Registers `project.symbols` and `engine.builtins`.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub(crate) fn register_tools<C: HasWorkbench + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(ProjectSymbols)?;
    registry.register(EngineBuiltinsCommand)?;
    registry.register(CompileCommand)?;
    registry.register(ChooseModuleCommand)?;
    registry.register(ProjectFiles)?;
    registry.register(ProjectInfoCommand)?;
    registry.register(ProjectFunctions)?;
    registry.register(ProjectSearch)
}

#[cfg(test)]
mod tests;
