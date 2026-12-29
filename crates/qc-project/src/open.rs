// SPDX-License-Identifier: GPL-3.0-or-later

//! Opening a project: from its `quakec.toml`, or from nothing but its code.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};

use qc_lexer::Code;
use qc_preproc::{FsLoader, Loader, normalize};
use qc_progs::Game;

use super::dialect::{Dialect, Target};
use super::graph::{ModuleRules, build_graph};
use super::manifest::{CheckedModule, ManifestError};
use super::module::{Module, ModuleKind};
use super::options::{CompilerOptions, OptionError};
use super::project::{Project, ProjectError, default_output};
use super::{PRJ_MANIFEST, manifest};

/// Opens the project at `path`, a directory or a file, from the file system (PRJ-1).
///
/// # Errors
///
/// [`ProjectError`] when the project cannot be opened. Problems in the file graphs are
/// diagnostics in each module's graph, not errors.
pub fn open(path: &Path) -> Result<Project, ProjectError> {
    let path = std::path::absolute(path).map_err(|source| ProjectError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let path = normalize(&path);
    if path.is_dir() {
        open_dir(&mut FsLoader, &path)
    } else {
        open_file(&mut FsLoader, &path)
    }
}

/// Opens the project in directory `dir` (PRJ-1.1, PRJ-1.2).
///
/// # Errors
///
/// [`ProjectError`] when `quakec.toml` cannot be read or is invalid, or when the directory has
/// neither it nor `progs.src`.
pub fn open_dir<L: Loader>(loader: &mut L, dir: &Path) -> Result<Project, ProjectError> {
    Opening::default().open_dir(loader, dir)
}

/// What the editor or `quakec-ide` says of how a project is read, beyond its directory.
#[derive(Clone, Copy, Debug)]
pub struct Opening<'a> {
    /// The compiler options each module is built with after its own (PRJ-2.18).
    pub options: &'a [String],
    /// The dialect a project with no `quakec.toml` is read in (PRJ-2.17).
    pub bare_dialect: Dialect,
}

impl Default for Opening<'_> {
    fn default() -> Self {
        Self {
            options: &[],
            bare_dialect: Dialect::Vanilla,
        }
    }
}

impl Opening<'_> {
    /// Opens the project in directory `dir` as [`open_dir`] does, as this says: each module
    /// built with its options after its own (PRJ-2.18), and a bare project read in its dialect.
    ///
    /// # Errors
    ///
    /// As [`open_dir`]; [`ManifestError::BadOption`], or for a bare project
    /// [`ProjectError::BadOption`], for an option that chooses the files or the output.
    pub fn open_dir<L: Loader>(&self, loader: &mut L, dir: &Path) -> Result<Project, ProjectError> {
        let opening = self;
        let manifest = dir.join(PRJ_MANIFEST);
        match loader.load(&manifest) {
            Ok(bytes) => from_manifest(loader, dir, &manifest, &bytes, opening.options),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let given = CompilerOptions::read(opening.bare_dialect, opening.options).map_err(
                    |OptionError::ChoosesFiles(option)| ProjectError::BadOption { option },
                )?;
                let progs = given.source(&dir.join("progs.src"));
                if let Err(err) = loader.load(&progs) {
                    return Err(if err.kind() == io::ErrorKind::NotFound {
                        ProjectError::NoProject {
                            dir: dir.to_path_buf(),
                        }
                    } else {
                        ProjectError::Read {
                            path: progs,
                            source: err,
                        }
                    });
                }
                let mut sources = vec![progs];
                let csprogs = dir.join("csprogs.src");
                if loader.load(&csprogs).is_ok() {
                    sources.push(csprogs);
                }
                Ok(bare(loader, dir, &sources, (opening, &given)))
            }
            Err(source) => Err(ProjectError::Read {
                path: manifest,
                source,
            }),
        }
    }
}

/// The project directory a file belongs to (PRJ-1.6): the nearest directory holding
/// `quakec.toml` or `progs.src`, from the file's own up to the root; `None` when there is none.
pub fn enclosing<L: Loader>(loader: &mut L, file: &Path) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|dir| {
        let is_project = [PRJ_MANIFEST, "progs.src"]
            .iter()
            .any(|name| loader.load(&dir.join(name)).is_ok());
        is_project.then(|| dir.to_path_buf())
    })
}

/// Opens the project of file `file`: a `quakec.toml`, or any other file as a bare project
/// (PRJ-1.1, PRJ-1.3).
///
/// # Errors
///
/// [`ProjectError`] when `file` is a `quakec.toml` that cannot be read or is invalid. Any
/// other file opens, and a source that cannot be read is a diagnostic (PRJ-4.5).
pub fn open_file<L: Loader>(loader: &mut L, file: &Path) -> Result<Project, ProjectError> {
    let dir = file.parent().map_or_default(Path::to_path_buf);
    if file.file_name().is_some_and(|n| n == PRJ_MANIFEST) {
        let bytes = loader.load(file).map_err(|source| ProjectError::Read {
            path: file.to_path_buf(),
            source,
        })?;
        return from_manifest(loader, &dir, file, &bytes, &[]);
    }
    let opening = Opening::default();
    let given = CompilerOptions::default();
    Ok(bare(
        loader,
        &dir,
        &[file.to_path_buf()],
        (&opening, &given),
    ))
}

/// The directory's own name, if it has one.
pub(super) fn dir_name(dir: &Path) -> Option<String> {
    dir.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The mod name of a project directory with no `mod` given (PRJ-1.4).
fn default_mod_name(dir: &Path) -> String {
    dir_name(dir)
        .filter(|n| manifest::valid_mod_name(n))
        .unwrap_or_else(|| "mod".to_owned())
}

/// What every module of one `quakec.toml` is read with.
struct Shared<'a> {
    /// The project's directory.
    root: &'a Path,
    /// The `quakec.toml`.
    manifest: &'a Path,
    mod_name: &'a str,
    /// The dialect and the target of a module that names none.
    dialect: Dialect,
    target: Target,
    /// Compiler options every module takes after its own (PRJ-2.18).
    extra_options: &'a [String],
}

impl Shared<'_> {
    /// One module, as the manifest declares it, with the files it compiles.
    fn module<L: Loader>(
        &self,
        loader: &mut L,
        declared: CheckedModule,
    ) -> Result<Module, ProjectError> {
        let dialect = declared.dialect.unwrap_or(self.dialect);
        let mut options = declared.options;
        options.extend_from_slice(self.extra_options);
        let given = CompilerOptions::read(dialect, &options).map_err(
            |OptionError::ChoosesFiles(option)| ProjectError::Manifest {
                path: self.manifest.to_path_buf(),
                error: ManifestError::BadOption {
                    module: declared.name.clone(),
                    option,
                },
            },
        )?;
        let src = given.source(&normalize(&self.root.join(&declared.src)));
        let mut include_dirs: Vec<PathBuf> = declared
            .include_dirs
            .iter()
            .map(|d| normalize(&self.root.join(d)))
            .collect();
        include_dirs.extend(given.include_dirs_from(&src));
        let mut defines = declared.defines;
        defines.extend(given.defines);
        let output = declared.output.map_or_else(
            || default_output(self.root, self.mod_name, declared.kind, Game::default()),
            |o| normalize(&self.root.join(o)),
        );
        let mut graph = build_graph(
            loader,
            &src,
            &defines,
            &include_dirs,
            dialect.into(),
            ModuleRules {
                files: dialect.file_rules(),
                fixed: &declared.fixed,
                missing: given.missing,
            },
        );
        // PRJ-2.12: a module whose source cannot be read is the manifest's problem, named by
        // the module that declares it.
        for d in &mut graph.diagnostics {
            if d.code == Code::E0402 && d.line == 0 && d.file == src {
                d.file = self.manifest.to_path_buf();
                d.message = format!("module {}: {}", declared.name, d.message);
            }
        }
        let mut module = Module {
            name: declared.name,
            kind: declared.kind,
            src,
            dialect,
            target: declared.target.unwrap_or(self.target),
            output,
            game: declared.game,
            defines,
            include_dirs,
            fixed: declared.fixed,
            options,
            graph,
            settings_files: Vec::new(),
        };
        module.read_gmqcc_config(loader);
        Ok(module)
    }
}

/// The project `quakec.toml` at `path`, whose text is `bytes`, declares.
fn from_manifest<L: Loader>(
    loader: &mut L,
    root: &Path,
    path: &Path,
    bytes: &[u8],
    extra_options: &[String],
) -> Result<Project, ProjectError> {
    let text = String::from_utf8_lossy(bytes);
    let manifest::Parsed {
        project,
        modules,
        tasks,
        actions,
    } = manifest::parse(&text).map_err(|error| ProjectError::Manifest {
        path: path.to_path_buf(),
        error,
    })?;
    let mod_name = project.mod_name.unwrap_or_else(|| default_mod_name(root));
    // PRJ-2.13: the base is not the mod's own directory, whether named or the default.
    if let Some(base) = &project.base
        && !manifest::valid_base(base, Some(&mod_name))
    {
        return Err(ProjectError::Manifest {
            path: path.to_path_buf(),
            error: ManifestError::BadBase(base.clone()),
        });
    }
    let dialect = project.dialect.unwrap_or(Dialect::Vanilla);
    let target = project.target.unwrap_or(Target::Quake);
    let shared = Shared {
        root,
        manifest: path,
        mod_name: &mod_name,
        dialect,
        target,
        extra_options,
    };
    let mut out = Vec::new();
    let mut defaulted = Vec::new();
    for module in modules {
        defaulted.push(module.output.is_none());
        out.push(shared.module(loader, module)?);
    }
    let mut opened = Project {
        root: root.to_path_buf(),
        manifest: Some(path.to_path_buf()),
        name: project
            .name
            .or_else(|| dir_name(root))
            .unwrap_or_else(|| "project".to_owned()),
        mod_name,
        base: project.base,
        dialect,
        target,
        modules: out,
        tasks,
        title: project.title,
        actions,
        game: project.game,
        default_module: project.default_module,
    };
    opened.place_default_outputs(&defaulted);
    Ok(opened)
}

/// A bare project's name for the module whose source is `src` (PRJ-1.4).
fn bare_module_name(root: &Path, src: &Path) -> String {
    let relative = src.strip_prefix(root).unwrap_or(src);
    let is_src = relative
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("src"));
    let relative = if is_src {
        relative.with_extension("")
    } else {
        relative.to_path_buf()
    };
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// A bare project of `sources` and every source file they register (PRJ-1.2 to PRJ-1.5), each
/// module read in the opening's dialect with its options' defines and include directories
/// (PRJ-2.18).
pub(super) fn bare<L: Loader>(
    loader: &mut L,
    root: &Path,
    sources: &[PathBuf],
    (opening, given): (&Opening<'_>, &CompilerOptions),
) -> Project {
    let mod_name = default_mod_name(root);
    let dialect = opening.bare_dialect;
    let mut queue: VecDeque<PathBuf> = sources.iter().map(|s| normalize(s)).collect();
    let mut seen: Vec<PathBuf> = queue.iter().cloned().collect();
    let mut modules: Vec<Module> = Vec::new();
    while let Some(src) = queue.pop_front() {
        let include_dirs = given.include_dirs_from(&src);
        let graph = build_graph(
            loader,
            &src,
            &given.defines,
            &include_dirs,
            dialect.into(),
            ModuleRules {
                files: dialect.file_rules(),
                fixed: &[],
                missing: given.missing,
            },
        );
        for registered in &graph.sourcefiles {
            if !seen.contains(registered) {
                seen.push(registered.clone());
                queue.push_back(registered.clone());
            }
        }
        if graph.is_program_list() {
            continue;
        }
        let kind = ModuleKind::from_declared_output(graph.declared_output.as_deref());
        let mut name = bare_module_name(root, &src);
        if modules.iter().any(|m| m.name == name) {
            name = src.to_string_lossy().into_owned();
        }
        let mut module = Module {
            name,
            kind,
            output: default_output(root, &mod_name, kind, Game::default()),
            game: None,
            src,
            dialect,
            target: Target::Quake,
            defines: given.defines.clone(),
            include_dirs,
            fixed: Vec::new(),
            options: opening.options.to_vec(),
            graph,
            settings_files: Vec::new(),
        };
        module.read_gmqcc_config(loader);
        modules.push(module);
    }
    let defaulted = vec![true; modules.len()];
    let mut opened = Project {
        root: root.to_path_buf(),
        manifest: None,
        name: dir_name(root).unwrap_or_else(|| "project".to_owned()),
        mod_name,
        base: None,
        dialect,
        target: Target::Quake,
        modules,
        tasks: Vec::new(),
        title: None,
        actions: Vec::new(),
        game: None,
        default_module: None,
    };
    opened.place_default_outputs(&defaulted);
    opened
}
