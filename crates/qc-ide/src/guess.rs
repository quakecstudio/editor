// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialect a module's sources are written in, guessed from what they use (PRJ-1.8): the
//! dialect a project with no `quakec.toml` is read in when none is given, and the one a vanilla
//! build that fails names as the one the project may need (PRJ-1.9).

use std::path::Path;

use qc_project::{
    Code, Dialect, Form, Loader, MissingSource, Module, ModuleRules, Opening, Via, build_graph,
};

/// The errors the vanilla dialect raises for what FTEQCC's reads (PRJ-1.8): an unknown escape,
/// punctuation or directive, and a construct only FTEQCC has.
const FTEQCC_SIGNS: [Code; 4] = [Code::E0103, Code::E0105, Code::E0108, Code::E0510];

/// A module's files read in one dialect: its file graph, as the dialect reads its directives,
/// and each file's syntax in the dialect.
struct Reading {
    /// How many errors there are.
    errors: usize,
    /// How many errors and syntax warnings there are.
    said: usize,
    /// Whether an error is among [`FTEQCC_SIGNS`].
    signs: Signs,
}

/// Whether a vanilla reading's errors show FTEQCC's QuakeC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signs {
    /// None of them does.
    Absent,
    /// One does.
    Present,
}

impl Reading {
    /// `module`'s files read in `dialect` (PRJ-1.8).
    fn of<L: Loader>(loader: &mut L, module: &Module, dialect: Dialect) -> Self {
        let graph = build_graph(
            loader,
            &module.src,
            &module.defines,
            &module.include_dirs,
            dialect.into(),
            ModuleRules {
                files: dialect.file_rules(),
                fixed: &module.fixed,
                missing: MissingSource::default(),
            },
        );
        let mut reading = Self {
            errors: 0,
            said: 0,
            signs: Signs::Absent,
        };
        for diagnostic in graph.diagnostics.iter().filter(|d| d.code.is_error()) {
            reading.error(diagnostic.code);
        }
        for file in &graph.files {
            let Ok(text) = loader.load(&file.path) else {
                continue;
            };
            let parsed = match file.via {
                Via::Root if graph.form == Some(Form::Source) => {
                    qc_syntax::parse_module_source(&text, dialect.into())
                }
                Via::Root | Via::Listed | Via::IncludeList | Via::Include => {
                    qc_syntax::parse_with(&text, dialect.into())
                }
            };
            for diagnostic in parsed.diagnostics() {
                if diagnostic.code.is_error() {
                    reading.error(diagnostic.code);
                } else {
                    reading.said = reading.said.saturating_add(1);
                }
            }
        }
        reading
    }

    /// Counts an error of `code`, noting whether it is a sign of FTEQCC's QuakeC.
    fn error(&mut self, code: Code) {
        self.errors = self.errors.saturating_add(1);
        self.said = self.said.saturating_add(1);
        if FTEQCC_SIGNS.contains(&code) {
            self.signs = Signs::Present;
        }
    }
}

/// The dialect `module`, read in the vanilla dialect, is written in (PRJ-1.8): FTEQCC's when its
/// files have fewer errors in FTEQCC's dialect, and either an error in the vanilla dialect is a
/// sign of FTEQCC's QuakeC or FTEQCC's says less of them, its warnings counted, than the vanilla
/// dialect's errors; vanilla otherwise. A mistake FTEQCC only warns of is no sign.
pub(crate) fn guess_dialect<L: Loader>(loader: &mut L, module: &Module) -> Dialect {
    let vanilla = Reading::of(loader, module, Dialect::Vanilla);
    if vanilla.errors == 0 {
        return Dialect::Vanilla;
    }
    let fteqcc = Reading::of(loader, module, Dialect::Fteqcc);
    let fewer = fteqcc.errors < vanilla.errors;
    let signs = vanilla.signs == Signs::Present || fteqcc.said < vanilla.errors;
    if fewer && signs {
        Dialect::Fteqcc
    } else {
        Dialect::Vanilla
    }
}

/// The dialect the project with no `quakec.toml` at `root` is read in when none is given
/// (PRJ-1.8): FTEQCC's when one of its modules, read in the vanilla dialect, is written in it,
/// vanilla otherwise; `None`, no guess, for a directory that holds a `quakec.toml`, which says
/// its dialect, or opens no project.
pub(crate) fn guess_bare<L: Loader>(
    loader: &mut L,
    root: &Path,
    options: &[String],
) -> Option<Dialect> {
    let opening = Opening {
        options,
        bare_dialect: Dialect::Vanilla,
    };
    match opening.open_dir(loader, root) {
        Ok(project) if project.manifest.is_none() => {
            let fteqcc = project
                .modules
                .iter()
                .any(|module| guess_dialect(loader, module) == Dialect::Fteqcc);
            Some(if fteqcc {
                Dialect::Fteqcc
            } else {
                Dialect::Vanilla
            })
        }
        Ok(_) | Err(_) => None,
    }
}
