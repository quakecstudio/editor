// SPDX-License-Identifier: GPL-3.0-or-later

//! Building and checking the open project: `project.build` compiles each module with
//! `qc-codegen` into its program and line map (PRJ-3.7, LNO-1), and `project.check` reports
//! its problems, so the toolbar, the CLI and the agent build and check it the same way.

use std::path::{Path, PathBuf};

use qc_codegen::{CompileError, Compiled, compile_module};
use qc_engines::Unloadable;
use qc_ide::ModuleBuild;
use qc_progs::Game;
use qc_project::{Loader, ModuleKind};
use qc_sema::FileDiagnostic;
use serde::{Deserialize, Serialize};

use crate::build_options::{Around, Compiler, FileTimes, ListedFile, SourceForm};
use crate::commands::Place;
use crate::mod_files::ModFileTexts;
use crate::{Diagnostic, Location, Workbench, WorkbenchError};

/// How a reported problem's place is written (FTEF-21.44): FTEQCC's `msvcstyle`, in force
/// where the problem is, writes it as MSVC does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceForm {
    /// `path:line:column: `.
    #[default]
    Gnu,
    /// `path(line) : `, which MSVC's IDE reads.
    Msvc,
}

impl PlaceForm {
    /// The form `flags` give a problem: [`PlaceForm::Msvc`] while `msvcstyle` is on.
    fn of(flags: qc_preproc::CompilerFlags) -> Self {
        if flags.has(qc_preproc::FteFlag::Msvcstyle) {
            Self::Msvc
        } else {
            Self::Gnu
        }
    }
}

/// How serious a reported problem is (QCD-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gravity {
    /// It stops the build.
    Error,
    /// It does not.
    Warning,
}

impl Gravity {
    /// How serious `diagnostic` is: an error stops the build, anything else does not.
    fn of(diagnostic: &Diagnostic) -> Self {
        if diagnostic.is_error() {
            Self::Error
        } else {
            Self::Warning
        }
    }
}

/// One problem a build or a check reports: where it is, when it is in a file, how serious it
/// is, its code and its message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// Where it is; `None` for a problem of the whole module.
    pub place: Option<Place>,
    /// How serious it is.
    pub gravity: Gravity,
    /// Its code (QCD-1.1), or `internal` for the compiler's own failure.
    pub code: String,
    /// How its place is written (FTEF-21.44).
    pub form: PlaceForm,
    /// What it says.
    pub message: String,
}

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
                one.problems.push(Reported {
                    form: PlaceForm::Gnu,
                    place: None,
                    gravity: Gravity::Warning,
                    code: "dialect".to_owned(),
                    message: format!(
                        "the project may need `dialect = \"{}\"` in quakec.toml: its files \
                         have fewer errors read in that dialect",
                        dialect.as_str()
                    ),
                });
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
            .map(|problem| Reported {
                form: PlaceForm::Gnu,
                place: Some(Place {
                    path: problem.path.clone(),
                    start: problem.diagnostic.span.start,
                    end: problem.diagnostic.span.end,
                    location: problem.location,
                }),
                gravity: Gravity::of(&problem.diagnostic),
                code: problem.diagnostic.code.as_str().to_owned(),
                message: problem.diagnostic.message.clone(),
            })
            .collect())
    }
}

/// Compiles `module` and writes what it compiled to.
#[expect(
    clippy::too_many_lines,
    reason = "one build in the compiler's order: its command line, the compile, the listing, the write and what follows it"
)]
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
    // PRJ-2.18: FTEQCC's command line warns before anything is read; its errors and the help
    // stop the build.
    let mut messages = around.messages();
    let help = around.help();
    if help.is_some() || messages.iter().any(|m| m.gravity == Gravity::Error) {
        return Ok(ModuleBuilt {
            name: name.to_owned(),
            output: output.to_path_buf(),
            built: false,
            problems: messages,
            printed: help.unwrap_or_default().to_owned(),
        });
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
    let mut printed = String::new();
    match around.file_times(output, source_form, &listed) {
        FileTimes::Unchecked => {}
        FileTimes::Unsupported => messages.push(Reported {
            form: PlaceForm::Gnu,
            place: None,
            gravity: Gravity::Warning,
            code: "fteqcc".to_owned(),
            message: "-ffiletimes unsupported with this input".to_owned(),
        }),
        FileTimes::Changed(name) => {
            printed.push_str(&name);
            printed.push_str(" changed\n");
        }
        FileTimes::Unchanged => {
            return Ok(ModuleBuilt {
                name: name.to_owned(),
                output: output.to_path_buf(),
                built: true,
                problems: messages,
                printed: "No changes\n".to_owned(),
            });
        }
    }
    // COMP-2: the graph's errors are the build's, so a module whose `progs.src` names a file
    // that cannot be read is not compiled without it.
    if graph.iter().any(|d| d.diagnostic.is_error()) {
        // The command line's problems come first, as they do after a compile.
        let mut problems = messages;
        problems.extend(graph.iter().map(|d| Reported {
            form: PlaceForm::Gnu,
            place: Some(Place {
                path: d.path.clone(),
                start: d.diagnostic.span.start,
                end: d.diagnostic.span.end,
                location: Location::of(&d.text, d.diagnostic.span.start),
            }),
            gravity: Gravity::of(&d.diagnostic),
            code: d.diagnostic.code.as_str().to_owned(),
            message: d.diagnostic.message.clone(),
        }));
        return Ok(ModuleBuilt {
            name: name.to_owned(),
            output: output.to_path_buf(),
            built: false,
            problems,
            printed,
        });
    }
    let compiled = compile_module(db, input, |id| {
        names.get(id.index()).cloned().unwrap_or_default()
    });
    let report = |diagnostic: &FileDiagnostic| {
        let text = db.file_text(diagnostic.file);
        Reported {
            // FTEF-21.44: the style in force where the problem is.
            form: db
                .flags_at_source(diagnostic.file, diagnostic.diagnostic.span.start)
                .map_or(PlaceForm::Gnu, PlaceForm::of),
            place: db.file_path(diagnostic.file).map(|path| Place {
                path: path.to_path_buf(),
                start: diagnostic.diagnostic.span.start,
                end: diagnostic.diagnostic.span.end,
                location: Location::of(text, diagnostic.diagnostic.span.start),
            }),
            gravity: Gravity::of(&diagnostic.diagnostic),
            code: diagnostic.diagnostic.code.as_str().to_owned(),
            message: diagnostic.diagnostic.message.clone(),
        }
    };
    // FTEF-21.44, FTEF-21.45: what the preprocessor printed as it read each file, in order.
    for file in input.prelude.iter().chain(&input.compiled) {
        for (_, text) in db.expanded_printed(*file) {
            printed.push_str(&String::from_utf8_lossy(text));
        }
    }
    let (built, mut problems) = match compiled {
        Ok(compiled) => {
            let mut problems: Vec<Reported> = compiled.warnings.iter().map(report).collect();
            match engine.unloadable(&compiled.progs) {
                // ENGT-3.12: a program its engine cannot load is not written.
                Some(why) => {
                    problems.push(Reported {
                        form: PlaceForm::Gnu,
                        place: None,
                        gravity: Gravity::Error,
                        code: "target".to_owned(),
                        // The function and line of an opcode the engine cannot run.
                        message: match why {
                            Unloadable::Opcode { statement, .. } => {
                                match compiled.function_and_line(statement) {
                                    (Some(name), Some(line)) => {
                                        format!("{why}: in {name}, at line {line}")
                                    }
                                    (Some(name), None) => format!("{why}: in {name}"),
                                    (None, _) => why.to_string(),
                                }
                            }
                            other => other.to_string(),
                        },
                    });
                    (false, problems)
                }
                None => {
                    // QC-25.8: `-asm` lists before the program is written; a name it cannot
                    // find ends the run.
                    let listed = around.listing(&compiled);
                    printed.push_str(&listed.printed);
                    if listed.problems.is_empty() {
                        // FTEF-21.46: what FTEQCC prints as it writes the program, and once
                        // it has.
                        printed.push_str(&compiled.printed);
                        let progs = program_bytes(output, &compiled)?;
                        write_program(output, &progs, &compiled)?;
                        printed.push_str(&qc_codegen::after_writing(
                            compiled.verbosity,
                            progs.len(),
                            &output.with_extension("lno"),
                        ));
                        // FTEF-21.41: `dumpfilenames` prints its lists once the progs is written.
                        if let Some(lists) = &compiled.file_lists {
                            printed.push_str(lists);
                        }
                        // The program is written; what `-copy` and `-pak` could not do is
                        // reported beside it.
                        let after = around.after_writing(&compiled);
                        printed.push_str(&after.printed);
                        problems.extend(after.problems);
                        (true, problems)
                    } else {
                        problems.extend(listed.problems);
                        (false, problems)
                    }
                }
            }
        }
        Err(CompileError::Diagnostics(errors)) => (false, errors.iter().map(report).collect()),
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
            (
                false,
                vec![Reported {
                    form: PlaceForm::Gnu,
                    place: db.file_path(file).map(|path| Place {
                        path: path.to_path_buf(),
                        start: span.start,
                        end: span.end,
                        location: Location::of(db.file_text(file), span.start),
                    }),
                    gravity: Gravity::Error,
                    code: code.to_owned(),
                    message,
                }],
            )
        }
        Err(error) => (
            false,
            vec![Reported {
                form: PlaceForm::Gnu,
                place: None,
                gravity: Gravity::Error,
                code: "internal".to_owned(),
                message: format!("the compiler stopped: {error:?}"),
            }],
        ),
    };
    let mut all = messages;
    all.append(&mut problems);
    Ok(ModuleBuilt {
        name: name.to_owned(),
        output: output.to_path_buf(),
        built,
        problems: all,
        printed,
    })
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

#[cfg(test)]
mod tests;
