// SPDX-License-Identifier: GPL-3.0-or-later

//! The typed tree of a function body: each statement and expression the checker read, in the
//! order it read them, with what it decided of each (ADR-0032).
//!
//! The tree is the model's account of a body for the code generator, which reads it in place of
//! the syntax: a node has its kind, its span, its children in source order, and, for an
//! expression, its type, the constant it is when the model knows its value, the definition a
//! name resolves to and the opcode `QCC_PR_ChooseOpcode` picked for it. The operators are the
//! syntax's own enums, re-exported here so the code generator names them through the model.

use std::collections::HashMap;

use qc_diag::Span;
use qc_preproc::{CompilerFlags, FrameRate};
use qc_progs::{Op, OpcodeTarget};
use qc_syntax::SyntaxKind;
use qc_syntax::ast::{self, AstNode as _};

pub use crate::cast::ConstType;
pub use crate::check::constant::Constant;
pub use qc_syntax::ast::{BinaryOp, UnaryOp};

use crate::symbol::DefId;
use crate::ty::Type;

/// A node of a [`Tree`], its index among the tree's nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

/// A statement of a body, by its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stmt {
    /// `{ ... }`.
    Block,
    /// `case e:` or `default:` (FTEF-16.16).
    Case,
    /// `e;`.
    Expr,
    /// `return e;`.
    Return,
    /// `return = e;`, which sets the value the function returns (FTEF-18.7).
    ReturnSet,
    /// `if (c) s else s`, and `if not (c)` and `if !(c)`, which act when `c` fails.
    If(IfTest),
    /// `while (c) s`, and `until (c) s`, which loops while `c` fails.
    While(Outcome),
    /// `do s while (c);`, and `do s until (c);`, which loops while `c` fails.
    Do(Outcome),
    /// `loop s` (FTEF-35.8).
    Loop,
    /// `for (i; c; s) s` (FTE-2).
    For,
    /// `switch (e) { ... }` (FTE-3).
    Switch,
    /// A statement of local definitions.
    Local,
    /// `break;`.
    Break,
    /// `continue;`.
    Continue,
    /// `name:` or `:name` (FTEF-18.23).
    Label,
    /// `goto name;`.
    Goto,
    /// `;` alone (FTE-21.5).
    Empty,
    /// `__exit;` (FTEF-35.8).
    Exit,
    /// An `extern` block of local definitions (FTEF-21.17).
    Extern,
    /// `state [frame, think];`.
    State,
    /// `thinktime e : t;`.
    Thinktime,
    /// `using`.
    Using,
    /// `asm` (FTEF-18.24).
    Asm,
}

impl Stmt {
    /// The kind of `stmt`.
    #[must_use]
    pub fn of(stmt: &ast::Stmt) -> Self {
        match stmt {
            ast::Stmt::Block(_) => Self::Block,
            ast::Stmt::Case(_) => Self::Case,
            ast::Stmt::Expr(_) => Self::Expr,
            ast::Stmt::Return(s) if s.sets() => Self::ReturnSet,
            ast::Stmt::Return(_) => Self::Return,
            ast::Stmt::If(s) => Self::If(match s.negation() {
                Some(ast::Negation::Not) => IfTest::Not,
                Some(ast::Negation::Bang) => IfTest::Bang,
                None => IfTest::Holds,
            }),
            ast::Stmt::While(s) if s.until() => Self::While(Outcome::Fails),
            ast::Stmt::While(_) => Self::While(Outcome::Holds),
            ast::Stmt::Do(s) if s.until() => Self::Do(Outcome::Fails),
            ast::Stmt::Do(_) => Self::Do(Outcome::Holds),
            ast::Stmt::Loop(_) => Self::Loop,
            ast::Stmt::For(_) => Self::For,
            ast::Stmt::Switch(_) => Self::Switch,
            ast::Stmt::Local(_) => Self::Local,
            ast::Stmt::Break(_) => Self::Break,
            ast::Stmt::Continue(_) => Self::Continue,
            ast::Stmt::Label(_) => Self::Label,
            ast::Stmt::Goto(_) => Self::Goto,
            ast::Stmt::Empty(_) => Self::Empty,
            ast::Stmt::Exit(_) => Self::Exit,
            ast::Stmt::Extern(_) => Self::Extern,
            ast::Stmt::State(_) => Self::State,
            ast::Stmt::Thinktime(_) => Self::Thinktime,
            ast::Stmt::Using(_) => Self::Using,
            ast::Stmt::Asm(_) => Self::Asm,
        }
    }
}

/// How an `if` tests its condition (FTEF-34.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IfTest {
    /// `if (c)`, which acts when `c` holds.
    Holds,
    /// `if not (c)`, which acts when `c` fails.
    Not,
    /// `if !(c)`, which acts when `c` fails: a float's or a string's `!c` is tested as `if`
    /// tests a condition, any other's as `if not` does.
    Bang,
}

impl IfTest {
    /// The outcome of its condition the `if` acts on.
    #[must_use]
    pub const fn outcome(self) -> Outcome {
        match self {
            Self::Holds => Outcome::Holds,
            Self::Not | Self::Bang => Outcome::Fails,
        }
    }
}

/// The outcome of its condition a conditional statement acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// When the condition holds: `if`, `while`, `do ... while`.
    Holds,
    /// When it fails: `if not`, `if !`, `until`, `do ... until`.
    Fails,
}

/// Which way a postfix operator steps its operand (FTE-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// `e++`.
    Increment,
    /// `e--`.
    Decrement,
}

/// An expression of a body, by its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Expr {
    /// A literal.
    Literal,
    /// A name.
    Name,
    /// `prior` in a `__wrap` body, which no definition names: the function it wraps
    /// (FTEF-15.11).
    Prior,
    /// `(e)`.
    Paren,
    /// `a OP b` of an operator that is not an assignment.
    Binary(Option<BinaryOp>),
    /// `a = b` and the compound assignments.
    Assign(BinaryOp),
    /// `e++` or `e--` (FTE-5).
    Postfix(Step),
    /// `e.f`.
    Member,
    /// `!e`.
    Not,
    /// `c ? a : b` (FTE-8).
    Ternary,
    /// `-e`, `+e` or `~e` (FTE-19.4).
    Unary(Option<UnaryOp>),
    /// `(type) e` (FTE-19.6).
    Cast,
    /// `[x, y, z]` (FTEF-16.3).
    Vector,
    /// `sizeof` (FTEF-18.12).
    Sizeof,
    /// The intrinsic `_length(e)` (FTEF-30.11).
    Length,
    /// The intrinsic `autocvar(NAME, default)`, whose value is the `autocvar_NAME` global its
    /// node's definition is (FTEF-32.12).
    Autocvar,
    /// `spawn(Class)` (FTEF-9.23): its definition `spawnfunc_Class`, called with the new entity
    /// as its helper, `self`; its callee the name `spawn`.
    Spawn,
    /// The intrinsic `va_arg(index, TYPE)` or `...(index, TYPE)`, of the type written: its
    /// children the callee and the index (FTEF-32.36).
    VaArg,
    /// `e[i]` (FTE-13).
    Index,
    /// `f(args)`.
    Call,
    /// An argument left empty, `f(a, , b)`, which takes its parameter's default (FTE-18.7).
    Empty,
    /// `{ ... }` inside a local's braces, a struct member's, an array's element's or a
    /// vector's own (FTE-14.10), its parts its children.
    Braces,
    /// `.name = part` in a struct's braces, the member's name its `member`, the part its child
    /// (FTE-14.10).
    Designated,
}

impl Expr {
    /// The kind of `expr`; `assign` is whether its operator is an assignment, and `length`
    /// whether it is the intrinsic `_length`, which the checker decides.
    #[must_use]
    pub fn of(expr: &ast::Expr, assign: Assignment, length: Intrinsic) -> Self {
        match expr {
            ast::Expr::Literal(_) => Self::Literal,
            ast::Expr::Name(_) => Self::Name,
            ast::Expr::Paren(_) => Self::Paren,
            ast::Expr::Binary(binary) => match (binary.op(), assign) {
                (Some(op), Assignment::Assigns) => Self::Assign(op),
                (op, Assignment::Assigns | Assignment::Not) => Self::Binary(op),
            },
            ast::Expr::Postfix(postfix) => {
                let increment = postfix
                    .syntax()
                    .child_tokens()
                    .any(|t| t.kind() == SyntaxKind::PlusPlus);
                Self::Postfix(if increment {
                    Step::Increment
                } else {
                    Step::Decrement
                })
            }
            ast::Expr::Field(_) => Self::Member,
            ast::Expr::Not(_) => Self::Not,
            ast::Expr::Ternary(_) => Self::Ternary,
            // GMQ-28.1: GMQCC's `_length e` is the length FTEQCC's `_length(e)` is.
            ast::Expr::Unary(unary) if unary.op() == Some(UnaryOp::Length) => Self::Length,
            ast::Expr::Unary(unary) => Self::Unary(unary.op()),
            ast::Expr::Cast(_) => Self::Cast,
            ast::Expr::Vector(_) => Self::Vector,
            ast::Expr::Sizeof(_) => Self::Sizeof,
            ast::Expr::Call(_) if length == Intrinsic::Length => Self::Length,
            ast::Expr::Call(_) if length == Intrinsic::Autocvar => Self::Autocvar,
            ast::Expr::Call(_) if length == Intrinsic::Spawn => Self::Spawn,
            ast::Expr::Call(_) if length == Intrinsic::VaArg => Self::VaArg,
            ast::Expr::Index(_) => Self::Index,
            ast::Expr::Call(_) => Self::Call,
        }
    }
}

/// Whether a binary expression's operator is an assignment, as the checker reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assignment {
    /// `=` or a compound assignment.
    Assigns,
    /// Any other operator.
    Not,
}

/// Whether a call is the intrinsic `_length` (FTEF-30.11), `autocvar` (FTEF-32.12) or
/// `spawn(Class)` (FTEF-9.23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intrinsic {
    /// `_length(e)`, its callee the name `_length` with no definition.
    Length,
    /// `autocvar(NAME, default)`, whose value is a global.
    Autocvar,
    /// `spawn(Class)` in a function, which calls `spawnfunc_Class` with the new entity as
    /// `self`.
    Spawn,
    /// `va_arg(index, TYPE)` or `...(index, TYPE)` (FTEF-32.36).
    VaArg,
    /// Any other call.
    Not,
}

/// What the check recorded of `expr` in `records`, its opcode or its helper: a binary
/// operator's by its token's span, as both checkers record it, any other's by the
/// expression's.
pub(crate) fn recorded_at<T: Copy>(
    expr: &ast::Expr,
    records: &HashMap<(usize, usize), T>,
) -> Option<T> {
    let span = expr.syntax().span();
    let token = match expr {
        ast::Expr::Binary(binary) => binary.op_token().map(|token| token.span()),
        _ => None,
    };
    token
        .and_then(|at| records.get(&(at.start, at.end)))
        .or_else(|| records.get(&(span.start, span.end)))
        .copied()
}

/// How a local's declarator is initialised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Init {
    /// `local float x;`.
    Absent,
    /// `local float x = 1;`: a value the code generator writes as the local's initial words.
    Value,
    /// `local float x = y;` under FTEQCC: a value stored to the local as the function runs, of
    /// the local's own type, which is no array.
    Stored,
    /// A nested function's body, `void() f = { ... };` (FTEF-18.2).
    Body,
    /// A `static` local's nested function body, `static void() f = { ... };` (FTEF-18.2).
    StaticBody,
    /// A struct's or a union's value of its own type, copied to the local word by word
    /// (FTE-14.9).
    Copied,
    /// Any other initialiser: an aggregate's braces, a builtin's number, or a value the check
    /// does not follow.
    Other,
}

impl Init {
    /// Whether the value is stored to the local as the function runs, an expression of its
    /// block's: not when there is none, nor a `const` local's constant or a `static` local's
    /// value, which is its initial value (`parse_variable`, GMQ-34.7).
    #[must_use]
    pub const fn is_stored(self) -> bool {
        !matches!(self, Self::Absent | Self::Value | Self::StaticBody)
    }
}

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A statement.
    Stmt(Stmt),
    /// An expression.
    Expr(Expr),
    /// A local a [`Stmt::Local`] declares, the definition its node's `def` is.
    Local(Init),
    /// A clause of a [`Stmt::For`], holding its expressions and locals in order; a `for`
    /// has one of each, the body after them.
    Clause(Clause),
    /// A frame cycle, `[++ first .. last]`, in a [`Stmt::State`]: its frames, then the names
    /// an emulated one reads (FTEF-18.43).
    Cycle(Animated),
}

/// The opcode a state sets its frame with: `OP_STATE` of `frame`, or `OP_WSTATE` of
/// `weaponframe`, which no engine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Animated {
    /// `frame`, by `OP_STATE`.
    Frame,
    /// `weaponframe`, by `OP_WSTATE`.
    WeaponFrame,
}

impl Animated {
    /// The field the cycle reads and the state sets.
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::WeaponFrame => "weaponframe",
        }
    }
}

/// Which clause of `for (init; condition; step)` a [`Kind::Clause`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clause {
    /// What runs once before the loop.
    Init,
    /// What is tested before each pass; the last expression is the test.
    Condition,
    /// What runs after each pass.
    Step,
}

/// What the checker decided of an expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// Its type; `None` when a fatal error ended its statement before it had one.
    pub ty: Option<Type>,
    /// The constant it is, when the model knows its value.
    pub constant: Option<Constant>,
    /// The definition a name resolves to, and a member's the name selecting it does.
    pub def: Option<DefId>,
    /// The opcode `QCC_PR_ChooseOpcode` picked for it.
    pub opcode: Option<Op>,
    /// A string literal's bytes, as the lexer reads them.
    pub string: Option<Vec<u8>>,
    /// The name a `.` selects a member by: a struct's or union's member, or an entity's
    /// field, which [`Typed::def`] then also is.
    pub member: Option<String>,
    /// The basic type of its value as the checker reads it (FTEF-23.3).
    pub etype: Option<crate::Etype>,
    /// The helper function called for an operator or a conversion the target lacks, here or
    /// on a value stored here (FTE-19.11); of a method a call reads, `self`, which the call
    /// sets to the method's object (FTEF-9.26).
    pub helper: Option<DefId>,
    /// The bitfield a struct's member is, read and stored by its bits in its word (FTEF-6.15).
    pub bitfield: Option<crate::Bitfield>,
    /// The accessor member it is, read and stored by calling its functions (FTEF-10.7).
    pub accessor: Option<Accessor>,
}

/// An accessor member as a read or a store of it calls its functions (FTEF-10.7, FTEF-10.14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accessor {
    /// The function a read calls, `getset_func[0]`, when the model knows it.
    pub getter: Option<DefId>,
    /// The function a store calls, `getset_func[1]`, when the model knows it.
    pub setter: Option<DefId>,
    /// The type its index is made, when it takes one; a member that takes one with none given
    /// passes an integer 0.
    pub indexer: Option<Type>,
    /// The type a stored value is cast to, its `set` member's.
    pub set_ty: Type,
}

/// A statement or an expression of a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: Kind,
    /// Where it is in the body's text.
    pub span: Span,
    /// The statements and expressions in it the checker read, in the order it read them.
    pub children: Vec<NodeId>,
    /// What the checker decided of it; the default for a statement.
    pub typed: Typed,
}

/// The typed tree of a body (ADR-0032).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    nodes: Vec<Node>,
    statements: Vec<NodeId>,
    /// The expression with a type at each span, the last closed there: the outer one where a
    /// parenthesis or a cast shares its operand's span.
    typed_at: HashMap<(usize, usize), NodeId>,
    /// The name each label and each `goto` names, by the statement's span (FTEF-18.23,
    /// GMQ-19.1).
    labels: HashMap<(usize, usize), String>,
    /// What the source sets in force where the body is.
    context: Context,
}

/// What the source sets in force at each offset of a body, which its code depends on: the
/// compiler flags (FTEF-21.1), the output target and its opcodes (FTEF-25) and the frame rate
/// of a state header (FTEF-14.88). Offsets are the spans' own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    flags: Vec<(usize, CompilerFlags)>,
    targets: Vec<(usize, OpcodeTarget)>,
    frame_rates: Vec<(usize, FrameRate)>,
}

impl Context {
    /// The context of marks, each the offset it holds from and what it sets, in order.
    pub(crate) const fn new(
        flags: Vec<(usize, CompilerFlags)>,
        targets: Vec<(usize, OpcodeTarget)>,
        frame_rates: Vec<(usize, FrameRate)>,
    ) -> Self {
        Self {
            flags,
            targets,
            frame_rates,
        }
    }

    /// The compiler flags in force at offset `at`: the last mark at or before it, else the
    /// defaults.
    #[must_use]
    pub fn flags_at(&self, at: usize) -> CompilerFlags {
        CompilerFlags::at(&self.flags, at)
    }

    /// The output target at offset `at`.
    #[must_use]
    pub fn target_at(&self, at: usize) -> OpcodeTarget {
        Self::mark_at(&self.targets, at)
    }

    /// `qcc_framerate` at offset `at`.
    #[must_use]
    pub fn frame_rate_at(&self, at: usize) -> FrameRate {
        Self::mark_at(&self.frame_rates, at)
    }

    /// What the last of `marks` at or before offset `at` sets, else the first, the command
    /// line's; the default with none.
    pub(crate) fn mark_at<T: Copy + Default>(marks: &[(usize, T)], at: usize) -> T {
        let index = marks.partition_point(|&(from, _)| from <= at);
        index
            .checked_sub(1)
            .and_then(|i| marks.get(i))
            .or_else(|| marks.first())
            .map_or_default(|&(_, value)| value)
    }
}

impl Tree {
    /// What the source sets in force where the body is.
    #[must_use]
    pub const fn context(&self) -> &Context {
        &self.context
    }

    /// The body's statements, in order.
    #[must_use]
    pub fn statements(&self) -> &[NodeId] {
        &self.statements
    }

    /// The node `id`.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0)
    }

    /// Whether the body has a `return =` (FTEF-18.7), which under GMQCC gives the function's
    /// end its value (`m_return_value`, GMQ-34.2).
    #[must_use]
    pub fn assigns_return(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| node.kind == Kind::Stmt(Stmt::ReturnSet))
    }

    /// The name the label or `goto` statement `node` names (FTEF-18.23, GMQ-19.1).
    #[must_use]
    pub fn label(&self, node: &Node) -> Option<&str> {
        let span = node.span;
        self.labels.get(&(span.start, span.end)).map(String::as_str)
    }

    /// The type of the expression at `span`, the last one closed there with a type.
    #[must_use]
    pub fn type_at(&self, span: Span) -> Option<&Type> {
        let id = self.typed_at.get(&(span.start, span.end))?;
        self.node(*id)?.typed.ty.as_ref()
    }
}

/// A node [`Builder::open`] started, which [`Builder::close`] ends.
#[must_use = "a node opened is closed with what the checker made of it"]
#[derive(Debug)]
pub(crate) struct Open {
    /// How many nodes were open before it.
    depth: usize,
}

/// A [`Tree`] being built as the checker reads a body: each node opened as the checker starts
/// reading it and closed when it has, the nodes it read in between its children.
#[derive(Clone, Debug, Default)]
pub(crate) struct Builder {
    tree: Tree,
    open: Vec<Vec<NodeId>>,
    /// The `case` last closed at each span, which [`Builder::set_case_opcode`] gives its jump.
    cases: HashMap<(usize, usize), NodeId>,
}

impl Builder {
    /// Starts a node.
    pub(crate) fn open(&mut self) -> Open {
        let depth = self.open.len();
        self.open.push(Vec::new());
        Open { depth }
    }

    /// Ends the node `open` started, as `kind` at `span` with `typed`. A node opened inside it
    /// and never closed gives its children to it, so each node closed keeps its own parent.
    pub(crate) fn close(&mut self, Open { depth }: Open, kind: Kind, span: Span, typed: Typed) {
        let mut children = Vec::new();
        while self.open.len() > depth {
            let mut inner = self.open.pop().unwrap_or_default();
            inner.append(&mut children);
            children = inner;
        }
        let id = NodeId(self.tree.nodes.len());
        if matches!(kind, Kind::Expr(_)) && typed.ty.is_some() {
            self.tree.typed_at.insert((span.start, span.end), id);
        }
        if kind == Kind::Stmt(Stmt::Case) {
            self.cases.insert((span.start, span.end), id);
        }
        self.tree.nodes.push(Node {
            kind,
            span,
            children,
            typed,
        });
        match self.open.last_mut() {
            Some(parent) => parent.push(id),
            None => self.tree.statements.push(id),
        }
    }

    /// Gives the node last closed, a label or a `goto`, the label name `name` (FTEF-18.23).
    pub(crate) fn name_label(&mut self, name: String) {
        if let Some(last) = self.tree.nodes.last() {
            let span = last.span;
            self.tree.labels.insert((span.start, span.end), name);
        }
    }

    /// Gives the `case` last closed at `span` the opcode `op`, which the checker chose
    /// after closing it: a `case`'s jump, made once the switch's body is read (FTEF-34.5).
    pub(crate) fn set_case_opcode(&mut self, span: Span, op: Op) {
        if let Some(&id) = self.cases.get(&(span.start, span.end))
            && let Some(node) = self.tree.nodes.get_mut(id.0)
        {
            node.typed.opcode = Some(op);
        }
    }

    /// Gives the expression last closed at `span` the helper `def`, called for a conversion of
    /// its value the checker made after closing it, an argument's (FTE-19.11), or `self` a
    /// method's call swaps (FTEF-9.26).
    pub(crate) fn set_helper(&mut self, span: Span, def: DefId) {
        if let Some(&id) = self.tree.typed_at.get(&(span.start, span.end))
            && let Some(node) = self.tree.nodes.get_mut(id.0)
        {
            node.typed.helper = Some(def);
        }
    }

    /// Makes the name last closed at `span` `prior`, the function a `__wrap` body wraps
    /// (FTEF-15.11).
    pub(crate) fn set_prior(&mut self, span: Span) {
        if let Some(&id) = self.tree.typed_at.get(&(span.start, span.end))
            && let Some(node) = self.tree.nodes.get_mut(id.0)
            && node.kind == Kind::Expr(Expr::Name)
        {
            node.kind = Kind::Expr(Expr::Prior);
        }
    }

    /// A node with no children: one the checker reads as a token, not an expression.
    pub(crate) fn leaf(&mut self, kind: Kind, span: Span, typed: Typed) {
        let open = self.open();
        self.close(open, kind, span, typed);
    }

    /// The tree, read in `context`.
    pub(crate) fn finish(self, context: Context) -> Tree {
        Tree {
            context,
            ..self.tree
        }
    }
}
