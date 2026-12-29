// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller
// Copyright (C) 2026 QuakeC Studio contributors

//! What GMQCC's code generation reports of a function's blocks (GMQ-34): a statement no block
//! reaches, and the end of a function that returns a value reached with none. It generates the
//! functions in the order the program defines them and stops at the first that fails.

use crate::resolve::resolver::Resolver;
use std::collections::HashMap;

use qc_diag::{Code, Span};
use qc_preproc::{DeadCodeFolding, GmqccCodegen, GmqccReport, LogicJumps};
use qc_syntax::ast::BinaryOp;

use crate::cast::ConstType;
use crate::check::TypedBody;
use crate::intrinsic::Intrinsic;
use crate::resolve::types::MAX_TYPEDEF_DEPTH;
use crate::symbol::{DefId, FileId, Location};
use crate::tree::{Expr, IfTest, Kind, Node, NodeId, Outcome, Stmt, Tree};
use crate::ty::{SimpleType, Type};

/// A function GMQCC generates, in the order its parser made them (`parser->functions`).
#[derive(Clone, Copy, Debug)]
pub(in crate::resolve) enum Generated {
    /// A function the program defines with a body, in its compiled file.
    Body(DefId, FileId),
    /// An intrinsic, made where the program first names it (GMQ-33.1, GMQ-34.1).
    Intrinsic(Intrinsic, Location),
}

/// The block GMQCC's code goes to, as far as its end is concerned.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BlockName {
    /// The function's first block, `entry`, which the end reports as reached however it is.
    Entry,
    /// A block `makeLabel` names with nothing, as it does with no `-dump` option.
    Unnamed,
    /// A label's block, named as the label is.
    Label(String),
}

/// Whether a block ends with a jump or a return (`m_final`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Open,
    Final,
}

/// Whether any jump goes to a block (`m_entries`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entered {
    No,
    Yes,
}

impl Entered {
    const fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::No, Self::No) => Self::No,
            _ => Self::Yes,
        }
    }
}

/// The block the next statement's code goes to.
#[derive(Clone, Debug)]
struct Block {
    name: BlockName,
    ended: Ended,
    entered: Entered,
}

impl Block {
    /// A block a jump goes to, as each branch, loop part and merge is.
    const fn jumped_to() -> Self {
        Self {
            name: BlockName::Unnamed,
            ended: Ended::Open,
            entered: Entered::Yes,
        }
    }
}

/// What generating one function found, in order.
#[derive(Debug, PartialEq, Eq)]
enum Finding {
    /// "unreachable statement", at the statement in that file.
    Unreachable(FileId, Span),
    /// "control reaches end of non-void function (`NAME`) via LABEL".
    EndReached(String),
}

/// GMQ-34.2 to GMQ-34.5: one function's code, block by block.
struct Blocks<'t> {
    tree: &'t Tree,
    /// The file `tree` is in.
    file: FileId,
    options: GmqccCodegen,
    block: Block,
    /// For each loop and switch a statement is in, whether a `break` left it.
    breaks: Vec<Entered>,
    /// The labels each `goto` made names.
    gotos: Vec<String>,
    findings: Vec<Finding>,
}

impl<'t> Blocks<'t> {
    /// GMQ-34.2: the statements of the function's bodies, from the `entry` block, an
    /// `[[accumulate]]` body's going on from the end of the one before; and what its end
    /// reports: reached with no `return` and no `return =` (`m_return_value`) in a function that
    /// returns a value, when the last block is `entry` or a jump goes to it.
    fn generate(
        bodies: &[(FileId, &'t Tree)],
        options: GmqccCodegen,
        value: Returns,
    ) -> Vec<Finding> {
        let Some(&(file, first)) = bodies.first() else {
            return Vec::new();
        };
        let mut blocks = Self {
            tree: first,
            file,
            options,
            block: Block {
                name: BlockName::Entry,
                ended: Ended::Open,
                entered: Entered::No,
            },
            breaks: Vec::new(),
            gotos: Vec::new(),
            findings: Vec::new(),
        };
        let mut returns_set = false;
        for &(file, tree) in bodies {
            blocks.tree = tree;
            blocks.file = file;
            blocks.statements(tree.statements());
            returns_set |= tree.assigns_return();
        }
        if value == Returns::Value && !returns_set && blocks.block.ended == Ended::Open {
            let entered = match &blocks.block.name {
                BlockName::Entry => Entered::Yes,
                BlockName::Label(name) if blocks.gotos.contains(name) => Entered::Yes,
                BlockName::Label(_) | BlockName::Unnamed => blocks.block.entered,
            };
            if entered == Entered::Yes {
                let label = match &blocks.block.name {
                    BlockName::Entry => "entry".to_owned(),
                    BlockName::Unnamed => String::new(),
                    BlockName::Label(name) => name.clone(),
                };
                blocks.findings.push(Finding::EndReached(label));
            }
        }
        blocks.findings
    }

    fn node(&self, id: NodeId) -> Option<&'t Node> {
        self.tree.node(id)
    }

    /// `ast_block::codegen`: each statement, but one after a block's end that starts no label,
    /// which is "unreachable statement" and made of nothing. A statement that makes no
    /// expression, `;`, a local whose value is not stored or a block of none, is no statement
    /// of the block's.
    fn statements(&mut self, ids: &[NodeId]) {
        for &id in ids {
            let Some(node) = self.node(id) else { continue };
            if !self.expresses(node) {
                continue;
            }
            // Each local given a value is an expression of its own, a store.
            if node.kind == Kind::Stmt(Stmt::Local) {
                let tree = self.tree;
                for local in node.children.iter().filter_map(|&id| tree.node(id)) {
                    if !matches!(local.kind, Kind::Local(init) if init.is_stored()) {
                        continue;
                    }
                    if self.block.ended == Ended::Final {
                        self.findings
                            .push(Finding::Unreachable(self.file, node.span));
                    } else {
                        self.expressions(&local.children);
                    }
                }
                continue;
            }
            if self.block.ended == Ended::Final && !self.starts_a_label(node) {
                self.findings
                    .push(Finding::Unreachable(self.file, node.span));
                continue;
            }
            self.statement(node);
        }
    }

    /// Whether the statement makes an expression of its block's (`m_exprs`).
    fn expresses(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Stmt(Stmt::Empty) => false,
            Kind::Stmt(Stmt::Local) => node.children.iter().any(|&id| {
                self.node(id).is_some_and(
                    |local| matches!(local.kind, Kind::Local(init) if init.is_stored()),
                )
            }),
            Kind::Stmt(Stmt::Block) => node
                .children
                .iter()
                .any(|&id| self.node(id).is_some_and(|child| self.expresses(child))),
            _ => true,
        }
    }

    /// `starts_a_label`: a label, or a block whose first expression starts one.
    fn starts_a_label(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Stmt(Stmt::Label) => true,
            Kind::Stmt(Stmt::Block) => node
                .children
                .iter()
                .filter_map(|&id| self.node(id))
                .find(|child| self.expresses(child))
                .is_some_and(|first| self.starts_a_label(first)),
            _ => false,
        }
    }

    /// One statement's code.
    fn statement(&mut self, node: &'t Node) {
        let Kind::Stmt(stmt) = node.kind else {
            self.expression(node);
            return;
        };
        match stmt {
            Stmt::Block => self.statements(&node.children),
            Stmt::Return | Stmt::Exit => {
                self.expressions(&node.children);
                self.block.ended = Ended::Final;
            }
            Stmt::Break => {
                if let Some(left) = self.breaks.last_mut() {
                    *left = Entered::Yes;
                }
                self.block.ended = Ended::Final;
            }
            Stmt::Continue => self.block.ended = Ended::Final,
            Stmt::Goto => {
                if let Some(name) = self.tree.label(node) {
                    self.gotos.push(name.to_owned());
                }
                self.block.ended = Ended::Final;
            }
            // `ast_label::codegen`: a block of its own, which the one before jumps to when it
            // has not ended.
            Stmt::Label => {
                let entered = match self.block.ended {
                    Ended::Open => Entered::Yes,
                    Ended::Final => Entered::No,
                };
                self.block = Block {
                    name: BlockName::Label(self.tree.label(node).unwrap_or_default().to_owned()),
                    ended: Ended::Open,
                    entered,
                };
            }
            Stmt::If(test) => self.if_stmt(node, test),
            Stmt::While(_) => {
                if let [condition, body] = node.children.as_slice() {
                    self.looped(Some(*condition), None, *body, None);
                }
            }
            Stmt::Do(_) => {
                if let [body, condition] = node.children.as_slice() {
                    self.looped(None, None, *body, Some(*condition));
                }
            }
            Stmt::For => {
                if let [init, condition, step, body] = node.children.as_slice() {
                    self.for_stmt(*init, *condition, *step, *body);
                }
            }
            Stmt::Loop => {
                if let [body] = node.children.as_slice() {
                    self.looped(None, None, *body, None);
                }
            }
            Stmt::Switch => self.switch(node),
            Stmt::Local
            | Stmt::Expr
            | Stmt::ReturnSet
            | Stmt::State
            | Stmt::Thinktime
            | Stmt::Extern
            | Stmt::Using
            | Stmt::Asm
            | Stmt::Case
            | Stmt::Empty => self.expressions(&node.children),
        }
    }

    fn expressions(&mut self, ids: &[NodeId]) {
        for &id in ids {
            if let Some(node) = self.node(id) {
                self.expression(node);
            }
        }
    }

    /// An expression's code: GMQ-34.4, a `?:` and, with logic jumps, `&&` and `||` end in a
    /// block a jump goes to; a constant makes no code.
    fn expression(&mut self, node: &'t Node) {
        if node.typed.constant.is_some() {
            return;
        }
        match node.kind {
            Kind::Expr(Expr::Ternary) => {
                if let [condition, then, otherwise] = node.children.as_slice() {
                    match self.folded(*condition) {
                        Some(Truth::True) => self.expressions(&[*then]),
                        Some(Truth::False) => self.expressions(&[*otherwise]),
                        None => {
                            self.expressions(&node.children);
                            self.block = Block::jumped_to();
                        }
                    }
                }
            }
            Kind::Expr(Expr::Binary(Some(BinaryOp::And | BinaryOp::Or)))
                if self.options.logic_jumps == LogicJumps::On =>
            {
                self.expressions(&node.children);
                self.block = Block::jumped_to();
            }
            _ => self.expressions(&node.children),
        }
    }

    /// GMQ-34.3: `fold::cond`, with `-Oconst-fold-dce`, of a condition that is a constant float:
    /// which way it goes.
    fn folded(&self, condition: NodeId) -> Option<Truth> {
        if self.options.dead_code_folding == DeadCodeFolding::Off {
            return None;
        }
        let constant = self.node(condition)?.typed.constant?;
        (constant.const_type() == ConstType::Float).then(|| {
            if constant.truth() {
                Truth::True
            } else {
                Truth::False
            }
        })
    }

    /// `ast_ifthen::codegen`: a folded condition makes the branch it takes, or nothing; else each
    /// branch is a block of its own, and the code after them a block they jump to unless both
    /// are there and both end.
    fn if_stmt(&mut self, node: &'t Node, test: IfTest) {
        let (condition, then, otherwise) = match node.children.as_slice() {
            [condition, then] => (*condition, *then, None),
            [condition, then, otherwise] => (*condition, *then, Some(*otherwise)),
            _ => return,
        };
        let present = |id: NodeId| {
            self.node(id)
                .filter(|branch| branch.kind != Kind::Stmt(Stmt::Empty))
                .map(|_| id)
        };
        let then = present(then);
        let otherwise = otherwise.and_then(present);
        if let Some(truth) = self.folded(condition) {
            let taken = match (truth, test.outcome()) {
                (Truth::True, Outcome::Holds) | (Truth::False, Outcome::Fails) => then,
                (Truth::False, Outcome::Holds) | (Truth::True, Outcome::Fails) => otherwise,
            };
            if let Some(branch) = taken.and_then(|id| self.node(id)) {
                self.statement(branch);
            }
            return;
        }
        if let Some(condition) = self.node(condition) {
            self.expression(condition);
        }
        let mut ends = Vec::new();
        for branch in [then, otherwise] {
            let Some(branch) = branch.and_then(|id| self.node(id)) else {
                ends.push(Ended::Open);
                continue;
            };
            self.block = Block::jumped_to();
            self.statement(branch);
            ends.push(self.block.ended);
        }
        if ends.contains(&Ended::Open) {
            self.block = Block::jumped_to();
        }
    }

    /// `for (init; condition; step) body`: the initialisers in the block before, then the loop.
    fn for_stmt(&mut self, init: NodeId, condition: NodeId, step: NodeId, body: NodeId) {
        if let Some(init) = self.node(init) {
            self.expressions(&init.children);
        }
        let condition = self
            .node(condition)
            .filter(|clause| !clause.children.is_empty())
            .map(|_| condition);
        self.looped(condition, Some(step), body, None);
    }

    /// GMQ-34.5: `ast_loop::codegen`: each part a block of its own, and the code after it the
    /// block `after_loop`, which a jump goes to from a condition before or after the body,
    /// constant or not, or from a `break`.
    fn looped(
        &mut self,
        before: Option<NodeId>,
        step: Option<NodeId>,
        body: NodeId,
        after: Option<NodeId>,
    ) {
        self.breaks.push(Entered::No);
        for part in [before, Some(body), after, step].into_iter().flatten() {
            self.block = Block::jumped_to();
            let Some(node) = self.node(part) else {
                continue;
            };
            if part == body {
                self.statement(node);
            } else if matches!(node.kind, Kind::Clause(_)) {
                self.expressions(&node.children);
            } else {
                self.expression(node);
            }
        }
        let left = self.breaks.pop().unwrap_or(Entered::No);
        let tested = if before.is_some() || after.is_some() {
            Entered::Yes
        } else {
            Entered::No
        };
        self.block = Block {
            name: BlockName::Unnamed,
            ended: Ended::Open,
            entered: tested.or(left),
        };
    }

    /// GMQ-34.5: `ast_switch::codegen`. With no case it makes nothing but its operand. Else each
    /// case is a block of its own, the default's code goes after the last case's test, and the
    /// code after the switch is `after_switch`, which a jump goes to from a `break`, from the
    /// end of the last case after the default when it does not end, and from the end of the
    /// default's code, or of the last test when there is no default, unless a case follows the
    /// default, which its end falls to.
    fn switch(&mut self, node: &'t Node) {
        let [scrutinee, body @ ..] = node.children.as_slice() else {
            return;
        };
        if let Some(scrutinee) = self.node(*scrutinee) {
            self.expression(scrutinee);
        }
        let mut cases: Vec<(&'t Node, Vec<NodeId>)> = Vec::new();
        for &id in body {
            let Some(child) = self.node(id) else { continue };
            if child.kind == Kind::Stmt(Stmt::Case) {
                cases.push((child, Vec::new()));
            } else if let Some((_, code)) = cases.last_mut() {
                code.push(id);
            }
        }
        if cases.is_empty() {
            return;
        }
        self.breaks.push(Entered::No);
        let mut fallen = Entered::No;
        let mut last_case: Option<Ended> = None;
        let mut default: Option<(&'t Node, Vec<NodeId>)> = None;
        let mut followed = false;
        for (case, code) in cases {
            if case.children.is_empty() {
                last_case = None;
                default = Some((case, code));
                continue;
            }
            if default.is_some() {
                followed = true;
            }
            self.expressions(&case.children);
            self.block = Block::jumped_to();
            self.statements(&code);
            last_case = Some(self.block.ended);
        }
        if last_case == Some(Ended::Open) {
            fallen = Entered::Yes;
        }
        self.block = Block::jumped_to();
        if let Some((_, code)) = default {
            self.statements(&code);
            if followed {
                self.block.ended = Ended::Final;
            }
        }
        if self.block.ended == Ended::Open {
            fallen = Entered::Yes;
        }
        let left = self.breaks.pop().unwrap_or(Entered::No);
        self.block = Block {
            name: BlockName::Unnamed,
            ended: Ended::Open,
            entered: fallen.or(left),
        };
    }
}

/// Which way a constant condition goes.
#[derive(Clone, Copy)]
enum Truth {
    True,
    False,
}

/// Whether a function returns a value, which its end must give.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Returns {
    Void,
    Value,
}

/// Where a function's findings are reported.
#[derive(Clone, Copy)]
enum Reported {
    /// At its own places: its definition, and each statement where it is.
    Own,
    /// All at one place: an intrinsic's, where the program first names it (GMQ-33.8).
    At(Location),
}

/// How generating a function ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Generation {
    Done,
    Failed,
}

impl Resolver<'_> {
    /// GMQ-34.1: under GMQCC, with no error found before, each function generated in the order
    /// the program made them, its findings reported as the command line has them; an error that
    /// bails stops the function, "failed to generate function NAME", and every one after it.
    pub(in crate::resolve) fn generate_functions(&mut self) {
        if !self.profile.gmqcc() {
            return;
        }
        let options = self.gmqcc.codegen;
        let erred = self.index.diagnostics.iter().any(|d| {
            d.diagnostic.is_error()
                && !(d.diagnostic.code == Code::E0386
                    && options.missing_return_values == GmqccReport::Werror)
        });
        if erred {
            return;
        }
        let generation = std::mem::take(&mut self.gmqcc.generated);
        let mut files: HashMap<DefId, Vec<FileId>> = HashMap::new();
        for generated in &generation {
            if let Generated::Body(def, file) = *generated {
                files.entry(def).or_default().push(file);
            }
        }
        let mut earlier: HashMap<DefId, Vec<usize>> = HashMap::new();
        for (at, &(owner, _)) in self.index.earlier_bodies.iter().enumerate() {
            earlier.entry(owner).or_default().push(at);
        }
        for &generated in &generation {
            let outcome = match generated {
                Generated::Body(def, _) => match files.remove(&def) {
                    Some(files) => {
                        let earlier = earlier.get(&def).map_or(&[][..], Vec::as_slice);
                        self.generate_body(def, &files, earlier, Reported::Own)
                    }
                    // An `[[accumulate]]` body adds to the function its first body made, and an
                    // intrinsic's body is made where the program first names it.
                    None => Generation::Done,
                },
                Generated::Intrinsic(intrinsic, location) => {
                    let def = self.intrinsic_def(intrinsic);
                    match def.and_then(|def| Some((def, files.remove(&def)?))) {
                        Some((def, files)) => {
                            let earlier = earlier.get(&def).map_or(&[][..], Vec::as_slice);
                            self.generate_body(def, &files, earlier, Reported::At(location))
                        }
                        None => Generation::Done,
                    }
                }
            };
            if outcome == Generation::Failed {
                return;
            }
        }
    }

    /// Generates the function `def`, whose bodies are in `files`, in order: those of
    /// `earlier_bodies` at `earlier`, then its last; each finding reported where `reported`
    /// says.
    fn generate_body(
        &mut self,
        def: DefId,
        files: &[FileId],
        earlier: &[usize],
        reported: Reported,
    ) -> Generation {
        let Some(definition) = self.index.def(def) else {
            return Generation::Done;
        };
        let name = definition.name.clone();
        let location = match reported {
            Reported::Own => definition.location,
            Reported::At(location) => location,
        };
        let returns = match &definition.ty {
            Type::Function(function) => {
                match self.resolved_deep(&function.ret, MAX_TYPEDEF_DEPTH) {
                    Type::Simple(SimpleType::Void) | Type::Unknown => Returns::Void,
                    _ => Returns::Value,
                }
            }
            _ => Returns::Void,
        };
        let bodies: Vec<(FileId, &Tree)> = earlier
            .iter()
            .filter_map(|&at| self.index.earlier_bodies.get(at))
            .map(|(_, body)| body)
            .chain(self.index.bodies.get(&def))
            .map(TypedBody::tree)
            .zip(files)
            .map(|(tree, &file)| (file, tree))
            .collect();
        let findings = Blocks::generate(&bodies, self.gmqcc.codegen, returns);
        for finding in findings {
            let (report, codes, at, message) = match finding {
                Finding::Unreachable(file, span) => (
                    self.gmqcc.codegen.unreachable_code,
                    (Code::E0387, Code::W0326),
                    match reported {
                        Reported::Own => self.at(file, span),
                        Reported::At(location) => location,
                    },
                    "unreachable statement".to_owned(),
                ),
                Finding::EndReached(label) => (
                    self.gmqcc.codegen.missing_return_values,
                    (Code::E0385, Code::W0324),
                    location,
                    format!("control reaches end of non-void function (`{name}`) via {label}"),
                ),
            };
            if self.gmqcc_report(report, codes, at, message) == Generation::Failed {
                let message = format!("failed to generate function {name}");
                self.report(Code::E0384, location, message);
                return Generation::Failed;
            }
        }
        Generation::Done
    }

    /// GMQ-34.1: `compile_warning`: nothing for a warning that is off, the warning's code for
    /// one, the error's for an error, which fails what found it when it bails.
    fn gmqcc_report(
        &mut self,
        report: GmqccReport,
        (error, warning): (Code, Code),
        location: Location,
        message: String,
    ) -> Generation {
        match report {
            GmqccReport::Off => Generation::Done,
            GmqccReport::Warning => {
                self.report(warning, location, message);
                Generation::Done
            }
            GmqccReport::Werror => {
                self.report(error, location, message);
                Generation::Done
            }
            GmqccReport::Error => {
                self.report(error, location, message);
                Generation::Failed
            }
        }
    }
}
