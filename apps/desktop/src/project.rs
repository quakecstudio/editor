// SPDX-License-Identifier: GPL-3.0-or-later

//! The Project, Symbols and Problems panels (P2-19): the open project's files as a tree, the
//! open file's or the whole project's symbols, and every problem. Choosing a row asks for its
//! file to be opened at that place; the shell runs `file.open` for it, so the panels open a
//! file the way the palette and the agent do.
//!
//! What the panels list is `qs-workbench`'s, worked out when the project opened; a frame only
//! reads it. Every string comes from [`crate::strings`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, CollapsingHeader, RichText, ScrollArea, Ui};
use qs_workbench::{EntryKind, OpenFile, Problem, Severity, Symbol, SymbolKind, TreeEntry};

use crate::features::LeftAction;
use crate::icons::{self, Icon, Toggled};
use crate::strings::{Text, problem_file, severity_toggle};
use crate::theme::{Theme, Token};

/// A file to open at a byte offset: what choosing a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Jump {
    /// The file.
    pub(crate) path: PathBuf,
    /// Where the caret goes.
    pub(crate) offset: usize,
}

/// Which symbols the Symbols section lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SymbolScope {
    /// The open file's.
    #[default]
    File,
    /// The whole project's.
    Project,
}

/// How the tree draws its file rows: the open file selected, and an unsaved file marked `M` in
/// the colour of modified files.
pub(crate) struct Rows<'a> {
    /// The open file.
    pub(crate) open: Option<&'a Path>,
    /// Whether a file is unsaved.
    pub(crate) unsaved: &'a dyn Fn(&Path) -> bool,
    /// The mark's colour, `status.warn`.
    pub(crate) mark: egui::Color32,
    /// Whether a file has edits waiting for review (P7-18).
    pub(crate) review: &'a dyn Fn(&Path) -> bool,
    /// That mark's colour, the accent.
    pub(crate) review_mark: egui::Color32,
}

impl Rows<'_> {
    /// The Project section's tree: each directory a collapsible header, each file a row that opens
    /// it.
    pub(crate) fn tree_ui(&self, ui: &mut Ui, entries: &[TreeEntry]) -> Option<Jump> {
        let mut jump = None;
        self.level(ui, entries, &mut jump);
        jump
    }

    /// Draws `entries`, whose first is at the shallowest depth among them, recursing into each
    /// directory's entries.
    fn level(&self, ui: &mut Ui, entries: &[TreeEntry], jump: &mut Option<Jump>) {
        let mut rest = entries;
        while let Some((entry, after)) = rest.split_first() {
            let children = after
                .iter()
                .take_while(|child| child.depth > entry.depth)
                .count();
            let (inside, next) = after.split_at(children);
            match &entry.kind {
                EntryKind::Directory => {
                    let header = CollapsingHeader::new(Icon::Project.before(&entry.name))
                        .id_salt((entry.depth, entry.name.as_str(), inside.len()))
                        .default_open(true)
                        .show(ui, |ui| self.level(ui, inside, jump));
                    icons::mark(ui, &header.header_response, &entry.name, icons::ROW);
                }
                EntryKind::File(path) => {
                    let selected = if self.open == Some(path.as_path()) {
                        Toggled::On
                    } else {
                        Toggled::Off
                    };
                    let row = ui
                        .horizontal(|ui| {
                            let row = Icon::of_file(path).row(ui, selected, &entry.name);
                            // A screen reader hears the marks with the name.
                            let mut name = entry.name.clone();
                            if (self.unsaved)(path) {
                                ui.label(RichText::new(Text::ModifiedMark.get()).color(self.mark));
                                name = format!("{name} {}", Text::ModifiedMark.get());
                            }
                            if (self.review)(path) {
                                let mark = RichText::new(Text::ReviewMark.get());
                                ui.label(mark.color(self.review_mark));
                                name = format!("{name} {}", Text::ReviewMarkName.get());
                            }
                            if name != entry.name {
                                icons::mark(ui, &row, &name, icons::ROW);
                            }
                            row
                        })
                        .inner;
                    if row.clicked() {
                        *jump = Some(Jump {
                            path: path.clone(),
                            offset: 0,
                        });
                    }
                }
            }
            rest = next;
        }
    }
}

impl SymbolScope {
    /// The Symbols section: the scope's switch and its symbols, each a row that opens its
    /// definition.
    pub(crate) fn symbols_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        open: Option<&OpenFile>,
        project: &[Symbol],
        max_height: f32,
    ) -> Option<Jump> {
        ui.horizontal(|ui| {
            for (value, icon, name, detail) in [
                (
                    SymbolScope::File,
                    Icon::File,
                    Text::File,
                    Text::SymbolsOfFileHelp,
                ),
                (
                    SymbolScope::Project,
                    Icon::Project,
                    Text::SymbolsAll,
                    Text::SymbolsOfProjectHelp,
                ),
            ] {
                let state = if *self == value {
                    Toggled::On
                } else {
                    Toggled::Off
                };
                if icon.toggle(ui, state, name, detail).clicked() {
                    *self = value;
                }
            }
        });
        let symbols = match self {
            SymbolScope::File => open.map_or(&[][..], OpenFile::outline),
            SymbolScope::Project => project,
        };
        if symbols.is_empty() {
            ui.label(RichText::new(Text::NoSymbols.get()).color(theme.color(Token::TextMuted)));
            return None;
        }
        let mut jump = None;
        let row_height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt(*self)
            .max_height(max_height)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, symbols.len(), |ui, rows| {
                for symbol in symbols.get(rows).unwrap_or_default() {
                    // The kind is the row's icon, and its word the row's hover.
                    let response = kind_icon(symbol.kind)
                        .row(ui, Toggled::Off, &symbol.name)
                        .on_hover_text(kind(symbol.kind).get());
                    if response.clicked() {
                        jump = Some(Jump {
                            path: symbol.range.path.clone(),
                            offset: symbol.range.span.start,
                        });
                    }
                }
            });
        jump
    }
}

/// The icon of a symbol's kind.
const fn kind_icon(kind: SymbolKind) -> Icon {
    match kind {
        SymbolKind::Function => Icon::Function,
        SymbolKind::Field => Icon::Field,
        SymbolKind::Constant => Icon::Constant,
        SymbolKind::Global => Icon::Variable,
    }
}

/// The word for a symbol's kind.
const fn kind(kind: SymbolKind) -> Text {
    match kind {
        SymbolKind::Function => Text::SymbolFunction,
        SymbolKind::Field => Text::SymbolField,
        SymbolKind::Constant => Text::SymbolConstant,
        SymbolKind::Global => Text::SymbolGlobal,
    }
}

/// Which problems the Problems tab lists (L-175): the severities shown and a text each row
/// holds, as VS Code's Problems filter and Zed's warnings toggle choose them; and the files whose
/// problems are folded under their heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProblemFilter {
    /// Whether errors are listed.
    pub(crate) errors: Toggled,
    /// Whether warnings are listed.
    pub(crate) warnings: Toggled,
    /// Text each listed problem's code, message or path holds, without regard to case.
    pub(crate) text: String,
    /// The files whose problems are folded away.
    pub(crate) folded: BTreeSet<PathBuf>,
}

impl Default for ProblemFilter {
    fn default() -> Self {
        Self {
            errors: Toggled::On,
            warnings: Toggled::On,
            text: String::new(),
            folded: BTreeSet::new(),
        }
    }
}

/// One row of the Problems tab: a file's heading or one of its problems.
enum ProblemRow<'a> {
    /// A file's heading: its path and how many of its problems are listed.
    File(&'a Path, usize),
    /// A problem listed under its file's heading, which is open.
    Problem(&'a Problem),
}

impl ProblemFilter {
    /// The rows listed, grouped by file in the order `problems` has them, which is by path, as
    /// Zed's diagnostics group them: each file's heading, then its problems unless it is folded.
    fn rows<'a>(&self, problems: &'a [Problem], root: Option<&Path>) -> Vec<ProblemRow<'a>> {
        let needle = self.text.trim().to_lowercase();
        let mut groups: Vec<(&'a Path, Vec<&'a Problem>)> = Vec::new();
        for problem in problems {
            let shown = match problem.diagnostic.severity() {
                Severity::Error => self.errors,
                Severity::Warning => self.warnings,
            };
            let kept = shown == Toggled::On
                && (needle.is_empty()
                    || problem_text(problem, root).to_lowercase().contains(&needle));
            if !kept {
                continue;
            }
            match groups.last_mut() {
                Some((path, rows)) if *path == problem.path.as_path() => rows.push(problem),
                Some(_) | None => groups.push((problem.path.as_path(), vec![problem])),
            }
        }
        let mut rows = Vec::new();
        for (path, problems) in groups {
            rows.push(ProblemRow::File(path, problems.len()));
            if !self.folded.contains(path) {
                rows.extend(problems.into_iter().map(ProblemRow::Problem));
            }
        }
        rows
    }
}

impl Theme {
    /// The Problems tab: a filter by text and severity, then every problem it keeps, grouped
    /// by file under a heading that folds, each a row that opens its file at its span. `root`
    /// is the project directory, which the paths are shown under. Only the rows in view are
    /// laid out.
    pub(crate) fn problems_ui(
        &self,
        ui: &mut Ui,
        problems: &[Problem],
        root: Option<&Path>,
        filter: &mut ProblemFilter,
    ) -> Option<Jump> {
        if problems.is_empty() {
            ui.label(RichText::new(Text::NoProblems.get()).color(self.color(Token::TextMuted)));
            return None;
        }
        let (errors, warnings) = counts(problems);
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut filter.text)
                .hint_text(Text::FilterProblems.get())
                .desired_width(FILTER_WIDTH);
            ui.add(field).accessible_name(Text::FilterProblems.get());
            for (severity, count, shown) in [
                (Severity::Error, errors, &mut filter.errors),
                (Severity::Warning, warnings, &mut filter.warnings),
            ] {
                let label = severity_toggle(severity, count);
                if ui.selectable_label(*shown == Toggled::On, label).clicked() {
                    *shown = match *shown {
                        Toggled::On => Toggled::Off,
                        Toggled::Off => Toggled::On,
                    };
                }
            }
        });
        let rows = filter.rows(problems, root);
        if rows.is_empty() {
            ui.label(
                RichText::new(Text::NoProblemsMatch.get()).color(self.color(Token::TextMuted)),
            );
            return None;
        }
        let mut jump = None;
        let mut fold = None;
        let row_height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt(Text::Problems)
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows.len(), |ui, shown| {
                for row in rows.get(shown).unwrap_or_default() {
                    match row {
                        ProblemRow::File(path, count) => {
                            let heading = problem_file(&shown_path(path, root), *count);
                            let openness = if filter.folded.contains(*path) {
                                FOLDED
                            } else {
                                OPEN
                            };
                            let response = ui
                                .horizontal(|ui| {
                                    let (_, triangle) = ui.allocate_exact_size(
                                        egui::Vec2::splat(ui.spacing().icon_width),
                                        egui::Sense::click(),
                                    );
                                    egui::collapsing_header::paint_default_icon(
                                        ui, openness, &triangle,
                                    );
                                    let name =
                                        Button::new(RichText::new(&heading).strong()).frame(false);
                                    triangle | ui.add(name)
                                })
                                .inner;
                            if response.clicked() {
                                fold = Some(path.to_path_buf());
                            }
                        }
                        ProblemRow::Problem(problem) => {
                            let button =
                                Button::new(problem_label(self, problem, root)).frame(false);
                            let clicked = ui
                                .horizontal(|ui| {
                                    ui.add_space(ui.spacing().indent);
                                    ui.add(button).clicked()
                                })
                                .inner;
                            if clicked {
                                jump = Some(Jump {
                                    path: problem.path.clone(),
                                    offset: problem.diagnostic.span.start,
                                });
                            }
                        }
                    }
                }
            });
        if let Some(path) = fold
            && !filter.folded.remove(&path)
        {
            filter.folded.insert(path);
        }
        jump
    }
}

/// How open a file's heading draws its triangle in the Problems tab: open, or folded.
const OPEN: f32 = 1.0;
const FOLDED: f32 = 0.0;

/// The width of the Problems tab's filter field, in points.
const FILTER_WIDTH: f32 = 220.0;

/// `path` as the Problems tab and the multibuffer show it: under `root` with `/` on every OS, as
/// `progs.src` lists it, or the whole path when it is not under `root`.
pub(crate) fn shown_path(path: &Path, root: Option<&Path>) -> String {
    root.and_then(|root| path.strip_prefix(root).ok())
        .map_or_else(
            || path.display().to_string(),
            |below| {
                below
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            },
        )
}

/// A problem's row: its severity's icon, its code and message, then where it is, as
/// `file:line:column` under `root`, or the whole path when it is not under `root`.
pub fn problem_text(problem: &Problem, root: Option<&Path>) -> String {
    let icon = match problem.diagnostic.severity() {
        Severity::Error => Icon::Error,
        Severity::Warning => Icon::Warning,
    };
    let shown = shown_path(&problem.path, root);
    format!(
        "{} {} {}  {}:{}:{}",
        icon.char(),
        problem.diagnostic.code.as_str(),
        problem.diagnostic.message,
        shown,
        problem.location.line(),
        problem.location.column()
    )
}

/// [`problem_text`] in the severity's colour.
fn problem_label(theme: &Theme, problem: &Problem, root: Option<&Path>) -> RichText {
    let color = match problem.diagnostic.severity() {
        Severity::Error => theme.color(Token::StatusError),
        Severity::Warning => theme.color(Token::StatusWarn),
    };
    RichText::new(problem_text(problem, root)).color(color)
}

/// How many of `problems` are errors and how many warnings.
pub(crate) fn counts(problems: &[Problem]) -> (usize, usize) {
    let errors = problems
        .iter()
        .filter(|p| p.diagnostic.severity() == Severity::Error)
        .count();
    (errors, problems.len().saturating_sub(errors))
}

/// The project directory's name, the tree's heading.
pub(crate) fn root_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A recent project's row: its name, which opens it, and a button that takes it off the list
/// (L-143); what was clicked, if either.
pub(crate) fn recent_row(ui: &mut egui::Ui, folder: &Path) -> Option<LeftAction> {
    use crate::strings::Text;
    ui.horizontal(|ui| {
        let open = ui
            .add(egui::Button::new(root_name(folder)).frame_when_inactive(false))
            .on_hover_text(folder.to_string_lossy());
        let forget = ui
            .add(egui::Button::new(Text::Remove.get()).frame_when_inactive(false))
            .on_hover_text(Text::ForgetRecentHelp.get());
        if open.clicked() {
            Some(LeftAction::Open(folder.to_path_buf()))
        } else if forget.clicked() {
            Some(LeftAction::Forget(folder.to_path_buf()))
        } else {
            None
        }
    })
    .inner
}

mod feature;

pub(crate) use feature::ProjectFeature;

#[cfg(test)]
mod tests;
