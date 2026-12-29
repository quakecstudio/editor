// SPDX-License-Identifier: GPL-3.0-or-later

//! The language features asked at a place in the open project: definition, references, hover,
//! completion, rename, quick fixes and parameter names.

use std::path::{Path, PathBuf};

use qc_ide::{Caution, CodeAction, Completion, Hover, Span};
use qc_project::Loader;
use qs_commands::params::ValueSource;
use qs_commands::{Command, Outcome};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::HasWorkbench;
use crate::editing::SaveFileParams;
use crate::editing::{Change, Saved, Source, TextStep};
use crate::ids::ActionIndex;
use crate::location::Place;
use crate::{DefKind, FileRange, Location, Workbench, WorkbenchError};

/// What a rename did: each file it changed, and what it could not check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// The files changed, in path order.
    pub changes: Vec<Change>,
    /// What a map may still name by the old name, if anything.
    pub caution: Option<Caution>,
}

impl<L: Loader> Workbench<L> {
    /// Where the name at byte `offset` of `path` is defined.
    pub fn definition(&mut self, path: &Path, offset: usize) -> Option<FileRange> {
        self.host.definition(path, offset)
    }

    /// Every declaration and use of the definition of the name at byte `offset` of `path`, by
    /// path and position.
    pub fn references(&mut self, path: &Path, offset: usize) -> Vec<FileRange> {
        self.host.references(path, offset, true)
    }

    /// What the name at byte `offset` of `path` is.
    pub fn hover(&mut self, path: &Path, offset: usize) -> Option<Hover> {
        self.host.hover(path, offset)
    }

    /// The names that may be written at byte `offset` of `path`.
    pub fn completions(&mut self, path: &Path, offset: usize) -> Vec<Completion> {
        self.host.completions(path, offset)
    }

    /// Renames the definition of the name at byte `offset` of `path` to `name`, in every file
    /// that writes it, as editors' texts; nothing is written to disk.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Rename`] when the rename is refused. A rename edits only QuakeC
    /// files, never a project file, so giving them their new text cannot fail.
    pub fn rename(
        &mut self,
        path: &Path,
        offset: usize,
        name: &str,
    ) -> Result<Renamed, WorkbenchError> {
        let rename = self
            .host
            .rename(path, offset, name)
            .map_err(WorkbenchError::Rename)?;
        let mut changes = Vec::new();
        for file in rename.edits {
            let before = self
                .host
                .text(&file.path)
                .ok_or_else(|| WorkbenchError::NoFile {
                    path: file.path.clone(),
                })?;
            let after = apply(&before, &file.edits);
            self.set_text(&file.path, after.clone(), Source::Elsewhere)?;
            changes.push(Change {
                path: file.path,
                before,
                after,
            });
        }
        Ok(Renamed {
            changes,
            caution: rename.caution,
        })
    }

    /// Whether a map can name what `caution`, from a rename to `new_name`, is about: a function
    /// that is a spawn function now named `new_name` or that the open map or a project map
    /// names as a classname or a key's value; a field a spawn function reads as a key, or that
    /// the open map or a project map sets as one.
    pub(crate) fn map_may_name(&mut self, caution: &Caution, new_name: &str) -> bool {
        let classes = self.entity_classes().unwrap_or_default();
        let old = caution.name().as_bytes();
        let maps = self.project_maps();
        // The open map as it is now, edits not yet saved included; the others from their files.
        let open = self.maps_mut().map();
        let names = |map: &qs_map::MapFile, named: &dyn Fn(&qs_map::Pair) -> bool| {
            map.entities.iter().any(|entity| entity.pairs().any(named))
        };
        let in_maps = |named: &dyn Fn(&qs_map::Pair) -> bool| {
            open.is_some_and(|document| names(document.file(), named))
                || maps
                    .iter()
                    .filter(|path| open.is_none_or(|document| document.path() != path.as_path()))
                    .any(|path| {
                        std::fs::read(path)
                            .ok()
                            .and_then(|text| qs_map::MapFile::parse(&text).ok())
                            .is_some_and(|map| names(&map, named))
                    })
        };
        match caution {
            Caution::MapFunction(_) => {
                classes.iter().any(|class| class.name == new_name)
                    || in_maps(&|pair| pair.value() == old)
            }
            Caution::MapField(_) => {
                classes
                    .iter()
                    .any(|class| class.keys.iter().any(|key| key.name == new_name))
                    || in_maps(&|pair| pair.key() == old)
            }
        }
    }

    /// The quick fixes for the diagnostics of `path` between bytes `start` and `end` (P4-34).
    pub fn code_actions(&mut self, path: &Path, start: usize, end: usize) -> Vec<CodeAction> {
        self.host
            .code_actions(path, Span::new(start, end.max(start)))
    }

    /// Applies `action`'s edit to its file, as the editor's text; nothing is saved.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when the file has no text.
    pub(crate) fn apply_action(&mut self, action: &CodeAction) -> Result<Change, WorkbenchError> {
        let path = action.edit.path.clone();
        let before = self
            .host
            .text(&path)
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        let after = apply(&before, &action.edit.edits);
        self.set_text(&path, after.clone(), Source::Elsewhere)?;
        Ok(Change {
            path,
            before,
            after,
        })
    }

    /// The parameter names shown before the arguments of the calls of `path` (inlay hints).
    pub fn inlay_hints(&mut self, path: &Path) -> Vec<qc_ide::ParameterHint> {
        self.host.parameter_hints(path, Span::new(0, usize::MAX))
    }
}

/// `text` with each `(span, replacement)` of `edits` made; the spans do not overlap.
pub(crate) fn apply(text: &[u8], edits: &[(Span, String)]) -> Vec<u8> {
    let mut sorted: Vec<&(Span, String)> = edits.iter().collect();
    sorted.sort_by_key(|(span, _)| span.start);
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    for (span, replacement) in sorted {
        let start = span.start.clamp(at, text.len());
        out.extend_from_slice(text.get(at..start).unwrap_or_default());
        out.extend_from_slice(replacement.as_bytes());
        at = span.end.clamp(start, text.len());
    }
    out.extend_from_slice(text.get(at..).unwrap_or_default());
    out
}

/// The id of the command that lists the quick fixes at a place (P4-34).
pub const CODE_ACTIONS: &str = "code.actions";

/// The id of the command that applies a quick fix (P4-34).
pub const CODE_FIX: &str = "code.fix";

/// The id of the command that gives a file's inlay hints (P4-34).
pub const INLAY_HINTS: &str = "file.inlay_hints";

/// The id of the command that finds where a name is defined.
pub const DEFINITION: &str = "symbol.definition";

/// The id of the command that finds every use of a name.
pub const REFERENCES: &str = "symbol.references";

/// The id of the command that says what a name is.
pub const HOVER: &str = "symbol.hover";

/// The id of the command that lists the names that may be written at a place.
pub const COMPLETE: &str = "symbol.complete";

/// The id of the command that renames a name everywhere it is written.
pub const RENAME: &str = "symbol.rename";

impl<L: Loader> Workbench<L> {
    /// `range` as a [`Place`], with its location in the file's current text.
    fn place(&mut self, range: FileRange) -> Place {
        let text = self.host.text(&range.path).unwrap_or_default();
        Place {
            location: Location::of(&text, range.span.start),
            start: range.span.start,
            end: range.span.end,
            path: range.path,
        }
    }
}

/// The parameters of a command asked at a place: a file and a byte offset in it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AtParams {
    /// The file.
    pub path: PathBuf,
    /// The byte offset of the place, in the file's current text; `line` and `column` name the
    /// place when absent.
    #[serde(default)]
    pub offset: Option<usize>,
    /// The line of the place, from 1, as answers give it, with `column`; `offset` names the
    /// place when absent.
    #[serde(default)]
    pub line: Option<u32>,
    /// The column of the place, from 1, in characters, with `line`; `offset` names the place
    /// when absent.
    #[serde(default)]
    pub column: Option<u32>,
}

impl AtParams {
    /// The place at byte `offset` of `path`.
    #[must_use]
    pub const fn at(path: PathBuf, offset: usize) -> Self {
        Self {
            path,
            offset: Some(offset),
            line: None,
            column: None,
        }
    }

    const fn spot(&self) -> Spot {
        Spot {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }
}

/// A place as a command was given it: a byte offset, or a line and a column.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub(crate) offset: Option<usize>,
    pub(crate) line: Option<u32>,
    pub(crate) column: Option<u32>,
}

impl Spot {
    /// The byte offset in `path`'s current text, in `workbench`, that the spot names.
    pub(crate) fn offset_in<L: Loader>(
        self,
        workbench: &mut Workbench<L>,
        path: &Path,
    ) -> Result<usize, WorkbenchError> {
        let text = workbench.text(path).ok_or_else(|| WorkbenchError::NoFile {
            path: path.to_path_buf(),
        })?;
        match self {
            Spot {
                offset: Some(offset),
                line: None,
                column: None,
            } => {
                if offset > text.len() {
                    return Err(WorkbenchError::Offset {
                        path: path.to_path_buf(),
                        offset,
                        len: text.len(),
                    });
                }
                Ok(offset)
            }
            Spot {
                offset: None,
                line: Some(line),
                column: Some(column),
            } => {
                let location = Location::new(line, column);
                location
                    .offset_in(&text)
                    .map_err(|beyond| WorkbenchError::Outside {
                        path: path.to_path_buf(),
                        location,
                        beyond,
                    })
            }
            Spot { .. } => Err(WorkbenchError::Place {
                path: path.to_path_buf(),
            }),
        }
    }
}

/// The parameters of `code.actions` and `code.fix`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeActionParams {
    /// The file.
    pub path: PathBuf,
    /// The byte offset the fixes are for (the diagnostics there); `line` and `column` name the
    /// place when absent.
    #[serde(default)]
    pub offset: Option<usize>,
    /// The line of the place, from 1, as answers give it, with `column`; `offset` names the
    /// place when absent.
    #[serde(default)]
    pub line: Option<u32>,
    /// The column of the place, from 1, in characters, with `line`; `offset` names the place
    /// when absent.
    #[serde(default)]
    pub column: Option<u32>,
    /// With `code.fix`, which fix, by its index in `code.actions`' list at the same place; the
    /// first when absent.
    #[serde(default)]
    pub index: Option<ActionIndex>,
}

impl CodeActionParams {
    /// The fixes at byte `offset` of `path`, fix `index` of them.
    #[must_use]
    pub const fn at(path: PathBuf, offset: usize, index: Option<ActionIndex>) -> Self {
        Self {
            path,
            offset: Some(offset),
            line: None,
            column: None,
            index,
        }
    }

    const fn spot(&self) -> Spot {
        Spot {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }
}

/// One quick fix, as `code.actions` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActionInfo {
    /// What it does.
    pub title: String,
    /// The diagnostic it fixes.
    pub code: String,
    /// The file it edits.
    pub path: PathBuf,
}

/// `code.actions`: the quick fixes for the diagnostics at a place.
pub(crate) struct CodeActions;

impl<C: HasWorkbench + 'static> Command<C> for CodeActions {
    const ID: &'static str = CODE_ACTIONS;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the quick fixes for the diagnostics at a place in a \
        file: a missing builtin declared, a misspelled field corrected, an unused local removed, \
        a missing precache added.";
    type Params = CodeActionParams;
    type Output = Vec<ActionInfo>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: CodeActionParams,
    ) -> Result<Outcome<Vec<ActionInfo>, C>, WorkbenchError> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let actions = workbench.code_actions(&params.path, offset, offset);
        Ok(Outcome::outside_history(
            actions
                .into_iter()
                .map(|action| ActionInfo {
                    title: action.title,
                    code: action.code.as_str().to_owned(),
                    path: action.edit.path,
                })
                .collect(),
        ))
    }
}

/// `code.fix`: applies one quick fix at a place.
pub(crate) struct CodeFix;

impl<C: HasWorkbench + 'static> Command<C> for CodeFix {
    const ID: &'static str = CODE_FIX;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Applies a quick fix for the diagnostics at a place in a file, \
        the first unless one is named by its index in code.actions' list; the file is not saved.";
    type Params = CodeActionParams;
    type Output = ActionInfo;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: CodeActionParams,
    ) -> Result<Outcome<ActionInfo, C>, WorkbenchError> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let actions = workbench.code_actions(&params.path, offset, offset);
        let action = actions
            .get(params.index.map_or(0, ActionIndex::get))
            .ok_or_else(|| WorkbenchError::NoFix {
                path: params.path.clone(),
                offset,
            })?;
        let change = workbench.apply_action(action)?;
        Ok(Outcome::undoable(
            ActionInfo {
                title: action.title.clone(),
                code: action.code.as_str().to_owned(),
                path: action.edit.path.clone(),
            },
            TextStep::new(vec![change], Saved::Unsaved),
        ))
    }
}

/// `file.inlay_hints`: the parameter names before a file's call arguments.
pub(crate) struct InlayHints;

impl<C: HasWorkbench + 'static> Command<C> for InlayHints {
    const ID: &'static str = INLAY_HINTS;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists a file's inlay hints: the name of the parameter each \
        argument of a call is passed as.";
    type Params = SaveFileParams;
    type Output = Vec<qc_ide::ParameterHint>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: SaveFileParams,
    ) -> Result<Outcome<Vec<qc_ide::ParameterHint>, C>, WorkbenchError> {
        let hints = context.workbench().inlay_hints(&params.path);
        Ok(Outcome::outside_history(hints))
    }
}

/// `symbol.definition`: where a name is defined.
pub(crate) struct Definition;

impl<C: HasWorkbench + 'static> Command<C> for Definition {
    const ID: &'static str = DEFINITION;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Finds where the name at a place is defined.";
    type Params = AtParams;
    type Output = Option<Place>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: AtParams,
    ) -> Result<Outcome<Option<Place>, C>, Self::Error> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let place = workbench
            .definition(&params.path, offset)
            .map(|range| workbench.place(range));
        Ok(Outcome::unchanged(place))
    }
}

/// `symbol.references`: every declaration and use of a name.
pub(crate) struct References;

impl<C: HasWorkbench + 'static> Command<C> for References {
    const ID: &'static str = REFERENCES;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Finds every declaration and use of the name at a place, in \
        every file.";
    type Params = AtParams;
    type Output = Vec<Place>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: AtParams,
    ) -> Result<Outcome<Vec<Place>, C>, Self::Error> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let places = workbench
            .references(&params.path, offset)
            .into_iter()
            .map(|range| workbench.place(range))
            .collect();
        Ok(Outcome::unchanged(places))
    }
}

/// What `symbol.hover` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoverInfo {
    /// The name's span.
    pub place: Place,
    /// Its declaration, as written.
    pub declaration: String,
    /// The comment written with it, if any.
    pub docs: Option<String>,
}

/// `symbol.hover`: what a name is.
pub(crate) struct HoverCommand;

impl<C: HasWorkbench + 'static> Command<C> for HoverCommand {
    const ID: &'static str = HOVER;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Says what the name at a place is: its declaration and its \
        comment.";
    type Params = AtParams;
    type Output = Option<HoverInfo>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: AtParams,
    ) -> Result<Outcome<Option<HoverInfo>, C>, Self::Error> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let info = workbench
            .hover(&params.path, offset)
            .map(|hover| HoverInfo {
                place: workbench.place(hover.range),
                declaration: hover.declaration,
                docs: hover.docs,
            });
        Ok(Outcome::unchanged(info))
    }
}

/// One name `symbol.complete` offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The name.
    pub label: String,
    /// What it is.
    pub kind: CandidateKind,
    /// Its type or declaration.
    pub detail: String,
}

/// What a completion candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CandidateKind {
    /// A variable or constant.
    Global,
    /// A function.
    Function,
    /// A field.
    Field,
    /// A parameter.
    Parameter,
    /// A local.
    Local,
}

impl From<DefKind> for CandidateKind {
    fn from(kind: DefKind) -> Self {
        match kind {
            DefKind::Global => Self::Global,
            DefKind::Function => Self::Function,
            DefKind::Field => Self::Field,
            DefKind::Param => Self::Parameter,
            DefKind::Local => Self::Local,
        }
    }
}

/// `symbol.complete`: the names that may be written at a place.
pub(crate) struct Complete;

impl<C: HasWorkbench + 'static> Command<C> for Complete {
    const ID: &'static str = COMPLETE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists the names that may be written at a place.";
    type Params = AtParams;
    type Output = Vec<Candidate>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: AtParams,
    ) -> Result<Outcome<Vec<Candidate>, C>, Self::Error> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let candidates = workbench
            .completions(&params.path, offset)
            .into_iter()
            .map(|c| Candidate {
                label: c.label,
                kind: c.kind.into(),
                detail: c.detail,
            })
            .collect();
        Ok(Outcome::unchanged(candidates))
    }
}

/// The parameters of `symbol.rename`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameParams {
    /// The file.
    pub path: PathBuf,
    /// The byte offset of the name; `line` and `column` name it when absent.
    #[serde(default)]
    pub offset: Option<usize>,
    /// The line of the name, from 1, with `column`; `offset` names it when absent.
    #[serde(default)]
    pub line: Option<u32>,
    /// The column of the name, from 1, in characters, with `line`; `offset` names it when absent.
    #[serde(default)]
    pub column: Option<u32>,
    /// The new name.
    pub name: String,
}

impl RenameParams {
    /// Renames the name at byte `offset` of `path` to `name`.
    #[must_use]
    pub const fn at(path: PathBuf, offset: usize, name: String) -> Self {
        Self {
            path,
            offset: Some(offset),
            line: None,
            column: None,
            name,
        }
    }

    const fn spot(&self) -> Spot {
        Spot {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }
}

/// What `symbol.rename` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RenameDone {
    /// The files changed, unsaved.
    pub files: Vec<PathBuf>,
    /// What a map may still name by the old name, given only when one can: a function the
    /// project spawns entities with or a project map names, a field a spawn function reads
    /// as a key or a project map sets.
    pub caution: Option<String>,
}

/// `symbol.rename`: renames a name everywhere it is written.
pub(crate) struct RenameCommand;

impl<C: HasWorkbench + 'static> Command<C> for RenameCommand {
    const ID: &'static str = RENAME;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Renames the name at a place everywhere it is written, in the \
        editor's text of each file; nothing is saved.";
    type Params = RenameParams;
    type Output = RenameDone;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: RenameParams,
    ) -> Result<Outcome<RenameDone, C>, WorkbenchError> {
        let workbench = context.workbench();
        let offset = params.spot().offset_in(workbench, &params.path)?;
        let renamed = workbench.rename(&params.path, offset, &params.name)?;
        let done = RenameDone {
            files: renamed.changes.iter().map(|c| c.path.clone()).collect(),
            caution: renamed
                .caution
                .filter(|caution| workbench.map_may_name(caution, &params.name))
                .map(|caution| caution.to_string()),
        };
        Ok(Outcome::undoable(
            done,
            TextStep::new(renamed.changes, Saved::Unsaved),
        ))
    }
}
