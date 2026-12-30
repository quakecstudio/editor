// SPDX-License-Identifier: GPL-3.0-or-later

//! Building and checking the open project: `project.build` compiles each module with
//! `qc-codegen` into its program and line map (PRJ-3.7, LNO-1), and `project.check` reports
//! its problems, so the toolbar, the CLI and the agent build and check it the same way.

use std::path::{Path, PathBuf};

use qc_codegen::{CompileError, Compiled, compile_module};
use qc_engines::Unloadable;
use qc_ide::ModuleBuild;
use qc_progs::{Game, OpcodeSet};
use qc_project::{Loader, ModuleKind};
use qc_sema::FileDiagnostic;
use qs_commands::{Command, NoParams, Outcome, Precondition};
use serde::{Deserialize, Serialize};

use crate::Place;
use crate::build_options::{Around, Compiler, FileTimes, ListedFile, SourceForm};
use crate::commands::HasWorkbench;
use crate::mod_files::ModFileTexts;
use crate::reported::{Gravity, PlaceForm, Reported};
use crate::{Workbench, WorkbenchError};

/// What building one module did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleBuilt {
    /// The module's name (PRJ-2.4).
    pub name: String,
    /// Where its program was written, or would have been (PRJ-3.7).
    pub output: PathBuf,
    /// Whether it compiled and its program was written, or was up to date; an error of a step
    /// after the writing, `-copy`, `-pak` or `-bspmodels`, is among its problems.
    pub built: bool,
    /// Its errors and warnings.
    pub problems: Vec<Reported>,
    /// What its compiler printed: the help, `-asm`'s listing or what `-copy`, `-pak` and
    /// `-bspmodels` did (PRJ-2.18).
    #[serde(default)]
    pub printed: String,
}

impl ModuleBuilt {
    /// Lists `compiled` as its options ask, writes it to the module's output, and takes the steps that
    /// follow the writing.
    fn write(&mut self, around: &Around<'_>, compiled: &Compiled) -> Result<(), WorkbenchError> {
        // QC-25.8: `-asm` lists before the program is written; a name it cannot find ends the run.
        let listed = around.listing(compiled);
        self.printed.push_str(&listed.printed);
        if !listed.problems.is_empty() {
            self.problems.extend(listed.problems);
            return Ok(());
        }
        // FTEF-21.46: what FTEQCC prints as it writes the program, and once it has.
        self.printed.push_str(&compiled.printed);
        let progs = program_bytes(&self.output, compiled)?;
        write_program(&self.output, &progs, compiled)?;
        self.built = true;
        self.printed.push_str(&qc_codegen::after_writing(
            compiled.verbosity,
            progs.len(),
            &self.output.with_extension("lno"),
        ));
        // FTEF-21.41: `dumpfilenames` prints its lists once the progs is written.
        if let Some(lists) = &compiled.file_lists {
            self.printed.push_str(lists);
        }
        // The program is written; what `-copy` and `-pak` could not do is reported beside it.
        let after = around.after_writing(compiled);
        self.printed.push_str(&after.printed);
        self.problems.extend(after.problems);
        Ok(())
    }
}

impl<L: Loader> Workbench<L> {
    /// Compiles each module of the open project, the editor's text of each open file
    /// included, and writes its program to its output and its line map beside it, the
    /// output with the extension `lno` (PRJ-3.7, LNO-1). A module with errors writes nothing.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoProject`] when no project is open, [`WorkbenchError::Save`]
    /// when a program or a line map cannot be written, and [`WorkbenchError::Project`] when the
    /// project, read again for the game its program was built for, no longer reads.
    pub fn build(&mut self) -> Result<Vec<ModuleBuilt>, WorkbenchError> {
        self.build_only(None)
    }

    /// [`Self::build`], of the module called `only` alone when it names one (L-152).
    ///
    /// # Errors
    ///
    /// As [`Self::build`]'s, and [`WorkbenchError::UnknownModule`] when the project has no
    /// module called `only`.
    pub fn build_only(&mut self, only: Option<&str>) -> Result<Vec<ModuleBuilt>, WorkbenchError> {
        if self.root.is_none() {
            return Err(WorkbenchError::NoProject);
        }
        if let Some(name) = only {
            self.known_module(name)?;
        }
        self.build_where(|name| only.is_none_or(|only| only == name))
    }

    /// [`Self::build`], of the modules whose names `wanted` takes alone, in the order declared.
    pub(crate) fn build_where(
        &mut self,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Vec<ModuleBuilt>, WorkbenchError> {
        if self.root.is_none() {
            return Err(WorkbenchError::NoProject);
        }
        let mut built = Vec::new();
        let mut server = None;
        let mut vanilla = Vec::new();
        for module in self.host.project_modules() {
            if !wanted(module.name) {
                continue;
            }
            let kind = module.kind;
            if module.dialect == qc_syntax::Dialect::Vanilla {
                vanilla.push(built.len());
            }
            let one = build_module(module)?;
            if kind == ModuleKind::Ssqc && server.is_none() {
                server = Some(built.len());
            }
            built.push(one);
        }
        // PRJ-1.9: a vanilla module that fails and reads better as FTEQCC's says so.
        for at in vanilla {
            let Some(one) = built.get_mut(at).filter(|one| !one.built) else {
                continue;
            };
            if let Some(dialect) = self.host.needed_dialect(&one.name) {
                one.problems.push(Reported::of_module(
                    Gravity::Warning,
                    "dialect",
                    format!(
                        "the project may need `dialect = \"{}\"` in quakec.toml: its files \
                         have fewer errors read in that dialect",
                        dialect.as_str()
                    ),
                ));
            }
        }
        self.write_mod_files(&mut built, server)?;
        // PRJ-3.15: a project that does not state its game takes the one this build wrote its
        // server program for.
        self.host.refresh_game().map_err(WorkbenchError::Project)?;
        Ok(built)
    }

    /// Writes the mod's `descript.ion` and `bindlist.lst` into its folder, `build/<mod>/`, when
    /// `built` has a server module, the one at `server`, removing those the project gives nothing
    /// for (MODF-3.4);
    /// and, when that program was written, adds to it the warning of each action whose impulse
    /// it never tests (MODF-3.3).
    fn write_mod_files(
        &self,
        built: &mut [ModuleBuilt],
        server: Option<usize>,
    ) -> Result<(), WorkbenchError> {
        let files = self.host.project_mod_files();
        let texts = ModFileTexts(files);
        let Some(module) = server.and_then(|i| built.get_mut(i)) else {
            return Ok(());
        };
        // MODF-3.4: into the mod's folder, where Play runs and the export packs, whatever
        // folder the server module writes its program to.
        if let (Some(root), Some(mod_name)) = (&self.root, self.host.project_mod()) {
            texts.write(&root.join("build").join(mod_name))?;
        }
        let Some(manifest) = &files.manifest else {
            return Ok(());
        };
        if !module.built {
            return Ok(());
        }
        let Ok(progs) = std::fs::read(&module.output) else {
            return Ok(());
        };
        module
            .problems
            .extend(texts.untested(&progs, manifest, &files.manifest_text));
        Ok(())
    }

    /// The game the open project is for (PRJ-3.15), its first server module's; Quake with no
    /// project open.
    #[must_use]
    pub const fn project_game(&self) -> Game {
        self.host.game()
    }

    /// The game of the module called `name` (PRJ-3.15), which Play, `project.test`,
    /// `scenario.run` and `vm.run` play its program as; the project's for a name it has not.
    pub fn module_game(&mut self, name: &str) -> Game {
        let game = self.host.game();
        self.host
            .project_modules()
            .iter()
            .find(|module| module.name == name)
            .map_or(game, |module| module.engine.game())
    }

    /// The opcodes that the program of the module called `name` is run with, its engine's
    /// (FTEVM-1.1); the game's own for a name the project has not.
    pub(crate) fn module_opcodes(&mut self, name: &str) -> OpcodeSet {
        self.host
            .project_modules()
            .iter()
            .find(|module| module.name == name)
            .map_or(OpcodeSet::Game, |module| module.engine.opcodes())
    }

    /// Every problem of the open project, as the Problems panel lists them.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoProject`] when no project is open.
    pub fn check(&self) -> Result<Vec<Reported>, WorkbenchError> {
        if self.root.is_none() {
            return Err(WorkbenchError::NoProject);
        }
        Ok(self
            .problems
            .iter()
            .map(|problem| {
                let place = Place {
                    path: problem.path.clone(),
                    start: problem.diagnostic.span.start,
                    end: problem.diagnostic.span.end,
                    location: problem.location,
                };
                Reported::of(&problem.diagnostic, Some(place))
            })
            .collect())
    }
}

/// Compiles `module` and writes what it compiled to, in the compiler's order. Each step adds
/// what it printed and the problems it found; a step that cannot go on ends the build.
fn build_module(module: ModuleBuild<'_>) -> Result<ModuleBuilt, WorkbenchError> {
    let ModuleBuild {
        name,
        output,
        base,
        db,
        input,
        names,
        engine,
        dialect,
        graph,
        ..
    } = module;
    let around = Around {
        options: &input.options,
        compiler: if dialect == qc_syntax::Dialect::Vanilla {
            Compiler::Qcc
        } else {
            Compiler::Fteqcc
        },
        base,
        line: &input.command_line,
        defines: &input.defines,
        include_dirs: &input.include_dirs,
    };
    let mut done = ModuleBuilt {
        name: name.to_owned(),
        output: output.to_path_buf(),
        built: false,
        // PRJ-2.18: FTEQCC's command line warns before anything is read.
        problems: around.messages(),
        printed: String::new(),
    };
    // Its errors and the help stop the build.
    if let Some(help) = around.help() {
        help.clone_into(&mut done.printed);
        return Ok(done);
    }
    if done.problems.iter().any(|m| m.gravity == Gravity::Error) {
        return Ok(done);
    }
    // FTEF-21.43: `filetimes` compiles only when a listed file is newer than the program.
    let listed: Vec<ListedFile<'_>> = input
        .compiled
        .iter()
        .map(|&file| ListedFile {
            name: names.get(file.index()).map_or("", String::as_str),
            path: db.file_path(file),
        })
        .collect();
    let source_form = if input.prelude.is_empty() {
        SourceForm::List
    } else {
        SourceForm::Preprocessed
    };
    match around.file_times(output, source_form, &listed) {
        FileTimes::Unchecked => {}
        FileTimes::Unsupported => done.problems.push(Reported::of_module(
            Gravity::Warning,
            "fteqcc",
            "-ffiletimes unsupported with this input".to_owned(),
        )),
        FileTimes::Changed(name) => {
            done.printed.push_str(&name);
            done.printed.push_str(" changed\n");
        }
        FileTimes::Unchanged => {
            done.printed.push_str("No changes\n");
            done.built = true;
            return Ok(done);
        }
    }
    // COMP-2: the graph's errors are the build's, so a module whose `progs.src` names a file
    // that cannot be read is not compiled without it.
    if graph.iter().any(|d| d.diagnostic.is_error()) {
        done.problems.extend(graph.iter().map(|d| {
            let place = Place::of(&d.path, &d.text, d.diagnostic.span);
            Reported::of(&d.diagnostic, Some(place))
        }));
        return Ok(done);
    }
    let compiled = compile_module(db, input, |id| {
        names.get(id.index()).cloned().unwrap_or_default()
    });
    // FTEF-21.44, FTEF-21.45: what the preprocessor printed as it read each file, in order.
    for file in input.prelude.iter().chain(&input.compiled) {
        for (_, text) in db.expanded_printed(*file) {
            done.printed.push_str(&String::from_utf8_lossy(text));
        }
    }
    let place = |file, span| {
        let path = db.file_path(file)?;
        Some(Place::of(path, db.file_text(file), span))
    };
    let report = |FileDiagnostic { file, diagnostic }: &FileDiagnostic| Reported {
        // FTEF-21.44: the style in force where the problem is.
        form: db
            .flags_at_source(*file, diagnostic.span.start)
            .map_or(PlaceForm::Gnu, PlaceForm::of),
        ..Reported::of(diagnostic, place(*file, diagnostic.span))
    };
    match compiled {
        Ok(compiled) => {
            done.problems.extend(compiled.warnings.iter().map(report));
            match engine.unloadable(&compiled.progs) {
                // ENGT-3.12: a program its engine cannot load is not written.
                Some(why) => done.problems.push(Reported::of_module(
                    Gravity::Error,
                    "target",
                    unloadable_message(&why, &compiled),
                )),
                None => done.write(&around, &compiled)?,
            }
        }
        Err(CompileError::Diagnostics(errors)) => done.problems.extend(errors.iter().map(report)),
        // The construct the compiler stopped at, so a modder can find it; a part of the
        // dialect not compiled yet is named as such.
        Err(CompileError::Internal {
            file,
            span,
            internal,
        }) => {
            let (code, message) = internal.uncompiled().map_or_else(
                || ("internal", format!("the compiler stopped: {internal:?}")),
                |message| ("uncompiled", message),
            );
            done.problems.push(Reported {
                place: place(file, span),
                ..Reported::of_module(Gravity::Error, code, message)
            });
        }
        Err(error) => done.problems.push(Reported::of_module(
            Gravity::Error,
            "internal",
            format!("the compiler stopped: {error:?}"),
        )),
    }
    Ok(done)
}

/// Why the engine cannot load `compiled`, with the function and line of an opcode it cannot run.
fn unloadable_message(why: &Unloadable, compiled: &Compiled) -> String {
    let Unloadable::Opcode { statement, .. } = why else {
        return why.to_string();
    };
    match compiled.function_and_line(*statement) {
        (Some(name), Some(line)) => format!("{why}: in {name}, at line {line}"),
        (Some(name), None) => format!("{why}: in {name}"),
        (None, _) => why.to_string(),
    }
}

/// `compiled`'s program as `output` will hold it.
fn program_bytes(output: &Path, compiled: &Compiled) -> Result<Vec<u8>, WorkbenchError> {
    let invalid = |e: String| WorkbenchError::Save {
        path: output.to_path_buf(),
        error: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
    };
    let mut bytes = qc_progs::write(&compiled.progs).map_err(|e| invalid(format!("{e:?}")))?;
    // FTEF-14.94: what follows the progs, FTEQCC's zip of the embedded files.
    compiled
        .embedded
        .append_to(&mut bytes)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(bytes)
}

/// Writes `progs`, `compiled`'s program, to `output` and its line map and dumps beside it,
/// making the directory.
fn write_program(output: &Path, progs: &[u8], compiled: &Compiled) -> Result<(), WorkbenchError> {
    let save = |path: &Path, error| WorkbenchError::Save {
        path: path.to_path_buf(),
        error,
    };
    let invalid = |error: String| std::io::Error::new(std::io::ErrorKind::InvalidData, error);
    let lno_path = output.with_extension("lno");
    let lno = compiled
        .lno
        .write()
        .map_err(|e| save(&lno_path, invalid(format!("{e:?}"))))?;
    if let Some(dir) = output.parent() {
        std::fs::create_dir_all(dir).map_err(|e| save(dir, e))?;
    }
    std::fs::write(output, progs).map_err(|e| save(output, e))?;
    std::fs::write(&lno_path, lno).map_err(|e| save(&lno_path, e))?;
    // FTEF-21.41: each dump flag's file, beside the output.
    for dump in &compiled.dumps {
        let path = dump.file.path(output);
        std::fs::write(&path, &dump.bytes).map_err(|e| save(&path, e))?;
    }
    Ok(())
}

/// The id of the command that builds the open project.
pub const BUILD_PROJECT: &str = "project.build";

/// The id of the command that reports the open project's problems.
pub const CHECK_PROJECT: &str = "project.check";

/// `project.build`: builds the open project.
pub(crate) struct BuildProject;

impl<C: HasWorkbench + 'static> Command<C> for BuildProject {
    const ID: &'static str = BUILD_PROJECT;
    const SUMMARY: &'static str = "Compiles each module of the open project, with the editor's \
        text of each open file, and writes its progs.dat and .lno.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = NoParams;
    type Output = Vec<ModuleBuilt>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<Vec<ModuleBuilt>, C>, WorkbenchError> {
        Ok(Outcome::outside_history(context.workbench().build()?))
    }
}

/// `project.check`: reports the open project's problems.
pub(crate) struct CheckProject;

impl<C: HasWorkbench + 'static> Command<C> for CheckProject {
    const ID: &'static str = CHECK_PROJECT;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists every error and warning in the open project, as the \
        Problems panel does.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = NoParams;
    type Output = Vec<Reported>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<Vec<Reported>, C>, WorkbenchError> {
        Ok(Outcome::outside_history(context.workbench().check()?))
    }
}

#[cfg(test)]
mod tests;
