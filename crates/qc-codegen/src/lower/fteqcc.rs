// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_PR_ParseFunctionBody, QCC_StoreToRef

//! The statements FTEQCC emits for a body, lowered from its typed tree (ADR-0032).
//!
//! The lowering covers the constructs ported so far. A body with any other stops at a [`Gap`],
//! which the compiler reports as an internal error, until the lowering covers every construct
//! (L-109).

use crate::ir::{
    BodyStatement, Effect, Immediate, ImmediateKind, Name, StatementIndex, StringIndex,
};
use qc_preproc::FteFlag;
use qc_progs::{Op, OpcodeTarget, TargetFormat};
use qc_sema::CScalar;
use qc_sema::tree::{
    Accessor, Animated, BinaryOp, ConstType, Constant, Expr, IfTest, Init, Kind, Node, NodeId,
    Outcome, Step as PostfixStep, Stmt, Tree, UnaryOp,
};
use qc_sema::ty::{Passing, VarargCount, VarargFloats};
use qc_sema::{
    Bitfield, DefId, DefKind, Emulation, Etype, Folded, FunctionType, MemberShape, ModuleIndex,
    Opcode, SimpleType, StructShape, Type, conversion_opcodes, emulation, fold, held_load,
    slot_load,
};

use super::zeroes::Zeroes;
use super::{Body, BodyMark, Recovery};
use crate::Internal;

/// The parameter slots the engine copies a call's arguments to (FTEF-32.26); a parameter past
/// them is copied by the body's first statements.
const ENGINE_SLOTS: u32 = 8;
/// The bits of a word.
const WORD_BITS: u32 = 32;
/// The bits of a byte, which `OP_BITEXTEND_*`'s operand holds the width in and the offset
/// above (`(bitofs<<8)|bits`).
const BYTE_BITS: u32 = 8;
/// An integer's sign bit, the bias that makes an unsigned comparison a signed one (FTEF-27.7).
const SIGN_BIT: u32 = 0x8000_0000;
/// The bits of a 16-bit integer.
const SHORT_BITS: u32 = 16;
/// The low byte of a word.
const BYTE_MASK: u32 = 0xff;
/// The bits of an index that place a byte in its word, `(32/8)-1`.
const BYTE_PLACE: u32 = 3;
/// The shift that makes an index of bytes an index of words.
const BYTE_SHIFT: u32 = 2;

/// An element at an index that is no constant: the index, scaled to words, and the words before
/// it.
type Element = (Name, IndexWord);

/// The parameter slots a variadic function's `__va_list` holds, past its named ones
/// (FTE-18.6).
const VA_SLOTS: u8 = 24;

/// The words `OP_STORE_I64` copies.
const PAIR_WORDS: u32 = 2;
/// The exponent bits of a float's word, `0xff<<23` (FTEF-21.33).
const FLOAT_EXPONENT: u32 = 0xff << 23;
/// The slot an `ArraySet*` function takes its value in, after the index's.
const SETTER_VALUE_SLOT: usize = 1;

/// The words of a vector, which `OP_STORE_V` copies.
const VECTOR_WORDS: u32 = 3;

/// The bytes of a word, `VMWORDSIZE`, that `OP_ADD_PIW` scales its index by (FTEF-27.24).
const WORD_BYTES: u32 = 4;

/// [`VECTOR_WORDS`] as the count of a vector constructor's components (FTEF-30.7).
const VECTOR_COMPONENTS: usize = 3;

/// A value read: what names it, and the constant it is when it is one.
type Val = (Name, Option<Constant>);

/// [`VECTOR_WORDS`] as the float a vector array's index is scaled by (FTEF-31.2).
const VECTOR_WORDS_FLOAT: f32 = 3.0;

/// FTEF-27.29: the words of `a` and `b` each word of `a >< b` multiplies, `a[i] * b[j] - a[j] *
/// b[i]`, in the order of the product's words.
const CROSS_WORDS: [(u32, u32); 3] = [(1, 2), (2, 0), (0, 1)];

/// [`VECTOR_WORDS`] as the integer an integer index of `__va_list` is scaled by (FTEF-32.36).
const VECTOR_WORDS_INT: i32 = 3;

/// The function a body belongs to, as the lowering reads it.
pub(crate) struct Function<'i> {
    /// Its type.
    pub(crate) ty: &'i FunctionType,
    /// Its definition.
    pub(crate) def: DefId,
    /// The module it is in.
    pub(crate) index: &'i ModuleIndex,
    /// Where the body starts in its file: which of the function's bodies it is.
    pub(crate) start: usize,
    /// Which part of the function's code the body is (FTEF-15.5, GMQ-16.2).
    pub(crate) part: Part,
    /// Whether a part before it returned the `ret*` local, which the last part returns
    /// (FTE-18.10).
    pub(crate) ret_local: RetLocal,
}

/// Which part of its function's code a body is: the whole of it, or one of the bodies of a
/// function `accumulate` marks, which run one after another as one function (FTEF-15.5,
/// GMQ-16.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The function's only body.
    Whole,
    /// The first of several: it copies the parameters past the engine's slots.
    First,
    /// One between the first and the last.
    Middle,
    /// The last: the function's `DONE` follows it.
    Last,
}

impl Part {
    /// The part at `at` of `count` bodies.
    pub(crate) const fn of(at: usize, count: usize) -> Self {
        match (at, count) {
            (_, 0 | 1) => Self::Whole,
            (0, _) => Self::First,
            _ if at.saturating_add(1) == count => Self::Last,
            _ => Self::Middle,
        }
    }

    /// Whether the function's code starts with it, so it copies the parameters.
    const fn opens(self) -> bool {
        matches!(self, Self::Whole | Self::First)
    }

    /// Whether the function's code ends with it, so its `DONE` follows it.
    const fn closes(self) -> bool {
        matches!(self, Self::Whole | Self::Last)
    }
}

/// What the lowering does not cover yet, which stopped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gap {
    /// The function's frame: an out parameter, a class's member function, or a parameter past
    /// the engine's slots of no known size or name.
    Frame,
    /// A statement of this kind.
    Stmt(Stmt),
    /// An expression of this kind where its value is read.
    Expr(Expr),
    /// An expression of this kind whose value is discarded.
    Discarded(Expr),
    /// A store the lowering does not cover: a conversion, a target that is no definition, or
    /// an opcode of another kind.
    Store,
    /// FTEF-27.5: a statement of this opcode, which the target where it is written lacks. The
    /// checker is to report such a statement ("not valid for target") from its model of the
    /// emitted code, so that the body has an error before it is lowered; this gap is a
    /// construct whose check does not.
    Target(Op),
}

impl std::fmt::Display for Gap {
    /// The construct, as the build names what it does not compile.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frame => f.write_str(
                "a function's frame: an out parameter, a class's member function, or a \
                 parameter past the engine's slots of no known size",
            ),
            Self::Stmt(kind) => write!(f, "a statement of kind {kind:?}"),
            Self::Expr(kind) => write!(f, "an expression of kind {kind:?} whose value is read"),
            Self::Discarded(kind) => {
                write!(f, "an expression of kind {kind:?} whose value is discarded")
            }
            Self::Store => f.write_str("a store of a conversion, or to a target that is no name"),
            Self::Target(op) => write!(f, "the opcode {op:?}, which the target lacks"),
        }
    }
}

/// The entity a field is read from or stored to: what a node names, or, in a class's member
/// function, `this`, the global `self` (FTEF-17.14).
#[derive(Clone, Copy, Debug)]
enum Entity<'t> {
    /// The value of the node.
    Node(&'t Node),
    /// The global `self`.
    This(DefId),
}

/// Why the lowering stopped: a construct it does not cover yet, or a tree it cannot lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// A construct not covered yet.
    Gap(Gap),
    /// A tree no construct has.
    Internal(Internal),
}

impl Stop {
    /// A gap reported as `gap`, the construct that holds it; a tree no construct has stays as
    /// it is.
    const fn within(self, gap: Gap) -> Self {
        match self {
            Self::Gap(_) => Self::Gap(gap),
            Self::Internal(_) => self,
        }
    }
}

impl From<Internal> for Stop {
    fn from(internal: Internal) -> Self {
        Self::Internal(internal)
    }
}

impl From<Gap> for Stop {
    fn from(gap: Gap) -> Self {
        Self::Gap(gap)
    }
}

/// Whether an expression's value is read or discarded (`QCC_PR_DiscardExpression`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueUse {
    /// Read by what holds it.
    Read,
    /// Discarded, as a statement's expression.
    Discarded,
}

/// A part of a body lowered, or why the lowering stopped.
type Lowered<T> = Result<T, Stop>;

impl<'i> Function<'i> {
    /// The function `def` of type `ty` in `index`, whose body starting at `start` is the whole
    /// of its code.
    pub(crate) const fn whole(
        ty: &'i FunctionType,
        def: DefId,
        index: &'i ModuleIndex,
        start: usize,
    ) -> Self {
        Self {
            ty,
            def,
            index,
            start,
            part: Part::Whole,
            ret_local: RetLocal::Unused,
        }
    }

    /// The statements FTEQCC emits for the function's body whose typed tree is `tree`, each
    /// statement it cannot lower dealt with as `recovery` says; refused, the [`Gap`] of the
    /// first construct the lowering does not cover yet, or of an opcode the target lacks.
    pub(crate) fn fteqcc(
        &self,
        tree: &Tree,
        recovery: Recovery,
    ) -> Result<Result<Body, Gap>, Internal> {
        let mut lowering = Fteqcc {
            tree,
            function: self,
            body: Body::default(),
            live: None,
            unfreed: None,
            not_of_return: None,
            copies: Vec::new(),
            switches: Vec::new(),
            loops: Vec::new(),
            ret_local: self.ret_local,
            this: self.this(),
            recovery,
            labels: Vec::new(),
            gotos: Vec::new(),
        };
        match lowering.body() {
            Ok(()) => Ok(lowering
                .invalid_opcode()
                .filter(|_| recovery == Recovery::Refuse)
                .map_or(Ok(lowering.body), |op| Err(Gap::Target(op)))),
            Err(Stop::Gap(gap)) => Ok(Err(gap)),
            Err(Stop::Internal(internal)) => Err(internal),
        }
    }

    /// FTEF-17.14: the global `self` a class's member function reads as `this`; `None` for
    /// any other function.
    fn this(&self) -> Option<DefId> {
        self.index.def(self.def)?.member_of?;
        self.index
            .definitions()
            .find(|(_, def)| def.name == "self" && def.owner.is_none() && def.member_of.is_none())
            .map(|(id, _)| id)
    }

    /// The body's own parameters in order, each its local, as its definition names them: a
    /// prototype's type may name none (FTEF-32.38).
    fn own_parameters(&self) -> &'i [DefId] {
        self.index.body_params(self.def, self.start)
    }
}

/// The lowering of one body.
struct Fteqcc<'t, 'f> {
    tree: &'t Tree,
    /// FTEF-17.14: in a class's member function, the global `self` that `this` is.
    this: Option<DefId>,
    function: &'f Function<'f>,
    body: Body,
    /// The words of a call's value still to be read from `RETURN`, which a later call
    /// overwrites (FTE-18.13).
    live: Option<u32>,
    /// The words of a call's value an operator read word by word and freed not, which the
    /// next statement copies out of `RETURN` (FTE-19.12, FTE-18.13).
    unfreed: Option<u32>,
    /// The words of the call's value the last `NOT_*`, of it or of a word of it, read: live
    /// again if a short `IF` drops the `NOT` (FTEF-34.16).
    not_of_return: Option<u32>,
    /// Each copy of a call's value out of `RETURN`, in order.
    copies: Vec<Name>,
    /// The loops the statement is in, the innermost last; a `switch` is one for its `break`s.
    loops: Vec<Loop>,
    /// The `case`s of each `switch` the statement is in, the innermost last (FTEF-16.16).
    switches: Vec<Vec<Case>>,
    /// Whether a bare `return` returned the `ret*` local, which the body returns once more
    /// before its `DONE` (FTE-18.10).
    ret_local: RetLocal,
    /// What it does with a statement it cannot lower.
    recovery: Recovery,
    /// Each label read, by its name, and the statement it stands at, in order (FTEF-18.23).
    labels: Vec<(String, u32)>,
    /// Each `goto` read, the jump and the label it names, set once the body is read.
    gotos: Vec<(usize, String)>,
}

/// How far a body's lowering has got, to go back to when a statement is left out: the body's
/// lists and the lowering's own state.
struct Mark {
    body: BodyMark,
    copies: usize,
    live: Option<u32>,
    unfreed: Option<u32>,
    not_of_return: Option<u32>,
    /// The loops' `break`s and `continue`s, each loop's.
    loops: Vec<(usize, usize)>,
    /// The `case`s of each `switch`.
    switches: Vec<usize>,
    ret_local: RetLocal,
    labels: usize,
    gotos: usize,
}

/// Whether a body returned its `ret*` local (FTE-18.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RetLocal {
    /// No bare `return` in a function that returns a value.
    #[default]
    Unused,
    /// A bare `return` returned it.
    Returned,
}

/// What the `lo` test of `&&` or `||` made its left operand (FTEF-21.32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogicMade {
    /// A vector's dot product with itself, a float.
    Float,
    /// A string compared with `""`, a truth value.
    Truth,
}

/// The arm of an `if` a constant condition takes; the other is generated and dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    /// The statement after the condition.
    Then,
    /// The `else` statement, or none.
    Otherwise,
}

/// A `case` label of a `switch`: its value, and its end for a range, none for `default`, and
/// what each names; the
/// jump the check chose for it, of a 0 or a range with no `OP_SWITCH_*`; where it stands.
struct Case {
    values: Vec<NodeId>,
    names: Vec<Name>,
    op: Option<Op>,
    at: u32,
}

/// A loop's `break`s and `continue`s, each a `GOTO` whose target is set at its end.
#[derive(Default)]
struct Loop {
    breaks: Vec<usize>,
    continues: Vec<usize>,
}

/// What a conditional jump does with a call's value still live in `RETURN` (FTE-18.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveCall {
    /// It copies it out first, as `if`, `while` and `do` do.
    Copied,
    /// It tests `RETURN` itself, as `for` does.
    Tested,
}

/// A target's `OP_RAND*` or `OP_RANDV*` (FTEF-27.26).
#[derive(Clone, Copy, Debug)]
struct Random {
    op: Op,
    /// The arguments it reads.
    args: usize,
    /// Their type and its value's.
    of: SimpleType,
    /// Its value's size.
    words: u32,
}

impl Random {
    /// The random opcode `op` is, if any.
    const fn of(op: Op) -> Option<Self> {
        let (args, of) = match op {
            Op::Rand0 => (0, SimpleType::Float),
            Op::Rand1 => (1, SimpleType::Float),
            Op::Rand2 => (2, SimpleType::Float),
            Op::Randv0 => (0, SimpleType::Vector),
            Op::Randv1 => (1, SimpleType::Vector),
            Op::Randv2 => (2, SimpleType::Vector),
            _ => return None,
        };
        let words = match of {
            SimpleType::Vector => VECTOR_WORDS,
            _ => 1,
        };
        Some(Self {
            op,
            args,
            of,
            words,
        })
    }
}

/// How often an accessor's index is read (FTEF-29.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexRead {
    /// By the one call, which may take it from the statement that made it.
    Once,
    /// By the getter and then the setter, so it stays where it was made.
    Twice,
}

/// What an array an accessor function reads or stores holds (FTEF-19.78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayOf {
    /// Values of a word.
    Words,
    /// Vectors, whose index the accessor takes divided by 3.
    Vectors,
    /// Values of two or three words in an array of another type than vectors, a vector in a
    /// row of an array type or a struct: the index counts words, the value is read a word at a
    /// time into a block (FTE-13.12) and stored to a setter by `OP_STORE_V` (FTEF-32.27).
    Wide(u32),
}

impl ArrayOf {
    /// The words of an element.
    const fn words(self) -> u32 {
        match self {
            Self::Words => 1,
            Self::Vectors => VECTOR_WORDS,
            Self::Wide(words) => words,
        }
    }

    /// The store of an element by its size.
    const fn store(self) -> Op {
        match self {
            Self::Words => Op::StoreF,
            Self::Vectors | Self::Wide(_) => Op::StoreV,
        }
    }
}

/// What a pointer points at, as its arithmetic counts it (FTEF-27.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointee {
    /// `void`, counted in bytes.
    Void,
    /// An 8- or 16-bit integer of these bits, counted in bytes.
    Bits(u32),
    /// A type of these words, counted in words.
    Words(u32),
}

/// What an index of a struct with bits of its own counts, which a store through a pointer
/// scales to bytes (FTEF-6.55).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexUnits {
    /// The units of the struct's alignment, as an index through a pointer counts (FTEF-6.53).
    Aligned,
    /// Words, as an index into a definition's array counts (FTEF-6.54).
    Words,
}

/// What an array's index is held as while it is scaled (FTEF-31.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexWord {
    /// The float it is written as.
    Float,
    /// An integer, as written or made by `OP_CONV_FTOI`.
    Integer,
}

impl IndexWord {
    /// What an index of the basic type `etype` is held as, an enum's or a typedef's that of
    /// the type it stands for; `None` for a type not covered yet.
    const fn of(etype: Option<Etype>) -> Option<Self> {
        match etype {
            Some(Etype::Float) => Some(Self::Float),
            Some(Etype::Integer) => Some(Self::Integer),
            _ => None,
        }
    }
}

/// How `QCC_LoadFromArray` reads an array on a target (FTEF-32.36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayRead {
    /// FTE's `OP_LOADA_*`, at an integer index.
    Loada,
    /// DarkPlaces' `OP_GLOAD_*`, at the array's first global's number plus an integer index.
    Gload,
    /// Hexen II's `OP_FETCH_GBL_*`, at a float index.
    Fetch,
    /// A call of the array's `ArrayGet*`.
    Getter,
}

/// An array's word index as FTEQCC carries it: a constant each statement of which folds, or
/// a value (FTEF-32.36).
#[derive(Clone, Copy, Debug)]
enum WordIndex {
    /// A constant.
    Constant(Constant),
    /// The value of a statement or a definition.
    Value(Name),
}

/// What an update stores its value to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Updated {
    /// A definition, or a word of one.
    Place(Name),
    /// The field of the entity, a definition or the value of an expression (FTEF-24.1).
    Field(Name, Name),
    /// A word and the bits of it the value is packed in (FTEF-6.15).
    Packed(Name, Bitfield),
    /// The element of an array read and stored by its accessors at an index (FTEF-29.14).
    Accessor(DefId, Name, ArrayOf),
    /// What a pointer points at, at an index of the word it is read by (FTEF-29.19).
    Pointer(Name, Option<(Val, IndexWord)>),
    /// The element of an array at an index that is no constant, the integer index, read by
    /// `OP_LOADA_*` and stored through the array's address (FTEF-31.20).
    Element(DefId, Name),
    /// The element of an array at an index that is no constant on DarkPlaces' target, the
    /// integer index, read by `OP_GLOAD_*` and stored by `OP_GSTOREP_*` through the number of
    /// its global, taken again for the store (FTEF-31.45).
    Global(DefId, Name),
    /// An 8- or 16-bit member of an element of the array at an index that is no constant, or a
    /// bitfield of one, its index in its units from the array's start, read and stored through
    /// the array's address, taken again for the store (FTEF-6.46).
    NarrowElement(DefId, Name, Bitfield),
}

/// Whether a value an initialiser stores is a constant 0, stored from zeroes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Zero {
    /// The value itself.
    Value,
    /// A zero of each store's size.
    Zero,
}

/// What the chain of elements and members a path reads starts at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    /// A definition, read as a global.
    Definition,
    /// An entity's field, or a definition (FTEF-31.33, FTEF-6.34).
    Field,
}

/// FTEF-29.17: the opcodes that update what an address points at in place, each a compound
/// assignment's (`opcodes_addstorep` and the others).
const IN_PLACE: [Op; 19] = [
    Op::AddstorepF,
    Op::AddstorepV,
    Op::AddstorepI,
    Op::AddstorepIf,
    Op::AddstorepFi,
    Op::SubstorepF,
    Op::SubstorepV,
    Op::SubstorepI,
    Op::SubstorepIf,
    Op::SubstorepFi,
    Op::MulstorepF,
    Op::MulstorepVf,
    Op::MulstorepVi,
    Op::MulstorepI,
    Op::MulstorepIf,
    Op::MulstorepFi,
    Op::DivstorepF,
    Op::BitsetstorepF,
    Op::BitclrstorepF,
];

/// Which outcome of its condition a conditional jump is taken on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    /// `IFNOT`'s: when the condition fails.
    WhenFails,
    /// `IF`'s: when it holds.
    WhenHolds,
}

/// FTEF-34.16: the `IF` the `IFNOT` `jump` of a condition the `NOT` `not` made is shortened
/// to, testing the `NOT`'s operand, `QCC_PR_StatementFlags`: `OP_IFNOT_I` shortens `NOT_F`,
/// `NOT_FNC` and `NOT_ENT`, to `OP_IF_F` for a `NOT_F` where `target` has it and `OP_IF_I`
/// otherwise; `OP_IFNOT_F` shortens `NOT_F` to `OP_IF_F`, and `OP_IFNOT_S` `NOT_S` to
/// `OP_IF_S`; any other pair is not shortened.
fn shortened(jump: Op, not: Op, target: &OpcodeTarget) -> Option<Op> {
    match (jump, not) {
        (Op::IfnotI, Op::NotF) if target.valid(Op::IfF) => Some(Op::IfF),
        (Op::IfnotI, Op::NotF | Op::NotFnc | Op::NotEnt) => Some(Op::IfI),
        (Op::IfnotF, Op::NotF) => Some(Op::IfF),
        (Op::IfnotS, Op::NotS) => Some(Op::IfS),
        _ => None,
    }
}

/// Whether a jump may drop the `NOT` that made its condition (FTEF-34.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotBefore {
    /// An `IFNOT` of it drops it and is the `IF` of its operand.
    Droppable,
    /// The condition is the value read after the jump, as `&&`'s, `||`'s and `c ?: b`'s
    /// left operand is (`QCC_Generate_OP_IFNOT(lhsd, true)`), so it stays.
    Kept,
}

impl<'t> Fteqcc<'t, '_> {
    /// `QCC_PR_ParseFunctionBody`: the body's statements, then its `DONE` (QC-13.7).
    fn body(&mut self) -> Lowered<()> {
        let part = self.function.part;
        if part.opens() {
            self.extra_parameters()?;
            self.arg_count()?;
            if self.function.ty.variadic {
                self.variadic_prologue();
            }
        }
        for &id in self.tree.statements() {
            let node = self.node(id)?;
            if node.kind == Kind::Stmt(Stmt::State) {
                self.state(node)?;
            } else {
                self.statement(node)?;
            }
        }
        self.land_gotos()?;
        // FTEF-15.5, GMQ-16.2: the next part runs on from this one, and the function's end
        // follows its last.
        if !part.closes() {
            return Ok(());
        }
        // FTEF-32.24: `QCC_PR_FinaliseFunction` writes the out parameters back before the
        // `ret*` local's `RETURN`, or else before the `DONE` of a body whose last statement is
        // neither a `RETURN` nor a `DONE` (`needsdone`).
        let ended = self
            .body
            .statements
            .last()
            .is_some_and(|last| matches!(last.op, Op::Return | Op::Done));
        if self.ret_local == RetLocal::Returned || !ended {
            self.return_outs()?;
        }
        if self.ret_local == RetLocal::Returned {
            self.push(BodyStatement {
                a: Some(Name::RetLocal),
                ..BodyStatement::bare(Op::Return)
            });
        }
        self.push(BodyStatement::bare(Op::Done));
        Ok(())
    }

    /// FTEF-32.24, `PR_GenerateReturnOuts`: where the function returns, each of its `__out`
    /// and `__inout` parameters stored from its local to its parameter's slot, a slot for each
    /// three words of the parameters before it: a type copied by its size piece by piece, each
    /// to its word of its slots (FTEF-32.25), any other by its type's store. One with no name,
    /// and one past the engine's slots, are not covered yet.
    fn return_outs(&mut self) -> Lowered<()> {
        let gap = Gap::Frame;
        let function = self.function;
        let target = self.tree.context().target_at(function.start);
        let mut slot: u32 = 0;
        for (at, (param, label)) in function
            .ty
            .params
            .iter()
            .zip(function.ty.labels.0.iter())
            .enumerate()
        {
            let held = slot;
            let words = self
                .element_words(Some(param))
                .or_else(|| Some(function.index.struct_shape(param)?.words))
                .unwrap_or(1);
            slot = slot.saturating_add(
                words
                    .saturating_add(2)
                    .checked_div(VECTOR_WORDS)
                    .unwrap_or(1),
            );
            if !label.passing.comes_back() {
                continue;
            }
            if slot > ENGINE_SLOTS {
                return Err(gap.into());
            }
            let local = *function.own_parameters().get(at).ok_or(gap)?;
            let held = u8::try_from(held).map_err(|_| Internal::TooLarge)?;
            let etype = function.index.etype(param).ok_or(gap)?;
            if self.copied_by_size(param) {
                for (op, word) in target.store_pieces(words) {
                    let from = held
                        .checked_add(
                            u8::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                                .map_err(|_| Internal::TooLarge)?,
                        )
                        .ok_or(Internal::TooLarge)?;
                    self.push(BodyStatement {
                        a: Some(Name::Def(local, word)),
                        b: Name::Parameter(from).word(word.checked_rem(VECTOR_WORDS).unwrap_or(0)),
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            let store = stored_by(&target, etype).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(Name::Def(local, 0)),
                b: Some(Name::Parameter(held)),
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTEF-18.3: the state header `[frame, think]`, `OP_STATE` of the frame and the think
    /// function where the target's frame rate needs no other statements.
    fn state(&mut self, node: &Node) -> Lowered<()> {
        if let [cycle] = node.children.as_slice()
            && let cycle = self.node(*cycle)?
            && let Kind::Cycle(animated) = cycle.kind
        {
            return self.cycle(cycle, animated);
        }
        let [frame, think] = node.children.as_slice() else {
            return Err(Gap::Stmt(Stmt::State).into());
        };
        let (frame, think) = (self.node(*frame)?, self.node(*think)?);
        let frame = self.value(frame)?;
        let think = self.value(think)?;
        self.state_of(node, Animated::Frame, (frame, think))
    }

    /// FTEF-18.7: `return = e;`: the value stored to the `ret*` local, as an assignment stores
    /// to a definition of the return type, with no cast (FTEF-34.1): a number converted to a
    /// number, any other value by the return type's store, or made in the local by the
    /// statement that made it when it is no wider; the body's end then returns the local
    /// (FTE-18.10).
    fn return_set(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::ReturnSet);
        let value = self.only_child(node)?;
        let ret = self.function.ty.ret.clone();
        let (Some(from), false) = (&value.typed.ty, ret == Type::Unknown) else {
            return Err(gap.into());
        };
        let index = self.function.index;
        let to = index.etype(&ret).ok_or(gap)?;
        let from_etype = index.etype(from).ok_or(gap)?;
        let read = self.value(value)?;
        let numbers = from_etype.is_number() && to.is_number();
        let read = if numbers && from_etype != to {
            self.converted(node, value, read, to, gap)?.0
        } else {
            read
        };
        let words = |etype: Etype, ty: &Type| match etype {
            Etype::Vector => Some(VECTOR_WORDS),
            Etype::Struct | Etype::Union => self.shape_of(ty).map(|shape| shape.words),
            _ => Some(1),
        };
        let (ret_words, value_words) = (words(to, &ret).ok_or(gap)?, words(from_etype, from));
        let store = match to {
            Etype::Struct | Etype::Union if ret_words == VECTOR_WORDS => Op::StoreV,
            Etype::Struct | Etype::Union if ret_words == 1 => Op::StoreF,
            _ => stored_by(&self.context_target(node), to).ok_or(gap)?,
        };
        let fits = value_words.is_some_and(|words| words <= ret_words);
        if fits && let Some(made) = self.made_last(read) {
            made.c = Some(Name::RetLocal);
        } else {
            self.push(BodyStatement {
                a: Some(read),
                b: Some(Name::RetLocal),
                ..BodyStatement::bare(store)
            });
        }
        self.ret_local = RetLocal::Returned;
        Ok(())
    }

    /// FTEF-14.88: `OP_STATE` of `frame` and `think`, as `QCC_PR_StatementFlags` writes it:
    /// the opcode itself at the engine's rate, else, and always for `weaponframe`,
    /// `self.frame = frame; self.think = think; self.nextthink = time + 1/rate;` through the
    /// fields' addresses, each definition the one of its name and of the type FTEQCC asks for.
    fn state_of(
        &mut self,
        node: &Node,
        animated: Animated,
        (frame, think): (Name, Name),
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::State);
        let rate = self.tree.context().frame_rate_at(node.span.start);
        let format = self.context_target(node).format();
        let interval = match animated {
            Animated::WeaponFrame => rate.weapon_interval(format),
            Animated::Frame => match rate.state_interval(format) {
                Some(interval) => interval,
                None => {
                    self.push(BodyStatement {
                        a: Some(frame),
                        b: Some(think),
                        ..BodyStatement::bare(Op::State)
                    });
                    return Ok(());
                }
            },
        };
        let index = self.function.index;
        let typed = |name: &str, wanted: &dyn Fn(&Type) -> bool| {
            index
                .global_named(name)
                .filter(|&def| {
                    index
                        .def(def)
                        .is_some_and(|d| wanted(index.alias(&d.ty).unwrap_or(&d.ty)))
                })
                .map(|def| Name::Def(def, 0))
                .ok_or(gap)
        };
        let float = Type::Simple(SimpleType::Float);
        let float_field = Type::Field(std::rc::Rc::new(float.clone()));
        let entity = typed("self", &|ty| *ty == Type::Simple(SimpleType::Entity))?;
        let time = typed("time", &|ty| *ty == float)?;
        let frame_field = typed(animated.field(), &|ty| *ty == float_field)?;
        let think_field = typed(
            "think",
            &|ty| matches!(ty, Type::Field(held) if held.is_function()),
        )?;
        let nextthink = typed("nextthink", &|ty| *ty == float_field)?;
        let target = self.context_target(node);
        let fields = [(frame_field, Etype::Float), (think_field, Etype::Function)];
        for ((field, etype), value) in fields.into_iter().zip([frame, think]) {
            let through = etype.storep(&target);
            self.store_field(&target, (Some(etype), through), (entity, field), value);
        }
        let step = float_immediate(interval);
        let at = self.next();
        self.body.effects.push((at, Effect::Make(step)));
        let next = self.made(Op::AddF, time, step);
        let through = Etype::Float.storep(&target);
        self.store_field(
            &target,
            (Some(Etype::Float), through),
            (entity, nextthink),
            next,
        );
        Ok(())
    }

    /// FTEF-34.21: `thinktime e : t;`, `t` made a float: `OP_THINKTIME` of the two where the
    /// target has it, else `OP_ADDRESS` of `e.nextthink`, `OP_ADD_F` of `time` and `t`, and
    /// `OP_STOREP_F` of the sum through the address.
    fn thinktime(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Thinktime);
        let [entity, time] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let entity = self.value(self.node(*entity)?)?;
        let time_node = self.node(*time)?;
        let read = self.value(time_node)?;
        let (time, _) = self.converted(node, time_node, read, Etype::Float, gap)?;
        if self.context_target(node).valid(Op::Thinktime) {
            self.push(BodyStatement {
                a: Some(entity),
                b: Some(time),
                ..BodyStatement::bare(Op::Thinktime)
            });
            return Ok(());
        }
        let index = self.function.index;
        let named = |name: &str| {
            index
                .global_named(name)
                .map(|def| Name::Def(def, 0))
                .ok_or(gap)
        };
        let (nextthink, now) = (named("nextthink")?, named("time")?);
        let address = self.made(Op::Address, entity, nextthink);
        let next = self.made(Op::AddF, now, time);
        self.push(BodyStatement {
            a: Some(next),
            b: Some(address),
            ..BodyStatement::bare(Op::StorepF)
        });
        Ok(())
    }

    /// FTEF-18.43: the frame cycle `node`, `[++ first .. last]`: the target's `OP_CSTATE` of
    /// the frames, else the frame read from `self`, `cycle_wrapped` cleared when it is
    /// defined, and for each way the frames may run the frame set to the first when outside
    /// them, else moved on by one and set to the first past the last, `cycle_wrapped` set
    /// then; then `OP_STATE` of the frame and the function itself. A cycle of `weaponframe`,
    /// or one whose state is not `OP_STATE`, is not covered yet.
    fn cycle(&mut self, node: &Node, animated: Animated) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::State);
        let [first, last, names @ ..] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (first, last) = (self.node(*first)?, self.node(*last)?);
        let float = Some(Type::Simple(SimpleType::Float));
        if first.typed.ty != float || last.typed.ty != float {
            return Err(gap.into());
        }
        let constants = (first.typed.constant, last.typed.constant);
        let (first, last) = (self.value(first)?, self.value(last)?);
        if let Some(op @ (Op::Cstate | Op::Cwstate)) = node.typed.opcode {
            self.push(BodyStatement {
                a: Some(first),
                b: Some(last),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        let mut defs = Vec::with_capacity(names.len());
        for &name in names {
            defs.push(Name::Def(self.node(name)?.typed.def.ok_or(gap)?, 0));
        }
        let (entity, field, wrapped) = match *defs.as_slice() {
            [entity, field] => (entity, field, None),
            [entity, field, wrapped] => (entity, field, Some(wrapped)),
            _ => return Err(gap.into()),
        };
        let own = Name::Def(self.function.def, 0);
        let frame = self.made(Op::LoadF, entity, field);
        if let Some(wrapped) = wrapped {
            self.store_made(float_immediate(0.0), wrapped);
        }
        // `dir`, from the constant frames: forwards when the last is at least the first.
        let ways = match constants {
            (Some(a), Some(b)) => {
                let [a, b] = [a, b].map(|c| f32::from_bits(c.words()[0]));
                if b >= a { [true, false] } else { [false, true] }
            }
            _ => [true, true],
        };
        let either = ways == [true, true];
        let fwd = if either {
            let ordered = self.made(Op::GeF, last, first);
            Some(self.jump(Op::IfnotI, Some(ordered)))
        } else {
            None
        };
        let mut entered = Vec::new();
        for (runs, outside, step, past) in [
            (ways[0], [Op::LtF, Op::GtF], Op::AddF, Op::GtF),
            (ways[1], [Op::GtF, Op::LtF], Op::SubF, Op::LtF),
        ] {
            if !runs {
                continue;
            }
            let before = self.made(outside[0], frame, first);
            let after = self.made(outside[1], frame, last);
            let out = self.made(Op::OrF, before, after);
            let inside = self.jump(Op::IfnotI, Some(out));
            self.store(first, frame);
            entered.push(self.jump(Op::Goto, None));
            self.land(inside);
            // The frame moved on in its own temporary, the 1 made where it is.
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Make(float_immediate(1.0))));
            self.push(BodyStatement {
                a: Some(frame),
                b: Some(float_immediate(1.0)),
                c: Some(frame),
                ..BodyStatement::bare(step)
            });
            let beyond = self.made(past, frame, last);
            let within = self.jump(Op::IfnotI, Some(beyond));
            self.store(first, frame);
            if let Some(wrapped) = wrapped {
                self.store_made(float_immediate(1.0), wrapped);
            }
            self.land(within);
            if let Some(fwd) = fwd.filter(|_| step == Op::AddF) {
                entered.push(self.jump(Op::Goto, None));
                self.land(fwd);
            }
        }
        for jump in entered {
            self.land(jump);
        }
        self.state_of(node, animated, (frame, own))
    }

    /// `OP_STORE_F` of `value` to `to`.
    fn store(&mut self, value: Name, to: Name) {
        self.push(BodyStatement {
            a: Some(value),
            b: Some(to),
            ..BodyStatement::bare(Op::StoreF)
        });
    }

    /// The constant `value` made where it is, then stored to `to`.
    fn store_made(&mut self, value: Name, to: Name) {
        let at = self.next();
        self.body.effects.push((at, Effect::Make(value)));
        self.store(value, to);
    }

    /// The node `id` of the tree.
    fn node(&self, id: NodeId) -> Result<&'t Node, Internal> {
        self.tree.node(id).ok_or(Internal::Unlowered)
    }

    /// The only child of `node`.
    fn only_child(&self, node: &Node) -> Result<&'t Node, Internal> {
        match node.children.as_slice() {
            [child] => self.node(*child),
            _ => Err(Internal::Unlowered),
        }
    }

    /// The expression `node` holds inside any parentheses.
    fn unparenthesised(&self, node: &'t Node) -> Lowered<&'t Node> {
        let mut node = node;
        while node.kind == Kind::Expr(Expr::Paren) {
            node = self.only_child(node)?;
        }
        Ok(node)
    }

    /// The indexed value of an element, `base` its node: a definition's name in parentheses
    /// is the definition (FTEF-31.50); an element or a field in parentheses stays one, since
    /// it is read first (FTEF-31.27, FTE-9.3).
    fn index_base(&self, base: NodeId) -> Lowered<&'t Node> {
        let node = self.node(base)?;
        let inner = self.unparenthesised(node)?;
        Ok(if inner.kind == Kind::Expr(Expr::Name) {
            inner
        } else {
            node
        })
    }

    /// Whether a value of type `ty` is of type `param` as `typecmp` reads it (FTEF-30.3): the
    /// same type once a typedef is read as its base, a class or struct by its name; a type the
    /// tree does not give is any.
    fn same_type(&self, ty: Option<&Type>, param: &Type) -> bool {
        let Some(ty) = ty else {
            return true;
        };
        let base = |ty| self.function.index.alias(ty).unwrap_or(ty);
        matches!((ty, param), (Type::Unknown, _) | (_, Type::Unknown)) || base(ty) == base(param)
    }

    /// FTEF-31.47: whether `node` is a vector's component by index, the vector an array's
    /// element at an index that is no constant, on a target that reads and stores elements by
    /// the array's functions, which divide the index by the element's words (`OP_DIV_F`): not
    /// lowered, so refused where it is read or stored.
    fn element_component_by_functions(&self, node: &Node) -> Lowered<bool> {
        let (Kind::Expr(Expr::Index), [base, _]) = (node.kind, node.children.as_slice()) else {
            return Ok(false);
        };
        let base = self.index_base(*base)?;
        let (Kind::Expr(Expr::Index), [_, index]) = (base.kind, base.children.as_slice()) else {
            return Ok(false);
        };
        Ok(base.typed.ty == Some(Type::Simple(SimpleType::Vector))
            && self.node(*index)?.typed.constant.is_none()
            && !self.context_target(node).indexes_words())
    }

    /// Whether a chain of elements and members, `node`, has an element at an index that is no
    /// constant.
    fn indexed_by_value(&self, node: &Node) -> Lowered<bool> {
        let mut at = node;
        loop {
            match (at.kind, at.children.as_slice()) {
                (Kind::Expr(Expr::Index), [base, index]) => {
                    if self.node(*index)?.typed.constant.is_none() {
                        return Ok(true);
                    }
                    at = self.node(*base)?;
                }
                (Kind::Expr(Expr::Member | Expr::Paren), [base]) => at = self.node(*base)?,
                _ => return Ok(false),
            }
        }
    }

    /// FTEF-27.5: the opcode of the first statement the target at its source statement lacks,
    /// as `QCC_PR_Statement` checks each (`QCC_OPCodeValid`); statements before the first source
    /// statement are read at that statement's target.
    fn invalid_opcode(&self) -> Option<Op> {
        let context = self.tree.context();
        let first = self.body.origins.first().map(|&(_, start)| start)?;
        self.body
            .statements
            .iter()
            .enumerate()
            .find_map(|(at, statement)| {
                let at = StatementIndex::new(u32::try_from(at).ok()?);
                let start = self.body.origin(at).unwrap_or(first);
                (!context.target_at(start).valid(statement.op)).then_some(statement.op)
            })
    }

    /// The index the next statement takes.
    fn next(&self) -> u32 {
        u32::try_from(self.body.statements.len()).unwrap_or(u32::MAX)
    }

    /// Emits `statement`; a call's value it reads is no longer live.
    fn push(&mut self, statement: BodyStatement) {
        // A call's value read, whole or a word of it, is no longer live (FTE-18.13).
        let reads = |name| matches!(name, Some(Name::Return | Name::ReturnWord(_)));
        if reads(statement.a) || reads(statement.b) {
            self.live = None;
        }
        self.body.statements.push(statement);
    }

    /// FTE-18.13: `QCC_ClobberDef(&def_ret)`, a call's value still to be read copied out of
    /// `RETURN` by its size before a call overwrites it.
    fn clobber(&mut self) {
        if let Some(words) = self.live.take() {
            let copy = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(Name::Return),
                b: Some(copy),
                ..BodyStatement::bare(if words == VECTOR_WORDS {
                    Op::StoreV
                } else {
                    Op::StoreF
                })
            });
            self.copies.push(copy);
        }
    }

    /// What `name`, read before the copies from `mark` on, names now: a call's value the first
    /// of them copied out of `RETURN` is the copy, and its first word the copy itself
    /// (FTEF-31.27).
    fn renamed(&self, name: Name, mark: usize) -> Name {
        match (name, self.copies.get(mark)) {
            (Name::Return | Name::ReturnWord(0), Some(&copy)) => copy,
            (Name::ReturnWord(word), Some(&copy)) => copy.word(word).unwrap_or(name),
            _ => name,
        }
    }

    /// [`Self::statement_of`] `node`; one it cannot lower is left out when its recovery says
    /// so, what it made of it dropped.
    fn statement(&mut self, node: &Node) -> Lowered<()> {
        let mark = (self.recovery == Recovery::LeaveOut).then(|| self.mark());
        match (self.statement_of(node), mark) {
            (Err(_), Some(mark)) => {
                self.rewind(mark);
                Ok(())
            }
            (lowered, _) => lowered,
        }
    }

    /// How far the lowering has got.
    fn mark(&self) -> Mark {
        Mark {
            body: self.body.mark(),
            copies: self.copies.len(),
            live: self.live,
            unfreed: self.unfreed,
            not_of_return: self.not_of_return,
            loops: (self.loops.iter())
                .map(|l| (l.breaks.len(), l.continues.len()))
                .collect(),
            switches: self.switches.iter().map(Vec::len).collect(),
            ret_local: self.ret_local,
            labels: self.labels.len(),
            gotos: self.gotos.len(),
        }
    }

    /// Drops what the lowering made after `mark`.
    fn rewind(&mut self, mark: Mark) {
        self.body.rewind(mark.body);
        self.copies.truncate(mark.copies);
        self.live = mark.live;
        self.unfreed = mark.unfreed;
        self.not_of_return = mark.not_of_return;
        self.loops.truncate(mark.loops.len());
        for (each, (breaks, continues)) in self.loops.iter_mut().zip(mark.loops) {
            each.breaks.truncate(breaks);
            each.continues.truncate(continues);
        }
        self.switches.truncate(mark.switches.len());
        for (cases, len) in self.switches.iter_mut().zip(mark.switches) {
            cases.truncate(len);
        }
        self.ret_local = mark.ret_local;
        self.labels.truncate(mark.labels);
        self.gotos.truncate(mark.gotos);
    }

    /// `QCC_PR_ParseStatement`: the statements of `node`, each recorded at its start.
    fn statement_of(&mut self, node: &Node) -> Lowered<()> {
        // A value the statement before left is discarded with it (FTE-18.13).
        self.live = None;
        let at = self.next();
        self.body.origins.push((at, node.span.start));
        // One the statement before read word by word and freed not is copied out of `RETURN`
        // by this statement's `QCC_ClobberDef(NULL)`.
        if let Some(words) = self.unfreed.take() {
            self.push(BodyStatement {
                a: Some(Name::Return),
                b: Some(Name::Made(at)),
                ..BodyStatement::bare(if words == VECTOR_WORDS {
                    Op::StoreV
                } else {
                    Op::StoreF
                })
            });
        }
        let Kind::Stmt(stmt) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        match stmt {
            Stmt::Block => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.statement(child)?;
                }
            }
            Stmt::Empty | Stmt::Using | Stmt::Extern => {}
            // `QCC_PR_DiscardExpression`: the value is discarded, never read.
            Stmt::Expr => {
                let expr = self.only_child(node)?;
                self.discarded(expr)?;
            }
            // FTEF-34.1: `return;` from a function of no value is `RETURN` of nothing.
            // FTEF-32.24: the out parameters are written back before any `RETURN`.
            Stmt::Return if node.children.is_empty() && self.returns_void() => {
                self.return_outs()?;
                self.push(BodyStatement::bare(Op::Return));
            }
            // FTE-18.10: a bare `return` in a function that returns a value returns its `ret*`
            // local.
            Stmt::Return if node.children.is_empty() => {
                if self.function.ty.ret == Type::Unknown {
                    return Err(Gap::Stmt(stmt).into());
                }
                self.return_outs()?;
                self.push(BodyStatement {
                    a: Some(Name::RetLocal),
                    ..BodyStatement::bare(Op::Return)
                });
                self.ret_local = RetLocal::Returned;
            }
            // FTEF-34.1: `return e;` is `RETURN` of its value, as it is when its basic type is
            // the function's or the function returns `void`, else cast to the function's type.
            // FTEF-21.28: a null is returned as the zero of a vector, or of a float.
            Stmt::Return if node.typed.opcode == Some(Op::Return) => {
                let gap = Gap::Stmt(stmt);
                let value = self.only_child(node)?;
                let ret = &self.function.ty.ret;
                let null = value.typed.constant.is_some_and(Constant::null);
                let to = self.function.index.etype(ret).ok_or(gap)?;
                let returns_void = self.returns_void();
                let mut returned = self.value(value)?;
                if !null && !returns_void {
                    returned = self.converted(node, value, returned, to, gap)?.0;
                }
                if null {
                    let kind = if to == Etype::Vector {
                        ImmediateKind::Vector
                    } else {
                        ImmediateKind::Float
                    };
                    returned = Name::Immediate(Immediate {
                        kind,
                        words: [0, 0, 0],
                    });
                }
                self.return_outs()?;
                self.push(BodyStatement {
                    a: Some(returned),
                    ..BodyStatement::bare(Op::Return)
                });
            }
            Stmt::ReturnSet => self.return_set(node)?,
            // FTEF-35.8: `exit;` is a `DONE`, the out parameters written back first.
            Stmt::Exit => {
                self.return_outs()?;
                self.push(BodyStatement::bare(Op::Done));
            }
            // FTEF-35.8: `loop s` is `s`, then a `GOTO` back to it; a `break` leaves the loop
            // and a `continue` goes to its top.
            Stmt::Loop => {
                let top = self.next();
                self.loops.push(Loop::default());
                self.statement(self.only_child(node)?)?;
                let back = self.jump(Op::Goto, None);
                self.target(back, top);
                self.close_loop(top)?;
            }
            // FTEF-20.5: `state [frame, next];` generates what a body's state header does.
            Stmt::State => self.state(node)?,
            Stmt::Thinktime => self.thinktime(node)?,
            Stmt::If(test) => self.if_stmt(node, test)?,
            Stmt::While(outcome) => self.while_stmt(node, outcome)?,
            Stmt::Do(outcome) => self.do_stmt(node, outcome)?,
            Stmt::For => self.for_stmt(node)?,
            // FTEF-34.3: `break` and `continue` are `GOTO`s out of the loop and to its test.
            Stmt::Break | Stmt::Continue => {
                let at = self.jump(Op::Goto, None);
                let inner = self.loops.last_mut().ok_or(Gap::Stmt(stmt))?;
                if stmt == Stmt::Break {
                    inner.breaks.push(at);
                } else {
                    inner.continues.push(at);
                }
            }
            Stmt::Local => {
                for &id in &node.children {
                    let child = self.node(id)?;
                    self.local(child)?;
                }
            }
            Stmt::Switch => self.switch(node)?,
            Stmt::Case => {
                // A case's value is read where its label stands, its strings numbered there.
                let at = self.next();
                let names = node
                    .children
                    .iter()
                    .map(|&id| self.value(self.node(id)?))
                    .collect::<Result<Vec<_>, _>>()?;
                let cases = self.switches.last_mut().ok_or(Gap::Stmt(stmt))?;
                cases.push(Case {
                    values: node.children.clone(),
                    names,
                    op: node.typed.opcode,
                    at,
                });
            }
            // FTEF-18.23: a label stands at the next statement; the first of a name is kept,
            // a later one being "Duplicate label".
            Stmt::Label => {
                let name = self.tree.label(node).ok_or(Gap::Stmt(stmt))?;
                let at = self.next();
                self.labels.push((name.to_owned(), at));
            }
            // FTEF-18.23, GMQ-19.1: `goto name;` is a `GOTO` to the label, which may stand after
            // it.
            Stmt::Goto => match node.children.as_slice() {
                [target] => self.computed_goto(self.node(*target)?)?,
                _ => {
                    let name = self.tree.label(node).ok_or(Gap::Stmt(stmt))?;
                    let at = self.jump(Op::Goto, None);
                    self.gotos.push((at, name.to_owned()));
                }
            },
            Stmt::Return | Stmt::Asm => {
                return Err(Gap::Stmt(stmt).into());
            }
        }
        self.live = None;
        Ok(())
    }

    /// GMQ-19.3: a computed `goto`'s target: a ternary the jump the check chose on its condition
    /// to its second arm, each arm a computed `goto` (a constant condition, which the check
    /// folded, has only the arm it takes); a name a `GOTO` to its label.
    fn computed_goto(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Goto);
        match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Ternary), [_, taken]) => self.computed_goto(self.node(*taken)?),
            (Kind::Expr(Expr::Ternary), [condition, then, otherwise]) => {
                let op = node.typed.opcode.ok_or(gap)?;
                let test = self.test(
                    self.node(*condition)?,
                    op,
                    NotBefore::Droppable,
                    LiveCall::Copied,
                )?;
                self.computed_goto(self.node(*then)?)?;
                self.land(test);
                self.computed_goto(self.node(*otherwise)?)
            }
            (Kind::Expr(Expr::Name), []) => {
                let name = self.tree.label(node).ok_or(gap)?;
                let at = self.jump(Op::Goto, None);
                self.gotos.push((at, name.to_owned()));
                Ok(())
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-32.4: a local's declarator: the local made where the next statement goes, then
    /// its value stored to it, or made in it by the statement that made the value
    /// (`opt_assignments`). FTEF-18.2: a nested function's body, its number stored to the local
    /// each time the function runs; a `static` local's is its value, stored by no statement. A
    /// constant's or a `static` one's initial value and a boolean local are not covered yet.
    fn local(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let Kind::Local(init) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        // A declarator the check made no definition of, such as `thinktime e : t;` read as
        // one where the keyword is not, makes nothing.
        let Some(def) = node.typed.def else {
            return match (init, node.children.is_empty()) {
                (Init::Absent, true) => Ok(()),
                // FTEF-6.40: a `.union { ... };`, the check's node of no definition, whose
                // fields are the function's locals, made here.
                (Init::Other, true) => {
                    let at = self.next();
                    self.body.effects.push((at, Effect::Fields(node.span)));
                    Ok(())
                }
                _ => Err(gap.into()),
            };
        };
        let index = self.function.index;
        if init == Init::Copied {
            return self.copied_local(node, def);
        }
        // FTE-14.9: the store of a word by the local's type, `OP_STORE_I` on any target.
        let etype = node.typed.etype.ok_or(gap)?;
        let store = definition_store(etype);
        let array = index.array_len(def).is_some();
        if array && !matches!(init, Init::Absent | Init::Other) {
            return Err(gap.into());
        }
        let at = self.next();
        self.body
            .effects
            .push((at, Effect::Make(Name::Def(def, 0))));
        match init {
            Init::Absent => Ok(()),
            Init::Stored => {
                let value_node = self.only_child(node)?;
                let null = value_node.typed.constant.is_some_and(Constant::null);
                let value = self.value(value_node)?;
                // FTEF-32.4: a value of another type is cast to the local's first; a boolean's
                // is compared with zero first (FTEF-23.8).
                let boolean = index
                    .def(def)
                    .and_then(|local| local.ty.fteqcc_scalar())
                    .is_some_and(CScalar::is_boolean);
                let mut value = if boolean {
                    let from = value_node.typed.etype.ok_or(gap)?;
                    let read = (value, value_node.typed.constant);
                    let (compared, read) = self.truth(node, read, from, gap)?;
                    self.convert(node, compared, read, etype, gap)?.0
                } else {
                    self.converted(node, value_node, value, etype, gap)?.0
                };
                // FTE-14.9: `QCC_PR_GenerateInitializerType`'s stores, one for a word or a vector.
                let pieces = self
                    .context_target(node)
                    .initialiser_pieces(etype.words(), etype.initialiser_store());
                let local = Name::Def(def, 0);
                let &[(store, 0, None)] = pieces.as_slice() else {
                    if null {
                        return Err(gap.into());
                    }
                    for (op, word, _) in pieces {
                        self.push(BodyStatement {
                            a: value.word(word),
                            b: local.word(word),
                            ..BodyStatement::bare(op)
                        });
                    }
                    return Ok(());
                };
                // FTEF-27.21: a null is stored from a zero of the store's size, a word's the
                // integer 0.
                if null {
                    value = null_zero(store);
                }
                let local = Some(Name::Def(def, 0));
                // `QCC_PR_StatementFlags`'s own fold, which has no width test (DIFF-14.11).
                if let Some(made) = self.made_last(value) {
                    made.c = local;
                    return Ok(());
                }
                self.push(BodyStatement {
                    a: Some(value),
                    b: local,
                    ..BodyStatement::bare(store)
                });
                Ok(())
            }
            Init::Body => {
                self.push(BodyStatement {
                    a: Some(Name::Nested(def)),
                    b: Some(Name::Def(def, 0)),
                    ..BodyStatement::bare(Op::StoreFnc)
                });
                Ok(())
            }
            Init::StaticBody => {
                let at = self.next();
                self.body
                    .effects
                    .push((at, Effect::Nested(Name::Def(def, 0))));
                Ok(())
            }
            Init::Other => self.aggregate(node, def, store),
            // FTEF-34.20, FTEF-19.91: a constant or `static` local's constant value is its initial
            // value, converted to its type and stored by no statement: a number's the words it
            // folded to, a string's its literal's text.
            Init::Value => {
                let value_node = self.only_child(node)?;
                let value = self.value(value_node)?;
                let constant = self
                    .converted(node, value_node, value, etype, gap)?
                    .1
                    .ok_or(gap)?;
                let local = Name::Def(def, 0);
                let effect = match constant.immediate() {
                    Some(words) => Effect::Value(local, words),
                    None if value_node.kind == Kind::Expr(Expr::Literal) => Effect::Constant(local),
                    None => return Err(gap.into()),
                };
                let at = self.next();
                self.body.effects.push((at, effect));
                Ok(())
            }
            Init::Copied => Err(gap.into()),
        }
    }

    /// FTE-14.9: a struct's or a union's local given a value of its own type, a definition's or
    /// an element's, copied by `QCC_PR_GenerateInitializerType`'s stores, each a word of the
    /// two, the local made first.
    fn copied_local(&mut self, node: &Node, def: DefId) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let ty = &self.function.index.def(def).ok_or(gap)?.ty;
        let words = self.shape_of(ty).ok_or(gap)?.words;
        let at = self.next();
        self.body
            .effects
            .push((at, Effect::Make(Name::Def(def, 0))));
        let from = self
            .struct_place(self.only_child(node)?)
            .map_err(|stop| stop.within(gap))?;
        let to = Name::Def(def, 0);
        for (op, word, _) in self
            .context_target(node)
            .initialiser_pieces(words, Op::StoreF)
        {
            // The value's first word is the value itself, a block's start.
            self.push(BodyStatement {
                a: match word {
                    0 => Some(from),
                    word => from.word(word),
                },
                b: to.word(word),
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }

    /// FTE-13.1: a local's braces, `vector v = {x, y, z};` or an array's elements, each read
    /// and stored to its word in turn by `store`, a vector's components by `STORE_F`, or folded
    /// into the statement that made it; a null is stored from a zero. A `const` local's braces
    /// are its value at compile time (FTEF-32.13); a `static` one's are its initial value, no
    /// part of its node, and generate no statement (FTEF-32.21). Braces of a struct, an
    /// element's own braces, and a part of another type than its word's, are not covered.
    fn aggregate(&mut self, node: &Node, def: DefId, store: Option<Op>) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let index = self.function.index;
        if index.is_constant(def) {
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Constant(Name::Def(def, 0))));
            return Ok(());
        }
        let ty = index.def(def).map(|local| &local.ty).ok_or(gap)?;
        let vector = Type::Simple(SimpleType::Vector);
        let shaped = self.shape_of(ty).is_some();
        let array = index.array_len(def).is_some();
        // FTE-14.10: a struct's or a union's braces are its members', an array of them or of
        // vectors each element's, a value or braces of the element's type.
        if shaped && !array {
            return self.struct_braces(node, &node.children, (def, 0), ty);
        }
        if array && (shaped || *ty == vector) {
            let words = self.element_words(Some(ty)).ok_or(gap)?;
            for (at, &id) in (0_u32..).zip(&node.children) {
                let at = at.saturating_mul(words);
                let part = self.node(id)?;
                match part.kind {
                    Kind::Expr(Expr::Braces) if shaped => {
                        self.struct_braces(node, &part.children, (def, at), ty)?;
                    }
                    Kind::Expr(Expr::Braces) => {
                        self.vector_parts(node, &part.children, (def, at))?;
                    }
                    _ => self.store_part(node, part, Name::Def(def, at), ty)?,
                }
            }
            return Ok(());
        }
        let part = match index.array_len(def) {
            // A vector's braces are a float a word.
            None if *ty == vector => (Type::Simple(SimpleType::Float), Op::StoreF, 1),
            Some(_) if self.element_words(Some(ty)) == Some(1) => {
                (ty.clone(), store.ok_or(gap)?, 1)
            }
            // FTE-14.9: an element of two words, a double's or a 64-bit integer's, stored as a
            // local's initialiser is, by `QCC_PR_GenerateInitializerType`'s pieces.
            Some(_) if self.element_words(Some(ty)) == Some(PAIR_WORDS) => {
                (ty.clone(), Op::StoreI64, PAIR_WORDS)
            }
            Some(_) | None => return Err(gap.into()),
        };
        let (part, store, width) = part;
        let target = self.context_target(node);
        let mut word: u32 = 0;
        for &id in &node.children {
            let value = self.node(id)?;
            if value.typed.ty.as_ref() != Some(&part) {
                return Err(gap.into());
            }
            let null = value.typed.constant.is_some_and(Constant::null);
            let mut value = self.value(value)?;
            let at = word;
            let to = Some(Name::Def(def, word));
            word = word.saturating_add(width);
            if width == PAIR_WORDS {
                if null {
                    value = null_zero(store);
                }
                for (op, piece, _) in target.initialiser_pieces(width, store) {
                    self.push(BodyStatement {
                        a: value.word(piece),
                        b: Some(Name::Def(def, at.saturating_add(piece))),
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            // `QCC_PR_StatementFlags`'s own fold, which has no width test (DIFF-14.11).
            if let Some(made) = self.made_last(value) {
                made.c = to;
                continue;
            }
            // FTEF-27.21: a null is stored from a zero of the store's size.
            if null {
                value = null_zero(store);
            }
            self.push(BodyStatement {
                a: Some(value),
                b: to,
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTE-14.10: a local struct's or union's braces `parts`, stored from the word `base` of
    /// `def` as `QCC_PR_ParseInitializerType` reads them: each part is its member's, in the
    /// members' order or the one a `.name =` gives it, a value stored to the member's words
    /// ([`Self::store_part`]) and a member's own braces read as its type's
    /// ([`Self::member_braces`]); then each member at a word no part was stored at is stored a
    /// zero, one store of its type, of an array its first element's, so a union's other
    /// members are not. `at` is the local's node.
    fn struct_braces(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
        ty: &Type,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let shape = self.shape_of(ty).ok_or(gap)?;
        // FTE-14.10: braces walk the members a word places, which a bitfield, a narrow integer
        // or an unnamed member is not, and take every part designated or none ("designated
        // initialisers require all members to be initialised the same way"); any other braces
        // are not lowered.
        let mut designated = Vec::with_capacity(parts.len());
        for &id in parts {
            designated.push(self.node(id)?.kind == Kind::Expr(Expr::Designated));
        }
        let mixed = designated.contains(&true) && designated.contains(&false);
        if !shape.placed() || mixed {
            return Err(gap.into());
        }
        let members = shape.members.clone();
        // FTEF-5.2: an array type's braces are its one unnamed member's elements.
        if let [member] = members.as_slice()
            && member.name.is_empty()
        {
            return self.member_braces(at, parts, (def, base), member);
        }
        // `isinited`: the words a part has been stored at, a union's members sharing one.
        let mut set: Vec<u32> = Vec::new();
        for (place, &id) in parts.iter().enumerate() {
            let mut part = self.node(id)?;
            let member = if part.kind == Kind::Expr(Expr::Designated) {
                let name = part.typed.member.as_deref().ok_or(gap)?;
                part = self.only_child(part)?;
                members.iter().find(|member| member.name == name)
            } else {
                members.get(place)
            };
            let member = member.ok_or(gap)?;
            set.push(member.word);
            let word = base.saturating_add(member.word);
            if part.kind == Kind::Expr(Expr::Braces) {
                self.member_braces(at, &part.children, (def, word), member)?;
            } else if member.elements.is_none() {
                self.store_part(at, part, Name::Def(def, word), &member.ty)?;
            } else {
                return Err(gap.into());
            }
        }
        // "anything not already set needs to be filled with a default value."
        for member in &members {
            if !set.contains(&member.word) {
                set.push(member.word);
                let to = Name::Def(def, base.saturating_add(member.word));
                self.initialiser_store(at, (Zeroes::integer(), Zero::Zero), to, &member.ty)?;
            }
        }
        Ok(())
    }

    /// FTE-14.10: the braces `parts` of `member`, one member of a struct's braces, stored from
    /// the word `base` of `def`: a struct's or a union's are its own members'
    /// ([`Self::struct_braces`]), a vector's up to three floats ([`Self::vector_parts`]), and
    /// an array's its elements, each a value or braces of the element's type.
    fn member_braces(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
        member: &MemberShape,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        if let Some(count) = member.elements {
            let words = self.element_words(Some(&member.ty)).ok_or(gap)?;
            let element = MemberShape {
                elements: None,
                ..member.clone()
            };
            if parts.len() > usize::try_from(count).map_err(|_| gap)? {
                return Err(gap.into());
            }
            for (index, &id) in (0_u32..).zip(parts) {
                let word = base.saturating_add(index.saturating_mul(words));
                let part = self.node(id)?;
                if part.kind == Kind::Expr(Expr::Braces) {
                    self.member_braces(at, &part.children, (def, word), &element)?;
                } else {
                    self.store_part(at, part, Name::Def(def, word), &member.ty)?;
                }
            }
            return Ok(());
        }
        if self.shape_of(&member.ty).is_some() {
            return self.struct_braces(at, parts, (def, base), &member.ty);
        }
        if self.function.index.etype(&member.ty) != Some(Etype::Vector) {
            return Err(gap.into());
        }
        self.vector_parts(at, parts, (def, base))
    }

    /// FTE-14.10: a vector's braces, read as an array of up to three floats ("vectors can be
    /// treated as an array of 3 floats"): each value stored as a float to its word from `base`
    /// of `def`; a word none is given is not filled.
    fn vector_parts(
        &mut self,
        at: &Node,
        parts: &[NodeId],
        (def, base): (DefId, u32),
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        if parts.len() > VECTOR_COMPONENTS {
            return Err(gap.into());
        }
        let float = Type::Simple(SimpleType::Float);
        for (word, &id) in (0_u32..).zip(parts) {
            let part = self.node(id)?;
            if part.kind == Kind::Expr(Expr::Braces) {
                return Err(gap.into());
            }
            self.store_part(at, part, Name::Def(def, base.saturating_add(word)), &float)?;
        }
        Ok(())
    }

    /// FTE-14.10, FTEF-32.4: one value of a local's braces, `part`, read, cast to `ty` when
    /// its type is another, and stored to `to` by [`Self::initialiser_store`], or made there by
    /// the statement that made it (FTEF-29.13), unless that statement's result is wider than
    /// `ty` (DIFF-14.11).
    fn store_part(&mut self, at: &Node, part: &Node, to: Name, ty: &Type) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let null = part.typed.constant.is_some_and(Constant::null);
        let read = self.value(part)?;
        let (Some(from), Some(etype)) = (part.typed.etype, self.function.index.etype(ty)) else {
            return Err(gap.into());
        };
        let value = if from == etype {
            read
        } else {
            self.converted(at, part, read, etype, gap)?.0
        };
        let words = self.element_words(Some(ty)).ok_or(gap)?;
        if let Some(made) = self.collapsed(value, words) {
            made.c = Some(to);
            return Ok(());
        }
        let zero = if null { Zero::Zero } else { Zero::Value };
        self.initialiser_store(at, (value, zero), to, ty)
    }

    /// FTE-14.9: `value` stored to `to`, of type `ty`, by `QCC_PR_GenerateInitializerType`'s
    /// stores ([`OpcodeTarget::initialiser_pieces`]), each a word of the two; a zero from
    /// zeroes of each store's size, a word stored alone from the integer 0.
    fn initialiser_store(
        &mut self,
        at: &Node,
        (value, zero): (Name, Zero),
        to: Name,
        ty: &Type,
    ) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Local);
        let words = self.element_words(Some(ty)).ok_or(gap)?;
        let lone = self
            .function
            .index
            .etype(ty)
            .ok_or(gap)?
            .initialiser_store();
        let steps = self.context_target(at).initialiser_pieces(words, lone);
        if steps.len() > 1 && zero == Zero::Value && value.word(0).is_none() {
            return Err(gap.into());
        }
        for (op, word, half) in steps {
            let word_of = |name: Name| {
                if word == 0 {
                    Some(name)
                } else {
                    name.word(word)
                }
            };
            let a = match zero {
                Zero::Zero => match (op, half) {
                    (Op::StoreFld, None) => None,
                    _ => Zeroes::OfAnInitialiser.source(op, half.unwrap_or(0)),
                }
                .or(Some(Zeroes::integer())),
                Zero::Value => word_of(value),
            };
            self.push(BodyStatement {
                a,
                b: word_of(to),
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }

    /// FTEF-34.2: `if (c) a; else b;`, the jump the check chose past `a` when `c` does not
    /// hold (holds, for `if not`), and a `GOTO` past `b` after `a`. A constant condition is no
    /// test: the branch it never takes is generated and dropped, what it made kept
    /// (`QCC_UngenerateStatements`).
    fn if_stmt(&mut self, node: &Node, test: IfTest) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::If(test));
        let outcome = test.outcome();
        let (condition, then, otherwise) = match node.children.as_slice() {
            [condition, then] => (*condition, *then, None),
            [condition, then, otherwise] => (*condition, *then, Some(*otherwise)),
            _ => return Err(gap.into()),
        };
        let condition = self.node(condition)?;
        let Some(op) = node.typed.opcode else {
            let constant = condition.typed.constant.ok_or(gap)?;
            let zero = constant_zero(constant);
            if test == IfTest::Bang && constant.const_type() == ConstType::Float {
                // FTEF-34.2: `!c` folds, and the constant it folds to is made.
                let at = self.next();
                let not = float_immediate(if zero { 1.0 } else { 0.0 });
                self.body.effects.push((at, Effect::Make(not)));
            }
            let arm = if zero == (outcome == Outcome::Holds) {
                Arm::Otherwise
            } else {
                Arm::Then
            };
            return self.constant_if(condition, arm, then, otherwise);
        };
        let float = Type::Simple(SimpleType::Float);
        let not = match &condition.typed.ty {
            Some(ty) if test == IfTest::Bang && as_stored(ty, &float) => Some(Op::NotF),
            Some(Type::Simple(SimpleType::String)) if test == IfTest::Bang => {
                let flags = self.tree.context().flags_at(condition.span.start);
                Etype::String.logical_not(flags)
            }
            _ => None,
        };
        let test = if let Some(not) = not {
            // FTEF-34.2: `if !(c)` of a float or a string tests `!c` as `if` tests a condition.
            let tested = self.value(condition)?;
            let made = self.not_of(not, tested);
            self.jump_of(condition, made, op, NotBefore::Droppable, LiveCall::Copied)?
        } else {
            self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?
        };
        self.statement(self.node(then)?)?;
        let Some(otherwise) = otherwise else {
            self.land(test);
            return Ok(());
        };
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        self.statement(self.node(otherwise)?)?;
        self.land(skip);
        Ok(())
    }

    /// FTEF-34.2: `if (c) a; else b;` of a constant `c`, which takes `arm`: for `b`, a `GOTO`
    /// past `a`, then `a`, both dropped; for `a`, `a`, then a `GOTO` past `b` and `b`, both
    /// dropped. A label or a `case` in a dropped branch is not lowered.
    fn constant_if(
        &mut self,
        condition: &Node,
        arm: Arm,
        then: NodeId,
        otherwise: Option<NodeId>,
    ) -> Lowered<()> {
        let skips = arm == Arm::Otherwise;
        self.value(condition)?;
        let start = self.body.statements.len();
        if skips {
            self.jump(Op::Goto, None);
        }
        self.statement(self.node(then)?)?;
        if skips {
            self.truncate(start);
        }
        let Some(otherwise) = otherwise else {
            return Ok(());
        };
        let here = self.body.statements.len();
        if !skips {
            self.jump(Op::Goto, None);
        }
        self.statement(self.node(otherwise)?)?;
        if !skips {
            self.truncate(here);
        }
        Ok(())
    }

    /// `QCC_UngenerateStatements` back to `from`: the statements from it on dropped, what each
    /// made and the temporary it took still made, in order among what was recorded between
    /// them, all before the statement that follows (FTE-3.6). What follows is recorded where
    /// the last statement read started.
    fn truncate(&mut self, from: usize) {
        let first = u32::try_from(from).unwrap_or(u32::MAX);
        let mut between = Vec::new();
        self.body.effects.retain(|&(at, effect)| {
            let moved = at >= first;
            if moved {
                between.push((at, effect));
            }
            !moved
        });
        let statements = self.body.statements.split_off(from);
        let mut between = between.into_iter().peekable();
        let mut dropped = Vec::new();
        for (index, statement) in (first..).zip(&statements) {
            while let Some((_, effect)) = between.next_if(|&(at, _)| at <= index) {
                dropped.push(effect.dropped());
            }
            dropped.extend(statement.effects(StatementIndex::new(index)));
        }
        dropped.extend(between.map(|(_, effect)| effect.dropped()));
        let kept = self.next();
        self.body
            .effects
            .extend(dropped.into_iter().map(|effect| (kept, effect)));
        // FTE-3.6: a `case` the dropped statements recorded is forgotten; one at the statement
        // rewound to is kept (DIFF-14.10).
        for cases in &mut self.switches {
            cases.retain(|case| case.at <= first);
        }
        for ended in &mut self.loops {
            ended.breaks.retain(|&at| at < from);
            ended.continues.retain(|&at| at < from);
        }
        if let Some(&(_, origin)) = self.body.origins.last() {
            self.body.origins.retain(|&(at, _)| at < kept);
            self.body.origins.push((kept, origin));
        }
    }

    /// FTEF-34.3: `while (c) s`: the jump the check chose past the loop when `c` does not hold
    /// (holds, for `until`), `s`, and a `GOTO` back to the test. A `break` leaves the loop and a
    /// `continue` goes to the test. A constant float condition is no test: a `GOTO` past the
    /// loop when the loop never runs, and nothing when it runs until a `break`.
    fn while_stmt(&mut self, node: &Node, outcome: Outcome) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::While(outcome));
        let [condition, body] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let condition = self.node(*condition)?;
        let top = self.next();
        let test = if let Some(zero) = float_zero(condition) {
            self.value(condition)?;
            (zero == (outcome == Outcome::Holds)).then(|| self.jump(Op::Goto, None))
        } else {
            let op = node.typed.opcode.ok_or(gap)?;
            Some(self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?)
        };
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let back = self.jump(Op::Goto, None);
        self.target(back, top);
        if let Some(test) = test {
            self.land(test);
        }
        self.close_loop(top)
    }

    /// FTEF-34.3: `do s while (c);`: `s`, then the jump the check chose back to `s` when `c`
    /// holds (fails, for `until`). A `break` leaves the loop and a `continue` goes to the test.
    /// A constant condition is no test: a `GOTO` back when the loop repeats, and nothing when
    /// it does not. A constant string is not covered yet.
    fn do_stmt(&mut self, node: &Node, outcome: Outcome) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Do(outcome));
        let [body, condition] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let top = self.next();
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let at = self.next();
        let condition = self.node(*condition)?;
        if let Some(constant) = condition.typed.constant {
            if constant.const_type() == ConstType::String {
                return Err(gap.into());
            }
            self.value(condition)?;
            let [word, ..] = constant.words();
            if (word == 0) == (outcome == Outcome::Fails) {
                let back = self.jump(Op::Goto, None);
                self.target(back, top);
            }
        } else {
            let op = node.typed.opcode.ok_or(gap)?;
            let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
            self.target(test, top);
        }
        self.close_loop(at)
    }

    /// FTEF-34.3: `for (init; c; step) s`: the init clause, its values discarded, the `IFNOT` the
    /// check chose past the loop of the last condition (none without one), `s`, the step's
    /// statements, read before `s` and moved after it with what they make, and a `GOTO` back to the
    /// condition. A `break` leaves the loop and a `continue` goes to the step. A step that jumps,
    /// or makes a vector the moved statements would no longer follow, is not covered.
    fn for_stmt(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::For);
        let [init, condition, step, body] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let begin = self.next();
        self.body.effects.push((begin, Effect::ForBegin));
        for &id in &self.node(*init)?.children {
            let child = self.node(id)?;
            match child.kind {
                Kind::Local(_) => self.local(child)?,
                Kind::Stmt(Stmt::Local) => {
                    for &id in &child.children {
                        self.local(self.node(id)?)?;
                    }
                }
                _ => self.discarded(child)?,
            }
        }
        self.live = None;
        let top = self.next();
        let test = match self.node(*condition)?.children.split_last() {
            Some((last, first)) => {
                for &id in first {
                    self.value(self.node(id)?)?;
                }
                let op = node.typed.opcode.ok_or(gap)?;
                Some(self.test(
                    self.node(*last)?,
                    op,
                    NotBefore::Droppable,
                    LiveCall::Tested,
                )?)
            }
            None => None,
        };
        let before_step = self.body.statements.len();
        let from = self.next();
        for &id in &self.node(*step)?.children {
            self.discarded(self.node(id)?)?;
        }
        self.live = None;
        let mut moved = self.body.statements.split_off(before_step);
        let jumps = moved.iter().any(|statement| {
            [statement.a, statement.b, statement.c]
                .iter()
                .any(|name| matches!(name, Some(Name::Jump(_))))
        });
        let blocks = self.body.effects.iter().any(|&(at, effect)| {
            at >= from && matches!(effect, Effect::Block(_) | Effect::BlockFor { .. })
        });
        if jumps || blocks {
            return Err(gap.into());
        }
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let next = self.next();
        let by = next.saturating_sub(from);
        for statement in &mut moved {
            statement.shift_made(from, by);
        }
        self.body.statements.extend(moved);
        let back = self.jump(Op::Goto, None);
        self.target(back, top);
        if let Some(test) = test {
            self.land(test);
        }
        self.close_loop(next)?;
        let end = self.next();
        self.body.effects.push((end, Effect::ForEnd));
        Ok(())
    }

    /// Ends the innermost loop: its `break`s go to the next statement, its `continue`s to
    /// `continued`.
    fn close_loop(&mut self, continued: u32) -> Lowered<()> {
        let ended = self.loops.pop().ok_or(Internal::Unlowered)?;
        let end = self.next();
        for at in ended.breaks {
            self.target(at, end);
        }
        for at in ended.continues {
            self.target(at, continued);
        }
        Ok(())
    }

    /// FTEF-34.5: `switch (e) s`: `e`, a call's value copied out of `RETURN`; the jump the
    /// check chose to the table after `s`, `OP_SWITCH_*` of `e` or a `GOTO`; `s`, then a `GOTO`
    /// past the table unless `s` ends by jumping away and nothing lands after it; the table,
    /// each `case` an `OP_CASE` or `OP_CASERANGE`, or a comparison and its jump, then a `GOTO`
    /// to `default`. A `break` leaves the switch, a `continue` belongs to the loop around it.
    /// A case of another type than the switch's is converted to it where the table reads it.
    fn switch(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Switch);
        let op = node.typed.opcode.ok_or(gap)?;
        let [scrutinee, body @ ..] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let scrutinee = self.node(*scrutinee)?;
        let ty = scrutinee.typed.ty.as_ref().ok_or(gap)?;
        let mut tested = self.value(scrutinee)?;
        // FTE-18.13: the jump copies a call's value the cases still read.
        if self.live.is_some() {
            let mark = self.copies.len();
            self.clobber();
            tested = self.renamed(tested, mark);
        }
        let table = self.jump(op, (op != Op::Goto).then_some(tested));
        let start = self.next();
        self.loops.push(Loop::default());
        self.switches.push(Vec::new());
        for &id in body {
            self.statement(self.node(id)?)?;
        }
        let cases = self.switches.pop().ok_or(Internal::Unlowered)?;
        let ended = self.loops.pop().ok_or(Internal::Unlowered)?;
        if !ended.continues.is_empty() {
            let outer = self.loops.last_mut().ok_or(gap)?;
            outer.continues.extend(ended.continues);
        }
        let here = self.next();
        let jumps_out = here != start
            && self
                .body
                .statements
                .last()
                .is_some_and(|last| matches!(last.op, Op::Return | Op::Done | Op::Goto));
        // FTE-3.7: a `case` at the statement after the body, or a jump to it, lands there.
        let landed = cases.iter().any(|case| case.at == here)
            || self.body.statements.iter().any(|statement| {
                [statement.a, statement.b, statement.c].contains(&Some(Name::Jump(here)))
            });
        let past = (!jumps_out || landed).then(|| self.jump(Op::Goto, None));
        self.land(table);
        let mut default = None;
        for case in cases {
            let values = case
                .values
                .iter()
                .map(|&id| self.node(id))
                .collect::<Result<Vec<_>, _>>()?;
            // A case of another type is converted to the switch's where the table reads it, a
            // constant made there.
            let mut vals: Vec<Val> = Vec::with_capacity(values.len());
            for (&name, value) in case.names.iter().zip(&values) {
                vals.push(if value.typed.ty.as_ref() == Some(ty) {
                    (name, value.typed.constant)
                } else {
                    let to = self.function.index.etype(ty).ok_or(gap)?;
                    self.converted(node, value, name, to, gap)?
                });
            }
            let names: Vec<Name> = vals.iter().map(|&(name, _)| name).collect();
            let on = (tested, scrutinee.typed.constant);
            let jump = match (values.as_slice(), names.as_slice(), op) {
                ([], _, _) => {
                    default = Some(case.at);
                    continue;
                }
                // A case of 0 is the test of the value itself.
                ([value], _, Op::Goto)
                    if value
                        .typed
                        .constant
                        .is_some_and(|c| matches!(c.words(), [0, ..])) =>
                {
                    let op = case.op.ok_or(gap)?;
                    self.jump_of(
                        scrutinee,
                        tested,
                        op,
                        NotBefore::Droppable,
                        LiveCall::Copied,
                    )?
                }
                ([_], [value], Op::Goto) => {
                    let eq = self
                        .function
                        .index
                        .etype(ty)
                        .and_then(Etype::switch_eq)
                        .ok_or(gap)?;
                    // `QCC_PR_StatementFlags` of the comparison: folded of two constants,
                    // emulated where the target lacks it.
                    let case = vals.first().copied().unwrap_or((*value, None));
                    let equal = self.emit(node, None, eq, on, Some(case), gap)?.0;
                    self.jump(Op::IfI, Some(equal))
                }
                ([_, _], [_, _], Op::Goto) => {
                    let (ge, le, and) = self
                        .function
                        .index
                        .etype(ty)
                        .and_then(Etype::case_range)
                        .ok_or(gap)?;
                    let op = case.op.ok_or(gap)?;
                    let (Some(&min), Some(&max)) = (vals.first(), vals.get(1)) else {
                        return Err(gap.into());
                    };
                    let above = self.emit(node, None, ge, on, Some(min), gap)?;
                    let below = self.emit(node, None, le, on, Some(max), gap)?;
                    let within = self.emit(node, None, and, above, Some(below), gap)?.0;
                    self.jump(op, Some(within))
                }
                ([_], [value], _) => self.jump(Op::Case, Some(*value)),
                ([_, _], [low, high], _) => {
                    let at = self.body.statements.len();
                    self.push(BodyStatement {
                        a: Some(*low),
                        b: Some(*high),
                        ..BodyStatement::bare(Op::Caserange)
                    });
                    at
                }
                _ => return Err(gap.into()),
            };
            self.target(jump, case.at);
        }
        if let Some(at) = default {
            let jump = self.jump(Op::Goto, None);
            self.target(jump, at);
        }
        if let Some(past) = past {
            self.land(past);
        }
        let end = self.next();
        for at in ended.breaks {
            self.target(at, end);
        }
        Ok(())
    }

    /// The jump `op` the check chose of `condition` by its type; its index, its target to be
    /// set. A call's value still live is copied before the jump, or for `call`
    /// [`LiveCall::Tested`] tested and left live (FTE-18.13); an `IFNOT` drops a `NOT` before
    /// it as `not` lets it (FTEF-34.16).
    fn test(&mut self, condition: &Node, op: Op, not: NotBefore, call: LiveCall) -> Lowered<usize> {
        let tested = self.value(condition)?;
        self.jump_of(condition, tested, op, not, call)
    }

    /// The jump `op` of `condition`, read as `tested`, as [`Fteqcc::test`] makes it. A vector
    /// under `ifvector` is tested by its `NOT_V`, which the jump the check chose for the other
    /// outcome reads and no jump drops (FTEF-30.21).
    fn jump_of(
        &mut self,
        condition: &Node,
        tested: Name,
        op: Op,
        not: NotBefore,
        call: LiveCall,
    ) -> Lowered<usize> {
        if condition.typed.ty == Some(Type::Simple(SimpleType::Vector))
            && self
                .tree
                .context()
                .flags_at(condition.span.start)
                .has(FteFlag::Ifvector)
        {
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(tested),
                c: Some(made),
                ..BodyStatement::bare(Op::NotV)
            });
            return Ok(self.jump(op, Some(made)));
        }
        self.jump_on(condition, tested, op, not, call)
    }

    /// The jump `op` of `condition`, read as `tested`, once [`Fteqcc::jump_of`] has made a
    /// vector's `NOT_V`: a call's value still live copied first, an `IFNOT` of a `NOT` the
    /// statement before made shortened to the `IF` of its operand (FTEF-34.16), and a float's or
    /// a string's jump the target lacks a comparison with 0 (FTEF-30.19).
    fn jump_on(
        &mut self,
        condition: &Node,
        mut tested: Name,
        mut op: Op,
        not: NotBefore,
        call: LiveCall,
    ) -> Lowered<usize> {
        if self.live.is_some() && call == LiveCall::Copied {
            let mark = self.copies.len();
            self.clobber();
            tested = self.renamed(tested, mark);
        }
        let target = self.context_target(condition);
        if not == NotBefore::Droppable
            && let Some(made) = self.made_last(tested)
            && let Some(short) = shortened(op, made.op, &target)
        {
            let not = *made;
            op = short;
            self.body.statements.pop();
            let at = self.next();
            let effects = not.effects(StatementIndex::new(at));
            self.body
                .effects
                .extend(effects.into_iter().map(|effect| (at, effect)));
            tested = not.a.ok_or(Internal::Unlowered)?;
            // FTE-18.13: a call's value the `NOT` read is live again, and the jump copies it.
            if matches!(tested, Name::Return | Name::ReturnWord(_)) {
                self.live = self.not_of_return.take();
                if call == LiveCall::Copied {
                    let mark = self.copies.len();
                    self.clobber();
                    tested = self.renamed(tested, mark);
                }
            }
        }
        // FTEF-30.19: a float's or a string's jump the target lacks is the integer one of a
        // comparison with the float 0 (`QCC_PR_StatementFlags`: `var_a =
        // QCC_PR_Statement(&pr_opcodes[OP_NE_F], var_a, tmp, NULL); op =
        // &pr_opcodes[OP_IFNOT_I];`).
        let compared = match op {
            Op::IfF | Op::IfnotF => Some(Op::NeF),
            Op::IfS | Op::IfnotS => Some(Op::NeS),
            _ => None,
        };
        let (op, tested) = match compared {
            Some(compare) if !self.context_target(condition).valid(op) => {
                let jump = if matches!(op, Op::IfF | Op::IfS) {
                    Op::IfI
                } else {
                    Op::IfnotI
                };
                (jump, self.made(compare, tested, float_immediate(0.0)))
            }
            _ => (op, tested),
        };
        // `for`'s jump is the condition's statement made a jump: a call's value is still live.
        let live = self.live;
        let at = self.jump(op, Some(tested));
        if call == LiveCall::Tested {
            self.live = live;
        }
        Ok(at)
    }

    /// Emits the jump `op`, of `tested` if it is conditional, its target to be set by
    /// [`Fteqcc::land`]; its index.
    fn jump(&mut self, op: Op, tested: Option<Name>) -> usize {
        let at = self.body.statements.len();
        self.push(BodyStatement {
            a: tested,
            ..BodyStatement::bare(op)
        });
        at
    }

    /// FTEF-34.12, GMQ-19.1: each `goto` jumps to the first label of its name. The check
    /// refuses a `goto` with no such label, so one here is a tree no body has.
    fn land_gotos(&mut self) -> Lowered<()> {
        for (at, name) in std::mem::take(&mut self.gotos) {
            let (_, to) = self
                .labels
                .iter()
                .find(|(label, _)| *label == name)
                .ok_or(Internal::Unlowered)?;
            self.target(at, *to);
        }
        Ok(())
    }

    /// Sets the target of the jump at `at` to the next statement.
    fn land(&mut self, at: usize) {
        let next = self.next();
        self.target(at, next);
    }

    /// Sets the target of the jump at `at` to the statement `to`.
    fn target(&mut self, at: usize, to: u32) {
        if let Some(jump) = self.body.statements.get_mut(at) {
            let to = Some(Name::Jump(to));
            match jump.op {
                Op::Goto => jump.a = to,
                Op::Caserange => jump.c = to,
                _ => jump.b = to,
            }
        }
    }

    /// An expression whose value is discarded: an assignment's store.
    fn discarded(&mut self, node: &Node) -> Lowered<()> {
        match node.kind {
            Kind::Expr(Expr::Assign(BinaryOp::Assign)) => {
                self.assign(node, ValueUse::Discarded).map(drop)
            }
            Kind::Expr(expr @ Expr::Assign(_)) => {
                let [target, value] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                let value = self.node(*value)?;
                let target = self.unparenthesised(self.node(*target)?)?;
                self.update(
                    node,
                    target,
                    Some(value),
                    ValueUse::Discarded,
                    Gap::Discarded(expr),
                )
                .map(drop)
            }
            Kind::Expr(
                expr @ (Expr::Postfix(_)
                | Expr::Unary(Some(UnaryOp::PreIncrement | UnaryOp::PreDecrement))),
            ) => {
                let target = self.unparenthesised(self.only_child(node)?)?;
                self.update(
                    node,
                    target,
                    None,
                    ValueUse::Discarded,
                    Gap::Discarded(expr),
                )
                .map(drop)
            }
            Kind::Expr(Expr::Paren) => self.discarded(self.only_child(node)?),
            Kind::Expr(Expr::Unary(Some(UnaryOp::Plus)) | Expr::Autocvar) => {
                self.value(node).map(drop)
            }
            Kind::Expr(Expr::Call) => self.call(node, Gap::Discarded(Expr::Call)).map(drop),
            Kind::Expr(Expr::Spawn) => self.spawn(node).map(drop),
            Kind::Expr(Expr::VaArg) => self.va_arg(node).map(drop),
            Kind::Expr(Expr::Ternary) if node.typed.etype == Some(Etype::Void) => {
                self.void_ternary(node)
            }
            Kind::Expr(expr @ (Expr::Member | Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))) => {
                self.discarded_reference(node, Gap::Discarded(expr))
            }
            // Any other expression whose value is unused is still read: an operator into a
            // temporary, a name to nothing.
            Kind::Expr(_) => self.value(node).map(drop),
            Kind::Stmt(_) | Kind::Local(_) | Kind::Clause(_) | Kind::Cycle(_) => {
                Err(Internal::Unlowered.into())
            }
        }
    }

    /// FTEF-29.13: `a = b`, the `OP_STORE_*` the check chose of the value to a definition of its
    /// type; the assignment's value is the value stored.
    #[expect(
        clippy::too_many_lines,
        reason = "one match over every kind of target, each arm FTEQCC's store for it"
    )]
    fn assign(&mut self, node: &Node, used: ValueUse) -> Lowered<Name> {
        let [target, value] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        // A target in parentheses is the target they hold.
        let target = self.unparenthesised(self.node(*target)?)?;
        let value = self.node(*value)?;
        if let Some(accessor) = &target.typed.accessor {
            return self.accessor_set((target, value), accessor);
        }
        // FTEF-6.46: an 8- or 16-bit member of an element at an index that is no constant,
        // or a bitfield of one, stored through the array's address at its units.
        if let Some((def, offset, narrow)) = self.narrow_element_offset(target, Gap::Store)? {
            let mark = self.copies.len();
            let read = self.value(value)?;
            let to = target.typed.etype.ok_or(Gap::Store)?;
            let read = self.converted(node, value, read, to, Gap::Store)?;
            let offset = self.renamed(offset, mark);
            self.element_small_store(target, (def, offset, narrow), read)?;
            return Ok(read.0);
        }
        if let Some(packed) = self.packed(target, Gap::Store)? {
            return self.bit_store(node, (target, value), packed, used);
        }
        let target_etype = target.typed.etype;
        // FTEF-6.31: a struct or a union is copied by its words to an element at a constant
        // index, whichever store the check gave the element,
        let constant_element = target.kind == Kind::Expr(Expr::Index)
            && match target.children.as_slice() {
                [_, index] => self.node(*index)?.typed.constant.is_some(),
                _ => false,
            };
        let structured = matches!(
            target_etype,
            Some(
                Etype::Struct
                    | Etype::Union
                    | Etype::Int64
                    | Etype::Uint64
                    | Etype::Double
                    | Etype::Variant
            )
        );
        // FTEF-31.20: and stored word by word through an element's address.
        // FTEF-6.53: a struct of 8- and 16-bit members is copied by its words too.
        let narrow_struct = self.narrow_shape(target.typed.ty.as_ref()).is_some();
        let by_words =
            structured && (constant_element || narrow_struct || self.by_address(target)?);
        let accessor = target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.accessor_words(ty))
            .is_some()
            && !self.is_field(target)?;
        let whole = self.copied_whole(node, target)?;
        let store = node
            .typed
            .opcode
            .filter(|_| !by_words && !accessor && !whole);
        let Some(store) = store else {
            return self.struct_assign(node, (target, value));
        };
        // FTEF-27.9: an `OP_STORE_I` the target lacks is written as `OP_STORE_F`.
        let written = match emulation(store) {
            Emulation::Replaced(other) if !self.context_target(node).valid(store) => other,
            _ => store,
        };
        // A value of another type than the target's is converted first (FTEF-29.21); a truth
        // value is a float's.
        let (Some(to), Some(from)) = (&target.typed.ty, &value.typed.ty) else {
            return Err(Gap::Store.into());
        };
        let decayed;
        let from = if self.whole_member_array(value)? {
            decayed = Type::Pointer(from.clone().into());
            &decayed
        } else {
            from
        };
        let converts = !as_stored(from, to);
        // FTEF-23.8: a value stored to a boolean is compared with zero first; a boolean of
        // anything but a definition is not covered yet.
        let truth = to.fteqcc_scalar().is_some_and(CScalar::is_boolean);
        if truth
            && (target.kind != Kind::Expr(Expr::Name)
                || self.through_pointer(target)?
                || self.by_global_number(target)?
                || self.is_field(target)?
                || self.by_address(target)?)
        {
            return Err(Gap::Store.into());
        }
        // FTEF-24.18: an entity's field under `qccx`, the field and the entity, then the value,
        // stored as a field is.
        if self.qccx_field(target) {
            let (entity, field) = self.qccx_operands(target, Gap::Store)?;
            let mark = self.copies.len();
            let read = self.value(value)?;
            let value = match target_etype {
                Some(to) if converts => self.converted(node, value, read, to, Gap::Store)?.0,
                _ => read,
            };
            let (entity, field) = (self.renamed(entity, mark), self.renamed(field, mark));
            let through = target_etype
                .ok_or(Gap::Store)?
                .storep(&self.context_target(target));
            self.write_field(target, (entity, field), value, through);
            return Ok(value);
        }
        if self.through_pointer(target)? {
            let to = target_etype.filter(|_| converts);
            let value = self.pointer_store(node, (target, value), to)?;
            if value == Name::Return && used == ValueUse::Read {
                self.live = Some(if store == Op::StoreV { VECTOR_WORDS } else { 1 });
            }
            return Ok(value);
        }
        if target.kind == Kind::Expr(Expr::Index) && self.character(target)?.is_some() {
            return self.character_store(target, value);
        }
        if self.by_global_number(target)? {
            let to = target_etype.filter(|_| converts);
            let value = self.global_store(node, (target, value), to)?;
            if value == Name::Return && used == ValueUse::Read {
                self.live = Some(if store == Op::StoreV { VECTOR_WORDS } else { 1 });
            }
            return Ok(value);
        }
        // FTEF-31.34: and an element of a struct field's member array at an index that is no
        // constant.
        let rooted = match self.field_rooted(target)? {
            Some(entity) if self.rooted_by_value(target, entity)? => Some(entity),
            _ => None,
        };
        if let Some(entity) = self.member_element(target)?.or(rooted) {
            let (entity, field) = self.element_field(target, entity, Gap::Store)?;
            let read = self.value(value)?;
            let value = match target_etype {
                Some(to) if converts => self.converted(node, value, read, to, Gap::Store)?.0,
                _ => read,
            };
            let through = target_etype
                .ok_or(Gap::Store)?
                .storep(&self.context_target(target));
            self.write_field(target, (entity, field), value, through);
            if value == Name::Return && used == ValueUse::Read {
                self.live = Some(if store == Op::StoreV { VECTOR_WORDS } else { 1 });
            }
            return Ok(value);
        }
        // FTEF-31.33, FTEF-6.34: an element of an entity's array of fields, or a member of a
        // struct a field holds, is written as a field is.
        let field = self.is_field(target)? || self.field_rooted(target)?.is_some();
        // An index in the entity's own expression is the entity's, not the field's.
        let addressed = !field && self.by_address(target)?;
        let place = matches!(
            target.kind,
            Kind::Expr(Expr::Name | Expr::Paren | Expr::Index | Expr::Member | Expr::Call)
        ) && !field
            && !addressed;
        // FTEF-19.81: a 64-bit value is stored whole where the target has `OP_STORE_I64`.
        let wide = store == Op::StoreI64 && self.context_target(node).valid(store);
        let word = matches!(store, Op::StoreI | Op::StoreP) || wide;
        if !plain_store(store) && !((place || field || addressed) && word) {
            return Err(Gap::Store.into());
        }
        if converts && !place && !field && !addressed {
            return Err(Gap::Store.into());
        }
        let words = if store == Op::StoreV { VECTOR_WORDS } else { 1 };
        if addressed {
            let to = target_etype.filter(|_| converts);
            let value = self.indexed_store(node, (target, value), to)?;
            if value == Name::Return && used == ValueUse::Read {
                self.live = Some(words);
            }
            return Ok(value);
        }
        if field {
            let to = target_etype.filter(|_| converts);
            let value = self.field_store(node, (target, value), to)?;
            if value == Name::Return && used == ValueUse::Read {
                self.live = Some(words);
            }
            return Ok(value);
        }
        let element = match target.kind {
            Kind::Expr(Expr::Member) => {
                Some(self.only_child(target)?).filter(|of| of.kind == Kind::Expr(Expr::Index))
            }
            Kind::Expr(Expr::Index) => Some(target),
            _ => None,
        };
        let target = if target.kind == Kind::Expr(Expr::Member) && element.is_none() {
            self.struct_member(target, Gap::Store)?
        } else if let Some(element) = element {
            let [base, index] = element.children.as_slice() else {
                return Err(Internal::Unlowered.into());
            };
            if self.element_component_by_functions(element)? {
                return Err(Gap::Store.into());
            }
            // FTEF-5.6: an element of a row is stored by the setter when any index of the
            // chain is no constant.
            let base_node = self.index_base(*base)?;
            let chained =
                base_node.kind == Kind::Expr(Expr::Index) && self.indexed_by_value(base_node)?;
            if self.node(*index)?.typed.constant.is_none() || chained {
                // FTEF-19.78: the assignment's value is the value stored, read again.
                let to = target_etype.filter(|_| converts);
                return self.array_set((node, target), value, (store, used), to);
            }
            if target.kind == Kind::Expr(Expr::Member) {
                self.struct_member(target, Gap::Store)?
            } else {
                self.element(target)?
            }
        } else if target.kind == Kind::Expr(Expr::Call) {
            // FTEF-29.27: a call's value is stored to as `RETURN`, which the store writes over.
            let returned = self.call(target, Gap::Store)?;
            self.live = None;
            returned
        } else {
            self.place(target)?
        };
        let read = self.value(value)?;
        let value = match target_etype {
            Some(to) if truth => {
                let from = value.typed.etype.ok_or(Gap::Store)?;
                let read = (read, value.typed.constant);
                self.stored_truth(node, read, (from, to), Gap::Store)?.0
            }
            Some(to) if converts => self.converted(node, value, read, to, Gap::Store)?.0,
            _ => read,
        };
        // `opt_assignments`: a value the statement before made is made in the target instead.
        if let Some(made) = self.collapsed_by(value, written) {
            made.c = Some(target);
            return Ok(target);
        }
        self.push(BodyStatement {
            a: Some(value),
            b: Some(target),
            ..BodyStatement::bare(written)
        });
        // FTE-18.13: an assignment whose value is read is still the call's, in `RETURN`.
        if value == Name::Return && used == ValueUse::Read {
            self.live = Some(words);
        }
        Ok(value)
    }

    /// FTEF-6.15, FTEF-2.12: the word `node` is packed in and its bits there, when it is a
    /// bitfield member of a struct a definition holds or of an element at a constant index (the
    /// struct's word plus the bitfield's), or an element of an array of 8- or 16-bit integers
    /// at a constant index (`index * bits` bits in, `ret.ofs += bitofs>>5`). `None` for any
    /// other value; a bitfield member of anything else is not covered yet.
    fn packed(&mut self, node: &Node, gap: Gap) -> Lowered<Option<(Name, Bitfield)>> {
        if let Some(bitfield) = node.typed.bitfield {
            if node.kind != Kind::Expr(Expr::Member) {
                return Err(gap.into());
            }
            // An 8- or 16-bit member through a pointer is read and stored at its own units
            // (FTEF-6.53); a bitfield through one is not covered yet.
            if self.through_pointer(node)? {
                return match self.narrow(node) {
                    Some(_) => Ok(None),
                    None => Err(gap.into()),
                };
            }
            let of = self.unparenthesised(self.only_child(node)?)?;
            let start = match of.kind {
                Kind::Expr(Expr::Name) => self.place(of)?,
                Kind::Expr(Expr::Index) if !self.indexed_by_value(of)? => self.element(of)?,
                _ => return Err(gap.into()),
            };
            let Name::Def(def, at) = start else {
                return Err(gap.into());
            };
            return Ok(Some((
                Name::Def(def, at.saturating_add(bitfield.word)),
                bitfield,
            )));
        }
        let (Kind::Expr(Expr::Index), [base, index]) = (node.kind, node.children.as_slice()) else {
            return Ok(None);
        };
        let (base, index) = (self.unparenthesised(self.node(*base)?)?, self.node(*index)?);
        let (Some(def), Some(constant), Some(narrow)) =
            (base.typed.def, index.typed.constant, self.narrow(node))
        else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) || self.function.index.array_len(def).is_none() {
            return Ok(None);
        }
        // The index is made an integer, a float constant's conversion folded to a constant.
        if let Some(from) = index.typed.etype.filter(|&etype| etype != Etype::Integer) {
            let at = (
                Name::Immediate(constant.immediate().ok_or(gap)?),
                Some(constant),
            );
            self.convert(node, at, from, Etype::Integer, gap)?;
        }
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let bit = at.wrapping_mul(narrow.bits);
        let word = bit.checked_div(WORD_BITS).unwrap_or(0);
        let offset = bit.checked_rem(WORD_BITS).unwrap_or(0);
        Ok(Some((Name::Def(def, word), Bitfield { offset, ..narrow })))
    }

    /// FTEF-6.15, FTEF-2.12: a packed value `node` read: its word extended from its bits.
    fn packed_read(&mut self, node: &Node, gap: Gap) -> Lowered<Option<Name>> {
        match self.packed(node, gap)? {
            Some((word, bitfield)) => self.extend(node, word, bitfield, gap).map(Some),
            None => Ok(None),
        }
    }

    /// `QCC_BitfieldToDef`: the bits `bitfield` of `word` by `OP_BITEXTEND_I` of a signed base,
    /// `OP_BITEXTEND_U` of an unsigned one, with `(bitofs<<8)|bits` (FTEF-6.15).
    fn extend(&mut self, at: &Node, word: Name, bitfield: Bitfield, gap: Gap) -> Lowered<Name> {
        let operand = Constant::uint(bitfield.extend_operand());
        let operand = (
            Name::Immediate(operand.immediate().ok_or(gap)?),
            Some(operand),
        );
        let op = bitfield.extend_op();
        Ok(self.emit(at, None, op, (word, None), Some(operand), gap)?.0)
    }

    /// FTEF-6.15, `QCC_PR_Statement_BitCopy`: `a = b` to the bitfield member `target`: the
    /// value read and converted to the member's type, then the word's bits cleared by
    /// `OP_BITAND_I`, the value's masked by `OP_BITAND_I` and shifted by `OP_LSHIFT_I`, each
    /// folded as any operator is, and the two joined by `OP_BITOR_I` into the word itself. The
    /// assignment's value is the bitfield read from its word again. A target with
    /// `OP_BITCOPY_I`, and a join that folds, are not covered yet.
    fn bit_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        (word, bitfield): (Name, Bitfield),
        used: ValueUse,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        if self.context_target(node).valid(Op::BitcopyI) {
            return Err(gap.into());
        }
        let read = self.value(value)?;
        let to = target.typed.etype.ok_or(gap)?;
        let read = self.converted(node, value, read, to, gap)?;
        self.pack(node, read, (word, bitfield), gap)?;
        if used == ValueUse::Read {
            return self.extend(target, word, bitfield, gap);
        }
        Ok(word)
    }

    /// FTEF-6.15, `QCC_PR_Statement_BitCopy`: `read` packed into `word` at `bitfield`'s bits:
    /// the word's bits cleared by `OP_BITAND_I`, the value's masked by `OP_BITAND_I` and
    /// shifted by `OP_LSHIFT_I`, each folded as any operator is, and the two joined by
    /// `OP_BITOR_I` into the word itself. A join that folds is not covered yet.
    fn pack(
        &mut self,
        node: &Node,
        read: Val,
        (word, bitfield): (Name, Bitfield),
        gap: Gap,
    ) -> Lowered<()> {
        let mask = |bits: u32| {
            let constant = Constant::uint(bits);
            constant
                .immediate()
                .map(|immediate| (Name::Immediate(immediate), Some(constant)))
                .ok_or(gap)
        };
        let cleared = mask(bitfield.kept_mask())?;
        let cleared = self.emit(node, None, Op::BitandI, (word, None), Some(cleared), gap)?;
        let masked = mask(bitfield.width_mask())?;
        let masked = self.emit(node, None, Op::BitandI, read, Some(masked), gap)?;
        let offset = mask(bitfield.offset)?;
        let shifted = self.emit(node, None, Op::LshiftI, masked, Some(offset), gap)?;
        let joined = self.emit(node, None, Op::BitorI, cleared, Some(shifted), gap)?;
        let made = self.made_last(joined.0).ok_or(gap)?;
        made.c = Some(word);
        Ok(())
    }

    /// FTEF-6.31: `a = b` of a struct or a union, `QCC_StoreToSRef`'s `default:`: `OP_STORE_V`
    /// for each three words, then `OP_STORE_I64` for each two where the target has it, then
    /// `OP_STORE_F` for the rest, from the value's words to the target's; the value is the
    /// target. FTEF-27.20: a 64-bit value or a variant is stored by its size, `OP_STORE_I64` as
    /// two `OP_STORE_FLD` where the target lacks it. A constant 0 is stored from the zero of
    /// each store's size (FTEF-27.21). One read or stored through an address is not covered
    /// yet.
    fn struct_assign(&mut self, node: &Node, (target, value): (&Node, &Node)) -> Lowered<Name> {
        if self.through_pointer(target)? {
            return self.pointer_store(node, (target, value), None);
        }
        if self.by_address(target)? {
            return self.indexed_store(node, (target, value), None);
        }
        if self.by_global_number(target)? {
            return self.global_store(node, (target, value), None);
        }
        let words = self
            .element_type(self.unparenthesised(target)?)
            .and_then(|ty| self.shape_of(ty))
            .map(|shape| shape.words)
            .or_else(|| {
                let ty = target.typed.ty.as_ref();
                self.narrow_shape(ty)
                    .map(|shape| shape.words)
                    .or_else(|| ty.and_then(|ty| self.accessor_words(ty)))
            });
        let opcodes = self.context_target(node);
        let pieces: Vec<(Op, u32, Option<u32>)> = match (words, target.typed.etype) {
            (Some(words), _) => opcodes
                .store_pieces(words)
                .into_iter()
                .map(|(op, word)| (op, word, None))
                .collect(),
            (None, Some(etype @ (Etype::Int64 | Etype::Uint64))) => {
                opcodes.initialiser_pieces(etype.words(), etype.initialiser_store())
            }
            // `QCC_StoreToSRef` has no case of a double or a variant: copied by its size.
            (None, Some(etype @ (Etype::Double | Etype::Variant))) => opcodes
                .store_pieces(etype.words())
                .into_iter()
                .map(|(op, word)| (op, word, None))
                .collect(),
            // FTEF-2.12: an 8- or 16-bit integer a definition holds whole takes its word, stored
            // by `OP_STORE_F`.
            (None, Some(etype))
                if self.narrow(target).is_some() && target.kind == Kind::Expr(Expr::Name) =>
            {
                let place = self.place(target)?;
                let read = self.value(value)?;
                let value = self.converted(node, value, read, etype, Gap::Store)?.0;
                self.push(BodyStatement {
                    a: Some(value),
                    b: Some(place),
                    ..BodyStatement::bare(Op::StoreF)
                });
                return Ok(value);
            }
            (None, _) => return Err(Gap::Store.into()),
        };
        let to = self.struct_place(target)?;
        let null = value.typed.constant.is_some_and(Constant::null);
        // The words the pieces write, which no statement folded into the store may pass
        // (DIFF-14.11).
        let stored = pieces
            .iter()
            .filter_map(|&(op, word, _)| {
                let [piece, _] = Opcode::of(op)?.operand_etypes();
                Some(word.saturating_add(piece.words()))
            })
            .max()
            .unwrap_or(0);
        let from = if null {
            None
        } else if self.is_field(value)?
            || self.through_pointer(value)?
            || self.indexed_by_value(value)?
        {
            // FTEF-6.34, FTEF-31.43: a struct a field holds, or one read through an address, of
            // one load's words is loaded into the target.
            let loaded = self.value(value)?;
            if let [_] = pieces.as_slice() {
                // A block of one word is that word's load.
                let word = loaded.word(0);
                if let Some(last) = self
                    .body
                    .statements
                    .last_mut()
                    .filter(|last| word.is_some() && last.c == word)
                {
                    last.c = Some(to);
                    self.body.effects.retain(|&(at, effect)| {
                        Name::Made(at) != loaded || !matches!(effect, Effect::Block(_))
                    });
                    return Ok(to);
                }
                if let Some(made) = self.collapsed(loaded, stored) {
                    made.c = Some(to);
                    return Ok(to);
                }
            }
            Some(loaded)
        } else if matches!(
            self.unparenthesised(value)?.kind,
            Kind::Expr(Expr::Name | Expr::Index | Expr::Member)
        ) {
            Some(self.struct_place(value)?)
        } else {
            // FTEF-27.20: any other value, a literal's immediate or a call's return, is copied
            // from its words; FTEF-29.13: a temporary the statement before made is that
            // statement's result instead (`opt_assignments`).
            let read = self.value(value)?;
            if let Some(made) = self.collapsed(read, stored) {
                made.c = Some(to);
                return Ok(to);
            }
            Some(read)
        };
        for (op, word, half) in pieces {
            let a = match from {
                Some(from) => from.word(word),
                None => Zeroes::OfAStore
                    .source(op, half.unwrap_or(0))
                    .or(Some(Zeroes::integer())),
            };
            self.push(BodyStatement {
                a,
                b: to.word(word),
                ..BodyStatement::bare(op)
            });
        }
        Ok(to)
    }

    /// The words of a struct `node` names with no statement: a definition, or an element of
    /// an array at a constant index.
    fn struct_place(&mut self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Index) => self.element(node),
            Kind::Expr(Expr::Paren) => self.struct_place(self.only_child(node)?),
            _ => self.place(node),
        }
    }

    /// FTEF-31.20: whether `target` is stored to through the array's address: an element at
    /// an index that is no constant on a target with `OP_GLOBALADDRESS`, or a struct's member of
    /// an element at such an index.
    fn by_address(&self, target: &Node) -> Lowered<bool> {
        if !self.context_target(target).valid(Op::Globaladdress) {
            return Ok(false);
        }
        let element = match target.kind {
            Kind::Expr(Expr::Member) if self.of_struct(target)? => self.only_child(target)?,
            Kind::Expr(Expr::Index) => target,
            _ => return Ok(false),
        };
        self.indexed_by_value(element)
    }

    /// FTEF-31.45: whether `target`, an element at an index that is no constant or a member of
    /// one, is stored through its global's number: on DarkPlaces' target, with
    /// `OP_GSTOREP_*` and no `OP_GLOBALADDRESS`.
    fn by_global_number(&self, target: &Node) -> Lowered<bool> {
        let opcodes = self.context_target(target);
        if opcodes.valid(Op::Globaladdress) || !opcodes.valid(Op::GstorepF) {
            return Ok(false);
        }
        let element = match target.kind {
            Kind::Expr(Expr::Member) if self.of_struct(target)? => self.only_child(target)?,
            Kind::Expr(Expr::Index) => target,
            _ => return Ok(false),
        };
        self.indexed_by_value(element)
    }

    /// FTEF-31.44, FTEF-31.45: `a[i] = v` on DarkPlaces' target (`QCC_StoreToArray`'s
    /// `OP_GSTOREP_F` branch): [`Self::indexed`], the value, converted `to` the element's type
    /// first, then the number of the array's first global with the index added by `OP_ADD_I`,
    /// then `QCC_StoreToGPointer`: a word type by its `OP_GSTOREP_*` through that global, a
    /// struct, a union or a 64-bit value by `OP_GSTOREP_V` for each three words and
    /// `OP_GSTOREP_F` for each word left, each piece's global the number plus its word by
    /// `OP_ADD_I`.
    fn global_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let etype = target.typed.etype.ok_or(gap)?;
        let narrow = matches!(
            target.typed.ty.as_ref().and_then(Type::fteqcc_scalar),
            Some(CScalar::Int8 | CScalar::Uint8 | CScalar::Int16 | CScalar::Uint16)
        );
        let op = match etype {
            _ if narrow => return Err(gap.into()),
            Etype::Struct | Etype::Union | Etype::Double | Etype::Int64 | Etype::Uint64 => None,
            etype => Some(global_store_op(etype).ok_or(gap)?),
        };
        let (def, at, mut word) = self.indexed(target, gap)?;
        let mark = self.copies.len();
        let read = self.value(value)?;
        let stored = match to {
            Some(to) => self.converted(node, value, read, to, gap)?.0,
            None => read,
        };
        let at = self.renamed(at, mark);
        let at = self.integer(at, &mut word);
        let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
        if let Some(op) = op {
            self.push(BodyStatement {
                a: Some(stored),
                b: Some(number),
                ..BodyStatement::bare(op)
            });
            return Ok(stored);
        }
        let words = match etype {
            Etype::Struct | Etype::Union => {
                let ty = self.element_type(target).ok_or(gap)?;
                self.shape_of(ty).ok_or(gap)?.words
            }
            other => other.words(),
        };
        let mut piece: u32 = 0;
        while piece < words {
            let (op, size) = if words.saturating_sub(piece) >= VECTOR_WORDS {
                (Op::GstorepV, VECTOR_WORDS)
            } else {
                (Op::GstorepF, 1)
            };
            let at = if piece == 0 {
                number
            } else {
                self.made(Op::AddI, number, int_immediate(piece).ok_or(gap)?)
            };
            self.push(BodyStatement {
                a: stored.word(piece),
                b: Some(at),
                ..BodyStatement::bare(op)
            });
            piece = piece.saturating_add(size);
        }
        Ok(stored)
    }

    /// FTEF-29.13: `e.f = v`, the entity, then the value, then `ADDRESS` of the entity's field and
    /// the `OP_STOREP_*` through it by the field's basic type (FTEF-6.18); FTEF-29.20: on a target
    /// with the field's `OP_STOREF_*`, that one statement of the entity, the field and the value
    /// instead. A value of another type is converted `to` the field's first (FTEF-29.21). An entity
    /// that is a call's value is copied before a call the value makes (FTE-18.13).
    fn field_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let rooted = self.field_rooted(target)?;
        let (entity, field) = match rooted {
            Some(entity) => match self.field_path(target, gap)? {
                (def, None, first) => (self.entity(entity)?, Name::Def(def, first)),
                (_, Some(_), _) => return Err(gap.into()),
            },
            None => self.field_place(target, gap)?,
        };
        let etype = target.typed.etype.ok_or(gap)?;
        let words = self.element_words(target.typed.ty.as_ref()).ok_or(gap)?;
        let opcodes = self.context_target(target);
        let index = self.function.index;
        // `storef_opcode`: by the type's own kind, so an accessor's is none; not for an array
        // of fields named whole.
        let accessor = target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| index.record(ty))
            .is_some_and(|record| record.number == Etype::ACCESSOR_NUMBER);
        let storef = field_storef(Some(etype)).filter(|&op| {
            let whole_array = rooted.is_none()
                && matches!(field, Name::Def(def, _) if index.array_len(def).is_some());
            !accessor && opcodes.valid(op) && !whole_array
        });
        let pairs = opcodes.valid(if storef.is_some() {
            Op::StorefI64
        } else {
            Op::StorepI64
        });
        let mark = self.copies.len();
        let read = self.value(value)?;
        let (value, stored) = match to {
            Some(to) => self.converted(node, value, read, to, gap)?,
            None => (read, value.typed.constant),
        };
        // FTEF-6.34: `QCC_SRef_IsNull` of the value stored, after its conversion: a 0 made a
        // 64-bit value is that value, stored as any.
        let null = stored.is_some_and(Constant::null) && words > 1;
        let entity = self.renamed(entity, mark);
        // FTEF-6.34: a value of more words than a vector's, or a pair the target stores no pair
        // of, in pieces, read from words the body names.
        let pieces = words > VECTOR_WORDS || (words == PAIR_WORDS && !pairs);
        let named = match value {
            Name::Def(..) | Name::Made(_) | Name::MadeWord(..) => true,
            Name::Return => words <= VECTOR_WORDS,
            _ => null,
        };
        if pieces && !named {
            return Err(gap.into());
        }
        // Three words at a time, then two where the target stores a pair, then one.
        let mut at: u32 = 0;
        while at < words {
            let left = words.saturating_sub(at);
            let size = if left >= VECTOR_WORDS {
                VECTOR_WORDS
            } else if left >= PAIR_WORDS && pairs {
                PAIR_WORDS
            } else {
                1
            };
            let field = match at {
                0 => field,
                at => field.word(at).ok_or(gap)?,
            };
            let piece = |zero: Option<Name>| match (null, at) {
                (true, _) => zero,
                (false, 0) => Some(value),
                (false, _) => value.word(at),
            };
            if let Some(single) = storef {
                let (op, zero) = match size {
                    VECTOR_WORDS => (
                        Op::StorefV,
                        Constant::vector([0.0; VECTOR_COMPONENTS]).immediate(),
                    ),
                    // A constant 0 to a pair is `OP_STOREF_V` of the zero vector in FTEQCC,
                    // three words to two, not covered.
                    PAIR_WORDS if null => return Err(gap.into()),
                    PAIR_WORDS => (Op::StorefI64, None),
                    _ => (single, Constant::int(0).immediate()),
                };
                self.push(BodyStatement {
                    op,
                    a: Some(entity),
                    b: Some(field),
                    c: piece(zero.map(Name::Immediate)),
                });
            } else {
                // FTEF-6.18: through the field's address, a float's store for a word of a
                // value of more than one.
                let (op, zero) = match size {
                    VECTOR_WORDS => (
                        Op::StorepV,
                        Constant::vector([0.0; VECTOR_COMPONENTS]).immediate(),
                    ),
                    PAIR_WORDS => (Op::StorepI64, Constant::int64(0).immediate()),
                    _ if words == 1 => (etype.storep(&opcodes), None),
                    _ => (Op::StorepF, Constant::float(0.0).immediate()),
                };
                let address = self.made(Op::Address, entity, field);
                self.push(BodyStatement {
                    a: piece(zero.map(Name::Immediate)),
                    b: Some(address),
                    ..BodyStatement::bare(op)
                });
            }
            at = at.saturating_add(size);
        }
        Ok(value)
    }

    /// FTEF-6.18: `*p = v`, `p[i] = v`, `p.m = v` or `p[i].m = v` (`QCC_StoreToPointer`): the
    /// pointer and its index ([`Self::pointer_index`]), then the value, converted `to` the
    /// pointee's type first (FTEF-29.21). A word type by its `OP_STOREP_*`; a 64-bit value by
    /// `OP_STOREP_I64`, or else two `OP_STOREP_FLD`; a struct or a union word by word, by
    /// [`OpcodeTarget::offset_store_pieces`] on a target whose stores take an offset, each at
    /// its word's index, `OP_ADD_I` of the index and the word, the word alone with no index;
    /// FTEF-6.45, FTEF-6.50: on one whose stores take none, through the pointer moved to the
    /// index by `OP_ADD_PIW`, then by [`OpcodeTarget::moved_store_pieces`] each through the
    /// pointer moved on to its word. A pointer that is a call's value is copied before a call
    /// the value makes (FTE-18.13). A pointee narrower than a word, or of bits of its own, is
    /// not covered yet.
    fn pointer_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let etype = target.typed.etype.ok_or(gap)?;
        // FTEF-6.44: an 8- or 16-bit integer by `OP_STOREP_I8` or `OP_STOREP_I16`.
        if let Some(narrow) = self.narrow(target) {
            let (pointer, index) = self.narrow_place(target, narrow, gap)?;
            let index = self.integer_index(target, index, gap)?;
            let mark = self.copies.len();
            let read = (self.value(value)?, value.typed.constant);
            let read = match to {
                Some(to) => self.converted(node, value, read.0, to, gap)?,
                None => read,
            };
            let pointer = self.renamed(pointer, mark);
            let index = index.map(|(at, constant)| (self.renamed(at, mark), constant));
            self.small_store(target, small_store_op(narrow), read, (pointer, index))?;
            return Ok(read.0);
        }
        // FTEF-6.55: a struct of 8- and 16-bit members by its bits.
        if let Some(shape) = self.narrow_shape(target.typed.ty.as_ref()) {
            let shape = (shape.words, shape.bits, shape.align);
            let (pointer, index) = self.pointer_index(target, gap)?;
            let index = self.integer_index(target, index, gap)?;
            let mark = self.copies.len();
            let read = self.value(value)?;
            let pointer = self.renamed(pointer, mark);
            let index = index.map(|(at, constant)| (self.renamed(at, mark), constant));
            let at = (pointer, index, IndexUnits::Aligned);
            self.narrow_struct_store(target, at, read, shape)?;
            return Ok(read);
        }
        let words = self.stored_words(target, etype)?;
        let (pointer, index) = self.pointer_index(target, gap)?;
        let index = match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(target, None, Op::ConvFtoi, at, None, gap)?.0)
            }
            Some((at, IndexWord::Integer)) => Some(at.0),
            None => None,
        };
        let mark = self.copies.len();
        let read = self.value(value)?;
        let value = match to {
            Some(to) => self.converted(node, value, read, to, gap)?.0,
            None => read,
        };
        let pointer = self.renamed(pointer, mark);
        let index = index.map(|index| self.renamed(index, mark));
        self.store_through(target, (pointer, index), value, (etype, words))?;
        Ok(value)
    }

    /// FTEF-6.55: `value`, a struct of 8- and 16-bit members of `words` words, `bits` bits and
    /// alignment `align`, stored through `pointer` at `index`, of `units` (`QCC_StoreToPointer`'s
    /// `case ev_struct:`). With an index and an alignment narrower than a word, the pointer is
    /// moved to it first: the index times `32/align`, or a word's bytes for words, added by
    /// `OP_ADD_I`, and stored through at no index. On a target whose stores take an offset, its
    /// whole words by [`OpcodeTarget::offset_store_pieces`], each at its word's index, then the
    /// 16 or 8 bits left by one small store at the index of the whole words in its units; on
    /// one whose stores take none, by [`OpcodeTarget::moved_store_pieces`] of its words through
    /// the pointer moved to the index by `OP_ADD_PIW` and on to each word. Any other bits left
    /// are the check's error "Underwrote".
    fn narrow_struct_store(
        &mut self,
        target: &Node,
        (pointer, index, units): (Name, Option<Val>, IndexUnits),
        value: Name,
        (words, bits, align): (u32, u32, u32),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        let (pointer, index) = match index {
            Some(index) if align != WORD_BITS => {
                let per_word = match units {
                    IndexUnits::Aligned => WORD_BITS.checked_div(align).unwrap_or(1),
                    IndexUnits::Words => WORD_BYTES,
                };
                let per_word = int_value(per_word).ok_or(gap)?;
                let bytes = self.emit(target, None, Op::MulI, index, Some(per_word), gap)?;
                let moved = self.emit(target, None, Op::AddI, (pointer, None), Some(bytes), gap)?;
                (moved.0, None)
            }
            index => (pointer, index),
        };
        if !opcodes.stores_at_offset() {
            let base = match index {
                None => pointer,
                Some((_, Some(constant))) if constant.eval_int() == Some(0) => pointer,
                Some((at, _)) => self.made(Op::AddPiw, pointer, at),
            };
            for (offset, op) in opcodes.moved_store_pieces(words) {
                let moved = match offset {
                    0 => base,
                    offset => self.made(Op::AddPiw, base, int_immediate(offset).ok_or(gap)?),
                };
                self.push(BodyStatement {
                    a: value.word(offset),
                    b: Some(moved),
                    ..BodyStatement::bare(op)
                });
            }
            return Ok(());
        }
        let full = bits.checked_div(WORD_BITS).unwrap_or(0);
        let rest = bits.checked_rem(WORD_BITS).unwrap_or(0);
        for (offset, op) in opcodes.offset_store_pieces(full) {
            let place = match index {
                None => int_immediate(offset).ok_or(gap)?,
                Some((at, _)) if offset == 0 => at,
                Some((_, Some(constant))) => {
                    let first = constant.eval_int().ok_or(gap)?;
                    let sum = u32::from_le_bytes(first.to_le_bytes()).wrapping_add(offset);
                    int_immediate(sum).ok_or(gap)?
                }
                Some((at, None)) => self.made(Op::AddI, at, int_immediate(offset).ok_or(gap)?),
            };
            self.push(BodyStatement {
                a: value.word(offset),
                b: Some(pointer),
                c: Some(place),
                ..BodyStatement::bare(op)
            });
        }
        let op = match rest {
            0 => return Ok(()),
            SHORT_BITS => Op::StorepI16,
            BYTE_BITS => Op::StorepI8,
            _ => return Err(gap.into()),
        };
        if index.is_some() {
            return Err(gap.into());
        }
        let from = value.word(full).ok_or(gap)?;
        if opcodes.valid(op) {
            // Its index counts its own units: two or four to a word.
            let in_word = WORD_BITS.checked_div(rest).unwrap_or(1);
            let at = int_immediate(full.saturating_mul(in_word)).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(from),
                b: Some(pointer),
                c: Some(at),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        // Emulated at the word itself: the word read, the value masked, shifted by nothing,
        // the word's bits cleared, the two joined and stored back, each constant unsigned.
        let uint = |value: u32| uint_value(value).map(|(name, _)| name).ok_or(gap);
        let mask = 1_u32
            .checked_shl(rest)
            .map_or(u32::MAX, |high| high.wrapping_sub(1));
        let at = uint(full)?;
        let word = self.made(Op::LoadpI, pointer, at);
        let masked = self.made(Op::BitandI, from, uint(mask)?);
        let shifted = self.made(Op::LshiftI, masked, uint(0)?);
        let cleared = self.made(Op::BitandI, word, uint(!mask)?);
        let joined = self.made(Op::BitorI, cleared, shifted);
        let store = if opcodes.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.push(BodyStatement {
            a: Some(joined),
            b: Some(pointer),
            c: Some(at),
            ..BodyStatement::bare(store)
        });
        Ok(())
    }

    /// FTEF-6.18: `QCC_PR_Statement_SmallStore`, `value` stored by `op`, `OP_STOREP_I8` or
    /// `OP_STOREP_I16`, through `pointer` at `index`: the opcode itself where the target has
    /// it; else the index (0 with none) split into its word, `>>` 2 or 1, and its place in it,
    /// `& 3` or `& 1`, the word read by `OP_LOADP_I`, the value masked and shifted to its place,
    /// the word's bits there cleared and the two or-ed, and the word stored by `OP_STOREP_I`,
    /// or `OP_STOREP_F` where the target lacks it.
    fn small_store(
        &mut self,
        target: &Node,
        op: Op,
        value: Val,
        (pointer, index): (Name, Option<Val>),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        if opcodes.valid(op) {
            self.push(BodyStatement {
                a: Some(value.0),
                b: Some(pointer),
                c: index.map(|(at, _)| at),
                ..BodyStatement::bare(op)
            });
            return Ok(());
        }
        let (bits, place, shift) = if op == Op::StorepI16 {
            (SHORT_BITS, 1, 1)
        } else {
            (BYTE_BITS, BYTE_PLACE, BYTE_SHIFT)
        };
        let uint = |value: u32| uint_value(value).ok_or(gap);
        let index = match index {
            Some(index) => index,
            None => uint(0)?,
        };
        let place = self.emit(target, None, Op::BitandI, index, Some(uint(place)?), gap)?;
        let word_index = self.emit(target, None, Op::RshiftI, index, Some(uint(shift)?), gap)?;
        let word = self.emit(
            target,
            None,
            Op::LoadpI,
            (pointer, None),
            Some(word_index),
            gap,
        )?;
        let bit = self.emit(target, None, Op::MulI, place, Some(uint(bits)?), gap)?;
        let mask = uint(
            1_u32
                .checked_shl(bits)
                .map_or(u32::MAX, |high| high.wrapping_sub(1)),
        )?;
        let shifted = self.emit(target, None, Op::BitandI, value, Some(mask), gap)?;
        let shifted = self.emit(target, None, Op::LshiftI, shifted, Some(bit), gap)?;
        let mask = self.emit(target, None, Op::LshiftI, mask, Some(bit), gap)?;
        let mask = self.emit(target, None, Op::BitnotI, mask, None, gap)?;
        let word = self.emit(target, None, Op::BitandI, word, Some(mask), gap)?;
        let joined = self.emit(target, None, Op::BitorI, word, Some(shifted), gap)?;
        let store = if opcodes.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.push(BodyStatement {
            a: Some(joined.0),
            b: Some(pointer),
            c: Some(word_index.0),
            ..BodyStatement::bare(store)
        });
        Ok(())
    }

    /// FTEF-6.18: the words `target`, of basic type `etype`, is stored by one at a time through
    /// an address (`QCC_StoreToPointer`'s `default: case ev_struct: case ev_union:`): a struct's
    /// or a union's words, one of bits of its own too (FTEF-6.54), a variant's three; `None` for
    /// a type stored whole. A value narrower than a word is not covered yet.
    fn stored_words(&self, target: &Node, etype: Etype) -> Lowered<Option<u32>> {
        let gap = Gap::Store;
        if self.narrow(target).is_some() {
            return Err(gap.into());
        }
        match etype {
            Etype::Struct | Etype::Union => {
                let shape =
                    (target.typed.ty.as_ref()).and_then(|ty| self.function.index.struct_shape(ty));
                Ok(Some(shape.ok_or(gap)?.words))
            }
            Etype::Variant => Ok(Some(VECTOR_WORDS)),
            // A strict enum and a boolean are no word type, stored word by word as a struct.
            Etype::Enum | Etype::Boolean => Ok(Some(
                self.element_words(target.typed.ty.as_ref()).ok_or(gap)?,
            )),
            Etype::Void => Err(gap.into()),
            _ => Ok(None),
        }
    }

    /// FTEF-6.18, FTEF-6.45, FTEF-6.50: `value`, of basic type `etype` and `words` words when
    /// stored word by word, stored through `pointer` at `index` as [`Self::pointer_store`] says.
    fn store_through(
        &mut self,
        target: &Node,
        (pointer, index): (Name, Option<Name>),
        value: Name,
        (etype, words): (Etype, Option<u32>),
    ) -> Lowered<()> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        let offset = opcodes.stores_at_offset();
        let pieces = match (words, etype) {
            (Some(words), _) if offset => opcodes.offset_store_pieces(words),
            (Some(words), _) => opcodes.moved_store_pieces(words),
            (None, Etype::Double | Etype::Int64 | Etype::Uint64)
                if !opcodes.valid(Op::StorepI64) =>
            {
                vec![(0, Op::StorepFld), (1, Op::StorepFld)]
            }
            (None, Etype::Double | Etype::Int64 | Etype::Uint64) => vec![(0, Op::StorepI64)],
            (None, _) => vec![(0, etype.storep(&opcodes))],
        };
        // FTEF-6.45: a store with no offset goes through the pointer moved to the index.
        let through = match index {
            // No words leave the pointer where it is, the `OP_ADD_PIW` folded away.
            Some(at) if at == int_immediate(0).ok_or(gap)? => pointer,
            Some(at) if !offset => self.made(Op::AddPiw, pointer, at),
            _ => pointer,
        };
        for (word, op) in pieces {
            // A value of one store is stored whole.
            let a = match (words, word) {
                (None, 0) => Some(value),
                _ => value.word(word),
            };
            let (b, c) = if offset {
                let at = match (index, word) {
                    (Some(at), 0) => at,
                    (Some(at), word) => self.made(Op::AddI, at, int_immediate(word).ok_or(gap)?),
                    (None, 0) if words.is_none() => {
                        self.push(BodyStatement {
                            a,
                            b: Some(through),
                            ..BodyStatement::bare(op)
                        });
                        continue;
                    }
                    (None, word) => int_immediate(word).ok_or(gap)?,
                };
                (through, Some(at))
            } else if word == 0 {
                (through, None)
            } else {
                (
                    self.made(Op::AddPiw, through, int_immediate(word).ok_or(gap)?),
                    None,
                )
            };
            self.push(BodyStatement {
                op,
                a,
                b: Some(b),
                c,
            });
        }
        Ok(())
    }

    /// FTEF-29.13: `value` written to the field `field` of `entity` that `target` names:
    /// `ADDRESS` of the field and `through` it; FTEF-29.20: on a target with the field's
    /// `OP_STOREF_*`, that one statement of the entity, the field and the value instead.
    fn write_field(
        &mut self,
        target: &Node,
        (entity, field): (Name, Name),
        value: Name,
        through: Op,
    ) {
        let storef = (target.typed.etype, through);
        self.store_field(&self.context_target(target), storef, (entity, field), value);
    }

    /// `value` stored to the field `field` of `entity` on `target`: by the field's
    /// `OP_STOREF_*` of `etype` where it has one, else `ADDRESS` of the field and `through` it.
    fn store_field(
        &mut self,
        target: &OpcodeTarget,
        (etype, through): (Option<Etype>, Op),
        (entity, field): (Name, Name),
        value: Name,
    ) {
        if let Some(op) = field_storef(etype).filter(|&op| target.valid(op)) {
            self.push(BodyStatement {
                op,
                a: Some(entity),
                b: Some(field),
                c: Some(value),
            });
            return;
        }
        let address = self.made(Op::Address, entity, field);
        self.push(BodyStatement {
            a: Some(value),
            b: Some(address),
            ..BodyStatement::bare(through)
        });
    }

    /// FTEF-29.2, FTEF-29.5: `a OP= b`, and `a++` or `a--` (`b` none, the step of 1 of the
    /// operator's type, -1 for `a--` added), whose value is discarded. FTEF-29.17: an entity's
    /// field the check updates in place is `OP_ADDRESS` of the field, then the in-place opcode
    /// of the value through it, which has a result unless it is right-associative
    /// (FTEF-29.18). Else the target is read, its entity first and its field after the value
    /// (FTE-6.4); the operator the check chose is emitted on what was read and the value
    /// converted to the operator's right operand, folded or emulated as a binary operator is;
    /// its result converted to the target's type; and stored back as an assignment stores
    /// (FTEF-29.13), into the statement that made it where it can be. What a pointer points
    /// at is updated in place through it, or loaded and stored back (FTEF-29.24, FTEF-29.19).
    /// A field of 8 or 16 bits is not covered yet.
    #[expect(
        clippy::too_many_lines,
        reason = "one update over every kind of target, in FTEQCC's order"
    )]
    fn update(
        &mut self,
        node: &Node,
        target: &Node,
        value: Option<&Node>,
        used: ValueUse,
        gap: Gap,
    ) -> Lowered<Name> {
        let etype = target.typed.etype.ok_or(gap)?;
        let (op, scale) = match node.typed.opcode {
            Some(op) => (op, 1),
            None if etype == Etype::Pointer && value.is_none() => {
                self.pointer_step(target).ok_or(gap)?
            }
            None => return Err(gap.into()),
        };
        let field = self.is_field(target)?;
        let place = if field {
            let (entity, field) = self.field_place(target, gap)?;
            Updated::Field(entity, field)
        } else if let Some((def, offset, narrow)) = self.narrow_element_offset(target, gap)? {
            Updated::NarrowElement(def, offset, narrow)
        } else if let Some((word, bitfield)) = self.packed(target, gap)? {
            Updated::Packed(word, bitfield)
        } else if let Some(entity) = self.member_element(target)? {
            // FTEF-31.33: an element of an entity's array of fields is updated as its field.
            let (entity, field) = self.element_field(target, entity, gap)?;
            Updated::Field(entity, field)
        } else if let Some((def, index, of)) = self.accessed_element(target)? {
            // FTEF-29.14: the index first, then the value.
            Updated::Accessor(def, self.accessor_index(target, index, of, gap)?, of)
        } else if self.through_pointer(target)? {
            // An 8- or 16-bit integer is updated as its own units (FTEF-6.44); a struct's
            // words are not covered yet.
            let (pointer, index) = match self.narrow(target) {
                Some(narrow) => self.narrow_place(target, narrow, gap)?,
                None if self.stored_words(target, etype)?.is_some() => return Err(gap.into()),
                None => self.pointer_index(target, gap)?,
            };
            Updated::Pointer(pointer, index)
        } else if self.by_address(target)? {
            if self.stored_words(target, etype)?.is_some() {
                return Err(gap.into());
            }
            let (def, at, mut word) = self.indexed(target, gap)?;
            Updated::Element(def, self.integer(at, &mut word))
        } else if self.by_global_number(target)? {
            if self.stored_words(target, etype)?.is_some() {
                return Err(gap.into());
            }
            let (def, at, mut word) = self.indexed(target, gap)?;
            Updated::Global(def, self.integer(at, &mut word))
        } else {
            Updated::Place(self.update_place(target, gap)?)
        };
        let postfix = matches!(node.kind, Kind::Expr(Expr::Postfix(_)));
        let mark = self.copies.len();
        let [_, by] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        // FTEF-6.44: an 8- or 16-bit place is loaded before the value is read.
        let narrow_place = self.narrow(target).is_some()
            && matches!(place, Updated::Pointer(..) | Updated::NarrowElement(..));
        let first = if narrow_place {
            None
        } else {
            Some(self.update_operand(node, value, (by, scale), gap)?)
        };
        // FTE-18.13: a call's value read first is copied out of `RETURN` before the getter's
        // call that reads the element overwrites it.
        let operand_mark = self.copies.len();
        if let Some((Name::Return, _)) = first {
            self.live = Some(if by == Etype::Vector { VECTOR_WORDS } else { 1 });
        }
        let current = match place {
            Updated::Field(entity, field) => {
                // A field an array's getter gave is copied out of `RETURN` by a call the value
                // makes.
                let (entity, field) = (self.renamed(entity, mark), self.renamed(field, mark));
                if IN_PLACE.contains(&op) {
                    let address = self.made(Op::Address, entity, field);
                    let makes = Opcode::of(op).is_some_and(Opcode::makes_value);
                    let made = makes.then(|| Name::Made(self.next()));
                    let operand = first.ok_or(gap)?;
                    self.push(BodyStatement {
                        a: Some(operand.0),
                        b: Some(address),
                        c: made,
                        ..BodyStatement::bare(op)
                    });
                    // FTEF-29.18: one with no result gives the value it was given.
                    return Ok(made.unwrap_or(operand.0));
                }
                // FTEF-27.9: a load the target lacks by the load it is written as.
                let load = field_load_op(Some(etype)).ok_or(gap)?;
                let load = match emulation(load) {
                    Emulation::Replaced(other) if !self.context_target(target).valid(load) => other,
                    _ => load,
                };
                let loaded = self.made(load, entity, field);
                (Updated::Field(entity, field), (loaded, None))
            }
            // FTEF-29.13: a step whose value is read copies the definition's old value to a
            // temporary first, by the store of its type (`QCC_StoreToSRef(tmp, ret, ...)`), and
            // adds to the copy; FTEF-27.9: an `OP_STORE_I` or `OP_STORE_P` the target lacks by
            // the store it is written as.
            Updated::Place(place) if used == ValueUse::Read && postfix => {
                let store = match etype {
                    Etype::Pointer => Some(Op::StoreP),
                    etype => definition_store(etype),
                };
                let store = store.ok_or(gap)?;
                let copy = match emulation(store) {
                    Emulation::Replaced(other) if !self.context_target(target).valid(store) => {
                        other
                    }
                    _ => store,
                };
                let old = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(place),
                    b: Some(old),
                    ..BodyStatement::bare(copy)
                });
                (Updated::Place(place), (old, None))
            }
            Updated::Place(place) => (Updated::Place(place), (place, target.typed.constant)),
            // FTEF-29.14: the element read by the getter; its old value, when it is the
            // update's, copied out of `RETURN` first.
            Updated::Accessor(def, at, of) => {
                let at = self.renamed(at, mark);
                let read =
                    self.getter_call(target, Name::ArrayGet(def), (at, of), IndexRead::Twice);
                let read = if used == ValueUse::Read && postfix {
                    let copy = Name::Made(self.next());
                    self.push(BodyStatement {
                        a: Some(read),
                        b: Some(copy),
                        ..BodyStatement::bare(of.store())
                    });
                    copy
                } else {
                    read
                };
                (Updated::Accessor(def, at, of), (read, None))
            }
            // FTEF-29.24: through the pointer, or `OP_ADD_PIW` of it and an index other than 0,
            // by the in-place opcode where the target has one; FTEF-29.19: else loaded by
            // `OP_LOADP_*` at the index made an integer, its value the old one, and stored at
            // the index made an integer again.
            Updated::Pointer(pointer, index) => {
                let pointer = self.renamed(pointer, mark);
                let read = index.map(|(at, word)| ((self.renamed(at.0, mark), at.1), word));
                let index = match read {
                    Some((at, word)) => Some(self.index_integer(target, (at, word), gap)?),
                    None => None,
                };
                let narrow = self.narrow(target);
                if let Some(narrow) = narrow {
                    let loaded = self.narrow_load(target, narrow, (pointer, index), gap)?;
                    (Updated::Pointer(pointer, read), (loaded, None))
                } else if IN_PLACE.contains(&op) {
                    let address = match index {
                        Some((_, Some(constant))) if constant.eval_int() == Some(0) => pointer,
                        Some((at, _)) => self.made(Op::AddPiw, pointer, at),
                        None => pointer,
                    };
                    let makes = Opcode::of(op).is_some_and(Opcode::makes_value);
                    let made = makes.then(|| Name::Made(self.next()));
                    let operand = first.ok_or(gap)?;
                    self.push(BodyStatement {
                        a: Some(operand.0),
                        b: Some(address),
                        c: made,
                        ..BodyStatement::bare(op)
                    });
                    // FTEF-29.18: one with no result gives the value it was given.
                    return Ok(made.unwrap_or(operand.0));
                } else {
                    let load = self.pointer_load_op(target, etype).ok_or(gap)?;
                    let loaded = Name::Made(self.next());
                    self.push(BodyStatement {
                        a: Some(pointer),
                        b: index.map(|(at, _)| at),
                        c: Some(loaded),
                        ..BodyStatement::bare(load)
                    });
                    // The store makes the index read an integer again, as the load did.
                    (Updated::Pointer(pointer, read), (loaded, None))
                }
            }
            // FTEF-6.48: a packed value is read from its bits and packed back into its word.
            Updated::Packed(word, bitfield) => {
                let read = self.extend(target, word, bitfield, gap)?;
                (Updated::Packed(word, bitfield), (read, None))
            }
            Updated::NarrowElement(def, offset, narrow) => {
                let offset = self.renamed(offset, mark);
                let read = self.narrow_element_load(target, (def, offset, narrow), gap)?;
                (Updated::NarrowElement(def, offset, narrow), (read, None))
            }
            // FTEF-31.19: the element loaded at the index, its value the old one.
            Updated::Element(def, at) => {
                let at = self.renamed(at, mark);
                let load = array_load_op(etype).ok_or(gap)?;
                let loaded = self.made(load, Name::Def(def, 0), at);
                (Updated::Element(def, at), (loaded, None))
            }
            // FTEF-31.46: the element loaded through its global's number.
            Updated::Global(def, at) => {
                let at = self.renamed(at, mark);
                let load = global_load_op(etype).ok_or(gap)?;
                let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
                let loaded = self.made_from(load, number);
                (Updated::Global(def, at), (loaded, None))
            }
        };
        let (place, current) = current;
        let operand = match first {
            Some((operand, constant)) => (self.renamed(operand, operand_mark), constant),
            None => self.update_operand(node, value, (by, scale), gap)?,
        };
        let updated = self.emit(node, None, op, current, Some(operand), gap)?;
        // FTEF-29.2: a compound assignment's result is converted to the target's type; a
        // step's is stored as it is (FTEF-29.5).
        let updated = match value {
            Some(_) => {
                let result = self.result_etype(node, op).ok_or(gap)?;
                self.convert(node, updated, result, etype, gap)?.0
            }
            None => updated.0,
        };
        let new = match place {
            Updated::Place(place) => place,
            Updated::Packed(..)
            | Updated::Accessor(..)
            | Updated::Field(..)
            | Updated::Pointer(..)
            | Updated::Element(..)
            | Updated::Global(..)
            | Updated::NarrowElement(..) => updated,
        };
        match place {
            Updated::Packed(word, bitfield) => {
                self.pack(node, (updated, None), (word, bitfield), gap)?;
            }
            Updated::NarrowElement(def, offset, narrow) => {
                self.element_small_store(target, (def, offset, narrow), (updated, None))?;
            }
            Updated::Accessor(def, at, of) => self.setter_call(def, (at, of), updated),
            Updated::Pointer(pointer, index) => {
                let index = match index {
                    Some(index) => Some(self.index_integer(target, index, gap)?),
                    None => None,
                };
                match self.narrow(target) {
                    Some(narrow) => {
                        let op = small_store_op(narrow);
                        self.small_store(target, op, (updated, None), (pointer, index))?;
                    }
                    None => {
                        let index = index.map(|(at, _)| at);
                        self.store_through(target, (pointer, index), updated, (etype, None))?;
                    }
                }
            }
            Updated::Field(entity, field) => {
                let through = etype.storep(&self.context_target(target));
                self.write_field(target, (entity, field), updated, through);
            }
            Updated::Element(def, at) => {
                let at = (def, at, IndexWord::Integer);
                self.address_store(target, at, updated, (etype, None))?;
            }
            Updated::Global(def, at) => {
                let store = global_store_op(etype).ok_or(gap)?;
                let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
                self.push(BodyStatement {
                    a: Some(updated),
                    b: Some(number),
                    ..BodyStatement::bare(store)
                });
            }
            Updated::Place(place) => {
                // `opt_assignments`: a value the statement before made is made in the target.
                let store = stored_by(&self.context_target(target), etype).ok_or(gap)?;
                if let Some(made) = self.collapsed_by(updated, store) {
                    made.c = Some(place);
                } else {
                    self.push(BodyStatement {
                        a: Some(updated),
                        b: Some(place),
                        ..BodyStatement::bare(store)
                    });
                }
            }
        }
        // FTEF-29.13: a step after its operand reads the old value, the copy, the field's load
        // or the definition; a step before it and a compound assignment the new one.
        Ok(if postfix { current.0 } else { new })
    }

    /// An update's operand: its value converted to the opcode's right operand (FTEF-29.2), or a
    /// step's 1, scaled by a pointer's step (FTEF-29.5).
    fn update_operand(
        &mut self,
        node: &Node,
        value: Option<&Node>,
        (by, scale): (Etype, i32),
        gap: Gap,
    ) -> Lowered<Val> {
        if let Some(value) = value {
            let read = self.value(value)?;
            return self.converted(node, value, read, by, gap);
        }
        let decrement = matches!(
            node.kind,
            Kind::Expr(
                Expr::Postfix(PostfixStep::Decrement) | Expr::Unary(Some(UnaryOp::PreDecrement))
            )
        );
        let step: i32 = if decrement { -1 } else { 1 };
        let step = match by {
            Etype::Float => Constant::float(f32::from(i8::try_from(step).map_err(|_| gap)?)),
            Etype::Integer | Etype::Uint => Constant::int(step.checked_mul(scale).ok_or(gap)?),
            _ => return Err(gap.into()),
        };
        Ok((Name::Immediate(step.immediate().ok_or(gap)?), Some(step)))
    }

    /// Whether every index of the chain of elements and members that `node` ends, down to its
    /// root, is a constant.
    fn constant_chain(&self, node: &Node) -> Lowered<bool> {
        let mut at = self.unparenthesised(node)?;
        loop {
            match at.kind {
                Kind::Expr(Expr::Member) => at = self.unparenthesised(self.only_child(at)?)?,
                Kind::Expr(Expr::Index) => {
                    let [base, index] = at.children.as_slice() else {
                        return Err(Internal::Unlowered.into());
                    };
                    if self.node(*index)?.typed.constant.is_none() {
                        return Ok(false);
                    }
                    at = self.unparenthesised(self.node(*base)?)?;
                }
                _ => return Ok(true),
            }
        }
    }

    /// FTE-13.17, FTE-13.18: a reference whose value is discarded is not read
    /// (`QCC_PR_DiscardRef`), only what names it: an entity's field its entity, an array's
    /// element read by an accessor its index, scaled to the element's words; a component of a
    /// value the value; any other element its base and then its index, and a struct's member
    /// its base, each a reference not read in turn and a definition nothing.
    fn discarded_reference(&mut self, node: &Node, gap: Gap) -> Lowered<()> {
        if self.is_field(node)? {
            self.field_place(node, gap)?;
            return Ok(());
        }
        if let Some((_, index, of)) = self.accessed_element(node)? {
            self.accessor_index(node, index, of, gap)?;
            return Ok(());
        }
        let vector = Some(Type::Simple(SimpleType::Vector));
        match node.kind {
            Kind::Expr(Expr::Member) if self.only_child(node)?.typed.ty == vector => {
                self.value(self.only_child(node)?).map(drop)
            }
            Kind::Expr(Expr::Member) if !Self::selected(node) && !self.constant_chain(node)? => {
                self.path(node, gap).map(drop)
            }
            Kind::Expr(Expr::Index | Expr::Member) if self.constant_chain(node)? => {
                match node.kind {
                    Kind::Expr(Expr::Member) => self.struct_member(node, gap).map(drop),
                    _ => self.element(node).map(drop),
                }
            }
            Kind::Expr(Expr::Index) => self.path(node, gap).map(drop),
            _ => Err(gap.into()),
        }
    }

    /// The definition, or the word of one, an update's `target` names: a definition, an
    /// element at a constant index, or a struct's member of either (FTEF-31.42).
    fn update_place(&mut self, target: &Node, gap: Gap) -> Lowered<Name> {
        let element = match target.kind {
            Kind::Expr(Expr::Member) => {
                Some(self.only_child(target)?).filter(|of| of.kind == Kind::Expr(Expr::Index))
            }
            Kind::Expr(Expr::Index) => Some(target),
            _ => None,
        };
        let Some(element) = element else {
            return match target.kind {
                Kind::Expr(Expr::Member) => self.struct_member(target, gap),
                _ => self.place(target).map_err(|stop| stop.within(gap)),
            };
        };
        let [base, index] = element.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let base = self.index_base(*base)?;
        if self.node(*index)?.typed.constant.is_none() || self.is_field(base)? {
            return Err(gap.into());
        }
        match target.kind {
            Kind::Expr(Expr::Member) => self.struct_member(target, gap),
            _ => self.element(target),
        }
    }

    /// FTEF-29.5: the step of a pointer `target`, the opcode adding it and the units of one,
    /// `inc * aux_type->size`: a narrow type's bytes by `OP_ADD_I`, else words by `OP_ADD_PIW`,
    /// one for `void`; `None` for a pointee of no size the lowering knows.
    fn pointer_step(&self, target: &Node) -> Option<(Op, i32)> {
        let Some(Type::Pointer(pointee)) = target.typed.ty.as_ref() else {
            return None;
        };
        if **pointee == Type::Simple(SimpleType::Void) {
            return Some((Op::AddPiw, 1));
        }
        let pointee = self.function.index.alias(pointee).unwrap_or(pointee);
        match pointee.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => return Some((Op::AddI, 1)),
            Some(CScalar::Int16 | CScalar::Uint16) => return Some((Op::AddI, 2)),
            _ => {}
        }
        let words = self.element_words(Some(pointee))?;
        Some((Op::AddPiw, i32::try_from(words).ok()?))
    }

    /// The output target at `node`'s start (FTEF-25).
    fn context_target(&self, node: &Node) -> OpcodeTarget {
        self.tree.context().target_at(node.span.start)
    }

    /// The last statement, when it made `value`, a temporary; FTEF-31.43: or the block one
    /// load filled, which is then no block.
    fn made_last(&mut self, value: Name) -> Option<&mut BodyStatement> {
        let last = u32::try_from(self.body.statements.len().checked_sub(1)?).ok()?;
        let made = Name::Made(last);
        let block = self
            .body
            .effects
            .last()
            .is_some_and(|&(at, effect)| at == last && matches!(effect, Effect::Block(_)));
        let filled = block
            && self
                .body
                .statements
                .last()
                .is_some_and(|statement| statement.c == Some(Name::MadeWord(last, 0)));
        let statement = self.body.statements.last()?;
        // `OpAssignsToC`: no store folds into an in-place update through an address.
        let assigns = Opcode::of(statement.op).is_some_and(|opcode| opcode.assigns_to_c());
        if value != made || !assigns || !(filled || statement.c == Some(made)) {
            return None;
        }
        if filled {
            self.body.effects.pop();
        }
        self.body.statements.last_mut()
    }

    /// `QCC_CollapseStore` (`opt_assignments`): the last statement, when it made `value`, to
    /// write its result into a store's target instead, unless its result is wider than the
    /// `words` stored (DIFF-14.11).
    fn collapsed(&mut self, value: Name, words: u32) -> Option<&mut BodyStatement> {
        let wider = self
            .body
            .statements
            .last()
            .and_then(|last| Opcode::of(last.op))
            .is_some_and(|made| made.result_etype().words() > words);
        if wider { None } else { self.made_last(value) }
    }

    /// [`Self::collapsed`] for a store by `store`, of the words its first operand reads.
    fn collapsed_by(&mut self, value: Name, store: Op) -> Option<&mut BodyStatement> {
        let [stored, _] = Opcode::of(store)?.operand_etypes();
        self.collapsed(value, stored.words())
    }

    /// The statement that made `value`, a temporary, when it is the last that took one: only a
    /// vector constructor's stores to its words follow it, which take none (FTE-18.12).
    fn made_last_temporary(&mut self, value: Name) -> Option<&mut BodyStatement> {
        let words = self.body.statements.iter().rev().take_while(|statement| {
            statement.op == Op::StoreF && matches!(statement.b, Some(Name::MadeWord(..)))
        });
        let last = self
            .body
            .statements
            .len()
            .checked_sub(words.count())?
            .checked_sub(1)?;
        let made = Name::Made(u32::try_from(last).ok()?);
        let statement = self.body.statements.get_mut(last)?;
        (value == made && statement.c == Some(made)).then_some(statement)
    }

    /// FTE-14.6, FTEF-6.31, FTEF-27.20: whether the `=` `node` stores to the definition `target`
    /// by its words, as `QCC_StoreToSRef` copies a type it has no case for, or a 64-bit value
    /// the target has no `OP_STORE_I64` for.
    fn copied_whole(&self, node: &Node, target: &Node) -> Lowered<bool> {
        let Some(ty) = target.typed.ty.as_ref() else {
            return Ok(false);
        };
        let split = matches!(target.typed.etype, Some(Etype::Int64 | Etype::Uint64))
            && !self.context_target(node).valid(Op::StoreI64);
        let definition = matches!(
            self.unparenthesised(target)?.kind,
            Kind::Expr(Expr::Name | Expr::Member)
        );
        // The basic type the check read the target as, which an unnamed struct's type has too.
        let by_size = matches!(
            target.typed.etype,
            Some(Etype::Struct | Etype::Union | Etype::Enum | Etype::Variant | Etype::Double)
        ) || self.copied_by_size(ty);
        Ok((split || by_size)
            && definition
            && !self.is_field(target)?
            && self.field_rooted(target)?.is_none()
            && !self.through_pointer(target)?
            && !self.by_address(target)?
            && !self.by_global_number(target)?)
    }

    /// `QCC_StoreToSRef`'s `default:`: whether a value of type `ty` is copied by its size,
    /// word by word: a struct, a union, an enum, a variant, a double, or an 8- or 16-bit
    /// integer (FTEF-6.31, FTEF-2.12).
    fn copied_by_size(&self, ty: &Type) -> bool {
        let index = self.function.index;
        let narrow = matches!(
            index.alias(ty).unwrap_or(ty).fteqcc_scalar(),
            Some(CScalar::Int8 | CScalar::Uint8 | CScalar::Int16 | CScalar::Uint16)
        );
        narrow
            || self.accessor_words(ty).is_some()
            || matches!(
                index.etype(ty),
                Some(Etype::Struct | Etype::Union | Etype::Enum | Etype::Variant | Etype::Double)
            )
    }

    /// FTEF-10.15: the words of a value of the accessor type `ty`, `ev_accessor` of its base's
    /// words, which `QCC_StoreToSRef` has no case of and copies by its size; `None` for any
    /// other type.
    fn accessor_words(&self, ty: &Type) -> Option<u32> {
        self.function
            .index
            .record(ty)
            .filter(|record| record.number == Etype::ACCESSOR_NUMBER)
            .map(|record| record.words)
    }

    /// FTEF-24.18: whether `node` is an entity's `[f]` or `^[f]` under `qccx`, its field at
    /// the value `f`.
    fn qccx_field(&self, node: &Node) -> bool {
        node.kind == Kind::Expr(Expr::Index)
            && self
                .tree
                .context()
                .flags_at(node.span.start)
                .has(FteFlag::Qccx)
            && node
                .children
                .first()
                .and_then(|&base| self.node(base).ok())
                .is_some_and(|base| {
                    base.typed.etype == Some(Etype::Entity) && self.array_head(base).is_none()
                })
    }

    /// FTEF-24.18: the entity and the field of a [`Self::qccx_field`] `node`: the field read
    /// first, its elements before the last discarded and each freed (FTE-18.13), then the
    /// entity.
    fn qccx_operands(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        let [base, elements @ .., last] = node.children.as_slice() else {
            return Err(gap.into());
        };
        for &element in elements {
            self.discarded(self.node(element)?)?;
            self.live = None;
        }
        let field = self.value(self.node(*last)?)?;
        let entity = self.value(self.node(*base)?)?;
        Ok((entity, field))
    }

    /// FTEF-2.12: the bitfield an 8- or 16-bit integer `node` is read as at bit 0 of its word,
    /// through a typedef too; `None` for a value of any other type.
    fn narrow(&self, node: &Node) -> Option<Bitfield> {
        let ty = node.typed.ty.as_ref()?;
        let ty = self.function.index.alias(ty).unwrap_or(ty);
        let (bits, signed) = match ty.fteqcc_scalar()? {
            CScalar::Int8 => (BYTE_BITS, true),
            CScalar::Uint8 => (BYTE_BITS, false),
            CScalar::Int16 => (SHORT_BITS, true),
            CScalar::Uint16 => (SHORT_BITS, false),
            _ => return None,
        };
        Some(Bitfield {
            bits,
            offset: 0,
            word: 0,
            byte: 0,
            signed,
        })
    }

    /// What a value names once the statements that make it are emitted: an operand, a binary
    /// operator's temporary or a field's load.
    fn value(&mut self, node: &Node) -> Lowered<Name> {
        match node.kind {
            // FTEF-5.2: an array's `.length` is the constant its first dimension is.
            Kind::Expr(Expr::Member)
                if node.typed.member.as_deref() == Some("length")
                    && let Some(length) = node.typed.constant =>
            {
                Ok(Name::Immediate(
                    length.immediate().ok_or(Gap::Expr(Expr::Member))?,
                ))
            }
            // FTEF-2.12: an 8- or 16-bit definition is read by its bits at bit 0 of its word.
            Kind::Expr(Expr::Name)
                if node.typed.constant.is_none()
                    && let Some(bitfield) = self.narrow(node) =>
            {
                let word = self.place(node)?;
                self.extend(node, word, bitfield, Gap::Expr(Expr::Name))
            }
            // `a, b`: `a` discarded, then `b`'s value.
            Kind::Expr(Expr::Binary(Some(BinaryOp::Comma))) => {
                let [first, second] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                self.discarded(self.node(*first)?)?;
                // FTEF-18.5, FTE-18.13: the value discarded is freed, which no call copies.
                self.live = None;
                self.value(self.node(*second)?)
            }
            Kind::Expr(Expr::Binary(Some(_))) => self.binary(node),
            Kind::Expr(Expr::Member | Expr::Index) if let Some(accessor) = &node.typed.accessor => {
                self.accessor_get(node, accessor)
            }
            Kind::Expr(Expr::Member | Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                if self.through_pointer(node)? =>
            {
                self.pointer_load(node)
            }
            Kind::Expr(Expr::Member) if Self::selected(node) => {
                self.field_load(node, Gap::Expr(Expr::Member))
            }
            Kind::Expr(Expr::Member) => {
                let base = self.only_child(node)?;
                let word = node.typed.member.as_deref().and_then(vector_component);
                match (
                    base.typed
                        .constant
                        .filter(|c| c.const_type() == ConstType::Vector),
                    word,
                ) {
                    // FTEF-26.13: a constant vector's component is a constant word of it, once
                    // the vector's own statements are emitted.
                    (Some(vector), Some(at)) => {
                        self.value(base)?;
                        self.constant_word(vector, at, Gap::Expr(Expr::Member))
                    }
                    _ => self.member(node),
                }
            }
            Kind::Expr(Expr::Name) if self.member_field(node).is_some() => {
                self.field_load(node, Gap::Expr(Expr::Name))
            }
            Kind::Expr(Expr::Index) if self.qccx_field(node) => {
                let gap = Gap::Expr(Expr::Index);
                let (entity, field) = self.qccx_operands(node, gap)?;
                let load = field_load_op(node.typed.etype).ok_or(gap)?;
                let load = match emulation(load) {
                    Emulation::Replaced(other) if !self.context_target(node).valid(load) => other,
                    _ => load,
                };
                Ok(self.made(load, entity, field))
            }
            Kind::Expr(Expr::Index) if self.character(node)?.is_some() => self.character_load(node),
            Kind::Expr(Expr::Index) => self.element(node),
            Kind::Expr(Expr::Call) => self.call(node, Gap::Expr(Expr::Call)),
            Kind::Expr(Expr::Not) => self.not(node),
            Kind::Expr(Expr::Vector) => self.vector(node),
            Kind::Expr(Expr::Autocvar) => self.autocvar(node),
            Kind::Expr(Expr::Spawn) => self.spawn(node),
            Kind::Expr(Expr::VaArg) => self.va_arg(node),
            Kind::Expr(Expr::Cast) => self.cast(node),
            Kind::Expr(Expr::Ternary) => self.ternary(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::Neg))) => self.negate(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::BitNot))) => self.bit_not(node),
            Kind::Expr(Expr::Unary(Some(UnaryOp::AddressOf))) => self.address_of(node),
            Kind::Expr(
                expr @ (Expr::Postfix(_)
                | Expr::Unary(Some(UnaryOp::PreIncrement | UnaryOp::PreDecrement))),
            ) => {
                let target = self.unparenthesised(self.only_child(node)?)?;
                self.update(node, target, None, ValueUse::Read, Gap::Expr(expr))
            }
            Kind::Expr(expr @ Expr::Assign(compound)) if compound != BinaryOp::Assign => {
                let [target, value] = node.children.as_slice() else {
                    return Err(Internal::Unlowered.into());
                };
                let value = self.node(*value)?;
                let target = self.unparenthesised(self.node(*target)?)?;
                self.update(node, target, Some(value), ValueUse::Read, Gap::Expr(expr))
            }
            // FTEF-16.7: `+e` is the operand unchanged.
            Kind::Expr(Expr::Unary(Some(UnaryOp::Plus))) => self.value(self.only_child(node)?),
            // FTEF-30.11, GMQ-28.1: `_length(e)` and GMQCC's `_length e` are the constant the
            // check made of them.
            Kind::Expr(Expr::Length) if let Some(length) = node.typed.constant => {
                Ok(self.make(length, Gap::Expr(Expr::Length))?.0)
            }
            // FTEF-30.11: `sizeof(TYPE)` is an unsigned constant, its immediate.
            Kind::Expr(Expr::Sizeof) if node.typed.constant.is_some() && self.of_type(node)? => {
                self.literal(node)
            }
            Kind::Expr(Expr::Sizeof) if node.typed.constant.is_some() => self.sizeof_value(node),
            Kind::Expr(Expr::Assign(BinaryOp::Assign)) => self.assign(node, ValueUse::Read),
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.value(inner)
            }
            _ => self.operand(node),
        }
    }

    /// FTEF-23.4: a binary operator, the opcode the check chose of its operands, each of the
    /// opcode's own type, into a temporary. Operands of other types, which are converted first,
    /// are not covered yet.
    fn binary(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        let gap = Gap::Expr(expr);
        let [lhs, rhs] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (lhs, rhs) = (self.node(*lhs)?, self.node(*rhs)?);
        let Some(op) = node.typed.opcode else {
            return self.operator_without_opcode(node, [lhs, rhs], gap);
        };
        if LOGIC.contains(&op) || matches!(op, Op::AndF | Op::OrF) {
            return self.logic(node, op, [lhs, rhs], gap);
        }
        let [a, b] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        let lhs_value = self.value(lhs)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let lhs_value = self.renamed(lhs_value, mark);
        let lhs = self.converted(node, lhs, lhs_value, a, gap)?;
        let rhs = self.converted(node, rhs, rhs_value, b, gap)?;
        Ok(self
            .emit(node, node.typed.constant, op, lhs, Some(rhs), gap)?
            .0)
    }

    /// A binary operator the check wrote as no opcode: a constant it folded to (GMQ-25.2), or
    /// a call of the helper it chose, of the two operands (GMQ-25.3).
    fn operator_without_opcode(
        &mut self,
        node: &Node,
        [lhs, rhs]: [&Node; 2],
        gap: Gap,
    ) -> Lowered<Name> {
        if let Some(constant) = node.typed.constant {
            return Ok(self.make(constant, gap)?.0);
        }
        let helper = node.typed.helper.ok_or(gap)?;
        let lhs_value = self.value(lhs)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let lhs_value = self.renamed(lhs_value, mark);
        Ok(self.helper_call(node, helper, &[lhs_value, rhs_value]))
    }

    /// FTE-19.10, FTEF-27.6, FTEF-27.22: `&&` or `||`, `op` the check chose of its operands, as
    /// `QCC_PR_StatementFlags` writes it: `op` on a target that has it; else a vector under
    /// `vectorlogic` is first its dot product with itself, the left operand's first, and the
    /// opcode is the integer one, `OP_AND_IF` or `OP_AND_FI` where the target has it by which
    /// operands are floats, a truth value being none, else the float one. A string under
    /// `ifstring` is compared with `""` before. A vector's or a string's `op` is `OP_AND_ANY` or
    /// `OP_OR_ANY`, which no target has. Two strings under `ifstring` are not covered yet.
    fn logic(&mut self, node: &Node, op: Op, operands: [&Node; 2], gap: Gap) -> Lowered<Name> {
        let context = self.tree.context();
        let target = context.target_at(node.span.start);
        let flags = context.flags_at(node.span.start);
        let valid = target.valid(op);
        let ifstring = flags.has(FteFlag::Ifstring);
        let vectorlogic = flags.has(FteFlag::Vectorlogic);
        let string = operands.map(|operand| ifstring && operand.typed.etype == Some(Etype::String));
        // Each operand a value of one word, whatever its type, or a vector.
        for operand in operands {
            let read = operand.typed.ty.is_some()
                && matches!(
                    operand.typed.etype,
                    Some(
                        Etype::Float
                            | Etype::Entity
                            | Etype::String
                            | Etype::Function
                            | Etype::Field
                            | Etype::Integer
                            | Etype::Uint
                            | Etype::Pointer
                            | Etype::Vector
                    )
                );
            if !read {
                return Err(gap.into());
            }
        }
        let [lhs, rhs] = operands;
        let lhs_value = self.value(lhs)?;
        let and = matches!(op, Op::AndF | Op::AndI | Op::AndFi | Op::AndIf | Op::AndAny);
        let taken = if and {
            Taken::WhenFails
        } else {
            Taken::WhenHolds
        };
        let (lhs_read, made, jump) = self.logic_test(node, (lhs, lhs_value), taken, gap)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let mut read = [
            (self.renamed(lhs_read.0, mark), lhs_read.1),
            (rhs_value, rhs.typed.constant),
        ];
        // `var_a.cast->type != ev_float`: a truth value is `ev_boolean`.
        let mut float =
            operands.map(|operand| operand.typed.ty == Some(Type::Simple(SimpleType::Float)));
        // A left operand the test made a float or a truth value is read as that.
        let mut string = string;
        match made {
            Some(LogicMade::Float) => float[0] = true,
            Some(LogicMade::Truth) => float[0] = false,
            None => {}
        }
        if made.is_some() {
            string[0] = false;
        }
        for (((value, float), operand), tested) in read
            .iter_mut()
            .zip(&mut float)
            .zip(operands)
            .zip([made.is_some(), false])
        {
            if vectorlogic && operand.typed.etype == Some(Etype::Vector) && !tested {
                *value = self.emit(node, None, Op::MulV, *value, Some(*value), gap)?;
                *float = true;
            }
        }
        // Two strings under `ifstring` are `!(!a || !b)` for `&&` and `!(!a && !b)` for `||`
        // ("just 3 extra instructions instead of 4").
        if string == [true, true] && jump.is_none() {
            let [a, b] = read;
            let not = Etype::String.logical_not(flags).ok_or(gap)?;
            let a = self.emit(node, None, not, a, None, gap)?;
            let b = self.emit(node, None, not, b, None, gap)?;
            let [integer, float] = if and {
                [Op::OrI, Op::OrF]
            } else {
                [Op::AndI, Op::AndF]
            };
            let (joined, not) = if target.valid(integer) {
                (integer, Op::NotI)
            } else {
                (float, Op::NotF)
            };
            let joined = self.emit(node, None, joined, a, Some(b), gap)?;
            return Ok(self
                .emit(node, node.typed.constant, not, joined, None, gap)?
                .0);
        }
        // A string under `ifstring` is compared with `""` (`QCC_MakeStringConst("")`), the left
        // operand's first, the right one's on the right.
        if string.contains(&true) {
            let index = u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
            self.body.strings.push(Vec::new());
            let empty = (Name::String(StringIndex::new(index)), None);
            let [lhs, rhs] = &mut read;
            if string[0] {
                *lhs = self.emit(node, None, Op::NeS, *lhs, Some(empty), gap)?;
            }
            if string[1] {
                *rhs = self.emit(node, None, Op::NeS, empty, Some(*rhs), gap)?;
            }
        }
        let [integer, integer_float, float_integer, floats] = if and {
            [Op::AndI, Op::AndIf, Op::AndFi, Op::AndF]
        } else {
            [Op::OrI, Op::OrIf, Op::OrFi, Op::OrF]
        };
        let chosen = match (valid, float) {
            (true, _) => op,
            (false, [false, false]) if target.valid(integer) => integer,
            (false, [false, true]) if target.valid(integer_float) => integer_float,
            (false, [true, false]) if target.valid(float_integer) => float_integer,
            (false, _) => floats,
        };
        let jump = jump.and_then(|at| self.short_jump(at, &mut read));
        let [lhs, rhs] = read;
        let before = self.body.statements.len();
        let value = self.emit(node, node.typed.constant, chosen, lhs, Some(rhs), gap)?;
        // FTEF-21.32: the jump lands on the operator's statement; an operator that folded drops
        // every statement from the jump on (`numstatements = logicjump-statements`).
        if let Some(at) = jump {
            if self.body.statements.len() > before {
                let last = self.next().saturating_sub(1);
                self.target(at, last);
            } else {
                self.truncate(at);
            }
        }
        Ok(value.0)
    }

    /// FTEF-21.32: under `lo` the left operand `lhs` of `&&` or `||`, read as `read`, is tested
    /// before the right operand is read: a vector under `ifvector` made its dot product with
    /// itself, a string under `ifstring` compared with `""`; then, unless it is a constant that
    /// is true, the jump past the right operand taken when it fails for `&&` and holds for
    /// `||`, the condition kept. The operand as the operator then reads it, what the test made
    /// it, and the jump's index.
    fn logic_test(
        &mut self,
        node: &Node,
        (lhs, read): (&Node, Name),
        taken: Taken,
        gap: Gap,
    ) -> Lowered<(Val, Option<LogicMade>, Option<usize>)> {
        let flags = self.tree.context().flags_at(node.span.start);
        let mut value = (read, lhs.typed.constant);
        if !flags.has(FteFlag::LogicopsOpt) {
            return Ok((value, None, None));
        }
        let mut made = None;
        match lhs.typed.etype {
            Some(Etype::Vector) if flags.has(FteFlag::Ifvector) => {
                value = self.emit(node, None, Op::MulV, value, Some(value), gap)?;
                made = Some(LogicMade::Float);
            }
            Some(Etype::String) if flags.has(FteFlag::Ifstring) => {
                let index =
                    u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
                self.body.strings.push(Vec::new());
                let empty = (Name::String(StringIndex::new(index)), None);
                value = self.emit(node, None, Op::NeS, value, Some(empty), gap)?;
                made = Some(LogicMade::Truth);
            }
            _ => {}
        }
        // `if (!QCC_Eval_Truth(QCC_SRef_EvalConst(lhsd), lhsd.cast, false))`.
        if value.1.is_some_and(Constant::truth) {
            return Ok((value, made, None));
        }
        let etype = match made {
            Some(LogicMade::Float) => Etype::Float,
            Some(LogicMade::Truth) => Etype::Integer,
            None if is_truth(lhs) => Etype::Integer,
            None => lhs.typed.etype.ok_or(gap)?,
        };
        let op = self.branch_op(node, etype, taken, gap)?;
        // `QCC_Generate_OP_IFNOT(lhsd, true)`: the operand is preserved, so no `NOT` before it
        // is dropped (FTEF-34.16).
        let at = self.jump_on(lhs, value.0, op, NotBefore::Kept, LiveCall::Copied)?;
        Ok((value, made, Some(at)))
    }

    /// The jump `QCC_Generate_OP_IFNOT` and `QCC_Generate_OP_IF` choose for a condition of basic
    /// type `etype`, taken when it is `taken`: a string's under `ifstring`, a float's under
    /// `iffloat` or where the target has it, else the integer's. A double and a 64-bit integer,
    /// compared with 0 first, are not covered yet.
    fn branch_op(&self, at: &Node, etype: Etype, taken: Taken, gap: Gap) -> Lowered<Op> {
        let flags = self.tree.context().flags_at(at.span.start);
        let [holds, fails] = match etype {
            Etype::String if flags.has(FteFlag::Ifstring) => [Op::IfS, Op::IfnotS],
            Etype::Float
                if flags.has(FteFlag::Iffloat) || self.context_target(at).valid(Op::IfnotF) =>
            {
                [Op::IfF, Op::IfnotF]
            }
            Etype::Double | Etype::Int64 | Etype::Uint64 => return Err(gap.into()),
            _ => [Op::IfI, Op::IfnotI],
        };
        Ok(match taken {
            Taken::WhenHolds => holds,
            Taken::WhenFails => fails,
        })
    }

    /// FTEF-21.32: the jump of `&&` or `||` at `at` once the right operand and the operands'
    /// conversions are made: none when it would land on the next statement, nor when one
    /// statement with no side effect is all it would skip, which then takes its place, the
    /// operands `read` named as they are after; else the jump.
    fn short_jump(&mut self, at: usize, read: &mut [Val; 2]) -> Option<usize> {
        let skipped = self.body.statements.len().saturating_sub(at);
        let pointless = skipped == 1
            || (u32::try_from(skipped).is_ok_and(|skipped| skipped == PAIR_WORDS)
                && !self.has_side_effects(at.saturating_add(1)));
        if !pointless {
            return Some(at);
        }
        self.remove_statement(at);
        let index = u32::try_from(at).unwrap_or(u32::MAX);
        for value in read {
            value.0 = value.0.without_statement(index);
        }
        None
    }

    /// `QCC_OpHasSideEffects` of the statement `at`: a call, or a statement that writes a
    /// definition that is not a temporary.
    fn has_side_effects(&self, at: usize) -> bool {
        let Some(statement) = self.body.statements.get(at) else {
            return false;
        };
        let op = statement.op;
        if (Op::Call0..=Op::Call8).contains(&op) || (Op::Call1h..=Op::Call8h).contains(&op) {
            return true;
        }
        let named = |name: Option<Name>| {
            name.is_some_and(|name| !matches!(name, Name::Made(_) | Name::MadeWord(..)))
        };
        Opcode::of(op).is_some_and(|row| {
            (named(statement.c) && row.assigns_to_c()) || (named(statement.b) && row.assigns_to_b())
        })
    }

    /// Takes the statement `at` out of the body: every statement after it is one earlier, with
    /// the names that refer to them and the copies kept by them; what the statement made is
    /// made where it was.
    fn remove_statement(&mut self, at: usize) {
        if at >= self.body.statements.len() {
            return;
        }
        let index = u32::try_from(at).unwrap_or(u32::MAX);
        let removed = self.body.statements.remove(at);
        for statement in self.body.statements.iter_mut().skip(at) {
            for operand in [&mut statement.a, &mut statement.b, &mut statement.c] {
                *operand = operand.map(|name| name.without_statement(index));
            }
        }
        for copy in &mut self.copies {
            *copy = copy.without_statement(index);
        }
        for (place, _) in &mut self.body.effects {
            if *place > index {
                *place = place.saturating_sub(1);
            }
        }
        let first = self
            .body
            .effects
            .iter()
            .position(|&(n, _)| n >= index)
            .unwrap_or(self.body.effects.len());
        let effects = removed.effects(StatementIndex::new(index));
        self.body.effects.splice(
            first..first,
            effects.into_iter().map(|effect| (index, effect)),
        );
    }

    /// GMQ-26.1: `c ? a : b` of two arms of no value, its value unused: the condition tested,
    /// then one arm run, its value dropped, as `ast_ternary::codegen` runs it.
    fn void_ternary(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Discarded(Expr::Ternary);
        let [condition, first, last] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (condition, first, last) = (
            self.node(*condition)?,
            self.node(*first)?,
            self.node(*last)?,
        );
        let op = node.typed.opcode.ok_or(gap)?;
        let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
        self.discarded(first)?;
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        self.discarded(last)?;
        self.land(skip);
        Ok(())
    }

    /// FTEF-30.3: `c ? a : b`, the jump the check chose past `a` when `c` does not hold, `a`
    /// stored by its size to a temporary, a `GOTO` past `b`, and `b` stored by its type to the
    /// same temporary, which is the value. An integer arm is made a float first where the
    /// target has no `OP_STORE_IF`, a truth value not; FTEF-30.18: a float first arm and an
    /// integer last, the last made a float; an integer first and a float last, the first's
    /// store `OP_STORE_IF`; two integers of one width, the same words. An arm made by the
    /// statement before its store is made in the temporary instead (FTEF-30.13); a call's
    /// value in the first arm is copied out of `RETURN` first (FTE-18.13). Arms of other types,
    /// one of more words than a vector's or copied by its size, and `c ?: b` are not covered
    /// yet.
    fn ternary(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Ternary);
        let (condition, first, last) = match node.children.as_slice() {
            [condition, first, last] => (*condition, Some(*first), *last),
            [condition, last] => (*condition, None, *last),
            _ => return Err(gap.into()),
        };
        let (condition, last) = (self.node(condition)?, self.node(last)?);
        let first = first.map(|first| self.node(first)).transpose()?;
        let op = node.typed.opcode.ok_or(gap)?;
        let (test, (value, first_etype), by_size) = match first {
            Some(first) => {
                let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
                let (value, etype) = self.ternary_arm(node, first, gap)?;
                // `switch(r.cast->size)`: the first arm is stored by its size; one of more than
                // three words is "oversized ternary result" (FTEF-30.10).
                let by_size = match self.arm_words(first, etype).ok_or(gap)? {
                    VECTOR_WORDS => Op::StoreV,
                    PAIR_WORDS => Op::StoreI64,
                    0 | 1 => Op::StoreF,
                    _ => return Err(gap.into()),
                };
                (test, (value, etype), by_size)
            }
            // FTE-8.3: `c ?: b` keeps the condition as the first arm, so the `NOT` that made it
            // is kept (FTEF-34.16), stored after the jump by `(r.cast->size>=3)?OP_STORE_V:
            // OP_STORE_F`.
            None => {
                let read = self.value(condition)?;
                let mark = self.copies.len();
                let test = self.jump_of(condition, read, op, NotBefore::Kept, LiveCall::Copied)?;
                let etype = condition.typed.etype.ok_or(gap)?;
                let by_size = if etype.words() >= VECTOR_WORDS {
                    Op::StoreV
                } else {
                    Op::StoreF
                };
                (test, (self.renamed(read, mark), etype), by_size)
            }
        };
        let (result, first_store) = if let Some(made) = self.made_last(value) {
            (made.c.ok_or(Internal::Unlowered)?, None)
        } else {
            let mut from = value;
            if value == Name::Return {
                // `QCC_ClobberDef` copies the call's whole value, by its size.
                let op = match self.live.take() {
                    Some(VECTOR_WORDS) => Op::StoreV,
                    Some(_) => Op::StoreF,
                    None => by_size,
                };
                let copy = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: Some(copy),
                    ..BodyStatement::bare(op)
                });
                from = copy;
            }
            let result = Name::Made(self.next());
            let at = self.body.statements.len();
            self.push(BodyStatement {
                a: Some(from),
                b: Some(result),
                ..BodyStatement::bare(by_size)
            });
            (result, Some(at))
        };
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        let (value, last_etype) = self.ternary_arm(node, last, gap)?;
        let plain = !is_truth(first.unwrap_or(condition)) && !is_truth(last);
        let (value, last_etype) = match (first_etype, last_etype) {
            (Etype::Float, Etype::Integer | Etype::Uint) if plain => {
                let float = self.convert(node, (value, None), last_etype, Etype::Float, gap)?;
                (float.0, Etype::Float)
            }
            _ => (value, last_etype),
        };
        let null = |arm: &Node| arm.typed.constant.is_some_and(Constant::null);
        let last_etype = match (first_etype, last_etype) {
            (a, b) if a == b => last_etype,
            (Etype::Integer, Etype::Float) if plain => {
                let store = first_store
                    .and_then(|at| self.body.statements.get_mut(at))
                    .filter(|store| matches!(store.op, Op::StoreF | Op::StoreI))
                    .ok_or(gap)?;
                store.op = Op::StoreIf;
                last_etype
            }
            (
                Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64,
                Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64,
            ) if first_etype.words() == last_etype.words() => last_etype,
            // FTEF-30.3: a null arm takes the other's type when they are of one size, so a null
            // last arm is stored by the first arm's type.
            _ if first_etype.words() == last_etype.words() && null(last) => first_etype,
            _ if first_etype.words() == last_etype.words() && null(first.unwrap_or(condition)) => {
                last_etype
            }
            _ => return Err(gap.into()),
        };
        // FTEF-30.20: a type copied by its size is stored by its pieces, as an assignment
        // copies it.
        if matches!(
            last_etype,
            Etype::Struct | Etype::Union | Etype::Variant | Etype::Double
        ) {
            let words = self.arm_words(last, last_etype).ok_or(gap)?;
            for (op, word, _) in self
                .context_target(node)
                .initialiser_pieces(words, Op::StoreF)
            {
                self.push(BodyStatement {
                    a: value.word(word),
                    b: result.word(word),
                    ..BodyStatement::bare(op)
                });
            }
            self.land(skip);
            return Ok(result);
        }
        let by_type = match definition_store(last_etype) {
            Some(Op::StoreI) if !self.context_target(node).valid(Op::StoreI) => Op::StoreF,
            Some(store) => store,
            None if matches!(last_etype, Etype::Int64 | Etype::Uint64) => Op::StoreI64,
            None => return Err(gap.into()),
        };
        if value != Name::Return
            && let Some(made) = self.made_last(value)
        {
            made.c = Some(result);
        } else {
            self.push(BodyStatement {
                a: Some(value),
                b: Some(result),
                ..BodyStatement::bare(by_type)
            });
        }
        self.land(skip);
        Ok(result)
    }

    /// An arm of the ternary `node` read, an integer made a float where the target has no
    /// `OP_STORE_IF` and it is no truth value (`val.cast->type == ev_integer`), with the basic
    /// type it then has.
    fn ternary_arm(&mut self, node: &Node, arm: &Node, gap: Gap) -> Lowered<(Name, Etype)> {
        let etype = arm.typed.etype.ok_or(gap)?;
        if etype == Etype::Void {
            return Err(gap.into());
        }
        let value = self.value(arm)?;
        if etype == Etype::Integer
            && !is_truth(arm)
            && !self.context_target(node).valid(Op::StoreIf)
        {
            let float =
                self.convert(node, (value, arm.typed.constant), etype, Etype::Float, gap)?;
            return Ok((float.0, Etype::Float));
        }
        Ok((value, etype))
    }

    /// The words of an arm of a ternary of basic type `etype`: a struct's or a union's its
    /// layout's.
    fn arm_words(&self, arm: &Node, etype: Etype) -> Option<u32> {
        match etype {
            Etype::Struct | Etype::Union => Some(self.shape_of(arm.typed.ty.as_ref()?)?.words),
            Etype::Variant => Some(VECTOR_WORDS),
            Etype::Double => Some(PAIR_WORDS),
            _ => Some(etype.words()),
        }
    }

    /// FTEF-30.4: `-e`, the operand, then the zero of its type made where it is, then `0 - e`
    /// by the subtraction the check chose of the operand's type, emitted as any.
    fn negate(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::Neg)));
        let operand = self.only_child(node)?;
        let op = node.typed.opcode.ok_or(gap)?;
        let zero = match op {
            Op::SubF => Constant::float(0.0),
            Op::SubD => Constant::double(0.0),
            Op::SubV => Constant::vector([0.0; VECTOR_COMPONENTS]),
            Op::SubI | Op::SubU => Constant::int(0),
            Op::SubI64 | Op::SubU64 => Constant::int64(0),
            _ => return Err(gap.into()),
        };
        let value = (self.value(operand)?, operand.typed.constant);
        let made = self.make(zero, gap)?;
        let value = self.emit(node, node.typed.constant, op, made, Some(value), gap)?;
        Ok(value.0)
    }

    /// The immediate `constant` made where it is (FTEF-26.2), with its constant.
    fn make(&mut self, constant: Constant, gap: Gap) -> Lowered<Val> {
        let immediate = Name::Immediate(constant.immediate().ok_or(gap)?);
        let at = self.next();
        self.body.effects.push((at, Effect::Make(immediate)));
        Ok((immediate, Some(constant)))
    }

    /// FTEF-27.1, `QCC_PR_StatementFlags`: `op` of the operands read at `at`, `rhs` none for
    /// an opcode of one: folded where both are constants, `checked` where the check gave the
    /// value (FTEF-26.2), or an operand a constant leaves unchanged is the value; else emitted
    /// where the target has it, into a temporary; else emulated, each step an opcode of its own
    /// folded, emitted or emulated in turn (FTEF-27.2). An emulation or a statement the
    /// lowering does not cover is `gap`.
    fn emit(
        &mut self,
        at: &Node,
        checked: Option<Constant>,
        op: Op,
        lhs: Val,
        rhs: Option<Val>,
        gap: Gap,
    ) -> Lowered<Val> {
        let flags = self.tree.context().flags_at(at.span.start);
        let rhs_constant = rhs.and_then(|(_, constant)| constant);
        // FTEF-27.19: `OP_ADD_PIW` of two constants is one, unless the word's size is undefined.
        if op == Op::AddPiw
            && let (Some(base), Some(words)) = (lhs.1, rhs_constant)
            && !flags.has(FteFlag::Undefwordsize)
        {
            let [base, ..] = base.words();
            let [words, ..] = words.words();
            let bytes = words.wrapping_mul(WORD_BYTES);
            let sum = i32::from_le_bytes(base.wrapping_add(bytes).to_le_bytes());
            return self.make(Constant::int(sum), gap);
        }
        match fold(op, lhs.1, rhs_constant, &mut Vec::new()) {
            Some(Folded::Left) => return Ok(lhs),
            Some(Folded::Right) => return rhs.ok_or_else(|| gap.into()),
            Some(Folded::Constant(folded)) => {
                // The check's value, which `#pragma flag enable assumeint` folds as integers.
                if checked.is_none() && flags.has(FteFlag::AssumeInteger) {
                    return Err(gap.into());
                }
                // A call's value the folded operation read is no longer live (FTE-18.13).
                if lhs.0 == Name::Return || rhs.is_some_and(|(rhs, _)| rhs == Name::Return) {
                    self.live = None;
                }
                return self.make(checked.unwrap_or(folded), gap);
            }
            None => {}
        }
        // FTEF-21.33: under `reciprocal-math` `OP_DIV_VF`, `OP_DIV_F` and `OP_DIV_IF` of a
        // constant float whose exponent is not 0 (`eval_b->_int&(0xff<<23)`) are `OP_MUL_VF`,
        // `OP_MUL_F` and `OP_MUL_IF` of `QCC_MakeFloatConst(1.0 / eval_b->_float)`, the quotient
        // a double.
        let multiply = match op {
            Op::DivVf => Some(Op::MulVf),
            Op::DivF => Some(Op::MulF),
            Op::DivIf => Some(Op::MulIf),
            _ => None,
        };
        if let (Some(multiply), Some(divisor)) = (multiply, rhs_constant)
            && flags.has(FteFlag::Reciprocalmaths)
            && divisor.words()[0] & FLOAT_EXPONENT != 0
        {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec FTEF-21.33: C's double to float conversion of the reciprocal rounds"
            )]
            let reciprocal = (1.0 / f64::from(f32::from_bits(divisor.words()[0]))) as f32;
            let by = self.make(Constant::float(reciprocal), gap)?;
            return self.emit(at, None, multiply, lhs, Some(by), gap);
        }
        let target = self.context_target(at);
        if op == Op::AddI && target.valid(op) {
            let rhs = rhs.ok_or(gap)?;
            return Ok((self.add_integer(at, lhs.0, rhs.0), None));
        }
        if target.valid(op) {
            let row = Opcode::of(op).ok_or(gap)?;
            if !row.makes_value() {
                return Err(gap.into());
            }
            let [_, b] = row.operand_etypes();
            let b = match rhs {
                Some((rhs, _)) if b != Etype::Void => Some(rhs),
                None if b == Etype::Void => None,
                Some(_) | None => return Err(gap.into()),
            };
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(lhs.0),
                b,
                c: Some(made),
                ..BodyStatement::bare(op)
            });
            return Ok((made, None));
        }
        // FTEF-26.12: a function's definition is a constant no folding reads; one read as
        // another type by an opcode the target lacks, but `~`'s subtraction from -1, is an
        // emulation the lowering does not follow (`x = (int)fn;` stores the function as it is
        // on the id target).
        let function = |name: Name| {
            matches!(name, Name::Def(def, 0) if self
                .function
                .index
                .def(def)
                .is_some_and(|def| def.kind == DefKind::Function))
        };
        let [lhs_etype, rhs_etype] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        let opaque = (function(lhs.0) && lhs_etype != Etype::Function)
            || rhs.is_some_and(|(rhs, _)| function(rhs) && rhs_etype != Etype::Function);
        if opaque && !matches!(op, Op::BitnotF | Op::BitnotV) {
            return Err(gap.into());
        }
        self.emulate(at, op, lhs, rhs, gap)
    }

    /// What the pointer of type `ty` points at, as its arithmetic counts it (FTEF-27.10): bytes
    /// for `void`, the bits of an 8- or 16-bit integer, else the words of its layout
    /// (`aux_type->size`); `None` for a type whose size the model does not know, or under
    /// `undefwordsize`, which refuses such arithmetic.
    fn pointee(&self, at: &Node, ty: Option<&Type>) -> Option<Pointee> {
        let Type::Pointer(inner) = ty? else {
            return None;
        };
        if self
            .tree
            .context()
            .flags_at(at.span.start)
            .has(FteFlag::Undefwordsize)
        {
            return None;
        }
        if **inner == Type::Simple(SimpleType::Void) {
            return Some(Pointee::Void);
        }
        match inner.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => Some(Pointee::Bits(BYTE_BITS)),
            Some(CScalar::Int16 | CScalar::Uint16) => Some(Pointee::Bits(SHORT_BITS)),
            _ => self.element_words(Some(inner)).map(Pointee::Words),
        }
    }

    /// FTEF-27.10: `OP_ADD_PF` and its kin, a pointer and an offset: the offset made an integer,
    /// scaled by what the pointer points at and added to it, as bytes for `void` and the narrow
    /// types (`OP_ADD_I` or `OP_SUB_I`), else in words by `OP_ADD_PIW`, a subtraction's size
    /// negated.
    fn pointer_offset(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let pointer_first = matches!(
            op,
            Op::AddPf | Op::AddPi | Op::AddPu | Op::SubPf | Op::SubPi | Op::SubPu
        );
        let (pointer, mut offset) = if pointer_first {
            (lhs, rhs)
        } else {
            (rhs, lhs)
        };
        if matches!(op, Op::AddPf | Op::AddFp | Op::SubPf) {
            offset = self.emit(at, None, Op::ConvFtoi, offset, None, gap)?;
        }
        let subtract = matches!(op, Op::SubPf | Op::SubPi | Op::SubPu);
        let bytewise = if subtract { Op::SubI } else { Op::AddI };
        match self.pointee(at, at.typed.ty.as_ref()).ok_or(gap)? {
            Pointee::Void => self.emit(at, None, bytewise, pointer, Some(offset), gap),
            Pointee::Bits(bits) => {
                if bits != BYTE_BITS {
                    let bytes = int_value(bits.checked_div(BYTE_BITS).unwrap_or(0)).ok_or(gap)?;
                    offset = self.emit(at, None, Op::MulI, offset, Some(bytes), gap)?;
                }
                self.emit(at, None, bytewise, pointer, Some(offset), gap)
            }
            Pointee::Words(words) => {
                let words = i32::try_from(words).map_err(|_| gap)?;
                let size = if subtract {
                    words.wrapping_neg()
                } else {
                    words
                };
                let size = int_value(u32::from_le_bytes(size.to_le_bytes())).ok_or(gap)?;
                offset = self.emit(at, None, Op::MulI, offset, Some(size), gap)?;
                self.emit(at, None, Op::AddPiw, pointer, Some(offset), gap)
            }
        }
    }

    /// FTEF-27.10: `OP_SUB_PP`, the difference of two pointers in bytes, divided by the size of
    /// what they point at: the bytes of a narrow type, or `OP_ADD_PIW` of 0 and its words,
    /// which folds to their bytes; a `void` pointer's difference is its bytes.
    fn pointer_difference(&mut self, at: &Node, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        let first = self.node(*at.children.first().ok_or(gap)?)?;
        let pointee = self.pointee(at, first.typed.ty.as_ref()).ok_or(gap)?;
        let difference = self.emit(at, None, Op::SubI, lhs, Some(rhs), gap)?;
        let divisor = match pointee {
            Pointee::Void => return Ok(difference),
            Pointee::Bits(bits) => {
                int_value(bits.checked_div(BYTE_BITS).unwrap_or(0)).ok_or(gap)?
            }
            Pointee::Words(words) => {
                let zero = int_value(0).ok_or(gap)?;
                let words = int_value(words).ok_or(gap)?;
                self.emit(at, None, Op::AddPiw, zero, Some(words), gap)?
            }
        };
        self.emit(at, None, Op::DivI, difference, Some(divisor), gap)
    }

    /// FTEF-27.15, FTEF-27.28: an integer shift the target lacks, by a constant, as the product
    /// or quotient by `1 << n` (`MUL_I` left, `DIV_U` right where the target has it, else
    /// `DIV_I`); a signed right shift tests the sign first (`OP_LT_I` against the float 0),
    /// and a negative value is shifted complemented, `~(~a / f)`, and jumped past by a
    /// `GOTO`, the positive form's quotient written to the same temporary. With the program's
    /// helper, or by a value (`2 *^ n`), it is not covered.
    fn shift_by_division(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let target = self.context_target(at);
        let (helper, divide) = match op {
            Op::LshiftI => ("LShiftInt", Op::MulI),
            Op::RshiftI if target.valid(Op::DivU) => ("RShiftInt", Op::DivU),
            Op::RshiftI => ("RShiftInt", Op::DivI),
            _ => ("RShiftUInt", Op::DivU),
        };
        if self.function.index.global_named(helper).is_some() {
            return Err(gap.into());
        }
        let [shift, ..] = rhs.1.ok_or(gap)?.words();
        let power = Constant::int(1_i32.checked_shl(shift).unwrap_or(0));
        let factor = (Name::Immediate(power.immediate().ok_or(gap)?), Some(power));
        if op != Op::RshiftI {
            return self.emit(at, None, divide, lhs, Some(factor), gap);
        }
        let zero = Constant::float(0.0);
        let sign = self.emit(
            at,
            None,
            Op::LtI,
            lhs,
            Some((float_immediate(0.0), Some(zero))),
            gap,
        )?;
        let test = self.jump(Op::IfnotI, Some(sign.0));
        let flipped = self.emit(at, None, Op::BitnotI, lhs, None, gap)?;
        let shifted = self.emit(at, None, divide, flipped, Some(factor), gap)?;
        let negative = self.emit(at, None, Op::BitnotI, shifted, None, gap)?;
        let goto = self.jump(Op::Goto, None);
        let positive = self.next();
        self.push(BodyStatement {
            a: Some(lhs.0),
            b: Some(factor.0),
            c: Some(negative.0),
            ..BodyStatement::bare(divide)
        });
        self.target(test, positive);
        self.land(goto);
        Ok((negative.0, None))
    }

    /// FTEF-27.3: an opcode with rules of its own, which the target lacks: float and integer
    /// shifts, an integer's complement, unsigned division and comparison, a bit extension and
    /// pointer arithmetic; any other is not covered.
    fn special(&mut self, at: &Node, op: Op, lhs: Val, rhs: Option<Val>, gap: Gap) -> Lowered<Val> {
        match op {
            // FTEF-27.27: a float shift as the integer shift of both operands made integers.
            Op::LshiftF | Op::RshiftF => {
                let shift = integer_shift(op).ok_or(gap)?;
                let rhs = rhs.ok_or(gap)?;
                if !self.context_target(at).valid(shift) {
                    return self.shift_by_helpers(at, op, (lhs, rhs), gap);
                }
                let lhs = self.emit(at, None, Op::ConvFtoi, lhs, None, gap)?;
                let rhs = self.emit(at, None, Op::ConvFtoi, rhs, None, gap)?;
                self.emit(at, None, shift, lhs, Some(rhs), gap)
            }
            // FTEF-27.9: an integer's `~a` as `-1 - a` by `OP_SUB_I`, the -1 made where it is;
            // by the program's `SubInt` where the target has no `OP_SUB_I`, not covered.
            Op::BitnotI => {
                if !self.context_target(at).valid(Op::SubI) {
                    return Err(gap.into());
                }
                let minus_one = self.make(Constant::int(-1), gap)?;
                self.emit(at, None, Op::SubI, minus_one, Some(lhs), gap)
            }
            // FTEF-27.7: an unsigned division as the signed one, "assuming the high bit is not
            // set".
            Op::DivU => self.emit(at, None, Op::DivI, lhs, rhs, gap),
            // FTEF-27.7: an unsigned comparison as floats where the target has no integer
            // comparison, else both biased by 2^31 and compared as signed integers.
            Op::LtU | Op::LeU => {
                let rhs = rhs.ok_or(gap)?;
                if !self.context_target(at).valid(Op::LtI) {
                    let lhs = self.emit(at, None, Op::ConvUf, lhs, None, gap)?;
                    let rhs = self.emit(at, None, Op::ConvUf, rhs, None, gap)?;
                    let then = if op == Op::LtU { Op::LtF } else { Op::LeF };
                    return self.emit(at, None, then, lhs, Some(rhs), gap);
                }
                let bias = uint_value(SIGN_BIT).ok_or(gap)?;
                let lhs = self.emit(at, None, Op::SubU, lhs, Some(bias), gap)?;
                let rhs = self.emit(at, None, Op::SubU, rhs, Some(bias), gap)?;
                let then = if op == Op::LtU { Op::LtI } else { Op::LeI };
                self.emit(at, None, then, lhs, Some(rhs), gap)
            }
            // FTEF-27.17: `!` of an integer as `== 0`, `OP_EQ_FNC` of the int 0, read where it
            // is.
            Op::NotI => {
                let zero = Constant::int(0);
                let read = (Name::Immediate(zero.immediate().ok_or(gap)?), Some(zero));
                self.emit(at, None, Op::EqFnc, lhs, Some(read), gap)
            }
            Op::AddPf
            | Op::AddFp
            | Op::AddPi
            | Op::AddIp
            | Op::AddPu
            | Op::AddUp
            | Op::SubPf
            | Op::SubPi
            | Op::SubPu => self.pointer_offset(at, op, (lhs, rhs.ok_or(gap)?), gap),
            Op::SubPp => self.pointer_difference(at, (lhs, rhs.ok_or(gap)?), gap),
            // FTEF-27.10: `OP_ADD_PIW` is the offset in words made bytes, `VMWORDSIZE *` it,
            // added by `OP_ADD_I`.
            Op::AddPiw => {
                let bytes = Constant::int(i32::try_from(WORD_BYTES).map_err(|_| gap)?);
                let bytes = (Name::Immediate(bytes.immediate().ok_or(gap)?), Some(bytes));
                let offset = self.emit(at, None, Op::MulI, bytes, rhs, gap)?;
                self.emit(at, None, Op::AddI, lhs, Some(offset), gap)
            }
            Op::LshiftI | Op::RshiftI | Op::RshiftU => {
                self.shift_by_division(at, op, (lhs, rhs.ok_or(gap)?), gap)
            }
            // FTEF-27.7: a bit extension of a constant width and offset by shifts, left by
            // `32 - (bits + offset)` and right by `32 - bits`, signed of `OP_BITEXTEND_I`,
            // unsigned of `OP_BITEXTEND_U`.
            Op::BitextendI | Op::BitextendU => {
                let field = rhs.and_then(|(_, constant)| constant).ok_or(gap)?;
                let [operand, ..] = field.words();
                let bits = operand & BYTE_MASK;
                let offset = operand >> BYTE_BITS;
                let (up, down) = if op == Op::BitextendI {
                    (Op::LshiftI, Op::RshiftI)
                } else {
                    (Op::LshiftU, Op::RshiftU)
                };
                let shift = |by: u32| {
                    let constant =
                        Constant::int(i32::from_le_bytes(WORD_BITS.wrapping_sub(by).to_le_bytes()));
                    constant
                        .immediate()
                        .map(|immediate| (Name::Immediate(immediate), Some(constant)))
                        .ok_or(gap)
                };
                let high = self.emit(
                    at,
                    None,
                    up,
                    lhs,
                    Some(shift(bits.wrapping_add(offset))?),
                    gap,
                )?;
                self.emit(at, None, down, high, Some(shift(bits)?), gap)
            }
            _ => Err(gap.into()),
        }
    }

    /// FTE-19.12: a vector operator as the float one `word_op` of each word, into a vector taken
    /// first; a call's value read so is freed not, and the next statement copies it.
    fn by_word(&mut self, word_op: Op, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        if lhs.0 == Name::Return || rhs.0 == Name::Return {
            self.unfreed = Some(VECTOR_WORDS);
        }
        let first = self.next();
        self.body.effects.push((first, Effect::Block(VECTOR_WORDS)));
        for word in 0..VECTOR_WORDS {
            self.push(BodyStatement {
                op: word_op,
                a: Some(lhs.0.word(word).ok_or(gap)?),
                b: Some(rhs.0.word(word).ok_or(gap)?),
                c: Some(Name::MadeWord(first, word)),
            });
        }
        Ok((Name::Made(first), None))
    }

    /// FTEF-27.29: `a >< b` on a target with no `OP_CROSS_V`: a vector taken first, then each of
    /// its words the `OP_SUB_F` of two `OP_MUL_F` of the operands' other words, `a.y * b.z -
    /// a.z * b.y`, `a.z * b.x - a.x * b.z` and `a.x * b.y - a.y * b.x`, in that order. The vector
    /// is the value of the first `OP_SUB_F`, which writes its first word, taken before the
    /// products' temporaries, so none of them is one of its words.
    fn cross(&mut self, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        if lhs.0 == Name::Return || rhs.0 == Name::Return {
            self.unfreed = Some(VECTOR_WORDS);
        }
        const FIRST_SUB: u32 = 2;
        let product = self.next().saturating_add(FIRST_SUB);
        self.body.effects.push((
            self.next(),
            Effect::BlockFor {
                value: product,
                words: VECTOR_WORDS,
            },
        ));
        for (word, (i, j)) in (0..).zip(CROSS_WORDS) {
            let first = self.made(
                Op::MulF,
                lhs.0.word(i).ok_or(gap)?,
                rhs.0.word(j).ok_or(gap)?,
            );
            let second = self.made(
                Op::MulF,
                lhs.0.word(j).ok_or(gap)?,
                rhs.0.word(i).ok_or(gap)?,
            );
            self.push(BodyStatement {
                a: Some(first),
                b: Some(second),
                c: Some(Name::MadeWord(product, word)),
                ..BodyStatement::bare(Op::SubF)
            });
        }
        Ok((Name::Made(product), None))
    }

    /// FTEF-27.30: `a <=> b` on a target with no `OP_SPACESHIP_F`: the difference `a - b`, then
    /// the value its `OP_GT_F` with 0, made -1 when its `OP_LT_F` with 0 is true.
    fn spaceship(&mut self, at: &Node, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        let difference = self.emit(at, None, Op::SubF, lhs, Some(rhs), gap)?;
        let zero = self.make(Constant::float(0.0), gap)?;
        let value = self.emit(at, None, Op::GtF, difference, Some(zero), gap)?;
        let less = self.emit(at, None, Op::LtF, difference, Some(zero), gap)?;
        let result = Opcode::of(Op::LtF).ok_or(gap)?.result_etype();
        let branch = self.branch_op(at, result, Taken::WhenFails, gap)?;
        let skip = self.jump(branch, Some(less.0));
        let minus_one = self.make(Constant::float(-1.0), gap)?;
        self.push(BodyStatement {
            a: Some(minus_one.0),
            b: Some(value.0),
            ..BodyStatement::bare(Op::StoreF)
        });
        self.land(skip);
        Ok((value.0, None))
    }

    /// FTE-19.7: `a ^ b` as `(a & ~b) | (b & ~a)` of the complement, `&` and `|` opcodes; for
    /// an `int`, the program's function `helper` when it defines one, whose call is not
    /// covered yet.
    fn xor(
        &mut self,
        at: &Node,
        (helper, [not, and, or]): (Option<&str>, [Op; 3]),
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        if helper.is_some_and(|helper| self.function.index.global_named(helper).is_some()) {
            return Err(gap.into());
        }
        let not_b = self.emit(at, None, not, rhs, None, gap)?;
        let left = self.emit(at, None, and, lhs, Some(not_b), gap)?;
        let not_a = self.emit(at, None, not, lhs, None, gap)?;
        let right = self.emit(at, None, and, rhs, Some(not_a), gap)?;
        self.emit(at, None, or, left, Some(right), gap)
    }

    /// FTEF-27.27: the helper the program defines for the conversion `op`, the first of its
    /// names it defines: `itof` of `OP_CONV_ITOF`, `ftoi` of `OP_CONV_FTOI`, and `utof`,
    /// `quake_utof`, `itof` or `quake_itof` of `OP_CONV_UF`.
    fn conversion_helper(&self, op: Op) -> Option<DefId> {
        let names: &[&str] = match op {
            Op::ConvItof => &["itof"],
            Op::ConvFtoi => &["ftoi"],
            Op::ConvUf => &["utof", "quake_utof", "itof", "quake_itof"],
            _ => return None,
        };
        let index = self.function.index;
        names.iter().find_map(|name| index.global_named(name))
    }

    /// FTE-19.11: a float shift `op` on a target with no integer shift: `floor(a * pow(2, b))`,
    /// or `/` for `>>`, with the program's `powf` or `pow` and `floor`; else `bitshift(a, b)`,
    /// or `bitshift(a, 0 - b)` for `>>`. With none of them it is refused, not covered.
    fn shift_by_helpers(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let index = self.function.index;
        let pow = index
            .global_named("powf")
            .or_else(|| index.global_named("pow"));
        if let (Some(pow), Some(floor)) = (pow, index.global_named("floor")) {
            let power = self.helper_call(at, pow, &[float_immediate(2.0), rhs.0]);
            let scale = if op == Op::LshiftF {
                Op::MulF
            } else {
                Op::DivF
            };
            let scaled = self.emit(at, None, scale, lhs, Some((power, None)), gap)?;
            return Ok((self.helper_call(at, floor, &[scaled.0]), None));
        }
        let bitshift = index.global_named("bitshift").ok_or(gap)?;
        if op == Op::LshiftF {
            return Ok((self.helper_call(at, bitshift, &[lhs.0, rhs.0]), None));
        }
        let zero = Constant::float(0.0);
        let negated = self.emit(
            at,
            None,
            Op::SubF,
            (float_immediate(0.0), Some(zero)),
            Some(rhs),
            gap,
        )?;
        Ok((self.helper_call(at, bitshift, &[lhs.0, negated.0]), None))
    }

    /// The basic type of the value `op` gives at `at`: its own where the target has it, else
    /// that of the opcode its emulation ends with (FTEF-27.2).
    fn result_etype(&self, at: &Node, op: Op) -> Option<Etype> {
        if !self.context_target(at).valid(op) {
            match emulation(op) {
                Emulation::ConvertRight(_, then)
                | Emulation::ConvertLeft(_, then)
                | Emulation::Instead(then)
                | Emulation::Swapped(then) => return self.result_etype(at, then),
                Emulation::Special => {
                    if let Some(shift) = integer_shift(op)
                        && self.context_target(at).valid(shift)
                    {
                        return self.result_etype(at, shift);
                    }
                }
                _ => {}
            }
        }
        Opcode::of(op).map(Opcode::result_etype)
    }

    /// FTEF-27.2: `op`, which the target at `at` lacks, as its emulation writes it.
    fn emulate(&mut self, at: &Node, op: Op, lhs: Val, rhs: Option<Val>, gap: Gap) -> Lowered<Val> {
        match emulation(op) {
            Emulation::ConvertRight(conv, then) => {
                let converted = self.emit(at, None, conv, rhs.ok_or(gap)?, None, gap)?;
                self.emit(at, None, then, lhs, Some(converted), gap)
            }
            Emulation::ConvertLeft(conv, then) => {
                let converted = self.emit(at, None, conv, lhs, None, gap)?;
                self.emit(at, None, then, converted, rhs, gap)
            }
            Emulation::Instead(other) if !LOGIC.contains(&op) => {
                self.emit(at, None, other, lhs, rhs, gap)
            }
            Emulation::Swapped(other) => {
                self.emit(at, None, other, rhs.ok_or(gap)?, Some(lhs), gap)
            }
            // FTE-19.8, FTEF-27.27: a call of the program's helper the check called, of a float
            // remainder; else `a - b * (a / b)`, the quotient floored (`d | d`) for a float.
            Emulation::Remainder(_, steps) => {
                let rhs = rhs.ok_or(gap)?;
                if let Some(helper) = at.typed.helper {
                    // FTEF-27.27: an int's remainder by a float, or a float's by an int, the
                    // int converted by `OP_CONV_FTOI` first, as FTEQCC writes it.
                    let (lhs, rhs) = match op {
                        Op::ModF => (lhs, rhs),
                        Op::ModIf => (self.emit(at, None, Op::ConvFtoi, lhs, None, gap)?, rhs),
                        Op::ModFi => (lhs, self.emit(at, None, Op::ConvFtoi, rhs, None, gap)?),
                        _ => return Err(gap.into()),
                    };
                    return Ok((self.helper_call(at, helper, &[lhs.0, rhs.0]), None));
                }
                let &[div, ref floor @ .., mul, sub] = steps else {
                    return Err(gap.into());
                };
                let mut quotient = self.emit(at, None, div, lhs, Some(rhs), gap)?;
                if let [floor] = floor {
                    quotient = self.emit(at, None, *floor, quotient, Some(quotient), gap)?;
                }
                let product = self.emit(at, None, mul, rhs, Some(quotient), gap)?;
                self.emit(at, None, sub, lhs, Some(product), gap)
            }
            // FTEF-27.9: `~a` as `-1 - a`, the -1 of its type made where it is.
            Emulation::Complement(sub) => {
                let minus_one = if sub == Op::SubV {
                    Constant::vector([-1.0; VECTOR_COMPONENTS])
                } else {
                    Constant::float(-1.0)
                };
                let minus_one = self.make(minus_one, gap)?;
                self.emit(at, None, sub, minus_one, Some(lhs), gap)
            }
            Emulation::Special => self.special(at, op, lhs, rhs, gap),
            // FTE-19.12: a vector operator as the float one of each word, into a vector taken
            // first; a call's value read so is freed not, and the next statement copies it.
            Emulation::ByWord(word_op) => self.by_word(word_op, (lhs, rhs.ok_or(gap)?), gap),
            Emulation::Expand(_) if op == Op::CrossV => self.cross((lhs, rhs.ok_or(gap)?), gap),
            Emulation::Expand(_) if op == Op::SpaceshipF => {
                self.spaceship(at, (lhs, rhs.ok_or(gap)?), gap)
            }
            // FTE-19.7: `a ^ b` as `(a & ~b) | (b & ~a)`; for an `int`, the program's function
            // when it defines one, whose call is not covered yet.
            Emulation::Xor {
                helper,
                not,
                and,
                or,
            } => self.xor(at, (helper, [not, and, or]), (lhs, rhs.ok_or(gap)?), gap),
            // FTEF-27.9: a pointer's comparison is the integer or entity one of the same
            // operands, whose value is its own temporary.
            Emulation::Replaced(other)
                if matches!(
                    op,
                    Op::EqP | Op::NeP | Op::GtP | Op::GeP | Op::LeP | Op::LtP
                ) =>
            {
                let rhs = rhs.ok_or(gap)?;
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(lhs.0),
                    b: Some(rhs.0),
                    c: Some(made),
                    ..BodyStatement::bare(other)
                });
                Ok((made, None))
            }
            // FTEF-27.9: a bit clear as `a - (a & b)`, where the target has no opcode of its own
            // that clears in place; DIFF-14.13: one that has clears `a` in place, the mask its
            // first operand, and its value is `a`.
            Emulation::Clear { and, sub, store } => {
                if let Some(store) = store.filter(|&store| self.context_target(at).valid(store)) {
                    let mask = rhs.ok_or(gap)?;
                    self.push(BodyStatement {
                        a: Some(mask.0),
                        b: Some(lhs.0),
                        c: Some(lhs.0),
                        ..BodyStatement::bare(store)
                    });
                    return Ok(lhs);
                }
                let masked = self.emit(at, None, and, lhs, rhs, gap)?;
                Ok((self.made(sub, lhs.0, masked.0), None))
            }
            // FTE-19.9: `v / f` as `v * (1 / f)`.
            Emulation::Reciprocal(div, then) => {
                let one = self.make(Constant::float(1.0), gap)?;
                let reciprocal = self.emit(at, None, div, one, rhs, gap)?;
                self.emit(at, None, then, lhs, Some(reciprocal), gap)
            }
            // FTE-19.8: a conversion is the call of the helper the program defines for it.
            Emulation::Conversion if let Some(helper) = self.conversion_helper(op) => {
                Ok((self.helper_call(at, helper, &[lhs.0]), None))
            }
            // FTEF-27.27: `OP_CONV_ITOF` as `a / 1i` and `OP_CONV_FTOI` as `a * 1i`, the
            // integer 1 made where it is; `OP_CONV_UF` as `OP_CONV_ITOF`.
            Emulation::Conversion => {
                let arith = match op {
                    Op::ConvItof => Op::DivF,
                    Op::ConvFtoi => Op::MulF,
                    Op::ConvUf => return self.emit(at, None, Op::ConvItof, lhs, None, gap),
                    _ => return Err(gap.into()),
                };
                let one = self.make(Constant::int(1), gap)?;
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(lhs.0),
                    b: Some(one.0),
                    c: Some(made),
                    ..BodyStatement::bare(arith)
                });
                Ok((made, None))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-23.5, FTEF-27.8: the value of `node`, read as `value`, as an operand of the basic type
    /// `to` of the opcode at `at`: by the conversion opcodes from its type, each emitted in turn; a
    /// signed and an unsigned integer of one width keep the word (FTEF-23.9), a number made a
    /// vector is scaled by `'1 1 1'` (FTEF-19.55), and a null of no conversion, a variant and a
    /// value made one are kept (FTEF-29.7). A constant whose conversion does not fold, and any
    /// other cast, are not covered yet.
    fn converted(
        &mut self,
        at: &Node,
        node: &Node,
        value: Name,
        to: Etype,
        gap: Gap,
    ) -> Lowered<Val> {
        let from = node.typed.etype.ok_or(gap)?;
        self.convert(at, (value, node.typed.constant), from, to, gap)
    }

    /// `value`, of basic type `from`, converted to `to` as [`Self::converted`] says.
    fn convert(&mut self, at: &Node, value: Val, from: Etype, to: Etype, gap: Gap) -> Lowered<Val> {
        if from == to {
            return Ok(value);
        }
        let opcodes = conversion_opcodes(from, to);
        if opcodes.is_empty() {
            // FTEF-19.55: a number made a vector is multiplied by `'1 1 1'`, a null too.
            let scale = match (from, to) {
                (Etype::Integer | Etype::Uint, Etype::Integer | Etype::Uint) => return Ok(value),
                // FTEF-19.31, FTEF-22.2: the casts "acceptable but probably an error", pointers,
                // strings, integers and functions among themselves, an integer to an entity and
                // back, and with `qccx` a float to an entity or a string and back, keep the word.
                (
                    Etype::Pointer | Etype::String | Etype::Integer | Etype::Uint | Etype::Function,
                    Etype::Pointer | Etype::String | Etype::Integer | Etype::Uint | Etype::Function,
                )
                | (Etype::Integer, Etype::Entity)
                | (Etype::Entity, Etype::Integer)
                | (Etype::Float, Etype::Entity | Etype::String)
                | (Etype::Entity | Etype::String, Etype::Float) => return Ok(value),
                (Etype::Float, Etype::Vector) => Op::MulFv,
                (Etype::Integer, Etype::Vector) => Op::MulIv,
                // FTEF-29.7: a null, or a variant or a value stored to one, is stored as it is.
                (Etype::Variant, _) | (_, Etype::Variant) => return Ok(value),
                _ if value.1.is_some_and(Constant::null) => return Ok(value),
                _ => return Err(gap.into()),
            };
            let ones = Constant::vector([1.0, 1.0, 1.0]);
            let ones = (Name::Immediate(ones.immediate().ok_or(gap)?), Some(ones));
            return self.emit(at, None, scale, value, Some(ones), gap);
        }
        let mut converted = value;
        for &conv in opcodes {
            converted = self.emit(at, None, conv, converted, None, gap)?;
        }
        if value.1.is_some() && converted.1.is_none() {
            return Err(gap.into());
        }
        Ok(converted)
    }

    /// FTEF-23.5: `(T)a`, the value by the conversion opcodes from its basic type to `T`'s,
    /// each emitted in turn, an entity's word made a float by `OP_CONV_ITOF` and a float's an
    /// entity by `OP_CONV_FTOI`; of types with none the value's words are `T`'s as they are.
    /// FTEF-23.8: a cast to a boolean is the comparison with zero the check recorded, its
    /// value converted to the boolean's parent type, the cast's. A cast of no basic type or of
    /// a list is not covered yet.
    fn cast(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Cast);
        let operand = self.only_child(node)?;
        let (Some(mut from), Some(to)) = (operand.typed.etype, node.typed.etype) else {
            return Err(gap.into());
        };
        let mut converted = (self.value(operand)?, operand.typed.constant);
        if node.typed.opcode.is_some() {
            (converted, from) = self.truth(node, converted, from, gap)?;
        }
        let opcodes: &[Op] = match (from, to) {
            (Etype::Entity, Etype::Float) => &[Op::ConvItof],
            (Etype::Float, Etype::Entity) => &[Op::ConvFtoi],
            _ => conversion_opcodes(from, to),
        };
        for &conv in opcodes {
            converted = self.emit(node, None, conv, converted, None, gap)?;
        }
        Ok(converted.0)
    }

    /// FTEF-23.8: `value`, of basic type `from`, compared with zero by the `!=` of its type
    /// (`QCC_PR_GenerateLogicalTruth`): the comparison's value and the basic type it is read as.
    fn truth(&mut self, at: &Node, value: Val, from: Etype, gap: Gap) -> Lowered<(Val, Etype)> {
        let flags = self.tree.context().flags_at(at.span.start);
        let (op, zero) = from.truth(flags).ok_or(gap)?;
        let zero = zero.ok_or(gap)?;
        let zero = (Name::Immediate(zero.immediate().ok_or(gap)?), Some(zero));
        let compared = self.emit(at, None, op, value, Some(zero), gap)?;
        // FTEF-27.12: on a target without `OP_NE_I` its `OP_NE_FNC`'s value is read as that
        // opcode's; any other test emulated is not covered yet.
        let read = match emulation(op) {
            _ if self.context_target(at).valid(op) => op,
            Emulation::Instead(other) if op == Op::NeI => other,
            _ => return Err(gap.into()),
        };
        Ok((compared, Opcode::of(read).ok_or(gap)?.read_etype()))
    }

    /// FTEF-23.8, FTEF-29.21: `value`, of basic type `from`, made a truth value of basic type
    /// `parent`: compared with zero and the comparison converted to `parent`, once by the
    /// assignment's cast and again by the store (`QCC_StoreSRefToRef`), as FTEQCC compares it.
    fn stored_truth(
        &mut self,
        at: &Node,
        value: Val,
        (from, parent): (Etype, Etype),
        gap: Gap,
    ) -> Lowered<Val> {
        let (compared, read) = self.truth(at, value, from, gap)?;
        let cast = self.convert(at, compared, read, parent, gap)?;
        let (compared, read) = self.truth(at, cast, parent, gap)?;
        self.convert(at, compared, read, parent, gap)
    }

    /// FTEF-21.6, FTE-19.7: `~a`, `OP_BITNOT_*` the check chose, emitted as any.
    fn bit_not(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::BitNot)));
        let operand = self.only_child(node)?;
        let op = node.typed.opcode.ok_or(gap)?;
        let value = (self.value(operand)?, operand.typed.constant);
        Ok(self
            .emit(node, node.typed.constant, op, value, None, gap)?
            .0)
    }

    /// FTE-19.11: the call of `helper`, the function the check called for an operator the
    /// target lacks, of `operands` read: on a target with `OP_CALL1H` the call's own operands,
    /// else each stored to its parameter slot, the first folded into the statement that made
    /// it; the value is the call's, in `RETURN`.
    fn helper_call(&mut self, node: &Node, helper: DefId, operands: &[Name]) -> Name {
        let registers = self.context_target(node).valid(Op::Call1h);
        for (slot, &operand) in (0_u8..).zip(operands) {
            let parameter = Name::Parameter(slot);
            if registers {
                // Read where it is.
            } else if let Some(made) = self.made_last(operand).filter(|_| slot == 0) {
                made.c = Some(parameter);
            } else {
                self.store(operand, parameter);
            }
        }
        if operands.contains(&Name::Return) {
            // A call's value the helper reads is not copied out before the call.
            self.live = None;
        }
        let named = |at: usize| operands.get(at).copied().filter(|_| registers);
        let (b, c) = (named(0), named(1));
        self.clobber();
        let op = match (operands.len() == 1, registers) {
            (true, false) => Op::Call1,
            (false, false) => Op::Call2,
            (true, true) => Op::Call1h,
            (false, true) => Op::Call2h,
        };
        self.push(BodyStatement {
            a: Some(Name::Def(helper, 0)),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        self.live = Some(1);
        Name::Return
    }

    /// FTEF-10.7: a read of the accessor member `node`, a call of its `get` function with the
    /// accessor and its index (FTEF-10.14); the value is the call's, in `RETURN`.
    fn accessor_get(&mut self, node: &Node, accessor: &Accessor) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Member);
        let getter = accessor.getter.ok_or(gap)?;
        let args = self.accessor_args(node, accessor, gap)?;
        self.accessor_call(node, getter, (&args, None), gap)?;
        Ok(Name::Return)
    }

    /// FTEF-10.7: `target = value` of the accessor member `target`, a call of its `set` function
    /// with the accessor, its index and the value made the type its `set` member stores; the
    /// value is the one stored.
    fn accessor_set(
        &mut self,
        (target, value): (&Node, &Node),
        accessor: &Accessor,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let setter = accessor.setter.ok_or(gap)?;
        let mut args = self.accessor_args(target, accessor, gap)?;
        let to = self.function.index.etype(&accessor.set_ty).ok_or(gap)?;
        let read = self.value(value)?;
        let stored = self.converted(target, value, read, to, gap)?.0;
        let mark = self.copies.len();
        args.push((stored, mark));
        let kept = args.len().checked_sub(1);
        self.accessor_call(target, setter, (&args, kept), gap)?;
        Ok(self.renamed(stored, mark))
    }

    /// The accessor and the index an accessor member's functions take first, each read with
    /// the copies made before it (`accessor_args`): the object of a member that takes an index
    /// is the member's own, and the index is made the indexer's type, an integer 0 when the
    /// member takes one and none is given.
    fn accessor_args(
        &mut self,
        node: &Node,
        accessor: &Accessor,
        gap: Gap,
    ) -> Lowered<Vec<(Name, usize)>> {
        let (object, index) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Index), [base, index]) => {
                let base = self.node(*base)?;
                let indexed = base.kind == Kind::Expr(Expr::Member)
                    && base
                        .typed
                        .accessor
                        .as_ref()
                        .is_some_and(|member| member.indexer.is_some());
                let object = if indexed {
                    self.only_child(base)?
                } else {
                    base
                };
                (object, Some(self.node(*index)?))
            }
            (Kind::Expr(Expr::Member), [object]) => (self.node(*object)?, None),
            _ => return Err(gap.into()),
        };
        let mut args = Vec::with_capacity(VECTOR_COMPONENTS);
        let read = self.value(object)?;
        args.push((read, self.copies.len()));
        if let Some(indexer) = &accessor.indexer {
            let to = self.function.index.etype(indexer).ok_or(gap)?;
            let index = match index {
                Some(index) => {
                    let read = self.value(index)?;
                    self.converted(node, index, read, to, gap)?.0
                }
                None => Name::Immediate(Constant::int(0).immediate().ok_or(gap)?),
            };
            args.push((index, self.copies.len()));
        }
        Ok(args)
    }

    /// FTEF-10.14: the call of an accessor member's function `function` with `args`, as a call
    /// the program writes is (FTE-18.12): on a target with `OP_CALL1H` the first two the call's
    /// own operands, the rest each stored to its slot by its size, the first folded into the
    /// statement that made it; a call's value still live is copied before the call, the one
    /// the argument `kept` reads too, which the store returns (`QCC_UnFreeTemp(source)`).
    fn accessor_call(
        &mut self,
        node: &Node,
        function: DefId,
        (args, kept): (&[(Name, usize)], Option<usize>),
        gap: Gap,
    ) -> Lowered<()> {
        let index = self.function.index;
        let Some(called) = index
            .def(function)
            .and_then(|def| index.function_type(&def.ty))
        else {
            return Err(gap.into());
        };
        let registers = self.context_target(node).valid(Op::Call1h);
        let calls = if registers {
            Op::CALLS_BY_OPERANDS.as_slice()
        } else {
            Op::CALLS.as_slice()
        };
        let op = *calls.get(args.len()).ok_or(gap)?;
        let operands = op.call().map_or(0, |(_, passing)| passing.operands());
        let mut operand = [None; 2];
        let mut first = true;
        for (slot, &(value, mark)) in args.iter().enumerate() {
            let value = self.renamed(value, mark);
            if let Some(operand) = operand.get_mut(slot).filter(|_| slot < operands) {
                *operand = Some(value);
                continue;
            }
            let param = called.params.get(slot).ok_or(gap)?;
            let store = slot_store(index.etype(param).ok_or(gap)?).ok_or(gap)?;
            let to = Some(Name::Parameter(
                u8::try_from(slot).map_err(|_| Internal::TooLarge)?,
            ));
            if first && let Some(made) = self.made_last_temporary(value) {
                made.c = to;
            } else {
                let live = self.live;
                self.push(BodyStatement {
                    a: Some(value),
                    b: to,
                    ..BodyStatement::bare(store)
                });
                if kept == Some(slot) {
                    self.live = live;
                }
            }
            first = false;
        }
        if operand.contains(&Some(Name::Return)) {
            self.live = None;
        }
        self.clobber();
        let [b, c] = operand;
        self.push(BodyStatement {
            a: Some(Name::Def(function, 0)),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        self.live = match index.etype(&called.ret).ok_or(gap)? {
            Etype::Void => None,
            etype => Some(etype.words()),
        };
        Ok(())
    }

    /// FTEF-30.7: `[x, y, z]`, `QCC_PR_GenerateVector`: each component read in order, a
    /// float 0 made for each left out; three constants a vector constant, made; two null
    /// components the third times its axis, `OP_MUL_VF`; else each component stored to its word
    /// of a vector temporary taken before the first store, which folds into the statement that
    /// made its value when that is the last one (FTE-18.12); FTEF-27.25: an integer component
    /// by `OP_STORE_IF`, which folds into nothing, and made a float before `OP_MUL_VF`. A
    /// component of another type, which is cast first, and an integer's store on a target that
    /// emulates `OP_STORE_IF`, are not covered yet.
    fn vector(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Vector);
        let float = Type::Simple(SimpleType::Float);
        let elements = node
            .children
            .iter()
            .map(|&id| self.node(id))
            .collect::<Result<Vec<_>, _>>()?;
        let integer = |element: &&Node| element.typed.etype == Some(Etype::Integer);
        if node.typed.constant.is_none()
            && elements
                .iter()
                .any(|element| element.typed.ty.as_ref() != Some(&float) && !integer(element))
        {
            return Err(gap.into());
        }
        // FTE-18.13: a call's value a component read is copied out of `RETURN` by a later call.
        let mut read = Vec::with_capacity(elements.len());
        for element in &elements {
            let name = self.value(element)?;
            read.push((name, self.copies.len()));
        }
        let mut names: Vec<Name> = read
            .into_iter()
            .map(|(name, mark)| self.renamed(name, mark))
            .collect();
        let zero = float_immediate(0.0);
        for _ in names.len()..VECTOR_COMPONENTS {
            let at = self.next();
            self.body.effects.push((at, Effect::Make(zero)));
            names.push(zero);
        }
        if let Some(constant) = node.typed.constant {
            let immediate = Name::Immediate(constant.immediate().ok_or(gap)?);
            let at = self.next();
            self.body.effects.push((at, Effect::Make(immediate)));
            return Ok(immediate);
        }
        let null = |at: usize| {
            elements
                .get(at)
                .is_none_or(|element| element.typed.constant.is_some_and(Constant::null))
        };
        for at in 0..VECTOR_COMPONENTS {
            let others = (0..VECTOR_COMPONENTS)
                .filter(|&other| other != at)
                .all(null);
            if let (Some(&value), true) = (names.get(at), others) {
                let value = match elements.get(at) {
                    Some(element) if integer(element) => {
                        let value = (value, element.typed.constant);
                        self.convert(node, value, Etype::Integer, Etype::Float, gap)?
                            .0
                    }
                    _ => value,
                };
                let mut axis = [0; VECTOR_COMPONENTS];
                if let Some(word) = axis.get_mut(at) {
                    *word = 1.0_f32.to_bits();
                }
                let axis = Name::Immediate(Immediate {
                    kind: ImmediateKind::Vector,
                    words: axis,
                });
                let made = self.next();
                self.body.effects.push((made, Effect::Make(axis)));
                return Ok(self.made(Op::MulVf, axis, value));
            }
        }
        // The vector's temporary is the statement that made its first component, when that is
        // the last one; else the next.
        let [first_name, rest @ ..] = names.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let folds = !elements.first().is_some_and(integer) && self.made_last(*first_name).is_some();
        let first = if folds {
            self.next().saturating_sub(1)
        } else {
            self.next()
        };
        let at = self.body.effects.partition_point(|&(at, _)| at <= first);
        self.body
            .effects
            .insert(at, (first, Effect::Block(VECTOR_WORDS)));
        if let Some(statement) = self.made_last(*first_name).filter(|_| folds) {
            statement.c = Some(Name::MadeWord(first, 0));
        }
        let stores = if folds { rest } else { names.as_slice() };
        let skipped = names.len().saturating_sub(stores.len());
        for (at, &value) in names.iter().enumerate().skip(skipped) {
            let word = u32::try_from(at).map_err(|_| gap)?;
            let store = match elements.get(at) {
                Some(element) if integer(element) => {
                    if !self.context_target(node).valid(Op::StoreIf) {
                        return Err(gap.into());
                    }
                    Op::StoreIf
                }
                _ => Op::StoreF,
            };
            self.push(BodyStatement {
                a: Some(value),
                b: Some(Name::MadeWord(first, word)),
                ..BodyStatement::bare(store)
            });
        }
        Ok(Name::Made(first))
    }

    /// FTEF-17.22: an intrinsic's global, a function the compiler defined for a name the program
    /// did not, is made where the call's `callee` names it, before its arguments.
    fn intrinsic(&mut self, callee: &Node) {
        let defined = callee.typed.def.filter(|&def| {
            self.function.index.def(def).is_some_and(|def| {
                def.generated && def.kind == DefKind::Global && matches!(def.ty, Type::Function(_))
            })
        });
        if let Some(def) = defined {
            let at = self.next();
            self.body
                .effects
                .push((at, Effect::Make(Name::Def(def, 0))));
        }
    }

    /// FTEF-32.36: `va_arg(i, T)` or `...(i, T)`: `QCC_LoadFromArray` of the function's
    /// `__va_list` at the word index `i * 3`, `OP_MUL_F` of a float index and `OP_MUL_I` of an
    /// integer one, read as `T`. `OP_LOADA_*` where the index is an integer or `T` no vector,
    /// else `OP_FETCH_GBL_*`; `OP_GLOAD_*` where the target has no `OP_LOADA_*`, else
    /// `OP_FETCH_GBL_*`; with neither, `OP_LOADA_*` where the target has it, else the call of
    /// `ArrayGet*__va_list` at the index divided by 3. Statements of a constant index fold.
    fn va_arg(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::VaArg);
        let [callee, index] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (callee, index) = (self.node(*callee)?, self.node(*index)?);
        self.intrinsic(callee);
        let etype = node.typed.etype.ok_or(gap)?;
        let word = IndexWord::of(index.typed.etype).ok_or(gap)?;
        let value = self.value(index)?;
        let at = match index.typed.constant {
            Some(constant) => WordIndex::Constant(constant),
            None => WordIndex::Value(value),
        };
        let at = match word {
            IndexWord::Float => {
                self.index_op(Op::MulF, at, Some(Constant::float(VECTOR_WORDS_FLOAT)), gap)?
            }
            IndexWord::Integer => {
                self.index_op(Op::MulI, at, Some(Constant::int(VECTOR_WORDS_INT)), gap)?
            }
        };
        let target = self.context_target(node);
        let mut read = if word == IndexWord::Integer || etype != Etype::Vector {
            ArrayRead::Loada
        } else {
            ArrayRead::Fetch
        };
        if read == ArrayRead::Loada && !target.valid(Op::LoadaF) {
            read = if target.valid(Op::GloadF) {
                ArrayRead::Gload
            } else {
                ArrayRead::Fetch
            };
        }
        if read == ArrayRead::Fetch && !target.valid(Op::FetchGblF) {
            read = if target.valid(Op::LoadaF) {
                ArrayRead::Loada
            } else {
                ArrayRead::Getter
            };
        }
        // The index made the integer or the float the read takes.
        let conversion = match (read, word) {
            (ArrayRead::Loada | ArrayRead::Gload, IndexWord::Float) => Some(Op::ConvFtoi),
            (ArrayRead::Fetch | ArrayRead::Getter, IndexWord::Integer) => Some(Op::ConvItof),
            _ => None,
        };
        let at = match conversion {
            Some(op) => self.index_op(op, at, None, gap)?,
            None => at,
        };
        match read {
            ArrayRead::Loada => {
                let load = array_load_op(etype).ok_or(gap)?;
                let at = self.index_name(at, gap)?;
                Ok(self.made(load, Name::VaList(0), at))
            }
            ArrayRead::Gload => {
                let load = global_load_op(etype).ok_or(gap)?;
                let at = self.index_name(at, gap)?;
                let number = self.made(Op::AddI, Name::VaListNumber, at);
                Ok(self.made_from(load, number))
            }
            ArrayRead::Fetch => {
                let fetch = match etype {
                    Etype::Float | Etype::Integer | Etype::Pointer | Etype::Field => Op::FetchGblF,
                    Etype::Vector => Op::FetchGblV,
                    Etype::String => Op::FetchGblS,
                    Etype::Entity => Op::FetchGblE,
                    Etype::Function => Op::FetchGblFnc,
                    _ => return Err(gap.into()),
                };
                let at = if fetch == Op::FetchGblV {
                    let three = Some(Constant::float(VECTOR_WORDS_FLOAT));
                    self.index_op(Op::DivF, at, three, gap)?
                } else {
                    at
                };
                let at = self.index_name(at, gap)?;
                Ok(self.made(fetch, Name::VaList(0), at))
            }
            ArrayRead::Getter => {
                // The getter returns a vector, whose words hold a value of up to three.
                if etype.words() > VECTOR_WORDS {
                    return Err(gap.into());
                }
                let three = Some(Constant::float(VECTOR_WORDS_FLOAT));
                let at = self.index_op(Op::DivF, at, three, gap)?;
                let at = self.index_name(at, gap)?;
                let value =
                    self.getter_call(node, Name::VaListGet, (at, ArrayOf::Words), IndexRead::Once);
                // `RETURN` holds the words of the type read.
                self.live = Some(etype.words());
                Ok(value)
            }
        }
    }

    /// FTEF-32.36: `op` of the word index `at` and `b`, folded where `at` is a constant, as
    /// `QCC_PR_Statement` folds one, else into a temporary.
    fn index_op(
        &mut self,
        op: Op,
        at: WordIndex,
        b: Option<Constant>,
        gap: Gap,
    ) -> Lowered<WordIndex> {
        match at {
            WordIndex::Constant(constant) => match fold(op, Some(constant), b, &mut Vec::new()) {
                Some(Folded::Constant(folded)) => Ok(WordIndex::Constant(folded)),
                _ => Err(gap.into()),
            },
            WordIndex::Value(value) => Ok(WordIndex::Value(match b {
                Some(b) => {
                    let b = Name::Immediate(b.immediate().ok_or(gap)?);
                    self.made(op, value, b)
                }
                None => self.made_from(op, value),
            })),
        }
    }

    /// The name of the word index `at`: a constant's immediate, made where it is first named.
    fn index_name(&mut self, at: WordIndex, gap: Gap) -> Lowered<Name> {
        match at {
            WordIndex::Value(value) => Ok(value),
            WordIndex::Constant(constant) => {
                let made = Name::Immediate(constant.immediate().ok_or(gap)?);
                let at = self.next();
                self.body.effects.push((at, Effect::Make(made)));
                Ok(made)
            }
        }
    }

    /// FTEF-32.12: `autocvar(NAME, default)`: the function named, then its default read; the
    /// value is the `autocvar_NAME` global, given the default when nothing initialised it.
    fn autocvar(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Autocvar);
        let [callee, default] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (callee, default) = (self.node(*callee)?, self.node(*default)?);
        let Some(global) = node.typed.def else {
            return Err(gap.into());
        };
        self.intrinsic(callee);
        self.value(default)?;
        let global = Name::Def(global, 0);
        let at = self.next();
        self.body.effects.push((at, Effect::Autocvar(global)));
        Ok(global)
    }

    /// FTEF-32.26: the words of each parameter in a slot past the engine's eight copied from
    /// the slot's `$parmN` global, which the engine fills only for the first eight
    /// (`//extra parms need to be explicitly copied.`), a piece for each slot by its size; a
    /// parameter takes a slot for each three of its words, and at least one.
    fn extra_parameters(&mut self) -> Lowered<()> {
        let function = self.function;
        let target = self.tree.context().target_at(function.start);
        let mut slot: u32 = 0;
        for (at, param) in function.ty.params.iter().enumerate() {
            let first = slot;
            // A type of no known size is a word, as any but a vector or a struct is.
            let words = self.element_words(Some(param)).or_else(|| {
                let shape = function.index.struct_shape(param)?;
                Some(shape.words)
            });
            let in_slots = words.unwrap_or(1).div_ceil(VECTOR_WORDS).max(1);
            slot = slot.saturating_add(in_slots);
            if slot <= ENGINE_SLOTS {
                continue;
            }
            let words = words.ok_or(Gap::Frame)?;
            let local = *function.own_parameters().get(at).ok_or(Gap::Frame)?;
            for (op, word) in target.store_pieces(words) {
                let from = first.saturating_add(word.checked_div(VECTOR_WORDS).unwrap_or(0));
                if from < ENGINE_SLOTS {
                    continue;
                }
                let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
                let from = u8::try_from(from).map_err(|_| Gap::Frame)?;
                self.push(BodyStatement {
                    a: Name::Parameter(from).word(within),
                    b: Some(Name::Def(local, word)),
                    ..BodyStatement::bare(op)
                });
            }
        }
        Ok(())
    }

    /// FTEF-32.35: in a function with `...NAME`, `SUB_F` of the named parameters' number from
    /// `__va_count` into the local NAME, after the parameters are read.
    fn arg_count(&mut self) -> Lowered<()> {
        let Some(count) = self.function.index.arg_count(self.function.def) else {
            return Ok(());
        };
        let named = u16::try_from(self.function.ty.params.len()).map_err(|_| Internal::TooLarge)?;
        self.push(BodyStatement {
            a: Some(Name::VaCount),
            b: Some(float_immediate(f32::from(named))),
            c: Some(Name::Def(count, 0)),
            ..BodyStatement::bare(Op::SubF)
        });
        Ok(())
    }

    /// FTE-18.6: `STORE_V` of each of the parameter slots after the named ones to its element
    /// of the function's `__va_list`.
    fn variadic_prologue(&mut self) {
        let named = u8::try_from(self.function.ty.params.len()).unwrap_or(u8::MAX);
        for i in 0..VA_SLOTS {
            self.push(BodyStatement {
                a: named.checked_add(i).map(Name::Parameter),
                b: Some(Name::VaList(u32::from(i).saturating_mul(VECTOR_WORDS))),
                ..BodyStatement::bare(Op::StoreV)
            });
        }
    }

    /// FTEF-9.23: `spawn(Class)`, `spawn` called, then `spawnfunc_Class` with the new entity as
    /// `self`, which is kept in a temporary and restored after; the value is the new entity,
    /// copied out of `RETURN` before the second call.
    fn spawn(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Spawn);
        let callee = self.node(*node.children.first().ok_or(gap)?)?;
        let (Some(spawn), Some(this), Some(spawnfunc)) =
            (callee.typed.def, node.typed.helper, node.typed.def)
        else {
            return Err(gap.into());
        };
        let def = |def| Some(Name::Def(def, 0));
        self.clobber();
        self.push(BodyStatement {
            a: def(spawn),
            ..BodyStatement::bare(Op::Call0)
        });
        let kept = Name::Made(self.next());
        self.push(BodyStatement {
            a: def(this),
            b: Some(kept),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        self.push(BodyStatement {
            a: Some(Name::Return),
            b: def(this),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        // The new entity is still to be read: the next call copies it out of `RETURN`.
        self.live = Some(1);
        let mark = self.copies.len();
        self.clobber();
        self.push(BodyStatement {
            a: def(spawnfunc),
            ..BodyStatement::bare(Op::Call0)
        });
        self.push(BodyStatement {
            a: Some(kept),
            b: def(this),
            ..BodyStatement::bare(Op::StoreEnt)
        });
        Ok(self.renamed(Name::Return, mark))
    }

    /// FTEF-30.21: `!a`, the `NOT` of the operand's type into a temporary, an integer's,
    /// unsigned integer's or pointer's `OP_NOT_I`. One the check folded is its constant, once
    /// the operand's statements are emitted (FTEF-26.3); one the target has not is emulated
    /// (FTEF-27.17).
    fn not(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Not);
        let operand = self.only_child(node)?;
        let float = Type::Simple(SimpleType::Float);
        let flags = self.tree.context().flags_at(node.span.start);
        let op = match (&operand.typed.ty, operand.typed.etype) {
            (Some(ty), _) if as_stored(ty, &float) => Op::NotF,
            (_, Some(etype)) if etype != Etype::Float => etype.logical_not(flags).ok_or(gap)?,
            _ => return Err(gap.into()),
        };
        let read = (self.value(operand)?, operand.typed.constant);
        // FTEF-26.3: `!` of a constant the check folded is the constant it folded to, once the
        // operand's statements are emitted: `!(0 & f())` still calls `f`.
        if let Some(folded) = node.typed.constant {
            return Ok(self.make(folded, gap)?.0);
        }
        // FTEF-27.17: one the target has not is emulated.
        if !self.context_target(node).valid(op) {
            return Ok(self.emit(node, None, op, read, None, gap)?.0);
        }
        Ok(self.not_of(op, read.0))
    }

    /// The `NOT` `op` of `operand`, made. A call's value, or a word of it, the `NOT` reads is
    /// freed, and live again if a jump drops the `NOT` (FTEF-34.16).
    fn not_of(&mut self, op: Op, operand: Name) -> Name {
        let live = self.live;
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(operand),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        self.not_of_return = None;
        if matches!(operand, Name::Return | Name::ReturnWord(_)) {
            self.live = None;
            self.not_of_return = live;
        }
        made
    }

    /// Whether `sizeof` `node` takes a type, not an expression.
    fn of_type(&self, node: &Node) -> Lowered<bool> {
        for &child in &node.children {
            if matches!(self.node(child)?.kind, Kind::Expr(_)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// FTEF-30.11: `sizeof e`, an unsigned constant, its immediate: the operand is read and its
    /// statements dropped (`numstatements = oldstcount;`), what each made still made at the
    /// statement that follows, and a call's value it read or copied as it was before. An
    /// operand that branches is not covered.
    fn sizeof_value(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Sizeof);
        let before = self.body.statements.len();
        let (live, unfreed, copies) = (self.live, self.unfreed, self.copies.len());
        for &child in &node.children {
            let child = self.node(child)?;
            if matches!(child.kind, Kind::Expr(_)) {
                self.value(child)?;
            }
        }
        if self.body.statements.len() > before {
            let statements = self.body.statements.split_off(before);
            let jumps = |name: Option<Name>| matches!(name, Some(Name::Jump(_)));
            if statements
                .iter()
                .any(|statement| jumps(statement.a) || jumps(statement.b) || jumps(statement.c))
            {
                return Err(gap.into());
            }
            let first = u32::try_from(before).map_err(|_| Internal::TooLarge)?;
            let at = self.next();
            let made = (first..)
                .zip(&statements)
                .flat_map(|(index, statement)| statement.effects(StatementIndex::new(index)))
                .map(|effect| (at, effect));
            self.body.effects.extend(made);
            (self.live, self.unfreed) = (live, unfreed);
            self.copies.truncate(copies);
        }
        self.literal(node)
    }

    /// FTEF-31.48: `&a`, by `OP_GLOBALADDRESS` into a temporary: of a definition named whole,
    /// or of an element of an array as [`Self::element`] reads it, the words to it an integer;
    /// FTEF-31.4: `&e.f`, `OP_ADDRESS` of the entity's field. A member of a struct and an
    /// address under `qccx` are not covered yet; on a target without `OP_GLOBALADDRESS` the
    /// checker refuses `&a`, so no written body has one.
    fn address_of(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::AddressOf)));
        let operand = self.only_child(node)?;
        let flags = self.tree.context().flags_at(node.span.start);
        if flags.has(FteFlag::Qccx) {
            return Err(gap.into());
        }
        if self.through_pointer(operand)? {
            return self.pointer_address(operand, gap);
        }
        if flags.has(FteFlag::Pointerrelocs)
            && let Some(address) = self.relocated(operand, gap)?
        {
            return Ok(address);
        }
        if let Some(address) = self.narrow_address(operand, gap)? {
            return Ok(address);
        }
        if operand.typed.bitfield.is_some() && operand.kind == Kind::Expr(Expr::Member) {
            return self.bitfield_address(operand, gap);
        }
        // FTEF-31.48: of an element at an index that is no constant, or a member of one, the
        // array's address at the index.
        let chained = operand.kind == Kind::Expr(Expr::Index)
            || (operand.kind == Kind::Expr(Expr::Member) && self.of_struct(operand)?);
        if chained
            && self.indexed_by_value(operand)?
            && !self.through_pointer(operand)?
            && self.character(operand)?.is_none()
        {
            let (def, at, mut word) = self.indexed(operand, gap)?;
            let at = self.integer(at, &mut word);
            return Ok(self.made(Op::Globaladdress, Name::Def(def, 0), at));
        }
        // FTEF-31.48: of a constant vector's component, by name or at a constant index, the
        // vector's own word, the vector made where it is read (FTEF-26.13).
        if let Some((def, vector, at)) = self.constant_component(operand)? {
            let made = self.next();
            let vector = Name::Immediate(vector.immediate().ok_or(gap)?);
            self.body.effects.push((made, Effect::Make(vector)));
            return self.global_address(def, at, gap);
        }
        // FTEF-31.32: of a struct's member, or an element of a member array, the definition's
        // address at its words.
        if operand.kind == Kind::Expr(Expr::Member) && self.of_struct(operand)? {
            let (def, None, words) = self.path(operand, gap)? else {
                return Err(gap.into());
            };
            return self.global_address(def, words, gap);
        }
        // FTEF-17.14: a class's member named bare is `this`'s field.
        if operand.kind == Kind::Expr(Expr::Member) || self.member_field(operand).is_some() {
            let (entity, field) = self.field_place(operand, gap)?;
            return Ok(self.made(Op::Address, entity, field));
        }
        let (base, index) = match operand.kind {
            Kind::Expr(Expr::Name) if let Some(def) = self.array_head(operand) => {
                (Name::Def(def, 0), None)
            }
            // An 8- or 16-bit definition is addressed, not read.
            Kind::Expr(Expr::Name) if self.narrow(operand).is_some() => {
                (self.place(operand)?, None)
            }
            Kind::Expr(Expr::Name) => match self.value(operand)? {
                name @ Name::Def(..) => (name, None),
                _ => return Err(gap.into()),
            },
            Kind::Expr(Expr::Index) => {
                // The element as it is read, its index scaled to words where it folds.
                let Name::Def(def, words) = self.element(operand)? else {
                    return Err(gap.into());
                };
                return self.global_address(def, words, gap);
            }
            _ => return Err(gap.into()),
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(base),
            b: index,
            c: Some(made),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        Ok(made)
    }

    /// A component of a constant vector named by its definition, `cv.y` or `cv[1]`: the
    /// definition, the vector and the component's word; `None` for any other node.
    fn constant_component(&self, node: &Node) -> Lowered<Option<(DefId, Constant, u32)>> {
        let (base, word) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Member), &[base]) => (
                base,
                node.typed.member.as_deref().and_then(vector_component),
            ),
            (Kind::Expr(Expr::Index), &[base, index]) => (
                base,
                self.node(index)?
                    .typed
                    .constant
                    .and_then(|at| element_index(at, VECTOR_WORDS)),
            ),
            _ => return Ok(None),
        };
        let base = self.unparenthesised(self.node(base)?)?;
        let vector = base
            .typed
            .constant
            .filter(|c| c.const_type() == ConstType::Vector);
        Ok(match (base.kind, base.typed.def, vector, word) {
            (Kind::Expr(Expr::Name), Some(def), Some(vector), Some(word)) => {
                Some((def, vector, word))
            }
            _ => None,
        })
    }

    /// FTEF-31.4, FTEF-31.12: `&p[i]`, `&*p` or the address of a member through a pointer:
    /// `p + i` by `OP_ADD_PIW` of the pointer and [`Self::pointer_index`] made an integer, or
    /// of an 8- or 16-bit integer `OP_ADD_I` of the pointer and the index times its bytes;
    /// the pointer itself at no index or a constant 0 (FTEF-6.49).
    fn pointer_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Name> {
        if let (Kind::Expr(Expr::Index), Some(narrow)) = (operand.kind, self.narrow(operand)) {
            let [base, at] = operand.children.as_slice() else {
                return Err(gap.into());
            };
            let (base, at) = (self.index_base(*base)?, self.node(*at)?);
            let pointer = self.value(base)?;
            let read = (self.value(at)?, at.typed.constant);
            let from = at.typed.etype.ok_or(gap)?;
            let index = self.convert(operand, read, from, Etype::Integer, gap)?;
            if index.1.is_some_and(|c| c.eval_int() == Some(0)) {
                return Ok(pointer);
            }
            let bytes = element_bytes(narrow.bits, gap)?;
            let offset = self.emit(operand, None, Op::MulI, bytes, Some(index), gap)?;
            return Ok(self
                .emit(operand, None, Op::AddI, (pointer, None), Some(offset), gap)?
                .0);
        }
        let (pointer, index) = self.pointer_index(operand, gap)?;
        let Some((at, word)) = index else {
            return Ok(pointer);
        };
        if at.1.is_some_and(|c| c.eval_int() == Some(0)) {
            return Ok(pointer);
        }
        let at = match word {
            IndexWord::Float => self.emit(operand, None, Op::ConvFtoi, at, None, gap)?,
            IndexWord::Integer => at,
        };
        // FTEF-6.53: a struct of 8- and 16-bit members is counted in bytes, its index times
        // its alignment's, `OP_ADD_I`.
        let narrow = self
            .narrow_shape(operand.typed.ty.as_ref())
            .map(|shape| shape.align)
            .filter(|&align| align != WORD_BITS);
        let (add, at) = match narrow {
            Some(align) => {
                let bytes = element_bytes(align, gap)?;
                (
                    Op::AddI,
                    self.emit(operand, None, Op::MulI, bytes, Some(at), gap)?,
                )
            }
            None => (Op::AddPiw, at),
        };
        Ok(self
            .emit(operand, None, add, (pointer, None), Some(at), gap)?
            .0)
    }

    /// FTEF-21.36: under `pointerrelocs` the address of an array's element at a constant index,
    /// the immediate `QCC_MakeGAddress` makes of the array and the element's bytes, relocated
    /// as the definition is laid out; an 8- or 16-bit element's bytes are its own. `None` for
    /// any other operand.
    fn relocated(&mut self, operand: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let (Kind::Expr(Expr::Index), [base, index]) = (operand.kind, operand.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(def), Some(constant)) = (base.typed.def, index.typed.constant) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) || self.function.index.array_len(def).is_none() {
            return Ok(None);
        }
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let bytes = match self.narrow(operand) {
            Some(narrow) => at.wrapping_mul(narrow.bits.checked_div(BYTE_BITS).ok_or(gap)?),
            None => {
                let words = self.element_words(self.element_type(operand)).ok_or(gap)?;
                at.wrapping_mul(words).wrapping_mul(WORD_BYTES)
            }
        };
        Ok(Some(Name::Address(def, bytes)))
    }

    /// FTEF-31.40: `&a[i]` of an array of 8- or 16-bit integers, which `OP_GLOBALADDRESS`'s
    /// index of words does not count: the index, checked against the array's length and made an
    /// integer, then the array's address, then `OP_ADD_I` of it and the index times the
    /// element's bytes, each folded. `None` for any other operand.
    fn narrow_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let (Kind::Expr(Expr::Index), [base, index]) = (operand.kind, operand.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(narrow), Some(def)) = (self.narrow(operand), base.typed.def) else {
            return Ok(None);
        };
        let Some(length) = self.function.index.array_len(def) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) {
            return Ok(None);
        }
        let at = if let Some(constant) = index.typed.constant {
            let at = Constant::int(constant.eval_int().ok_or(gap)?);
            (Name::Immediate(at.immediate().ok_or(gap)?), Some(at))
        } else {
            let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
            let mut at = self.value(index)?;
            if self.checks_bounds(operand) {
                at = self.integer(at, &mut word);
                self.push(BodyStatement {
                    a: Some(at),
                    b: Some(Name::Count(length)),
                    ..BodyStatement::bare(Op::Boundcheck)
                });
            }
            (self.integer(at, &mut word), None)
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(Name::Def(def, 0)),
            c: Some(made),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        let bytes = element_bytes(narrow.bits, gap)?;
        let offset = self.emit(operand, None, Op::MulI, at, Some(bytes), gap)?;
        let address = self.emit(operand, None, Op::AddI, (made, None), Some(offset), gap)?;
        Ok(Some(address.0))
    }

    /// FTEF-31.48: `&s.m` of a bitfield or an 8- or 16-bit member (`QCC_PR_GenerateAddressOf`):
    /// of an 8- or 16-bit one, which `OP_GLOBALADDRESS`'s words do not count, the definition's
    /// address and `OP_ADD_I` of its bytes to the member's; of a wider one, the address at the
    /// member's word; then `OP_ADD_I` of the bytes into the word the member starts at, where
    /// there are any.
    fn bitfield_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Name> {
        let Some((Name::Def(def, word), bitfield)) = self.packed(operand, gap)? else {
            return Err(gap.into());
        };
        let bytes = bitfield.offset.checked_div(BYTE_BITS).unwrap_or(0);
        let (index, bytes) = match self.narrow(operand) {
            Some(_) => (0, word.saturating_mul(WORD_BYTES).saturating_add(bytes)),
            None => (word, bytes),
        };
        let index = match index {
            0 => None,
            index => Some(int_immediate(index).ok_or(gap)?),
        };
        let address = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(Name::Def(def, 0)),
            b: index,
            c: Some(address),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        if bytes == 0 {
            return Ok(address);
        }
        Ok(self.made(Op::AddI, address, int_immediate(bytes).ok_or(gap)?))
    }

    /// FTEF-31.48: `OP_GLOBALADDRESS` of `def` at `words`, an integer immediate, into a
    /// temporary.
    fn global_address(&mut self, def: DefId, words: u32, gap: Gap) -> Lowered<Name> {
        // FTEF-31.48: an index before the array's start is the statement's as it is written.
        let words = i32::from_le_bytes(words.to_le_bytes());
        let index = Constant::int(words).immediate().ok_or(gap)?;
        Ok(self.made(Op::Globaladdress, Name::Def(def, 0), Name::Immediate(index)))
    }

    /// Whether `node`, `*p`, `p[i]`, `p.m` or `p[i].m`, is reached through a pointer.
    fn through_pointer(&self, node: &Node) -> Lowered<bool> {
        let base = match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => return Ok(true),
            // An array of pointers is indexed as an array; FTEF-6.49: a member array of a struct
            // reached through a pointer is indexed through it.
            Kind::Expr(Expr::Index) => match node.children.first() {
                Some(&base) => match self.unparenthesised(self.node(base)?)? {
                    base if self.whole_member_array(base)? => return self.through_pointer(base),
                    // FTEF-31.25: a component of a vector member read through one.
                    base if base.typed.etype == Some(Etype::Vector)
                        && base.kind == Kind::Expr(Expr::Member) =>
                    {
                        return self.through_pointer(base);
                    }
                    base if base
                        .typed
                        .def
                        .and_then(|def| self.function.index.array_len(def))
                        .is_some() =>
                    {
                        return Ok(false);
                    }
                    base => base,
                },
                None => return Ok(false),
            },
            // FTEF-24.1: a field an expression selects is an entity's.
            Kind::Expr(Expr::Member) if Self::selected(node) => return Ok(false),
            // FTEF-24.1: a member of an entity is its field, the entity read through a pointer
            // or not.
            Kind::Expr(Expr::Member) if node.typed.member.is_some() && !self.of_struct(node)? => {
                return Ok(false);
            }
            // A member of a pointer, or of an element read through one; FTEF-31.34: a component
            // of a vector member read through one.
            Kind::Expr(Expr::Member) => match self.unparenthesised(self.only_child(node)?)? {
                of if of.typed.etype == Some(Etype::Vector)
                    && of.kind == Kind::Expr(Expr::Member) =>
                {
                    return self.through_pointer(of);
                }
                of if of.typed.etype != Some(Etype::Pointer)
                    && matches!(
                        of.kind,
                        Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                    ) =>
                {
                    return self.through_pointer(of);
                }
                of => of,
            },
            _ => return Ok(false),
        };
        Ok(base.typed.etype == Some(Etype::Pointer))
    }

    /// FTEF-31.2: the string and the index of `node` when it is `s[i]`, a string's character,
    /// outside `qccx`, which offsets the string instead.
    fn character(&self, node: &Node) -> Lowered<Option<(&'t Node, &'t Node)>> {
        let [base, index] = node.children.as_slice() else {
            return Ok(None);
        };
        let base = self.index_base(*base)?;
        let qccx = self
            .tree
            .context()
            .flags_at(node.span.start)
            .has(FteFlag::Qccx);
        // An array of strings, or a row of one, is indexed as an array.
        let array = base.kind == Kind::Expr(Expr::Index)
            || base
                .typed
                .def
                .is_some_and(|def| self.function.index.array_len(def).is_some());
        if base.typed.etype != Some(Etype::String) || qccx || array {
            return Ok(None);
        }
        Ok(Some((base, self.node(*index)?)))
    }

    /// FTEF-31.18: `s[i]`, the string, then the index, then `OP_LOADP_C` of them at a float
    /// index, else `OP_LOADP_U8` of the index made an integer, into a temporary.
    fn character_load(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let (string, index) = self.character(node)?.ok_or(gap)?;
        let string = self.value(string)?;
        let at = (self.value(index)?, index.typed.constant);
        let from = index.typed.etype.ok_or(gap)?;
        let (load, at) = if from == Etype::Float {
            (Op::LoadpC, at.0)
        } else {
            (
                Op::LoadpU8,
                self.convert(index, at, from, Etype::Integer, gap)?.0,
            )
        };
        Ok(self.made(load, string, at))
    }

    /// FTEF-31.5: `s[i] = v`, a string's character stored (`QCC_StoreSRefToRef`, `case
    /// REF_STRING:`): the string and the index, then the value; `OP_STOREP_C` of a float where
    /// the target has it, or where it has no `OP_STOREP_I8`, else `OP_STOREP_I8`; the value
    /// made a float or an integer for it, then the index an integer. A target whose stores take
    /// no offset, or without the store, which is emulated, is not covered yet.
    fn character_store(&mut self, target: &Node, value: &Node) -> Lowered<Name> {
        let gap = Gap::Store;
        let (string, index) = self.character(target)?.ok_or(gap)?;
        let opcodes = self.context_target(target);
        let from = value.typed.etype.ok_or(gap)?;
        let float = from == Etype::Float;
        let (op, to) = if (float && opcodes.valid(Op::StorepC))
            || (!opcodes.valid(Op::StorepI8) && opcodes.valid(Op::StorepC))
        {
            (Op::StorepC, Etype::Float)
        } else {
            (Op::StorepI8, Etype::Integer)
        };
        if !opcodes.valid(op) || !opcodes.stores_at_offset() {
            return Err(gap.into());
        }
        let string = self.value(string)?;
        let at = (self.value(index)?, index.typed.constant);
        let read = (self.value(value)?, value.typed.constant);
        let stored = self.convert(target, read, from, to, gap)?.0;
        let at_from = index.typed.etype.ok_or(gap)?;
        let at = self.convert(target, at, at_from, Etype::Integer, gap)?.0;
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(string),
            c: Some(at),
            ..BodyStatement::bare(op)
        });
        Ok(stored)
    }

    /// FTEF-31.21, FTEF-4.6: `*p`, `p[i]`, `p.m` or `p[i].m`, read by `OP_LOADP_*` of the
    /// value's type, of the pointer and [`Self::pointer_index`] made an integer
    /// (`QCC_SupplyConversion(ref->index, ev_integer, true)`), none for `*p`, into a temporary.
    /// A struct or a union read whole and an 8- or 16-bit integer or a bitfield are not covered
    /// yet.
    fn pointer_load(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        let gap = Gap::Expr(expr);
        // FTEF-31.32, FTEF-6.49: a member array through a pointer read whole is its address,
        // `OP_ADD_PIW` of the pointer and the member's index; at no words the pointer itself.
        if self.whole_member_array(node)? {
            let (pointer, index) = self.pointer_index(node, gap)?;
            let (at, word) = index.ok_or(gap)?;
            if at.1.and_then(Constant::eval_int) == Some(0) {
                return Ok(pointer);
            }
            let at = self.index_integer(node, (at, word), gap)?;
            return Ok(self
                .emit(node, None, Op::AddPiw, (pointer, None), Some(at), gap)?
                .0);
        }
        let etype = node.typed.etype.ok_or(gap)?;
        if matches!(etype, Etype::Struct | Etype::Union) {
            return self.pointer_block(node, gap);
        }
        let load = self.pointer_load_op(node, etype).ok_or(gap)?;
        if let Some(narrow) = self.narrow(node) {
            let (pointer, index) = self.narrow_place(node, narrow, gap)?;
            let index = self.integer_index(node, index, gap)?;
            return self.narrow_load(node, narrow, (pointer, index), gap);
        }
        let (pointer, index) = self.pointer_index(node, gap)?;
        let index = self.integer_index(node, index, gap)?.map(|(at, _)| at);
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(pointer),
            b: index,
            c: Some(made),
            ..BodyStatement::bare(load)
        });
        Ok(made)
    }

    /// The index [`Self::pointer_index`] gave made an integer
    /// (`QCC_SupplyConversion(ref->index, ev_integer, true)`).
    fn integer_index(
        &mut self,
        node: &Node,
        index: Option<(Val, IndexWord)>,
        gap: Gap,
    ) -> Lowered<Option<Val>> {
        Ok(match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(node, None, Op::ConvFtoi, at, None, gap)?)
            }
            Some((at, IndexWord::Integer)) => Some(at),
            None => None,
        })
    }

    /// FTEF-6.44, FTEF-6.53: the pointer and the index of `node`, the 8- or 16-bit integer
    /// `narrow` reached through a pointer, counted in its own units: of `*p` or `p[i]` as
    /// [`Self::pointer_index`] gives them; of a member of a struct of such integers, the
    /// struct's index times its alignment over the member's, plus the member's place in the
    /// member's units (`ofs*(32/align) + (mbitofs>>3)`), which alone is the index of a member
    /// of what the pointer points at. Any other place is not covered yet.
    fn narrow_place(
        &mut self,
        node: &Node,
        narrow: Bitfield,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => self.pointer_index(node, gap),
            Kind::Expr(Expr::Index) => {
                let base = node.children.first().ok_or(Internal::Unlowered)?;
                let base = self.unparenthesised(self.node(*base)?)?;
                if base.typed.etype != Some(Etype::Pointer) || self.whole_member_array(base)? {
                    return Err(gap.into());
                }
                self.pointer_index(node, gap)
            }
            Kind::Expr(Expr::Member) => {
                let of = self.unparenthesised(self.only_child(node)?)?;
                let element = matches!(
                    of.kind,
                    Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                ) && of.typed.etype != Some(Etype::Pointer);
                let pointee = match of.typed.ty.as_ref().ok_or(gap)? {
                    Type::Pointer(pointee) => pointee.as_ref(),
                    ty => ty,
                };
                let align = self.narrow_shape(Some(pointee)).ok_or(gap)?.align;
                let place = node.typed.bitfield.ok_or(gap)?;
                let offset = place
                    .word
                    .checked_mul(WORD_BITS)
                    .and_then(|bits| bits.checked_add(place.byte.checked_mul(BYTE_BITS)?))
                    .and_then(|bits| bits.checked_div(narrow.bits))
                    .ok_or(gap)?;
                let (pointer, index) = if element {
                    self.pointer_index(of, gap)?
                } else {
                    (self.value(of)?, None)
                };
                let index = match self.integer_index(node, index, gap)? {
                    None => int_value(offset).ok_or(gap)?,
                    Some(mut index) => {
                        let scale = align.checked_div(narrow.bits).unwrap_or(1);
                        if scale > 1 {
                            let scale = int_value(scale).ok_or(gap)?;
                            index = self.emit(node, None, Op::MulI, index, Some(scale), gap)?;
                        }
                        if offset != 0 {
                            let offset = int_value(offset).ok_or(gap)?;
                            index = self.emit(node, None, Op::AddI, index, Some(offset), gap)?;
                        }
                        index
                    }
                };
                Ok((pointer, Some((index, IndexWord::Integer))))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-6.44, FTEF-27.10: `narrow`, an 8- or 16-bit integer, read through `pointer` at
    /// `index`: by its `OP_LOADP_*` where the target has it; a signed byte by `OP_LOADP_U8` and
    /// its sign extended where the target has that; else the word that holds it read by
    /// `OP_LOADP_I` at the index's word, shifted up to drop the bits above it and down to drop
    /// those below, the sign extended for a signed one.
    fn narrow_load(
        &mut self,
        node: &Node,
        narrow: Bitfield,
        (pointer, index): (Name, Option<Val>),
        gap: Gap,
    ) -> Lowered<Name> {
        let op = match (narrow.bits, narrow.signed) {
            (BYTE_BITS, true) => Op::LoadpI8,
            (BYTE_BITS, false) => Op::LoadpU8,
            (_, true) => Op::LoadpI16,
            (_, false) => Op::LoadpU16,
        };
        let opcodes = self.context_target(node);
        // `*p` is read at the index `QCC_MakeUIntConst(0)`.
        let at = match index {
            Some((at, _)) => at,
            None => uint_value(0).ok_or(gap)?.0,
        };
        let mut load = |op: Op| {
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(pointer),
                b: Some(at),
                c: Some(made),
                ..BodyStatement::bare(op)
            });
            made
        };
        if opcodes.valid(op) {
            return Ok(load(op));
        }
        if op == Op::LoadpI8 && opcodes.valid(Op::LoadpU8) {
            let byte = load(Op::LoadpU8);
            return self.extend(node, byte, narrow, gap);
        }
        let index = match index {
            Some(index) => index,
            None => int_value(0).ok_or(gap)?,
        };
        // A byte's place in its word is two bits of the index, a 16-bit integer's one.
        let (place, shift) = if narrow.bits == BYTE_BITS {
            (BYTE_PLACE, BYTE_SHIFT)
        } else {
            (1, 1)
        };
        let (up, down) = if narrow.signed {
            (Op::LshiftI, Op::RshiftI)
        } else {
            (Op::LshiftU, Op::RshiftU)
        };
        let uint = |value: u32| uint_value(value).ok_or(gap);
        let within = self.emit(node, None, Op::BitandI, index, Some(uint(place)?), gap)?;
        let word_index = self.emit(node, None, Op::RshiftI, index, Some(uint(shift)?), gap)?;
        let word = self.emit(
            node,
            None,
            Op::LoadpI,
            (pointer, None),
            Some(word_index),
            gap,
        )?;
        let bit = self.emit(node, None, Op::MulI, uint(narrow.bits)?, Some(within), gap)?;
        let unused = WORD_BITS.saturating_sub(narrow.bits);
        let shift = self.emit(node, None, Op::SubI, uint(unused)?, Some(bit), gap)?;
        let high = self.emit(node, None, up, word, Some(shift), gap)?;
        Ok(self
            .emit(
                node,
                None,
                down,
                high,
                Some(int_value(unused).ok_or(gap)?),
                gap,
            )?
            .0)
    }

    /// FTEF-31.21: the `OP_LOADP_*` a value of basic type `etype` is read through a pointer by,
    /// a pointer's `OP_LOADP_I` on a target without `OP_LOADP_P`; `None` for a type with none.
    fn pointer_load_op(&self, node: &Node, etype: Etype) -> Option<Op> {
        Some(match etype {
            Etype::Float => Op::LoadpF,
            Etype::String => Op::LoadpS,
            Etype::Vector => Op::LoadpV,
            Etype::Entity => Op::LoadpEnt,
            Etype::Field => Op::LoadpFld,
            Etype::Function => Op::LoadpFnc,
            Etype::Integer | Etype::Uint => Op::LoadpI,
            Etype::Pointer if self.context_target(node).valid(Op::LoadpP) => Op::LoadpP,
            Etype::Pointer => Op::LoadpI,
            _ => return None,
        })
    }

    /// FTEF-6.14: a struct or a union read through a pointer into a block, `OP_LOADP_V` for
    /// each three words and `OP_LOADP_I` for each word after them, each at its word's index:
    /// the word alone with no index, the index itself at the first word, a constant index's
    /// sum with the word, else `OP_ADD_I` of the index and the word. One of bits of its own is
    /// not covered yet.
    fn pointer_block(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let ty = node.typed.ty.as_ref().ok_or(gap)?;
        // FTEF-6.53: one of 8- and 16-bit members by its words too.
        let words = self.function.index.struct_shape(ty).ok_or(gap)?.words;
        let (pointer, index) = self.pointer_index(node, gap)?;
        let index = match index {
            Some((at, IndexWord::Float)) => {
                Some(self.emit(node, None, Op::ConvFtoi, at, None, gap)?)
            }
            Some((at, IndexWord::Integer)) => Some(at),
            None => None,
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                (Op::LoadpV, VECTOR_WORDS)
            } else {
                (Op::LoadpI, 1)
            };
            let word = int_immediate(at).ok_or(gap)?;
            let place = match index {
                None => word,
                Some((index, _)) if at == 0 => index,
                Some((_, Some(constant))) => {
                    let sum = constant
                        .eval_int()
                        .and_then(|first| u32::try_from(first).ok())
                        .map(|first| first.wrapping_add(at))
                        .ok_or(gap)?;
                    int_immediate(sum).ok_or(gap)?
                }
                Some((index, None)) => self.made(Op::AddI, index, word),
            };
            self.push(BodyStatement {
                op,
                a: Some(pointer),
                b: Some(place),
                c: Some(Name::MadeWord(block, at)),
            });
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// FTEF-6.19, FTEF-6.14: the pointer `node` reads through and its index, if any: `p[i]`'s
    /// index scaled by its element's words when more than one, `OP_MUL_F` of a float and
    /// `OP_MUL_I` of an integer; a member's word added to it, `OP_ADD_I` of the index made an
    /// integer where the target has it, else `OP_ADD_F` of it made a float; with no index the
    /// word itself, an integer or a float as the addition would be. Each step folds. The
    /// pointer is read first; one read by statements of its own before an index's is not
    /// covered yet (FTEF-31.34).
    fn pointer_index(
        &mut self,
        node: &Node,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        match node.kind {
            Kind::Expr(Expr::Unary(Some(UnaryOp::Deref))) => {
                Ok((self.value(self.only_child(node)?)?, None))
            }
            Kind::Expr(Expr::Index) => {
                let [base, at] = node.children.as_slice() else {
                    return Err(gap.into());
                };
                let (base, at) = (self.unparenthesised(self.node(*base)?)?, self.node(*at)?);
                if self.whole_member_array(base)? {
                    return self.member_array_index(node, base, at, gap);
                }
                // FTEF-31.25: a vector member's component at a constant index is the member's
                // index plus the component's word.
                if base.typed.etype == Some(Etype::Vector) && base.kind == Kind::Expr(Expr::Member)
                {
                    let constant = at.typed.constant.ok_or(gap)?;
                    let component = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
                    let (pointer, index) = self.pointer_index(base, gap)?;
                    let held = self.held_load(pointer);
                    let index = self.member_index(node, index, component, gap)?;
                    let pointer = self.push_held(held, pointer);
                    return Ok((pointer, Some(index)));
                }
                // FTEF-6.44: an 8- or 16-bit integer's index counts its own units; FTEF-6.53: a
                // struct of them is counted in its alignment's, `t->bits/t->align` of them.
                let units = self
                    .narrow_shape(node.typed.ty.as_ref())
                    .map(|shape| shape.bits.checked_div(shape.align).unwrap_or(1));
                let words = match (self.narrow(node), units) {
                    (Some(_), _) | (None, Some(_)) => 1,
                    (None, None) => self.element_words(node.typed.ty.as_ref()).ok_or(gap)?,
                };
                let mut word = IndexWord::of(at.typed.etype).ok_or(gap)?;
                let pointer = self.value(base)?;
                let held = self.held_load(pointer);
                let read = self.body.statements.len();
                let mut index = (self.value(at)?, at.typed.constant);
                if let Some(units) = units {
                    let from = at.typed.etype.ok_or(gap)?;
                    index = self.convert(node, index, from, Etype::Integer, gap)?;
                    word = IndexWord::Integer;
                    if units > 1 {
                        let units = int_value(units).ok_or(gap)?;
                        index = self.emit(node, None, Op::MulI, index, Some(units), gap)?;
                    }
                }
                if words > 1 {
                    index = match word {
                        IndexWord::Float => {
                            let size =
                                Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
                            let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                            self.emit(node, None, Op::MulF, index, Some(size), gap)?
                        }
                        IndexWord::Integer => {
                            let size = Constant::int(i32::try_from(words).map_err(|_| gap)?);
                            let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                            self.emit(node, None, Op::MulI, index, Some(size), gap)?
                        }
                    };
                }
                // FTEF-31.34: a pointer a load of its own reads is loaded after the whole index,
                // the load moved past the index's statements.
                if held.is_none()
                    && base.kind != Kind::Expr(Expr::Name)
                    && self.body.statements.len() != read
                {
                    return Err(gap.into());
                }
                let pointer = self.push_held(held, pointer);
                Ok((pointer, Some((index, word))))
            }
            Kind::Expr(Expr::Member) => {
                let of = self.unparenthesised(self.only_child(node)?)?;
                // FTEF-31.34: a vector member's component is the member's index plus its word.
                if of.typed.etype == Some(Etype::Vector) && of.kind == Kind::Expr(Expr::Member) {
                    let component = self.member_word(node, of).ok_or(gap)?;
                    let (pointer, index) = self.pointer_index(of, gap)?;
                    let held = self.held_load(pointer);
                    let index = self.member_index(node, index, component, gap)?;
                    let pointer = self.push_held(held, pointer);
                    return Ok((pointer, Some(index)));
                }
                let name = node.typed.member.as_deref().ok_or(gap)?;
                // `p[i].m` and `(*p).m` of the element, unless it is itself a pointer; `p.m`
                // and `p->m` of what the pointer `p` points at.
                let element = matches!(
                    of.kind,
                    Kind::Expr(Expr::Index | Expr::Unary(Some(UnaryOp::Deref)))
                ) && of.typed.etype != Some(Etype::Pointer);
                let pointee = match of.typed.ty.as_ref().ok_or(gap)? {
                    Type::Pointer(pointee) => pointee.as_ref(),
                    ty => ty,
                };
                let shape = self.shape_of(pointee).ok_or(gap)?;
                let member = shape.member(name).ok_or(gap)?.word;
                let (pointer, index) = if element {
                    self.pointer_index(of, gap)?
                } else {
                    (self.value(of)?, None)
                };
                // FTEF-31.34: the member's word is added before the pointer is loaded.
                let held = self.held_load(pointer);
                let index = self.member_index(node, index, member, gap)?;
                let pointer = self.push_held(held, pointer);
                Ok((pointer, Some(index)))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-31.34: the last statement, taken out of the body, when it is the load that made
    /// `loaded`, a pointer or an entity, to be pushed again after the index it is read at: an
    /// entity's pointer field's `OP_LOAD_P` among them.
    fn held_load(&mut self, loaded: Name) -> Option<BodyStatement> {
        let last = self.body.statements.last()?;
        let load = matches!(
            last.op,
            Op::LoadP
                | Op::LoadpI
                | Op::LoadpP
                | Op::LoadpFld
                | Op::LoadpEnt
                | Op::LoadEnt
                | Op::LoadaEnt
        );
        if !load || last.c != Some(loaded) {
            return None;
        }
        self.body.statements.pop()
    }

    /// FTEF-31.34: the load [`Self::held_load`] took out, pushed again, making the
    /// pointer where it now is; the pointer, `pointer` when nothing was held.
    fn push_held(&mut self, held: Option<BodyStatement>, pointer: Name) -> Name {
        let Some(load) = held else {
            return pointer;
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            c: Some(made),
            ..load
        });
        made
    }

    /// FTEF-6.49, FTEF-31.24: `p->a[i]` or `p[j].a[i]`, an element of the member array `base`
    /// of a struct reached through a pointer: the pointer and the member's index, then the
    /// element's index, checked by `OP_BOUNDCHECK` against the member's length when it is no
    /// constant and the target checks, and scaled by the element's words, added to it: by
    /// `OP_ADD_F` where both are floats, else by `OP_ADD_I` of both made integers. An element of
    /// bits of its own (FTEF-6.53) is not covered yet.
    fn member_array_index(
        &mut self,
        node: &Node,
        base: &Node,
        at: &Node,
        gap: Gap,
    ) -> Lowered<(Name, Option<(Val, IndexWord)>)> {
        let name = base.typed.member.as_deref().ok_or(gap)?;
        let count = self
            .element_type(self.only_child(base)?)
            .map(|ty| match ty {
                Type::Pointer(pointee) => pointee.as_ref(),
                ty => ty,
            })
            .and_then(|ty| self.shape_of(ty))
            .and_then(|shape| shape.member(name))
            .and_then(|member| member.elements)
            .ok_or(gap)?;
        // FTEF-6.53: an element of 8- and 16-bit members is counted in its alignment's units,
        // `bits/align` of them, the member's word too, `32/align` to a word.
        let narrow = self
            .narrow_shape(node.typed.ty.as_ref())
            .map(|shape| (shape.bits, shape.align));
        let words = match narrow {
            Some((bits, align)) => bits.checked_div(align).unwrap_or(1),
            None => self.element_words(node.typed.ty.as_ref()).ok_or(gap)?,
        };
        let (pointer, start) = self.pointer_index(base, gap)?;
        let (mut start, mut start_word) = start.ok_or(gap)?;
        if let Some((_, align)) = narrow {
            let first = start.1.and_then(Constant::eval_int).ok_or(gap)?;
            let per_word = WORD_BITS.checked_div(align).unwrap_or(1);
            let units = u32::try_from(first)
                .ok()
                .and_then(|first| first.checked_mul(per_word))
                .ok_or(gap)?;
            start = int_value(units).ok_or(gap)?;
            start_word = IndexWord::Integer;
        }
        let read = self.body.statements.len();
        let mut word = IndexWord::of(at.typed.etype).ok_or(gap)?;
        let mut index = (self.value(at)?, at.typed.constant);
        if at.typed.constant.is_none() && self.checks_bounds(node) {
            index = self.index_integer(node, (index, word), gap)?;
            word = IndexWord::Integer;
            self.push(BodyStatement {
                a: Some(index.0),
                b: Some(Name::Count(count)),
                ..BodyStatement::bare(Op::Boundcheck)
            });
        }
        if words > 1 {
            index = match word {
                IndexWord::Float => {
                    let size = Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
                    let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                    self.emit(node, None, Op::MulF, index, Some(size), gap)?
                }
                IndexWord::Integer => {
                    let size = Constant::int(i32::try_from(words).map_err(|_| gap)?);
                    let size = (Name::Immediate(size.immediate().ok_or(gap)?), Some(size));
                    self.emit(node, None, Op::MulI, index, Some(size), gap)?
                }
            };
        }
        // FTEF-31.34: a pointer read by statements of its own is read after the index's, which
        // moves them, not covered yet.
        if matches!(pointer, Name::Made(_) | Name::MadeWord(..))
            && self.body.statements.len() != read
        {
            return Err(gap.into());
        }
        let sum = if (start_word, word) == (IndexWord::Float, IndexWord::Float) {
            (
                self.emit(node, None, Op::AddF, start, Some(index), gap)?,
                IndexWord::Float,
            )
        } else {
            let start = self.index_integer(node, (start, start_word), gap)?;
            let index = self.index_integer(node, (index, word), gap)?;
            (
                self.emit(node, None, Op::AddI, start, Some(index), gap)?,
                IndexWord::Integer,
            )
        };
        Ok((pointer, Some(sum)))
    }

    /// FTEF-31.19: the index `at`, held as `word` says, made an integer by `OP_CONV_FTOI`
    /// when it is a float, a constant folded.
    fn index_integer(
        &mut self,
        node: &Node,
        (at, word): (Val, IndexWord),
        gap: Gap,
    ) -> Lowered<Val> {
        match word {
            IndexWord::Integer => Ok(at),
            IndexWord::Float => self.convert(node, at, Etype::Float, Etype::Integer, gap),
        }
    }

    /// FTEF-6.19: `index` with the member's `word` added, as [`Self::pointer_index`] says.
    fn member_index(
        &mut self,
        node: &Node,
        index: Option<(Val, IndexWord)>,
        word: u32,
        gap: Gap,
    ) -> Lowered<(Val, IndexWord)> {
        if let (0, Some(index)) = (word, index) {
            return Ok(index);
        }
        let (add, conv, made, offset) = if self.context_target(node).valid(Op::AddI) {
            let offset = Constant::int(i32::try_from(word).map_err(|_| gap)?);
            (Op::AddI, Op::ConvFtoi, IndexWord::Integer, offset)
        } else {
            let offset = Constant::float(f32::from(u16::try_from(word).map_err(|_| gap)?));
            (Op::AddF, Op::ConvItof, IndexWord::Float, offset)
        };
        let offset = (
            Name::Immediate(offset.immediate().ok_or(gap)?),
            Some(offset),
        );
        let Some((at, held)) = index else {
            return Ok((offset, made));
        };
        let at = if held == made {
            at
        } else {
            self.emit(node, None, conv, at, None, gap)?
        };
        Ok((self.emit(node, None, add, at, Some(offset), gap)?, made))
    }

    /// FTEF-24.2: `e.f`, the field `f` of the entity `e` loaded by its type into a temporary,
    /// a class's member among them (FTEF-9.3); FTEF-24.8: an array definition's only member,
    /// `length`, its constant size, read from nothing.
    fn member(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Member);
        let base = self.only_child(node)?;
        let array = base
            .typed
            .def
            .is_some_and(|def| self.function.index.array_len(def).is_some());
        if array {
            return self.literal(node);
        }
        // FTE-13.18: an entity's vector field's component is its own field, loaded.
        if self.component_field(node)?.is_some() {
            return self.field_load(node, gap);
        }
        if self.of_struct(node)? {
            return self.struct_member(node, gap);
        }
        // FTEF-9.2: a class's `nonvirtual` member function is the global `Class::member`,
        // the entity it is selected of not read.
        let method = self
            .nonvirtual_method(node)
            .filter(|_| base.kind == Kind::Expr(Expr::Name));
        if let Some(def) = method {
            return Ok(Name::Def(def, 0));
        }
        self.field_load(node, gap)
    }

    /// FTEF-9.2: the global `Class::name` a `nonvirtual` member function `node` names, which is
    /// no field; `None` for any other node.
    fn nonvirtual_method(&self, node: &Node) -> Option<DefId> {
        node.typed.def.filter(|&def| {
            self.function
                .index
                .def(def)
                .is_some_and(|def| def.kind == DefKind::Function && def.member_of.is_some())
        })
    }

    /// FTEF-9.2, FTEF-9.26: the function the method `node`, `object.name`, calls and its object,
    /// read once as any value is: a `nonvirtual` member function is the global `Class::name`,
    /// the object read on its own; a virtual one is loaded from the object's field.
    fn method(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        if let Some(def) = self.nonvirtual_method(node) {
            let object = self.value(self.only_child(node)?)?;
            return Ok((Name::Def(def, 0), object));
        }
        let (object, field) = self.field_place(node, gap)?;
        let load = field_load_op(node.typed.etype).ok_or(gap)?;
        Ok((self.made(load, object, field), object))
    }

    /// FTEF-34.9: the field `node` reads loaded by `OP_LOAD_*` of its type, emitted or on a
    /// target without it as it is replaced (FTEF-27.9). FTEF-6.34: a struct or a union of one
    /// load's words is that load, `OP_LOAD_V` for three, `OP_LOAD_I64` for two where the target
    /// has it, `OP_LOAD_F` for one; any other is loaded in pieces into a block, three words at
    /// a time, then two where the target loads a pair, then one, each from the field at its
    /// word.
    fn field_load(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let opcodes = self.context_target(node);
        let words = match node.typed.etype {
            Some(Etype::Struct | Etype::Union) => {
                let ty = node.typed.ty.as_ref().ok_or(gap)?;
                Some(self.shape_of(ty).ok_or(gap)?.words)
            }
            _ => None,
        };
        let one = match words {
            Some(VECTOR_WORDS) => Some(Op::LoadV),
            Some(2) if opcodes.valid(Op::LoadI64) => Some(Op::LoadI64),
            Some(1) => Some(Op::LoadF),
            Some(_) => None,
            None => Some(field_load_op(node.typed.etype).ok_or(gap)?),
        };
        let (entity, field) = self.field_place(node, gap)?;
        if let Some(load) = one {
            let load = match emulation(load) {
                Emulation::Replaced(other) if !opcodes.valid(load) => other,
                _ => load,
            };
            return Ok(self.made(load, entity, field));
        }
        let Name::Def(def, 0) = field else {
            return Err(gap.into());
        };
        let words = words.ok_or(gap)?;
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let pairs = opcodes.valid(Op::LoadI64);
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = match words.saturating_sub(at) {
                left if left >= VECTOR_WORDS => (Op::LoadV, VECTOR_WORDS),
                left if left >= 2 && pairs => (Op::LoadI64, 2),
                _ => (Op::LoadF, 1),
            };
            self.push(BodyStatement {
                a: Some(entity),
                b: Some(Name::Def(def, at)),
                c: Some(Name::MadeWord(block, at)),
                ..BodyStatement::bare(op)
            });
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// Whether `node` reads an entity's field: `e.f`, an entity's vector field's component, or
    /// in a class's member function a member named bare (FTEF-17.14); a `nonvirtual` member
    /// function is a global, no field (FTEF-9.2).
    fn is_field(&self, node: &Node) -> Lowered<bool> {
        Ok(self.member_field(node).is_some()
            || self.component_field(node)?.is_some()
            || node.kind == Kind::Expr(Expr::Member)
                && !self.of_struct(node)?
                && self.nonvirtual_method(node).is_none())
    }

    /// Whether `node`, a member, selects a struct's or a union's member by its name rather than
    /// an entity's field.
    fn of_struct(&self, node: &Node) -> Lowered<bool> {
        if node.typed.member.is_none() {
            return Ok(false);
        }
        let base = self.only_child(node)?;
        Ok(base.typed.etype != Some(Etype::Entity))
    }

    /// FTEF-31.32: whether `node` is a struct's member array named whole, which is read as its
    /// address, a pointer to its elements.
    fn whole_member_array(&self, node: &Node) -> Lowered<bool> {
        if node.kind != Kind::Expr(Expr::Member) || !self.of_struct(node)? {
            return Ok(false);
        }
        let element = self.only_child(node)?;
        Ok(self
            .element_type(element)
            .map(|ty| match ty {
                Type::Pointer(pointee) => pointee.as_ref(),
                ty => ty,
            })
            .and_then(|ty| self.shape_of(ty))
            .and_then(|shape| shape.member(node.typed.member.as_deref()?))
            .is_some_and(|member| member.elements.is_some()))
    }

    /// FTEF-6.46: `a[i].m`, an 8- or 16-bit member of an element at an index that is no
    /// constant, or a bitfield of one, read through the array's address at its units
    /// ([`Self::narrow_element_offset`], [`Self::narrow_element_load`]). `None` for any other
    /// member.
    fn narrow_element_member(&mut self, node: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let Some(at) = self.narrow_element_offset(node, gap)? else {
            return Ok(None);
        };
        self.narrow_element_load(node, at, gap).map(Some)
    }

    /// FTEF-6.46: the array, the index in the member's units from its start and the 8- or
    /// 16-bit integer of `node`, a member of an element at an index that is no constant:
    /// [`Self::path`] of the element, `OP_MUL_I` by the member's units in a word, then
    /// `OP_ADD_I` of the member's units in the struct. A bitfield member of such an element
    /// (FTEF-6.15) is the element's word index plus the bitfield's word, its bit offset
    /// dropped (FTEF-6.51), an 8- or 16-bit one's store taken as a narrow integer's. `None` for
    /// any other node, and on a target without `OP_GLOBALADDRESS`.
    fn narrow_element_offset(
        &mut self,
        node: &Node,
        gap: Gap,
    ) -> Lowered<Option<(DefId, Name, Bitfield)>> {
        if node.kind == Kind::Expr(Expr::Index) {
            return self.narrow_array_index(node);
        }
        let Some(place) = node.typed.bitfield else {
            return Ok(None);
        };
        if node.kind != Kind::Expr(Expr::Member) {
            return Ok(None);
        }
        let of = self.unparenthesised(self.only_child(node)?)?;
        if !self.indexed_by_value(of)? || !self.context_target(node).valid(Op::Globaladdress) {
            return Ok(None);
        }
        let (def, at, mut word) = self.indexed(of, gap)?;
        let mut at = (self.integer(at, &mut word), None);
        let Some(narrow) = self.narrow(node) else {
            if place.word != 0 {
                let words = int_value(place.word).ok_or(gap)?;
                at = self.emit(node, None, Op::AddI, at, Some(words), gap)?;
            }
            return Ok(Some((def, at.0, place)));
        };
        // `idx = OP_MUL_I(idx, t->align/p->type->align)`: the element's words counted in the
        // member's units, then the member's own units added.
        let per_word = WORD_BITS.checked_div(narrow.bits).ok_or(gap)?;
        if per_word != 1 {
            let ratio = int_value(per_word).ok_or(gap)?;
            at = self.emit(node, None, Op::MulI, at, Some(ratio), gap)?;
        }
        let bytes = narrow.bits.checked_div(BYTE_BITS).ok_or(gap)?;
        let units = place
            .word
            .checked_mul(per_word)
            .and_then(|w| w.checked_add(place.byte.checked_div(bytes)?))
            .ok_or(gap)?;
        if units != 0 {
            let units = int_value(units).ok_or(gap)?;
            at = self.emit(node, None, Op::AddI, at, Some(units), gap)?;
        }
        Ok(Some((def, at.0, narrow)))
    }

    /// FTEF-6.46: the 8- or 16-bit integer `narrow` at `offset` of its units from the start of
    /// the array `def`, read through `OP_GLOBALADDRESS` of the array and `OP_ADD_I` of the
    /// offset's bytes, at no index as [`Self::narrow_load`] reads; a bitfield's word read by
    /// `OP_LOADA_I` at the offset, then its bits (FTEF-6.15).
    fn narrow_element_load(
        &mut self,
        node: &Node,
        (def, offset, narrow): (DefId, Name, Bitfield),
        gap: Gap,
    ) -> Lowered<Name> {
        if self.narrow(node).is_none() {
            let word = self.made(Op::LoadaI, Name::Def(def, 0), offset);
            return self.extend(node, word, narrow, gap);
        }
        let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
        let bytes = element_bytes(narrow.bits, gap)?;
        let offset = self.emit(node, None, Op::MulI, (offset, None), Some(bytes), gap)?;
        let address = self.made(Op::AddI, address, offset.0);
        self.narrow_load(node, narrow, (address, None), gap)
    }

    /// FTEF-31.40: the array, the integer index and the 8- or 16-bit integer of `node`, `a[i]`
    /// of an array of them a name gives at an index that is no constant: the index, checked
    /// against the array's length where the target checks and made an integer. `None` for any
    /// other node, and on a target without `OP_GLOBALADDRESS`.
    fn narrow_array_index(&mut self, node: &Node) -> Lowered<Option<(DefId, Name, Bitfield)>> {
        let gap = Gap::Expr(Expr::Index);
        let [base, index] = node.children.as_slice() else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(narrow), Some(def)) = (self.narrow(node), base.typed.def) else {
            return Ok(None);
        };
        let Some(length) = self.function.index.array_len(def) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name)
            || index.typed.constant.is_some()
            || !self.context_target(node).valid(Op::Globaladdress)
        {
            return Ok(None);
        }
        let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
        let mut at = self.value(index)?;
        if self.checks_bounds(node) {
            at = self.integer(at, &mut word);
            self.push(BodyStatement {
                a: Some(at),
                b: Some(Name::Count(length)),
                ..BodyStatement::bare(Op::Boundcheck)
            });
        }
        Ok(Some((def, self.integer(at, &mut word), narrow)))
    }

    /// FTEF-31.20: `value` stored by [`Self::small_store`] to the 8- or 16-bit `narrow` at
    /// `offset` of its units from the start of the array `def`: through the array's address at
    /// the offset, or on a target whose stores take no offset through `OP_GLOBALADDRESS` of the
    /// array at it (FTEF-31.39).
    fn element_small_store(
        &mut self,
        target: &Node,
        (def, offset, narrow): (DefId, Name, Bitfield),
        value: Val,
    ) -> Lowered<()> {
        // FTEF-6.18: a width but 8 and 16 is "ptr-to-bitfld has unsupported bit depth".
        if ![BYTE_BITS, SHORT_BITS].contains(&narrow.bits) {
            return Err(Gap::Store.into());
        }
        let op = small_store_op(narrow);
        if self.context_target(target).stores_at_offset() {
            let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
            return self.small_store(target, op, value, (address, Some((offset, None))));
        }
        let address = self.made(Op::Globaladdress, Name::Def(def, 0), offset);
        self.small_store(target, op, value, (address, None))
    }

    /// FTEF-6.19: `s.m` or `a[i].m`, the member of a struct or union that is a definition or an
    /// array's element: the definition's word at the member's; at a constant index the array's word
    /// at the element's plus the member's; else loaded at the index plus the member's word
    /// (FTEF-31.19).
    fn struct_member(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        if let Some(read) = self.narrow_element_member(node, gap)? {
            return Ok(read);
        }
        if let Some(read) = self.packed_read(node, gap)? {
            return Ok(read);
        }
        if let Some(entity) = self.field_rooted(node)? {
            return self.rooted_load(node, entity, gap);
        }
        let element = self.only_child(node)?;
        // FTEF-31.27: a component of a vector value, a call's or a statement's or one in
        // parentheses, is that word of the return global or of the temporary.
        if element.typed.etype == Some(Etype::Vector)
            && !matches!(element.kind, Kind::Expr(Expr::Name | Expr::Index))
        {
            let word = self.member_word(node, element).ok_or(gap)?;
            let value = self.value(element)?;
            // A temporary's first word is the temporary itself.
            return match (value, word) {
                (Name::Made(_), 0) => Ok(value),
                _ => value.word(word).ok_or_else(|| gap.into()),
            };
        }
        // FTEF-31.32: a struct's member array read whole is its address.
        if self.whole_member_array(node)? {
            let (def, None, words) = self.path(node, gap)? else {
                return Err(gap.into());
            };
            return self.global_address(def, words, gap);
        }
        if element.kind == Kind::Expr(Expr::Name) {
            let word = self.member_word(node, element).ok_or(gap)?;
            return match self.place(element)? {
                Name::Def(def, at) => Ok(Name::Def(def, at.saturating_add(word))),
                _ => Err(gap.into()),
            };
        }
        // FTEF-6.19: a member of a struct's member is the definition's word at the words of
        // both.
        if element.kind == Kind::Expr(Expr::Member) {
            let (def, None, word) = self.path(node, gap)? else {
                return Err(gap.into());
            };
            return Ok(Name::Def(def, word));
        }
        let [_, index] = element.children.as_slice() else {
            return Err(gap.into());
        };
        let index = self.node(*index)?;
        if index.typed.constant.is_none() {
            let base = element
                .children
                .first()
                .map(|&base| self.node(base))
                .transpose()?;
            let target = self.context_target(node);
            // FTEF-31.15: only a definition has the length prefix a fetch reads.
            let named = base.is_some_and(|base| base.kind == Kind::Expr(Expr::Name));
            return match base.and_then(|base| base.typed.def) {
                Some(_) if target.valid(Op::LoadaF) => self.loaded(node, gap),
                // FTEF-31.35: fetched at the index plus the member's word; FTEF-31.47: a vector
                // element's component from the vector fetched whole.
                Some(def) if named && target.valid(Op::FetchGblF) && self.prefixed(def) => {
                    if element.typed.etype == Some(Etype::Vector) && !target.indexes_words() {
                        let word = self.member_word(node, element).ok_or(gap)?;
                        let vector = self.fetched(element, gap)?;
                        return match word {
                            0 => Ok(vector),
                            word => vector.word(word).ok_or_else(|| gap.into()),
                        };
                    }
                    self.fetched(node, gap)
                }
                Some(def) => self.array_get(node, def, index),
                None => self.loaded(node, gap),
            };
        }
        // FTEF-31.32: a member of an element of a struct's member array.
        let [base, _] = element.children.as_slice() else {
            return Err(gap.into());
        };
        let base = self.node(*base)?;
        if base.kind == Kind::Expr(Expr::Member) {
            return match self.path(node, gap)? {
                (def, None, word) => Ok(Name::Def(def, word)),
                (_, Some(_), _) => Err(gap.into()),
            };
        }
        let word = self.member_word(node, element).ok_or(gap)?;
        match self.element(element)? {
            Name::Def(def, at) => Ok(Name::Def(def, at.saturating_add(word))),
            _ => Err(gap.into()),
        }
    }

    /// FTEF-31.33, FTEF-6.34: the entity whose field `node`, an element of an entity's array of
    /// fields or a member of a struct a field holds, or a chain of them, is in; `None` for any
    /// other node.
    fn field_rooted(&self, node: &Node) -> Lowered<Option<Entity<'t>>> {
        // FTE-13.18: a vector field's component is a field of its own.
        if self.component_field(node)?.is_some() {
            return Ok(None);
        }
        let mut at = self.unparenthesised(node)?;
        let mut chained = false;
        loop {
            match at.kind {
                // FTE-9.3: a field in parentheses is loaded as a copy, which is no field.
                Kind::Expr(Expr::Member) if self.of_struct(at)? => at = self.only_child(at)?,
                Kind::Expr(Expr::Index) => {
                    let base = at.children.first().ok_or(Gap::Expr(Expr::Index))?;
                    at = self.node(*base)?;
                }
                Kind::Expr(Expr::Member) if chained && self.is_field(at)? => {
                    return Ok(Some(self.field_of(at, Gap::Expr(Expr::Member))?.0));
                }
                // FTEF-31.33: a class's member array named bare in its member function, `this`'s.
                Kind::Expr(Expr::Name) if chained => {
                    return Ok(self.member_field(at).map(|(entity, _)| entity));
                }
                _ => return Ok(None),
            }
            chained = true;
        }
    }

    /// FTEF-31.33, FTEF-6.34: `node`, a word of the field its chain starts at
    /// ([`Self::field_rooted`]), loaded from `entity` by its type: at a constant index the
    /// field's word; FTEF-31.34: at one that is no constant the element
    /// [`Self::element_field`] reads.
    fn rooted_load(&mut self, node: &Node, entity: Entity<'_>, gap: Gap) -> Lowered<Name> {
        let load = field_load_op(node.typed.etype).ok_or(gap)?;
        if self.rooted_by_value(node, entity)? {
            if !self.context_target(node).valid(Op::LoadaFld) {
                return Err(gap.into());
            }
            let (entity, field) = self.element_field(node, entity, gap)?;
            return Ok(self.made(load, entity, field));
        }
        let (def, None, word) = self.field_path(node, gap)? else {
            return Err(gap.into());
        };
        let entity = self.entity(entity)?;
        Ok(self.made(load, entity, Name::Def(def, word)))
    }

    /// FTEF-24.1: whether `node` is `e.(f)`, a field an expression selects.
    fn selected(node: &Node) -> bool {
        node.kind == Kind::Expr(Expr::Member) && node.children.len() == 2
    }

    /// FTEF-24.1: the entity and the field of `e.f` or `e.(f)`, read in that order: a field the
    /// member names, or the value of the expression that selects it.
    fn field_place(&mut self, node: &Node, gap: Gap) -> Lowered<(Name, Name)> {
        if let ([base, selector], true) = (node.children.as_slice(), Self::selected(node)) {
            let (base, selector) = (self.node(*base)?, self.node(*selector)?);
            let entity = self.value(base)?;
            let mark = self.copies.len();
            let field = self.value(selector)?;
            return Ok((self.renamed(entity, mark), field));
        }
        let (base, def) = self.field_of(node, gap)?;
        Ok((self.entity(base)?, Name::Def(def, 0)))
    }

    /// The entity and the field of `e.f`, a field of the member's own type of an entity; `gap`
    /// for any other member, and for a field an expression selects, `e.(f)`.
    fn field_of(&self, node: &Node, gap: Gap) -> Lowered<(Entity<'t>, DefId)> {
        if let Some(component) = self.component_field(node)? {
            return Ok(component);
        }
        if let Some(field) = self.member_field(node) {
            return Ok(field);
        }
        let [base] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let base = self.node(*base)?;
        let (Some(def), Some(ty)) = (node.typed.def, &node.typed.ty) else {
            return Err(gap.into());
        };
        let field = self.function.index.def(def).ok_or(gap)?;
        // FTEF-9.3: a class's member is a field typed by the value it holds, a field of a
        // field type among them; FTEF-19.92: a typedef stands for the type it names.
        let index = self.function.index;
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        let held = match &field.ty {
            Type::Field(held) if base_of(held) == base_of(ty) => true,
            own => field.kind == DefKind::Field && base_of(own) == base_of(ty),
        };
        if !held || base.typed.etype != Some(Etype::Entity) {
            return Err(gap.into());
        }
        Ok((Entity::Node(base), def))
    }

    /// FTEF-17.14: in a class's member function, a field named bare, read as `this.field`: one
    /// whose name the check read as the value the field holds, not the field itself (`::name`);
    /// `None` for any other node.
    fn member_field(&self, node: &Node) -> Option<(Entity<'t>, DefId)> {
        let this = self.this?;
        if node.kind != Kind::Expr(Expr::Name) {
            return None;
        }
        let def = node.typed.def?;
        let field = self.function.index.def(def)?;
        // FTEF-9.3: a class's member is a field typed by the value it holds.
        let held = match &field.ty {
            Type::Field(held) => held.as_ref(),
            own if field.kind == DefKind::Field && field.member_of.is_some() => own,
            _ => return None,
        };
        let index = self.function.index;
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        (node.typed.ty.as_ref().map(base_of) == Some(base_of(held)))
            .then_some((Entity::This(this), def))
    }

    /// Whether the chain from `entity`'s field to `node` has an index that is no constant, so
    /// its field is an element [`Self::element_field`] reads; an index within the entity's own
    /// expression is not the field's.
    fn rooted_by_value(&self, node: &Node, entity: Entity<'_>) -> Lowered<bool> {
        let mut at = node;
        loop {
            if let Entity::Node(entity) = entity
                && std::ptr::eq(entity, at)
            {
                return Ok(false);
            }
            match (at.kind, at.children.as_slice()) {
                (Kind::Expr(Expr::Index), [base, index]) => {
                    if self.node(*index)?.typed.constant.is_none() {
                        return Ok(true);
                    }
                    at = self.node(*base)?;
                }
                (Kind::Expr(Expr::Member | Expr::Paren), [base]) => at = self.node(*base)?,
                _ => return Ok(false),
            }
        }
    }

    /// The value of the entity `entity`.
    fn entity(&mut self, entity: Entity<'_>) -> Lowered<Name> {
        match entity {
            Entity::Node(node) => self.value(node),
            Entity::This(this) => Ok(Name::Def(this, 0)),
        }
    }

    /// FTEF-26.13: word `at` of the constant vector `vector`, its immediate's, the vector made
    /// where it is read.
    fn constant_word(&mut self, vector: Constant, at: u32, gap: Gap) -> Lowered<Name> {
        let vector = vector.immediate().ok_or(gap)?;
        let made = self.next();
        self.body
            .effects
            .push((made, Effect::Make(Name::Immediate(vector))));
        Ok(Name::ImmediateWord(vector, at))
    }

    /// FTE-13.18: the entity and the field of `e.fv.y` or `e.fv[k]`, a component of a vector
    /// field named bare at a constant index: the component's own field, `fv_y`; FTEF-17.14: in
    /// a class's member function the field may be named bare, `this`'s. `None` for any other
    /// node.
    fn component_field(&self, node: &Node) -> Lowered<Option<(Entity<'t>, DefId)>> {
        let (base, word) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Member), &[base]) => {
                let Some(word) = node.typed.member.as_deref().and_then(vector_component) else {
                    return Ok(None);
                };
                (base, word)
            }
            (Kind::Expr(Expr::Index), &[base, index]) => {
                let word = self
                    .node(index)?
                    .typed
                    .constant
                    .and_then(|constant| element_index(constant, VECTOR_WORDS));
                let Some(word) = word else {
                    return Ok(None);
                };
                (base, word)
            }
            _ => return Ok(None),
        };
        let base = self.node(base)?;
        if base.typed.etype != Some(Etype::Vector) {
            return Ok(None);
        }
        let index = self.function.index;
        if let Some((this, field)) = self.member_field(base) {
            return Ok(index
                .component(field, word)
                .map(|component| (this, component)));
        }
        if base.kind != Kind::Expr(Expr::Member) {
            return Ok(None);
        }
        let [entity] = base.children.as_slice() else {
            return Ok(None);
        };
        let entity = self.node(*entity)?;
        if entity.typed.etype != Some(Etype::Entity) {
            return Ok(None);
        }
        let component = base
            .typed
            .def
            .filter(|&def| index.def(def).is_some_and(|def| def.kind == DefKind::Field))
            .and_then(|def| index.component(def, word));
        Ok(component.map(|component| (Entity::Node(entity), component)))
    }

    /// Emits `op` of `a` and `b` into a temporary, which it names.
    fn made(&mut self, op: Op, a: Name, b: Name) -> Name {
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(a),
            b: Some(b),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        made
    }

    /// FTEF-32.37: the function a call's callee names: one in parentheses is the function they
    /// hold, and the last operand of a comma the function, its operands before it run first.
    fn callee(&mut self, mut node: &'t Node) -> Lowered<&'t Node> {
        loop {
            match node.kind {
                Kind::Expr(Expr::Paren) => node = self.only_child(node)?,
                Kind::Expr(Expr::Binary(Some(BinaryOp::Comma))) => {
                    let [left, right] = node.children.as_slice() else {
                        return Err(Internal::Unlowered.into());
                    };
                    self.discarded(self.node(*left)?)?;
                    // FTEF-18.5: the value discarded is freed, which no call copies.
                    self.live = None;
                    node = self.node(*right)?;
                }
                _ => return Ok(node),
            }
        }
    }

    /// FTEF-32.27: a call of a function by its name, each argument of its parameter's type
    /// stored to its slot by its size, then `OP_CALLn` of the function; the call's value is in
    /// `RETURN`; each parameter after the arguments the call passes is given its default, an
    /// out parameter passes nothing and is stored back after the call (FTEF-32.24), and on a
    /// target that passes arguments as the call's operands the first two go there
    /// (FTEF-32.19). `gap` is what stops at an argument past the slots. A call's value still
    /// live is copied before the call.
    #[expect(
        clippy::too_many_lines,
        reason = "FTEF-32.27: a call's statements in the order FTEQCC emits them, read whole"
    )]
    fn call(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let [callee, args @ ..] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let callee = self.callee(self.node(*callee)?)?;
        // GMQ-33.6: `__builtin_debug_typestring(x)` is a string constant; `x` makes no code.
        if node.typed.opcode.is_none() && node.typed.string.is_some() {
            return self.literal(node);
        }
        // FTEF-32.32, FTEF-32.17: a builtin of constants folds, its value a constant and no
        // call, once its arguments' statements are emitted: `floor(0 & f())` still calls `f`.
        if node.typed.opcode.is_none() && node.typed.constant.is_some() {
            for &id in args {
                let arg = self.node(id)?;
                // FTE-18.7: an argument left empty is its parameter's default, which emits nothing.
                if arg.kind != Kind::Expr(Expr::Empty) {
                    self.value(arg)?;
                }
            }
            return self.literal(node);
        }
        self.intrinsic(callee);
        // FTEF-32.39: a callee that names no function, `(c ? f : g)`, is a value made first.
        let computed = matches!(callee.kind, Kind::Expr(Expr::Ternary));
        if !computed
            && !matches!(
                callee.kind,
                Kind::Expr(Expr::Name | Expr::Member | Expr::Prior)
            )
        {
            return Err(gap.into());
        }
        // FTEF-32.22: `_("text")` is the `dotranslate_N` global of its literal, no call.
        let translation = callee
            .typed
            .def
            .and_then(|def| self.function.index.def(def))
            .is_some_and(|def| def.generated && def.name == "_");
        if translation {
            let [literal] = args else {
                return Err(gap.into());
            };
            let literal = self.node(*literal)?;
            let Name::String(index) = self.literal(literal)? else {
                return Err(gap.into());
            };
            // FTEF-21.41: the translation is made where its literal starts.
            self.body.translated.push((index.get(), literal.span.start));
            return Ok(Name::Translated(index));
        }
        let variant;
        let called = callee
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.function.index.function_type(ty));
        let function = match called {
            // FTEF-15.11: `prior` is of the wrapping function's own type.
            _ if callee.kind == Kind::Expr(Expr::Prior) => self.function.ty,
            Some(function) => function,
            // A variant is called as a function of any arguments returning a variant.
            _ if callee.typed.etype == Some(Etype::Variant) => {
                variant = FunctionType::variant_call();
                &variant
            }
            _ => return Err(gap.into()),
        };
        let index = self.function.index;
        // The words of the call's value, by its type's layout (`QCC_ClobberDef` copies the
        // whole of it, FTE-18.13).
        let returned = match index.etype(&function.ret).ok_or(gap)? {
            Etype::Void => None,
            Etype::Struct | Etype::Union => {
                Some(index.struct_shape(&function.ret).ok_or(gap)?.words)
            }
            etype => Some(etype.words()),
        };
        let op = node.typed.opcode.ok_or(gap)?;
        if let Some(random) = Random::of(op) {
            return self.random((node, callee), random, args, gap);
        }
        // A call of no arguments with some is `random`'s on a target with no `OP_RAND0`.
        if op == Op::Call0 && !args.is_empty() {
            return self.random_call(callee, args, gap);
        }
        // A float past the parameters a type passes as a double is converted (FTEF-21.37).
        let (passed, passing) = op.call().ok_or(gap)?;
        // FTEF-32.19: on a target with `OP_CALL1H` the first two arguments are the call's own
        // operands, read where they are.
        let operands = passing.operands();
        // FTE-18.6: the call counts at most the engine's slots, the arguments past them stored
        // to their `$parmN` globals.
        let slots = usize::try_from(ENGINE_SLOTS).map_err(|_| Internal::TooLarge)?;
        if passed < args.len() && passed < slots {
            return Err(gap.into());
        }
        // A function read from a field is loaded before the arguments.
        let bare = self.member_field(callee);
        // FTEF-9.26: a method's object is read once, before the function a virtual method
        // loads from it, and the call makes it `self`; a method named bare is `this`'s.
        let (called, newself) = match (callee.typed.helper, bare) {
            (Some(this), Some((object, _))) => {
                let called = self.field_load(callee, gap)?;
                (called, Some((this, self.entity(object)?)))
            }
            (Some(this), None) if callee.kind == Kind::Expr(Expr::Member) && !computed => {
                let (called, object) = self.method(callee, gap)?;
                (called, Some((this, object)))
            }
            _ => {
                // FTEF-24.5: a member read through a pointer is loaded from it.
                let called = if computed || callee.kind == Kind::Expr(Expr::Member) {
                    self.value(callee)?
                } else if callee.kind == Kind::Expr(Expr::Prior) {
                    Name::Prior
                } else if bare.is_some() {
                    self.field_load(callee, gap)?
                } else {
                    self.place(callee).map_err(|stop| stop.within(gap))?
                };
                (called, None)
            }
        };
        let mut stores = Vec::with_capacity(args.len());
        let mut loads = Vec::new();
        let mut wides = Vec::new();
        let mut registers = [None; 2];
        // FTEF-32.25: the slot each argument starts at, a struct passed in pieces taking one
        // for each three of its words.
        let mut next_slot: usize = 0;
        for (at, &arg) in args.iter().enumerate() {
            let arg = self.node(arg)?;
            let slot = next_slot;
            next_slot = next_slot.saturating_add(1);
            // FTE-18.7: an argument left empty is its parameter's default, read where it is.
            if arg.kind == Kind::Expr(Expr::Empty) {
                let [(default, to, store)] =
                    defaults(index, callee, function, (at..at.saturating_add(1), slot))
                        .ok_or(gap)?[..]
                else {
                    return Err(gap.into());
                };
                match (slot < operands).then(|| registers.get_mut(slot)).flatten() {
                    Some(operand) => *operand = Some((default, self.copies.len())),
                    None => stores.push((default, self.copies.len(), to, store)),
                }
                continue;
            }
            // FTEF-32.24: `__out args do not actually need to pass anything`: not read, one slot
            // whatever its words, an operand of the call's written as none.
            if function.labels.0.get(at).map(|label| label.passing) == Some(Passing::Out) {
                if let Some(operand) = (slot < operands).then(|| registers.get_mut(slot)).flatten()
                {
                    *operand = Some((Name::Count(0), self.copies.len()));
                }
                continue;
            }
            // An argument of another basic type is converted first (FTEF-29.21), one cast to a
            // boolean compared with zero (FTEF-23.8); one past the parameters of a variadic
            // function is passed as it is.
            // An array named alone is passed as its address.
            let from = if self.array_head(self.unparenthesised(arg)?).is_some() {
                Etype::Pointer
            } else {
                arg.typed.etype.ok_or(gap)?
            };
            let to = match function.params.get(at) {
                Some(param) => index.etype(param).ok_or(gap)?,
                // FTEF-21.37: a float past the parameters a type passes as a double is cast
                // to one.
                None if from == Etype::Float && function.varargs == VarargFloats::Doubles => {
                    Etype::Double
                }
                None => from,
            };
            let store = match to {
                // FTEF-32.25: a struct or a union of up to three words is stored to its slot by
                // its size; one of more is copied in pieces, a slot for each three words, once
                // every argument is read.
                Etype::Struct | Etype::Union => {
                    // FTEF-6.34: a struct an entity's field holds is loaded in pieces, held back
                    // as a field's load is, each to its slot's word, which is not lowered.
                    if self.field_of(self.unparenthesised(arg)?, gap).is_ok() {
                        return Err(gap.into());
                    }
                    // Its layout is kept by the type as it is written, its parameter's.
                    let ty = function
                        .params
                        .get(at)
                        .or(arg.typed.ty.as_ref())
                        .ok_or(gap)?;
                    let words = self.shape_of(ty).ok_or(gap)?.words;
                    let target = self.context_target(arg);
                    match words {
                        VECTOR_WORDS => Op::StoreV,
                        PAIR_WORDS if target.valid(Op::StoreI64) => Op::StoreI64,
                        PAIR_WORDS => Op::StoreV,
                        1 => Op::StoreF,
                        _ => {
                            let value = self.value(arg)?;
                            if !matches!(value, Name::Def(..) | Name::Made(_)) {
                                return Err(gap.into());
                            }
                            let taken = usize::try_from(words.div_ceil(VECTOR_WORDS))
                                .map_err(|_| Internal::TooLarge)?;
                            next_slot = slot.saturating_add(taken);
                            wides.push((value, self.copies.len(), slot, (words, target)));
                            continue;
                        }
                    }
                }
                // FTE-18.9: a variant or a field of one takes three words, whatever is passed.
                _ if function
                    .params
                    .get(at)
                    .is_some_and(Type::is_variant_parameter) =>
                {
                    Op::StoreV
                }
                // FTEF-32.27: two words by `OP_STORE_I64` where the target has it, else
                // `OP_STORE_V`.
                Etype::Int64 | Etype::Uint64 | Etype::Double => {
                    if self.context_target(arg).valid(Op::StoreI64) {
                        Op::StoreI64
                    } else {
                        Op::StoreV
                    }
                }
                _ => slot_store(to).ok_or(gap)?,
            };
            let register = (slot < operands).then_some(slot);
            let slot = u8::try_from(slot).map_err(|_| Internal::TooLarge)?;
            // FTE-18.11: a field read as an argument, in parentheses or not, is loaded once
            // every argument is read: to its slot by its size, or as the field's own load to
            // a value an operand names.
            let arg = self.unparenthesised(arg)?;
            // FTEF-32.20, FTEF-32.28: one whose type is not the parameter's is loaded where it
            // is read, by its own type's load, and its value converted.
            let same = from == to
                && function
                    .params
                    .get(at)
                    .is_none_or(|param| self.same_type(arg.typed.ty.as_ref(), param));
            if same && self.is_field(arg)? {
                let (entity, field) = self.field_place(arg, Gap::Expr(Expr::Member))?;
                let load = BodyStatement {
                    a: Some(entity),
                    b: Some(field),
                    ..BodyStatement::bare(field_load_op(arg.typed.etype).ok_or(gap)?)
                };
                loads.push((load, self.copies.len(), (slot, register)));
                continue;
            }
            let value = self.value(arg)?;
            // FTEF-32.29: an element's is loaded as a field is: the load its reading made last,
            // into a temporary.
            let referenced = matches!(arg.kind, Kind::Expr(Expr::Index | Expr::Member))
                || self.array_head(arg).is_some();
            let held = self.body.statements.last().copied().filter(|last| {
                referenced
                    && held_load(last.op)
                    && matches!(value, Name::Made(_))
                    && last.c == Some(value)
            });
            if let Some(load) = held {
                if from != to {
                    return Err(gap.into());
                }
                self.body.statements.pop();
                loads.push((load, self.copies.len(), (slot, register)));
                continue;
            }
            let value = self.converted(arg, arg, value, to, gap)?.0;
            match register.and_then(|register| registers.get_mut(register)) {
                Some(operand) => *operand = Some((value, self.copies.len())),
                None => stores.push((value, self.copies.len(), slot, store)),
            }
        }
        // The parameters after the arguments take their defaults, to the slots the call passes
        // past the arguments', a struct's in pieces among them. The call counts at most the
        // engine's slots (FTE-18.6): none follows where no parameter is left, and a count of all
        // of them is every one left only when they all fit.
        let left = function.params.len().saturating_sub(args.len());
        let defaulted = match passed.checked_sub(next_slot) {
            _ if left == 0 => 0,
            Some(defaulted) if passed < slots || next_slot.saturating_add(left) <= slots => {
                defaulted
            }
            _ => return Err(gap.into()),
        };
        let after = defaults(
            index,
            callee,
            function,
            (args.len()..args.len().saturating_add(defaulted), next_slot),
        )
        .ok_or(gap)?;
        let after_count = after.len();
        // FTEF-9.26: `self` kept and the object made `self` before the arguments are passed,
        // an argument that names `self` the kept one.
        let kept = newself.map(|(this, object)| {
            let kept = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(Name::Def(this, 0)),
                b: Some(kept),
                ..BodyStatement::bare(Op::StoreEnt)
            });
            self.push(BodyStatement {
                a: Some(object),
                b: Some(Name::Def(this, 0)),
                ..BodyStatement::bare(Op::StoreEnt)
            });
            (this, kept)
        });
        let unswapped = |name: Name| match kept {
            Some((this, kept)) if name == Name::Def(this, 0) => kept,
            _ => name,
        };
        let mut operand = [None; 2];
        // FTE-18.11: a register's is the argument's own load, a slot's by its size.
        for (load, mark, (slot, register)) in loads.iter().copied() {
            let from = load.a.map(|from| unswapped(self.renamed(from, mark)));
            let (op, to) = match register.and_then(|register| operand.get_mut(register)) {
                Some(operand) => {
                    let made = Name::Made(self.next());
                    *operand = Some(made);
                    (load.op, made)
                }
                None => (slot_load(load.op), Name::Parameter(slot)),
            };
            self.push(BodyStatement {
                op,
                a: from,
                c: Some(to),
                ..load
            });
        }
        // FTEF-32.25: a struct in pieces is copied before the other arguments are stored, by the
        // widest store the target has for each piece, to the words of its slots: of a slot that
        // is one of the call's operands, to a value of its own, made at its first piece, which
        // the operand names.
        for &(value, mark, slot, (words, target)) in &wides {
            let value = unswapped(self.renamed(value, mark));
            self.wide_pieces(value, (slot, operands), (words, target), &mut operand)?;
        }
        // FTE-18.12: only the first store can fold, into the statement that made its value,
        // and none after a field's load or a struct's pieces.
        let mut first = loads.is_empty() && wides.is_empty();
        for (value, mark, slot, store) in stores {
            let value = unswapped(self.renamed(value, mark));
            let to = Some(Name::Parameter(slot));
            if first && let Some(made) = self.made_last_temporary(value) {
                made.c = to;
            } else {
                self.push(BodyStatement {
                    a: Some(value),
                    b: to,
                    ..BodyStatement::bare(store)
                });
            }
            first = false;
        }
        for (default, slot, store) in after {
            match operand
                .get_mut(usize::from(slot))
                .filter(|_| usize::from(slot) < operands)
            {
                Some(operand) => *operand = Some(default),
                None => self.push(BodyStatement {
                    a: Some(default),
                    b: Some(Name::Parameter(slot)),
                    ..BodyStatement::bare(store)
                }),
            }
        }
        // An operand read where it is names a call's value it reads, which is not copied.
        for (operand, register) in operand.iter_mut().zip(registers) {
            if let Some((value, mark)) = register {
                *operand = Some(unswapped(self.renamed(value, mark)));
            }
        }
        // FTEF-32.35: a function with `...NAME` is passed its arguments' count, defaults
        // included, in `__va_count`, once every argument is stored.
        if function.count == VarargCount::Counted {
            let count = u16::try_from(args.len().saturating_add(after_count))
                .map_err(|_| Internal::TooLarge)?;
            self.push(BodyStatement {
                a: Some(float_immediate(f32::from(count))),
                b: Some(Name::VaCount),
                ..BodyStatement::bare(Op::StoreF)
            });
        }
        if operand.contains(&Some(Name::Return)) {
            self.live = None;
        }
        self.clobber();
        let [b, c] = operand;
        self.push(BodyStatement {
            a: Some(called),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        // `self` restored from where it was kept.
        if let Some((this, kept)) = kept {
            self.push(BodyStatement {
                a: Some(kept),
                b: Some(Name::Def(this, 0)),
                ..BodyStatement::bare(Op::StoreEnt)
            });
        }
        self.store_back(function, args, gap)?;
        self.live = returned;
        Ok(Name::Return)
    }

    /// FTEF-32.24: each `__out` and `__inout` argument of a call of `function` stored back after
    /// it from its parameter's slot (`QCC_StoreSRefToRef(arglist[i], d, false, false)`), a slot
    /// for each three words of the parameters before it (`parm += (func.cast->params[i].type->
    /// size+2)/3`): to an entity's field by its store, to a definition or an element at a
    /// constant index by its type's store; one of more than a vector's words a piece from each
    /// slot's words to the definition's (FTEF-32.25). Any other place is not covered yet.
    fn store_back(&mut self, function: &FunctionType, args: &[NodeId], gap: Gap) -> Lowered<()> {
        let mut slot: u32 = 0;
        for (at, (param, label)) in function
            .params
            .iter()
            .zip(function.labels.0.iter())
            .enumerate()
        {
            let held = slot;
            let words = self.element_words(Some(param)).ok_or(gap)?;
            slot = slot.saturating_add(
                words
                    .saturating_add(2)
                    .checked_div(VECTOR_WORDS)
                    .unwrap_or(1),
            );
            let Some(&arg) = args.get(at).filter(|_| label.passing.comes_back()) else {
                continue;
            };
            if slot > ENGINE_SLOTS {
                return Err(gap.into());
            }
            let target = self.unparenthesised(self.node(arg)?)?;
            let first = u8::try_from(held).map_err(|_| Internal::TooLarge)?;
            let etype = self.function.index.etype(param).ok_or(gap)?;
            if words > VECTOR_WORDS || self.copied_by_size(param) {
                // A field's pieces go through `OP_ADDRESS` of each word, a definition's to it.
                let to = if self.is_field(target)? {
                    let (base, field) = self.field_of(target, gap)?;
                    Err((self.entity(base)?, field))
                } else {
                    Ok(self.struct_place(target)?)
                };
                for (op, word) in self.context_target(target).store_pieces(words) {
                    let from = first
                        .checked_add(
                            u8::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                                .map_err(|_| Internal::TooLarge)?,
                        )
                        .ok_or(Internal::TooLarge)?;
                    let piece =
                        Name::Parameter(from).word(word.checked_rem(VECTOR_WORDS).unwrap_or(0));
                    let (op, b) = match to {
                        Err((entity, field)) => {
                            let through = match op {
                                Op::StoreV => Op::StorepV,
                                Op::StoreI64 => Op::StorepI64,
                                _ => Op::StorepF,
                            };
                            (
                                through,
                                Some(self.made(Op::Address, entity, Name::Def(field, word))),
                            )
                        }
                        Ok(to) => (op, to.word(word)),
                    };
                    self.push(BodyStatement {
                        a: piece,
                        b,
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            let value = Name::Parameter(first);
            if self.is_field(target)? {
                let (entity, field) = self.field_place(target, gap)?;
                let through = etype.storep(&self.context_target(target));
                self.write_field(target, (entity, field), value, through);
                continue;
            }
            let place = self.update_place(target, gap)?;
            let store = stored_by(&self.context_target(target), etype).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(value),
                b: Some(place),
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTEF-27.26: `random` or `randomv` on a target with its opcode, `op` of its arguments,
    /// each of its own type, into a temporary; on a Hexen II format into `RETURN`, which is
    /// copied out first, as a call's value is ("hexen2 requires the output be def_ret").
    fn random(
        &mut self,
        (node, callee): (&Node, &Node),
        random: Random,
        args: &[NodeId],
        gap: Gap,
    ) -> Lowered<Name> {
        if args.len() != random.args {
            return Err(gap.into());
        }
        // A `randomv` records its opcode on a target that has none: `OP_RANDV0` decides.
        if random.of == SimpleType::Vector && !self.context_target(node).valid(Op::Randv0) {
            return self.randomv_call(callee, args, gap);
        }
        let mut read = [None; 2];
        for (slot, &arg) in read.iter_mut().zip(args) {
            *slot = Some(self.random_arg(node, self.node(arg)?, random.of, gap)?.0);
        }
        let format = self.context_target(node).format();
        let hexen2 = matches!(format, TargetFormat::Hexen2 | TargetFormat::Uhexen2);
        if hexen2 {
            self.clobber();
        }
        // The operands are named as they were read, before the clobber copied a call's value.
        let [a, b] = read;
        let made = if hexen2 {
            // `out = nullsref;`: the result operand is written as none.
            Name::Count(0)
        } else {
            Name::Made(self.next())
        };
        self.push(BodyStatement {
            a,
            b,
            c: Some(made),
            ..BodyStatement::bare(random.op)
        });
        if !hexen2 {
            return Ok(made);
        }
        self.live = Some(random.words);
        Ok(Name::Return)
    }

    /// FTEF-27.26: an argument of `random`, read and made a float as soon as it is
    /// (`QCC_SupplyConversion(e, ev_float, true)`); one of `randomv` is a vector as it is.
    fn random_arg(&mut self, at: &Node, arg: &Node, of: SimpleType, gap: Gap) -> Lowered<Val> {
        let value = (self.value(arg)?, arg.typed.constant);
        match (of, arg.typed.etype) {
            (SimpleType::Float, Some(Etype::Float)) | (SimpleType::Vector, Some(Etype::Vector)) => {
                Ok(value)
            }
            (SimpleType::Float, Some(_)) => self.converted(at, arg, value.0, Etype::Float, gap),
            _ => Err(gap.into()),
        }
    }

    /// FTEF-27.26: `random(scale)` and `random(low, high)` on a target with no `OP_RAND0`: the
    /// arguments, the call of the function, and its value scaled by `scale`, or by
    /// `high - low` with `low` then added.
    fn random_call(&mut self, callee: &Node, args: &[NodeId], gap: Gap) -> Lowered<Name> {
        let mut read = Vec::with_capacity(args.len());
        for &arg in args {
            read.push(self.random_arg(callee, self.node(arg)?, SimpleType::Float, gap)?);
        }
        let function = self.place(callee).map_err(|stop| stop.within(gap))?;
        self.clobber();
        self.push(BodyStatement {
            a: Some(function),
            ..BodyStatement::bare(Op::Call0)
        });
        match *read.as_slice() {
            [(scale, _)] => Ok(self.made(Op::MulF, Name::Return, scale)),
            [low, high] => {
                // `high - low` folds only when both are constants.
                let range = match (high, low) {
                    ((_, Some(_)), (_, Some(_))) => {
                        self.emit(callee, None, Op::SubF, high, Some(low), gap)?.0
                    }
                    _ => self.made(Op::SubF, high.0, low.0),
                };
                let scaled = self.made(Op::MulF, Name::Return, range);
                Ok(self.made(Op::AddF, scaled, low.0))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-27.26: `randomv()`, `randomv(scale)` and `randomv(low, high)` on a target with no
    /// `OP_RANDV0`: the arguments, `high - low` for two, then the function called three times,
    /// each value written to a word of `RETURN`, the last word first, multiplied by that word
    /// of the scale; `low` then added. The arguments are named as they were read.
    fn randomv_call(&mut self, callee: &Node, args: &[NodeId], gap: Gap) -> Lowered<Name> {
        let vector = Some(Type::Simple(SimpleType::Vector));
        let mut read = Vec::with_capacity(args.len());
        for &arg in args {
            let arg = self.node(arg)?;
            if arg.typed.ty != vector {
                return Err(gap.into());
            }
            read.push((self.value(arg)?, arg.typed.constant));
        }
        let function = self.place(callee).map_err(|stop| stop.within(gap))?;
        let (low, scale) = match *read.as_slice() {
            [] => (None, None),
            [(scale, _)] => (None, Some(scale)),
            [low, high] => {
                // `high - low` folds only when both are constants.
                let range = match (high, low) {
                    ((_, Some(_)), (_, Some(_))) => {
                        self.emit(callee, None, Op::SubV, high, Some(low), gap)?.0
                    }
                    _ => self.made(Op::SubV, high.0, low.0),
                };
                (Some(low.0), Some(range))
            }
            _ => return Err(gap.into()),
        };
        self.clobber();
        for word in (0..VECTOR_WORDS).rev() {
            self.push(BodyStatement {
                a: Some(function),
                ..BodyStatement::bare(Op::Call0)
            });
            let to = Name::Return.word(word);
            match scale {
                Some(scale) => self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: scale.word(word),
                    c: to,
                    ..BodyStatement::bare(Op::MulF)
                }),
                None if word > 0 => self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: to,
                    ..BodyStatement::bare(Op::StoreF)
                }),
                None => {}
            }
        }
        let Some(low) = low else {
            self.live = Some(VECTOR_WORDS);
            return Ok(Name::Return);
        };
        Ok(self.made(Op::AddV, Name::Return, low))
    }

    /// A definition a store names: a name of a definition that is no array.
    fn place(&self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Name) => {
                let def = node.typed.def.ok_or(Gap::Store)?;
                let index = self.function.index;
                // FTEF-19.69: an unknown name's stand-in, an error, names nothing to read.
                // FTEF-21.30: under `brokenarray` an array named alone is its first element.
                let head = index.array_len(def).is_some() && !self.broken_array(node);
                if head || index.stands_in_for_unknown(def) {
                    return Err(Gap::Store.into());
                }
                Ok(Name::Def(def, 0))
            }
            Kind::Expr(Expr::Paren) => {
                let inner = self.only_child(node)?;
                self.place(inner)
            }
            _ => Err(Gap::Store.into()),
        }
    }

    /// The array `node` names alone, its head, outside `brokenarray` (FTEF-21.30).
    fn array_head(&self, node: &Node) -> Option<DefId> {
        let def = node.typed.def?;
        (node.kind == Kind::Expr(Expr::Name)
            && self.function.index.array_len(def).is_some()
            && !self.broken_array(node))
        .then_some(def)
    }

    /// FTEF-21.30: whether `brokenarray` is on at `node`, which makes an array named alone its
    /// first element.
    fn broken_array(&self, node: &Node) -> bool {
        self.tree
            .context()
            .flags_at(node.span.start)
            .has(FteFlag::Brokenarrays)
    }

    /// What an operand that needs no statement names: a definition, or a literal's immediate
    /// or string.
    fn operand(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        match expr {
            // FTEF-14.81: `__FUNC__` names no definition but the function's name, a string.
            Expr::Name if node.typed.string.is_some() => self.literal(node),
            // FTEF-19.80: `nil` names no definition but the constant 0.
            Expr::Name if node.typed.def.is_none() && node.typed.constant.is_some() => {
                self.literal(node)
            }
            // FTEF-31.4: an array named alone is its address, `OP_GLOBALADDRESS` of it.
            Expr::Name if let Some(def) = self.array_head(node) => {
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(Name::Def(def, 0)),
                    c: Some(made),
                    ..BodyStatement::bare(Op::Globaladdress)
                });
                Ok(made)
            }
            Expr::Name => self
                .place(node)
                .map_err(|stop| stop.within(Gap::Expr(expr))),
            Expr::Literal => self.literal(node),
            Expr::Paren => {
                let inner = self.only_child(node)?;
                self.operand(inner)
            }
            _ => Err(Gap::Expr(expr).into()),
        }
    }

    /// An element of an entity's vector field: its component's field (QC-11.7, FTEF-31.26), or
    /// `None` when the base is no vector field.
    fn vector_field_element(
        &mut self,
        node: &Node,
        (base, index): (&Node, &Node),
        gap: Gap,
    ) -> Lowered<Option<Name>> {
        let vector = Some(Type::Simple(SimpleType::Vector));
        // QC-11.7: an entity's vector field at a constant index is its component's field, loaded;
        // FTEF-31.33: an array of vector fields is indexed by its elements.
        let array = base
            .typed
            .def
            .is_some_and(|def| self.function.index.array_len(def).is_some());
        let field = !array && self.is_field(base)?;
        if let (true, true, Some(constant)) = (field, base.typed.ty == vector, index.typed.constant)
        {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            let (entity, field) = self.field_of(base, gap)?;
            let component = self.function.index.component(field, at).ok_or(gap)?;
            let entity = self.entity(entity)?;
            return Ok(Some(self.made(Op::LoadF, entity, Name::Def(component, 0))));
        }
        // FTEF-31.26: at an index that is no constant the component's field is loaded from the
        // vector field's own, as an array of fields' is, and read through the entity.
        if field
            && base.typed.ty == vector
            && index.typed.constant.is_none()
            && self.context_target(node).valid(Op::LoadaFld)
            && self.member_element(node)?.is_none()
        {
            let (entity, field) = self.field_of(base, gap)?;
            let entity = self.entity(entity)?;
            let mut word = IndexWord::of(index.typed.etype).ok_or(gap)?;
            let mut at = self.value(index)?;
            if self.checks_bounds(node) {
                at = self.integer(at, &mut word);
                self.push(BodyStatement {
                    a: Some(at),
                    b: Some(Name::Count(VECTOR_WORDS)),
                    ..BodyStatement::bare(Op::Boundcheck)
                });
            }
            let at = self.integer(at, &mut word);
            let component = self.made(Op::LoadaFld, Name::Def(field, 0), at);
            return Ok(Some(self.made(Op::LoadF, entity, component)));
        }
        // FTEF-31.26: on a target without `OP_LOADA_FLD`, the component's field from the vector
        // field's getter, `ArrayGet*NAME`, as an array of fields' is (FTEF-19.78).
        if field && base.typed.ty == vector && index.typed.constant.is_none() {
            let (entity, field) = self.field_of(base, gap)?;
            let entity = self.entity(entity)?;
            if entity == Name::Return || index.typed.ty != Some(Type::Simple(SimpleType::Float)) {
                return Err(gap.into());
            }
            let at = self.value(index)?;
            let component = self.getter_call(
                node,
                Name::ArrayGet(field),
                (at, ArrayOf::Words),
                IndexRead::Once,
            );
            return Ok(Some(self.made(Op::LoadF, entity, component)));
        }
        Ok(None)
    }

    /// FTEF-31.2: `a[i]` of a constant index, the element of the array or the vector `a` it
    /// names, a word for each word before it; a vector array's index is scaled by 3 as a
    /// constant, made where it is. An index that is no constant, and an element of anything
    /// else, are not covered yet.
    fn element(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let [base, index] = node.children.as_slice() else {
            return Err(gap.into());
        };
        if let Some(read) = self.packed_read(node, gap)? {
            return Ok(read);
        }
        if self.element_component_by_functions(node)? {
            return Err(gap.into());
        }
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        // FTEF-31.40: an element of an array of 8- or 16-bit integers at an index that is no
        // constant is read through its address.
        if index.typed.constant.is_none()
            && self.context_target(node).valid(Op::Globaladdress)
            && let Some(narrow) = self.narrow(node)
            && let Some(address) = self.narrow_address(node, gap)?
        {
            return self.narrow_load(node, narrow, (address, None), gap);
        }
        if let Some(read) = self.vector_field_element(node, (base, index), gap)? {
            return Ok(read);
        }
        let vector = Some(Type::Simple(SimpleType::Vector));
        // FTEF-26.13: a constant vector's element is a constant word of it, once the vector's
        // and the index's own statements are emitted.
        if let (Some(vector), Some(constant)) = (base.typed.constant, index.typed.constant) {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            self.value(base)?;
            self.value(index)?;
            return self.constant_word(vector, at, gap);
        }
        // FTEF-31.27: a vector value at a constant index, a call's or a statement's, is that
        // word of the return global or of the temporary.
        if !matches!(
            base.kind,
            Kind::Expr(Expr::Index | Expr::Name | Expr::Member)
        ) && base.typed.ty == vector
            && let Some(constant) = index.typed.constant
        {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            let value = self.value(base)?;
            return value.word(at).ok_or_else(|| gap.into());
        }
        if index.typed.constant.is_some()
            && let Some(entity) = self.field_rooted(node)?
        {
            return self.rooted_load(node, entity, gap);
        }
        // FTEF-31.33: an element of an entity's array of fields.
        if self.member_element(node)?.is_some() {
            return self.loaded(node, gap);
        }
        // FTEF-31.34: an element of a struct field's member array at an index that is no
        // constant.
        if let Some(entity) = self.field_rooted(node)? {
            return self.rooted_load(node, entity, gap);
        }
        // FTEF-31.32, FTEF-31.47: an element of a struct's member array, or of an element, at
        // an index that is no constant, is read at the definition's words.
        let chained = base.kind == Kind::Expr(Expr::Index)
            || (base.kind == Kind::Expr(Expr::Member) && self.of_struct(base)?);
        if chained && self.indexed_by_value(node)? {
            let target = self.context_target(node);
            return if target.valid(Op::LoadaF) {
                self.loaded(node, gap)
            } else if target.valid(Op::GloadF) {
                self.global_loaded(node, gap)
            } else {
                // FTEF-19.78: else by the array's getter, at the chain's index in words.
                let def = self.root_def(node).ok_or(gap)?;
                let index = self.node(*node.children.get(1).ok_or(gap)?)?;
                self.array_get(node, def, index)
            };
        }
        // FTEF-31.32: an element of an element, every index a constant, is the definition's
        // word the chain reaches.
        if base.kind == Kind::Expr(Expr::Index)
            && base.typed.ty != Some(Type::Simple(SimpleType::Vector))
            && let (def, None, word) = self.path(node, gap)?
        {
            return Ok(Name::Def(def, word));
        }
        // The base is read before the index.
        let inner = match base.kind {
            Kind::Expr(Expr::Index) => Some(self.element(base)?),
            Kind::Expr(Expr::Name) => None,
            Kind::Expr(Expr::Member) if self.of_struct(base)? => {
                return match self.path(node, gap)? {
                    (def, None, word) => Ok(Name::Def(def, word)),
                    (_, Some(_), _) => Err(gap.into()),
                };
            }
            _ => return Err(gap.into()),
        };
        let Some(constant) = index.typed.constant else {
            let target = self.context_target(node);
            let def = base.typed.def.filter(|_| inner.is_none()).ok_or(gap)?;
            return if target.valid(Op::LoadaF) {
                self.loaded(node, gap)
            } else if target.valid(Op::GloadF) {
                self.global_loaded(node, gap)
            } else if target.valid(Op::FetchGblF) && self.prefixed(def) {
                self.fetched(node, gap)
            } else {
                self.array_get(node, def, index)
            };
        };
        self.value(index)?;
        // A vector's word, of a vector or of a vector array's element, or an array's element.
        let (def, offset, array) = match (inner, base.typed.def) {
            (Some(Name::Def(def, offset)), _) if base.typed.ty == vector => (def, offset, false),
            (None, Some(def)) => match self.function.index.array_len(def) {
                Some(_) => (def, 0, true),
                None if base.typed.ty == vector => (def, 0, false),
                None => return Err(gap.into()),
            },
            _ => return Err(gap.into()),
        };
        if !array {
            let at = element_index(constant, VECTOR_WORDS).ok_or(gap)?;
            if let (None, Some(vector)) = (inner, base.typed.constant) {
                return self.constant_word(vector, at, gap);
            }
            return Ok(Name::Def(def, offset.saturating_add(at)));
        }
        if base.typed.constant.is_some() {
            return Err(gap.into());
        }
        // FTE-13.6: an index outside the array is its word as FTEQCC reads it, which the
        // writer refuses.
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let words = self.element_words(self.element_type(node)).ok_or(gap)?;
        if words > 1 {
            // The index scaled by `OP_MUL_F` of the element's words, which folds.
            let size = Constant::float(f32::from(u16::try_from(words).map_err(|_| gap)?));
            if constant.const_type() != ConstType::Float {
                return Err(gap.into());
            }
            if let Some(Folded::Constant(scaled)) =
                fold(Op::MulF, Some(constant), Some(size), &mut Vec::new())
            {
                let made = Name::Immediate(scaled.immediate().ok_or(gap)?);
                let at = self.next();
                self.body.effects.push((at, Effect::Make(made)));
            }
        }
        Ok(Name::Def(def, at.wrapping_mul(words)))
    }

    /// FTEF-31.7: the words an array's element of type `ty` takes, `t->size`: a vector's 3, a
    /// struct's or a union's as it is laid out, and a word for any other type covered; `None`
    /// for one not covered yet.
    fn element_words(&self, ty: Option<&Type>) -> Option<u32> {
        match ty? {
            Type::Simple(SimpleType::Vector) => Some(VECTOR_WORDS),
            Type::Simple(SimpleType::Float | SimpleType::String | SimpleType::Entity)
            | Type::Field(_)
            | Type::Function(_)
            | Type::Pointer(_) => Some(1),
            ty if ty.fteqcc_scalar() == Some(CScalar::Integer) => Some(1),
            // FTEF-6.53: an 8- or 16-bit value is packed by its bits, not covered yet.
            ty if matches!(
                self.function.index.alias(ty).unwrap_or(ty).fteqcc_scalar(),
                Some(CScalar::Int8 | CScalar::Uint8 | CScalar::Int16 | CScalar::Uint16)
            ) =>
            {
                None
            }
            ty => match self.function.index.etype(ty)? {
                // FTEF-6.54: one of 8- and 16-bit members keeps its words too.
                Etype::Struct | Etype::Union => self
                    .function
                    .index
                    .struct_shape(ty)
                    .map(|shape| shape.words),
                Etype::Void => None,
                etype => Some(etype.words()),
            },
        }
    }

    /// The layout of the struct or union `ty` when it has bits of its own, of 8- and 16-bit
    /// members, which is read and stored by its bits (FTEF-6.53); `None` for any other type.
    fn narrow_shape(&self, ty: Option<&Type>) -> Option<&StructShape> {
        self.function
            .index
            .struct_shape(ty?)
            .filter(|shape| shape.bits != 0)
    }

    /// The layout of the struct or union `ty` as it is written, when the model lays it out in
    /// whole words.
    fn shape_of(&self, ty: &Type) -> Option<&StructShape> {
        self.function
            .index
            .struct_shape(ty)
            .filter(|shape| shape.bits == 0)
    }

    /// The type of `element`, a definition or an element of an array a definition names, as
    /// the definition is written: the type a struct's or a union's layout is kept by.
    fn element_type<'a>(&'a self, element: &'a Node) -> Option<&'a Type> {
        let named = match element.kind {
            Kind::Expr(Expr::Name) => element,
            Kind::Expr(Expr::Index) => match self.node(*element.children.first()?).ok()? {
                base if base.kind == Kind::Expr(Expr::Name) => base,
                _ => return element.typed.ty.as_ref(),
            },
            _ => return element.typed.ty.as_ref(),
        };
        let ty = &self.function.index.def(named.typed.def?)?.ty;
        // FTEF-31.33: a class's member array is an array of fields, of the type each holds.
        match ty {
            Type::Field(held) if self.member_field(named).is_some() => Some(held),
            ty => Some(ty),
        }
    }

    /// FTEF-6.19: the word of the member `node` selects of the struct or union its child, a
    /// definition or an array's element, is, by the member's name: a union's members all at
    /// its start; a vector's component by its name. `None` for a member array, and
    /// for a bitfield or a narrow integer, which the layout leaves out.
    fn member_word(&self, node: &Node, of: &Node) -> Option<u32> {
        let name = node.typed.member.as_deref()?;
        // FTEF-24.2: a vector's component, of a definition or an element, is its word by the
        // selector's name.
        if of.typed.etype == Some(Etype::Vector) && of.typed.constant.is_none() {
            return vector_component(name);
        }
        let shape = self.shape_of(self.element_type(of)?)?;
        // FTEF-6.38: an anonymous member's members are the struct's own.
        let member = shape
            .members
            .iter()
            .chain(&shape.reached)
            .find(|member| member.name == name && member.elements.is_none())?;
        Some(member.word)
    }

    /// FTEF-31.24, FTEF-31.7, FTEF-6.19, FTEF-31.32: the array and the word index of `a[i]`,
    /// `a[i].m` or `s.m[i]`, an element at an index that is no constant, or a member of one, on
    /// a target that reads and stores arrays by opcodes: [`Self::path`] with its one index.
    fn indexed(&mut self, node: &Node, gap: Gap) -> Lowered<(DefId, Name, IndexWord)> {
        match self.path(node, gap)? {
            (def, Some((at, word)), _) => Ok((def, at, word)),
            (_, None, _) => Err(gap.into()),
        }
    }

    /// FTEF-31.24, FTEF-31.7, FTEF-6.19, FTEF-31.32: the definition `node` is in, a chain of
    /// elements and struct members from a definition, with the index of its one element at an
    /// index that is no constant and the words before it. The index is made an integer and
    /// checked against its array's length by `OP_BOUNDCHECK` when the target has it and
    /// `boundchecks` is on; scaled by the element's words when more than one, `OP_MUL_F` of a
    /// float and `OP_MUL_I` of an integer; then the words before it added at once, and each
    /// member's and constant element's after it in turn, `OP_ADD_I` of an integer when the
    /// target has it, else `OP_ADD_F` of a float. The index is a float or an integer as the
    /// last step left it. With no such index, the words of the whole chain.
    fn path(&mut self, node: &Node, gap: Gap) -> Lowered<(DefId, Option<Element>, u32)> {
        self.path_from(node, Root::Definition, gap)
    }

    /// FTEF-31.33, FTEF-6.34: [`Self::path`] of a chain that may start at an entity's field:
    /// the field, the index and the words, as the field's words are counted.
    fn field_path(&mut self, node: &Node, gap: Gap) -> Lowered<(DefId, Option<Element>, u32)> {
        self.path_from(node, Root::Field, gap)
    }

    /// [`Self::path`] of a chain starting at `root`; one that starts at a field where a
    /// definition is read is `gap`.
    fn path_from(
        &mut self,
        node: &Node,
        root: Root,
        gap: Gap,
    ) -> Lowered<(DefId, Option<Element>, u32)> {
        let mut steps = Vec::new();
        let mut at = self.unparenthesised(node)?;
        let def = loop {
            match at.kind {
                Kind::Expr(Expr::Name) => {
                    break at
                        .typed
                        .def
                        .filter(|_| at.typed.constant.is_none())
                        .ok_or(gap)?;
                }
                // FTEF-31.33: an entity's array of fields is the field's.
                Kind::Expr(Expr::Member) if !self.of_struct(at)? => {
                    if root == Root::Definition {
                        return Err(gap.into());
                    }
                    break self.field_of(at, gap)?.1;
                }
                Kind::Expr(Expr::Member) => {
                    steps.push(at);
                    at = self.unparenthesised(self.only_child(at)?)?;
                }
                Kind::Expr(Expr::Index) => {
                    steps.push(at);
                    let base = at.children.first().ok_or(gap)?;
                    at = self.unparenthesised(self.node(*base)?)?;
                }
                _ => return Err(gap.into()),
            }
        };
        let mut ty = self.function.index.def(def).ok_or(gap)?.ty.clone();
        // An entity's field holds its element's type.
        if at.kind == Kind::Expr(Expr::Member)
            && let Type::Field(held) = ty
        {
            ty = std::rc::Rc::unwrap_or_clone(held);
        }
        let mut length = self.function.index.array_len(def);
        let mut before: u32 = 0;
        let mut index: Option<(Name, IndexWord)> = None;
        let target = self.context_target(node);
        // Whether the step before was a struct's member array, which a constant index counts
        // from the definition's start (FTEF-6.49).
        let mut member_array = false;
        for step in steps.into_iter().rev() {
            let after_member_array = std::mem::take(&mut member_array);
            let (word, held, elements) = if step.kind == Kind::Expr(Expr::Member) {
                let name = step.typed.member.as_deref().ok_or(gap)?;
                if ty == Type::Simple(SimpleType::Vector) {
                    // FTEF-31.47: a vector element's component is a word at the index only
                    // where the target indexes words; elsewhere the vector is read whole.
                    if index.is_some() && !target.indexes_words() {
                        return Err(gap.into());
                    }
                    let word = vector_component(name).ok_or(gap)?;
                    (word, Type::Simple(SimpleType::Float), None)
                } else {
                    let shape = self.shape_of(&ty).ok_or(gap)?;
                    let member = shape.member(name).ok_or(gap)?;
                    member_array = member.elements.is_some();
                    (member.word, member.ty.clone(), member.elements)
                }
            } else {
                let [_, element] = step.children.as_slice() else {
                    return Err(gap.into());
                };
                let element = self.node(*element)?;
                // FTEF-5.2: an array type, a row of a later dimension, is indexed by its one
                // member's elements.
                if length.is_none()
                    && let Some(member) = self
                        .function
                        .index
                        .struct_shape(&ty)
                        .and_then(StructShape::array_member)
                {
                    length = member.elements;
                    ty = member.ty.clone();
                }
                // FTEF-31.47: a vector that is no array is indexed by its components.
                let component = length.is_none() && ty == Type::Simple(SimpleType::Vector);
                if component {
                    ty = Type::Simple(SimpleType::Float);
                    length = Some(VECTOR_WORDS);
                }
                let count = length.ok_or(gap)?;
                let words = self.element_words(Some(&ty)).ok_or(gap)?;
                if let Some(constant) = element.typed.constant {
                    let at = element_index(constant, count).ok_or(gap)?;
                    if after_member_array && root == Root::Definition && index.is_none() {
                        self.member_array_constant(node, constant, words, before, gap)?;
                    }
                    if index.is_some() && target.valid(Op::AddI) {
                        self.scaled_constant_index(constant, at, words, gap)?;
                    }
                    (at.saturating_mul(words), ty.clone(), None)
                } else {
                    let mut word = IndexWord::of(element.typed.etype).ok_or(gap)?;
                    let mut at = self.value(element)?;
                    if self.checks_bounds(node) {
                        at = self.integer(at, &mut word);
                        self.push(BodyStatement {
                            a: Some(at),
                            b: Some(Name::Count(count)),
                            ..BodyStatement::bare(Op::Boundcheck)
                        });
                    }
                    if words > 1 {
                        at = match word {
                            IndexWord::Float => {
                                let words = f32::from(u16::try_from(words).map_err(|_| gap)?);
                                self.made(Op::MulF, at, float_immediate(words))
                            }
                            IndexWord::Integer => {
                                self.made(Op::MulI, at, int_immediate(words).ok_or(gap)?)
                            }
                        };
                    }
                    // FTEF-5.2: a later dimension's index, scaled, is added to the rows'.
                    if let Some((rows, rows_word)) = index.as_mut() {
                        let sum = if *rows_word == IndexWord::Float && word == IndexWord::Float {
                            self.made(Op::AddF, *rows, at)
                        } else if target.valid(Op::AddI) {
                            let lhs = self.integer(*rows, rows_word);
                            let rhs = self.integer(at, &mut word);
                            self.made(Op::AddI, lhs, rhs)
                        } else {
                            return Err(gap.into());
                        };
                        *rows = sum;
                        (0, ty.clone(), None)
                    } else {
                        // The words before the index are added to it at once, the first operand.
                        if before != 0 {
                            at = if target.valid(Op::AddI) {
                                let at = self.integer(at, &mut word);
                                self.made(Op::AddI, int_immediate(before).ok_or(gap)?, at)
                            } else {
                                let before = f32::from(u16::try_from(before).map_err(|_| gap)?);
                                self.made(Op::AddF, float_immediate(before), at)
                            };
                        }
                        index = Some((at, word));
                        (0, ty.clone(), None)
                    }
                }
            };
            ty = held;
            length = elements;
            match &mut index {
                None => before = before.saturating_add(word),
                Some((at, index_word)) if word != 0 => {
                    *at = self.add_word(node, *at, index_word, word, gap)?;
                }
                Some(_) => {}
            }
        }
        Ok((def, index, before))
    }

    /// FTEF-31.7: the constants FTEQCC makes for the constant index `constant`, element `at`,
    /// of an element of `words` words after an index that is no constant, where it adds
    /// integers: the index scaled to the words when they are not 1, folded, then made an
    /// integer, folded; each made where the next statement is. An integer index of one word
    /// makes none.
    fn scaled_constant_index(
        &mut self,
        constant: Constant,
        at: u32,
        words: u32,
        gap: Gap,
    ) -> Lowered<()> {
        let scaled = at.checked_mul(words).ok_or(gap)?;
        let float = constant.const_type() == ConstType::Float;
        let made = self.next();
        if float && words != 1 {
            let scaled = f32::from(u16::try_from(scaled).map_err(|_| gap)?);
            self.body
                .effects
                .push((made, Effect::Make(float_immediate(scaled))));
        }
        if float || words != 1 {
            let scaled = int_immediate(scaled).ok_or(gap)?;
            self.body.effects.push((made, Effect::Make(scaled)));
        }
        Ok(())
    }

    /// FTEF-6.49, FTEF-31.7: the constants FTEQCC makes for a struct's member array at the
    /// constant index `constant`: the index scaled to the element's `words` (`OP_MUL_F` of a
    /// float, else `OP_MUL_I` of it made an integer), then the member's word `start` added
    /// (`OP_ADD_F` of floats on a target with no `OP_ADD_I`, else `OP_ADD_I` of both made
    /// integers), each folded; the word itself is known.
    fn member_array_constant(
        &mut self,
        node: &Node,
        constant: Constant,
        words: u32,
        start: u32,
        gap: Gap,
    ) -> Lowered<()> {
        let mut at: Val = (
            Name::Immediate(constant.immediate().ok_or(gap)?),
            Some(constant),
        );
        let float = |at: &Val| at.1.is_some_and(|c| c.const_type() == ConstType::Float);
        if words > 1 {
            at = if float(&at) {
                let size = f32::from(u16::try_from(words).map_err(|_| gap)?);
                let size = (float_immediate(size), Some(Constant::float(size)));
                self.emit(node, None, Op::MulF, at, Some(size), gap)?
            } else {
                let size = int_value(words).ok_or(gap)?;
                self.emit(node, None, Op::MulI, at, Some(size), gap)?
            };
        }
        let int_target = self.context_target(node).valid(Op::AddI);
        if !int_target && float(&at) {
            let offset = f32::from(u16::try_from(start).map_err(|_| gap)?);
            let offset = (float_immediate(offset), Some(Constant::float(offset)));
            self.emit(node, None, Op::AddF, offset, Some(at), gap)?;
            return Ok(());
        }
        let offset = if int_target {
            int_value(start).ok_or(gap)?
        } else {
            let offset = f32::from(u16::try_from(start).map_err(|_| gap)?);
            let offset = (float_immediate(offset), Some(Constant::float(offset)));
            self.convert(node, offset, Etype::Float, Etype::Integer, gap)?
        };
        let from = if float(&at) {
            Etype::Float
        } else {
            Etype::Integer
        };
        let at = self.convert(node, at, from, Etype::Integer, gap)?;
        self.emit(node, None, Op::AddI, offset, Some(at), gap)?;
        Ok(())
    }

    /// The index `at` with `word` words added, `OP_ADD_I` of an integer when the target has it,
    /// else `OP_ADD_F` of a float (FTEF-6.19).
    fn add_word(
        &mut self,
        node: &Node,
        at: Name,
        index: &mut IndexWord,
        word: u32,
        gap: Gap,
    ) -> Lowered<Name> {
        if self.context_target(node).valid(Op::AddI) {
            let at = self.integer(at, index);
            let word = int_immediate(word).ok_or(gap)?;
            return Ok(self.add_integer(node, at, word));
        }
        // Only a target with no array opcodes has no `OP_ADD_I`, and its index is the float its
        // accessor takes.
        let word = f32::from(u16::try_from(word).map_err(|_| gap)?);
        Ok(self.made(Op::AddF, at, float_immediate(word)))
    }

    /// FTEF-31.24: whether an index read at `node` is checked by `OP_BOUNDCHECK`: where the
    /// target has it and `boundchecks` is on.
    fn checks_bounds(&self, node: &Node) -> bool {
        self.context_target(node).valid(Op::Boundcheck)
            && self
                .tree
                .context()
                .flags_at(node.span.start)
                .has(FteFlag::Boundchecks)
    }

    /// `OP_ADD_I` of `at` and `addend` at `node`; FTEF-27.24: when `at` is the temporary the
    /// statement before made by `OP_MUL_I` of a value and the word's size, 4, and the word's
    /// size is defined, that statement is dropped and the sum is `OP_ADD_PIW` of the addend and
    /// the value.
    fn add_integer(&mut self, node: &Node, at: Name, addend: Name) -> Name {
        let flags = self.tree.context().flags_at(node.span.start);
        let scaled = match self.body.statements.last() {
            Some(&BodyStatement {
                op: Op::MulI,
                a: Some(index @ (Name::Made(_) | Name::Def(..))),
                b,
                c: Some(c),
            }) if b == int_immediate(WORD_BYTES)
                && c == at
                && !flags.has(FteFlag::Undefwordsize) =>
            {
                Some(index)
            }
            _ => None,
        };
        let Some(index) = scaled else {
            return self.made(Op::AddI, at, addend);
        };
        self.body.statements.pop();
        self.made(Op::AddPiw, addend, index)
    }

    /// The index `at`, a float or an integer as `word` says, made an integer by
    /// `OP_CONV_FTOI` when it is a float (FTEF-31.19).
    fn integer(&mut self, at: Name, word: &mut IndexWord) -> Name {
        if *word == IndexWord::Integer {
            return at;
        }
        *word = IndexWord::Integer;
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(at),
            c: Some(made),
            ..BodyStatement::bare(Op::ConvFtoi)
        });
        made
    }

    /// FTEF-31.19: `a[i]` or `a[i].m` at an index that is no constant, on a target with
    /// `OP_LOADA_*`: [`Self::indexed`], the index made an integer, then the `OP_LOADA_*` of the
    /// element's type of the array at it into a temporary.
    fn loaded(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        if let Some(entity) = self.member_element(node)? {
            let (entity, field) = self.element_field(node, entity, gap)?;
            let load = field_load_op(node.typed.etype).ok_or(gap)?;
            let load = match emulation(load) {
                Emulation::Replaced(other) if !self.context_target(node).valid(load) => other,
                _ => load,
            };
            return Ok(self.made(load, entity, field));
        }
        let load = match node.typed.etype.ok_or(gap)? {
            Etype::Struct | Etype::Union => return self.loaded_block(node, gap),
            etype => array_load_op(etype).ok_or(gap)?,
        };
        let (def, at, mut word) = match self.path(node, gap)? {
            (def, Some((at, word)), _) => (def, at, word),
            // FTEF-31.32: a chain of constant elements and members is the definition's words.
            (def, None, word) => return Ok(Name::Def(def, word)),
        };
        let at = self.integer(at, &mut word);
        Ok(self.made(load, Name::Def(def, 0), at))
    }

    /// FTEF-31.19: a struct or a union at an index that is no constant read word by word into
    /// a block, `OP_LOADA_V` for each three words, `OP_LOADA_I64` for each two where the target
    /// has it and `OP_LOADA_I` for each word left, each of the array's word at the index.
    fn loaded_block(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let words = self
            .stored_words(node, node.typed.etype.ok_or(gap)?)?
            .ok_or(gap)?;
        let (def, Some((at, mut word)), _) = self.path(node, gap)? else {
            return Err(gap.into());
        };
        let at = self.integer(at, &mut word);
        let pairs = self.context_target(node).valid(Op::LoadaI64);
        // FTEF-31.43: a value one load reads is read into a block by that load, which an
        // assignment then makes in its target ([`Self::made_last`]).
        let one = match words {
            VECTOR_WORDS => Some(Op::LoadaV),
            2 if pairs => Some(Op::LoadaI64),
            1 => Some(Op::LoadaI),
            _ => None,
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        if let Some(op) = one {
            self.push(BodyStatement {
                op,
                a: Some(Name::Def(def, 0)),
                b: Some(at),
                c: Some(Name::MadeWord(block, 0)),
            });
            return Ok(Name::Made(block));
        }
        let mut piece: u32 = 0;
        while piece < words {
            let left = words.saturating_sub(piece);
            let (op, size) = if left >= VECTOR_WORDS {
                (Op::LoadaV, VECTOR_WORDS)
            } else if left >= 2 && pairs {
                (Op::LoadaI64, 2)
            } else {
                (Op::LoadaI, 1)
            };
            self.push(BodyStatement {
                op,
                a: Some(Name::Def(def, piece)),
                b: Some(at),
                c: Some(Name::MadeWord(block, piece)),
            });
            piece = piece.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// FTEF-31.33: the entity `node`, `a[i]` or `a[i].m` at an index that is no constant, is
    /// read through when `a` is an array of fields: a class's member array named bare in one of
    /// its member functions, `this`'s, or `e.a`, the entity `e`'s.
    fn member_element(&self, node: &Node) -> Lowered<Option<Entity<'t>>> {
        let element = match node.kind {
            Kind::Expr(Expr::Member) if Self::selected(node) => return Ok(None),
            // FTEF-24.1: a member of an element that is an entity is the element's field.
            Kind::Expr(Expr::Member) if !self.of_struct(node)? => return Ok(None),
            Kind::Expr(Expr::Member) => self.only_child(node)?,
            _ => node,
        };
        let (Kind::Expr(Expr::Index), [base, index]) = (element.kind, element.children.as_slice())
        else {
            return Ok(None);
        };
        if self.node(*index)?.typed.constant.is_some() {
            return Ok(None);
        }
        let base = self.node(*base)?;
        let (entity, field) = match self.member_field(base) {
            Some(bare @ (Entity::This(_), _)) => bare,
            _ => {
                if base.kind != Kind::Expr(Expr::Member) || self.of_struct(base)? {
                    return Ok(None);
                }
                let Ok(of) = self.field_of(base, Gap::Expr(Expr::Member)) else {
                    return Ok(None);
                };
                of
            }
        };
        Ok(self.function.index.array_len(field).map(|_| entity))
    }

    /// FTEF-31.33, FTEF-31.34: the entity and the field of a member array's element, or of its
    /// component, at an index that is no constant: the entity, its own load held past the
    /// field's index ([`Self::held_load`]), [`Self::indexed`], then `OP_LOADA_FLD` of the array
    /// at the index.
    fn element_field(
        &mut self,
        node: &Node,
        entity: Entity<'_>,
        gap: Gap,
    ) -> Lowered<(Name, Name)> {
        let entity = self.entity(entity)?;
        // FTEF-31.49: on a target with no `OP_LOADA_FLD` the field is the value of the array's
        // `ArrayGet*` at the index.
        if !self.context_target(node).valid(Op::LoadaFld) {
            let element = match node.kind {
                Kind::Expr(Expr::Member) => self.only_child(node)?,
                _ => node,
            };
            let [base, index] = element.children.as_slice() else {
                return Err(gap.into());
            };
            let (base, index) = (self.index_base(*base)?, self.node(*index)?);
            let (_, array) = self.field_of(base, gap)?;
            let mark = self.copies.len();
            let field = self.array_get(element, array, index)?;
            return Ok((self.renamed(entity, mark), field));
        }
        let held = self.held_load(entity);
        let (def, Some((at, mut word)), _) = self.field_path(node, gap)? else {
            return Err(gap.into());
        };
        let at = self.integer(at, &mut word);
        let entity = self.push_held(held, entity);
        Ok((entity, self.made(Op::LoadaFld, Name::Def(def, 0), at)))
    }

    /// FTEF-31.46: `a[i]` at an index that is no constant on DarkPlaces' target, with
    /// `OP_GLOAD_*` and no `OP_LOADA_*`: the index made an integer, added by `OP_ADD_I` to the
    /// number of the array's first global, then the `OP_GLOAD_*` of the element's type of
    /// that global. A value of more words than a vector's, or a member of an element, is not
    /// covered yet.
    fn global_loaded(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let etype = node.typed.etype.ok_or(gap)?;
        let load = match etype {
            Etype::Variant
            | Etype::Struct
            | Etype::Union
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double => None,
            etype => Some(global_load_op(etype).ok_or(gap)?),
        };
        if node.kind != Kind::Expr(Expr::Index) {
            return Err(gap.into());
        }
        let (def, at, mut word) = self.indexed(node, gap)?;
        let at = self.integer(at, &mut word);
        let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
        if let Some(load) = load {
            return Ok(self.made_from(load, number));
        }
        // FTEF-31.46: a value of other words is read into a block, `OP_GLOAD_V` for each three
        // and `OP_GLOAD_I` for each word left, the number moved on after each, the last
        // included.
        let words = match etype {
            Etype::Struct | Etype::Union => {
                let ty = self.element_type(node).ok_or(gap)?;
                self.shape_of(ty).ok_or(gap)?.words
            }
            other => other.words(),
        };
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut global = number;
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                (Op::GloadV, VECTOR_WORDS)
            } else {
                (Op::GloadI, 1)
            };
            self.push(BodyStatement {
                a: Some(global),
                c: Some(Name::MadeWord(block, at)),
                ..BodyStatement::bare(op)
            });
            global = self.made(Op::AddI, global, int_immediate(size).ok_or(gap)?);
            at = at.saturating_add(size);
        }
        Ok(Name::Made(block))
    }

    /// `op` of `a` alone into a temporary.
    fn made_from(&mut self, op: Op, a: Name) -> Name {
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(a),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        made
    }

    /// FTEF-31.15, FTEF-31.35: `a[i]` or `a[i].m` at an index that is no constant on a target
    /// with `OP_FETCH_GBL_*` (Hexen II's): [`Self::indexed`], the index in words, then the
    /// `OP_FETCH_GBL_*` of the element's type of the array at it, a vector's index divided by 3
    /// first; a struct's words fetched one at a time into a block, each at the index plus its
    /// word.
    fn fetched(&mut self, node: &Node, gap: Gap) -> Lowered<Name> {
        let fetch = match node.typed.etype.ok_or(gap)? {
            Etype::Float | Etype::Integer | Etype::Pointer | Etype::Field => Some(Op::FetchGblF),
            Etype::Vector => Some(Op::FetchGblV),
            Etype::String => Some(Op::FetchGblS),
            Etype::Entity => Some(Op::FetchGblE),
            Etype::Function => Some(Op::FetchGblFnc),
            Etype::Struct | Etype::Union => None,
            _ => return Err(gap.into()),
        };
        let (def, at, word) = self.indexed(node, gap)?;
        let at = match word {
            IndexWord::Float => at,
            IndexWord::Integer => self.made_from(Op::ConvItof, at),
        };
        match fetch {
            Some(Op::FetchGblV) => {
                let at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
                Ok(self.made(Op::FetchGblV, Name::Def(def, 0), at))
            }
            Some(fetch) => Ok(self.made(fetch, Name::Def(def, 0), at)),
            None => {
                let ty = self.element_type(node).ok_or(gap)?;
                let words = self.shape_of(ty).ok_or(gap)?.words;
                let block = self.next();
                self.body.effects.push((block, Effect::Block(words)));
                for word in 0..words {
                    let index = match word {
                        0 => at,
                        word => {
                            let word = f32::from(u16::try_from(word).map_err(|_| gap)?);
                            self.made(Op::AddF, at, float_immediate(word))
                        }
                    };
                    self.push(BodyStatement {
                        a: Some(Name::Def(def, 0)),
                        b: Some(index),
                        c: Some(Name::MadeWord(block, word)),
                        ..BodyStatement::bare(Op::FetchGblF)
                    });
                }
                Ok(Name::Made(block))
            }
        }
    }

    /// FTEF-31.15: whether the array `def` has the length prefix `OP_FETCH_GBL_*` reads, as
    /// the semantic model decided where it is declared.
    fn prefixed(&self, def: DefId) -> bool {
        self.function.index.has_length_prefix(def)
    }

    /// FTEF-31.20: `a[i] = v` or `a[i].m = v` at an index that is no constant, on a target
    /// with `OP_GLOBALADDRESS`: [`Self::indexed`], the value, then
    /// `OP_GLOBALADDRESS` of the array, the index made an integer, and the value stored through
    /// the address at the index as [`Self::store_through`] does, a struct word by word; on one
    /// whose stores take none, `OP_GLOBALADDRESS` of the array at the index, stored through at
    /// no index. An index that is a call's value is copied before a call the value makes
    /// (FTE-18.13). A value of another basic type is converted to `to` as soon as it is read.
    fn indexed_store(
        &mut self,
        node: &Node,
        (target, value): (&Node, &Node),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let opcodes = self.context_target(target);
        if !opcodes.valid(Op::Globaladdress) {
            return Err(gap.into());
        }
        let etype = target.typed.etype.ok_or(gap)?;
        // FTEF-6.54: a struct of 8- and 16-bit members, a word to each element, through the
        // array's address moved to the element's bytes.
        if let Some(shape) = self.narrow_shape(target.typed.ty.as_ref()) {
            let shape = (shape.words, shape.bits, shape.align);
            let (def, at, mut word) = self.indexed(target, gap)?;
            let mark = self.copies.len();
            let value = self.stored_value(node, value, to, gap)?;
            let at = self.renamed(at, mark);
            // On a target whose stores take no offset, the array's address at the index.
            let at = if self.context_target(target).stores_at_offset() {
                let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
                let at = self.integer(at, &mut word);
                (address, Some((at, None)), IndexUnits::Words)
            } else {
                let at = self.integer(at, &mut word);
                let address = self.made(Op::Globaladdress, Name::Def(def, 0), at);
                (address, None, IndexUnits::Words)
            };
            self.narrow_struct_store(target, at, value, shape)?;
            return Ok(value);
        }
        let words = self.stored_words(target, etype)?;
        let (def, at, word) = self.indexed(target, gap)?;
        let mark = self.copies.len();
        let value = self.stored_value(node, value, to, gap)?;
        let at = self.renamed(at, mark);
        self.address_store(target, (def, at, word), value, (etype, words))?;
        Ok(value)
    }

    /// The value `value` an assignment `node` stores, read, and converted to `to` when it is of
    /// another basic type.
    fn stored_value(
        &mut self,
        node: &Node,
        value: &Node,
        to: Option<Etype>,
        gap: Gap,
    ) -> Lowered<Name> {
        let read = self.value(value)?;
        match to {
            Some(to) => Ok(self.converted(node, value, read, to, gap)?.0),
            None => Ok(read),
        }
    }

    /// FTEF-31.20: `value` stored to the element of the array `def` at the index `at`, held
    /// as `word` says: `OP_GLOBALADDRESS` of the array, then the index made an integer, stored
    /// through the address at it as [`Self::store_through`] stores; on a target whose stores
    /// take no offset, the index made an integer, then `OP_GLOBALADDRESS` of the array at it,
    /// stored through at no index.
    fn address_store(
        &mut self,
        target: &Node,
        (def, at, mut word): (DefId, Name, IndexWord),
        value: Name,
        (etype, words): (Etype, Option<u32>),
    ) -> Lowered<()> {
        if !self.context_target(target).stores_at_offset() {
            let at = self.integer(at, &mut word);
            let address = self.made(Op::Globaladdress, Name::Def(def, 0), at);
            return self.store_through(target, (address, None), value, (etype, words));
        }
        let address = self.made_from(Op::Globaladdress, Name::Def(def, 0));
        let at = self.integer(at, &mut word);
        self.store_through(target, (address, Some(at)), value, (etype, words))
    }

    /// FTEF-29.14: the array, the index and what the array holds of `target`, an element at
    /// an index that is no constant of an array a name gives, when its accessors read and store
    /// it; `None` for any other target.
    fn accessed_element(&self, target: &Node) -> Lowered<Option<(DefId, &'t Node, ArrayOf)>> {
        // A struct's member of such an element is read and stored by them too (FTEF-31.36).
        let element = match target.kind {
            Kind::Expr(Expr::Member) => self.only_child(target)?,
            _ => target,
        };
        let (Kind::Expr(Expr::Index), [base, index]) = (element.kind, element.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let Some(def) = base
            .typed
            .def
            .filter(|_| base.kind == Kind::Expr(Expr::Name))
        else {
            return Ok(None);
        };
        if index.typed.constant.is_some() {
            return Ok(None);
        }
        let by = [Op::Globaladdress, Op::GstorepF, Op::Call1h];
        Ok(self.accessed(target, def, &by).map(|of| (def, index, of)))
    }

    /// The array `def` an element of `node`'s type is read from or stored to by its
    /// `ArrayGet*` or `ArraySet*` function at `node`: whether it holds vectors, whose index is
    /// divided by 3; `None` where the target reads or stores arrays by opcodes, or the element
    /// is not covered yet.
    fn accessed(&self, node: &Node, def: DefId, by: &[Op]) -> Option<ArrayOf> {
        let target = self.context_target(node);
        if by.iter().any(|&op| target.valid(op)) {
            return None;
        }
        let index = self.function.index;
        index.array_len(def)?;
        // A vector array's index is divided by 3: the array's own type decides (`if
        // (base.sym->type->type == ev_vector)`), whatever the type read from it.
        // FTEF-19.92: a typedef stands for the type it names; FTEF-9.3: a class is an entity.
        let base_of = |ty| index.alias(ty).unwrap_or(ty);
        let vectors = *base_of(&index.def(def)?.ty) == Type::Simple(SimpleType::Vector);
        match base_of(node.typed.ty.as_ref()?) {
            Type::Simple(SimpleType::Vector) if vectors => Some(ArrayOf::Vectors),
            Type::Simple(SimpleType::Vector) => Some(ArrayOf::Wide(VECTOR_WORDS)),
            Type::Simple(SimpleType::Float | SimpleType::String | SimpleType::Entity)
            | Type::Field(_)
            | Type::Function(_) => Some(ArrayOf::Words),
            Type::Named(_) if node.typed.etype == Some(Etype::Entity) => Some(ArrayOf::Words),
            // FTE-13.12: a struct of more than one word, a word at a time.
            ty if !vectors => self
                .shape_of(ty)
                .map(|shape| shape.words)
                .filter(|&words| words >= 2)
                .map(ArrayOf::Wide),
            _ => None,
        }
    }

    /// The float index an `ArrayGet*` or `ArraySet*` function of the array `of` takes for
    /// `node`, an element at `index` or a struct's member of one: a member's the element's
    /// index scaled to words and its word added ([`Self::indexed`], FTE-13.12); an element's
    /// the index, a vector array's scaled to words by 3.
    fn accessor_index(
        &mut self,
        node: &Node,
        index: &Node,
        of: ArrayOf,
        gap: Gap,
    ) -> Lowered<Name> {
        if index.typed.ty != Some(Type::Simple(SimpleType::Float)) {
            return Err(gap.into());
        }
        // FTEF-5.2: an element of a row, the rows' index scaled to their words and the
        // element's added (FTE-13.12).
        let chained = node
            .children
            .first()
            .map(|&base| self.node(base))
            .transpose()?
            .is_some_and(|base| base.kind == Kind::Expr(Expr::Index));
        if node.kind == Kind::Expr(Expr::Index) && chained {
            return Ok(self.indexed(node, gap)?.1);
        }
        if node.kind == Kind::Expr(Expr::Member) {
            // A vector element's component is a word FTEQCC reaches by `OP_ADD_I`, which a
            // target reading arrays by accessors has not ("Opcode ADD_I not valid for target").
            let vector = self.only_child(node)?.typed.etype == Some(Etype::Vector);
            if of == ArrayOf::Vectors || vector {
                return Err(gap.into());
            }
            return Ok(self.indexed(node, gap)?.1);
        }
        let at = self.value(index)?;
        // An element of more words than one is at the index scaled to its words.
        match of {
            ArrayOf::Words => Ok(at),
            ArrayOf::Vectors => Ok(self.made(Op::MulF, at, float_immediate(VECTOR_WORDS_FLOAT))),
            ArrayOf::Wide(words) => {
                let words = f32::from(u8::try_from(words).map_err(|_| gap)?);
                Ok(self.made(Op::MulF, at, float_immediate(words)))
            }
        }
    }

    /// The definition a chain of elements and members `node` starts from, a name's.
    fn root_def(&self, node: &Node) -> Option<DefId> {
        let mut at = node;
        loop {
            match at.kind {
                Kind::Expr(Expr::Name) => return at.typed.def,
                Kind::Expr(Expr::Index | Expr::Member | Expr::Paren) => {
                    at = self.node(*at.children.first()?).ok()?;
                }
                _ => return None,
            }
        }
    }

    /// FTEF-32.25: `value`, a struct of `words` words, copied to the slots from `slot` in
    /// pieces, by the widest store `target` has for each, to the words of its slots: of a slot
    /// that is one of the call's `operands`, to a value of its own, made at its first piece,
    /// which `operand` names.
    fn wide_pieces(
        &mut self,
        value: Name,
        (slot, operands): (usize, usize),
        (words, target): (u32, OpcodeTarget),
        operand: &mut [Option<Name>; 2],
    ) -> Lowered<()> {
        for (op, word) in target.store_pieces(words) {
            let at = usize::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                .map_err(|_| Internal::TooLarge)?;
            let at = slot.saturating_add(at);
            let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
            let to = match operand.get_mut(at).filter(|_| at < operands) {
                Some(register) => {
                    let made = match *register {
                        Some(Name::Made(made)) => made,
                        _ => self.next(),
                    };
                    // The words left for the slot: a piece of fewer is one of several that
                    // write the value's words.
                    let left = words.saturating_sub(word).min(VECTOR_WORDS);
                    let stored = match op {
                        Op::StoreV => VECTOR_WORDS,
                        Op::StoreI64 => PAIR_WORDS,
                        _ => 1,
                    };
                    let whole = within == 0 && stored == left;
                    if within == 0 {
                        *register = Some(Name::Made(made));
                        if !whole {
                            self.body.effects.push((made, Effect::Block(left)));
                        }
                    }
                    if whole {
                        Some(Name::Made(made))
                    } else {
                        Some(Name::MadeWord(made, within))
                    }
                }
                None => {
                    let at = u8::try_from(at).map_err(|_| Internal::TooLarge)?;
                    Name::Parameter(at).word(within)
                }
            };
            self.push(BodyStatement {
                a: value.word(word),
                b: to,
                ..BodyStatement::bare(op)
            });
        }
        Ok(())
    }

    /// FTEF-19.78: `a[i]` of an index that is no constant, or a struct's member of it, on a
    /// target with no opcode to read an array by: [`Self::accessor_index`], a vector array's
    /// divided back by 3, stored to the getter's parameter unless it folds, or its own operand
    /// with `OP_CALL1H`, then the call of `ArrayGet*`; the value is the call's.
    fn array_get(&mut self, node: &Node, def: DefId, index: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Index);
        let of = self
            .accessed(node, def, &[Op::LoadaF, Op::GloadF, Op::FetchGblF])
            .ok_or(gap)?;
        let at = self.accessor_index(node, index, of, gap)?;
        Ok(self.getter_call(node, Name::ArrayGet(def), (at, of), IndexRead::Once))
    }

    /// FTEF-19.78: the call of an array's `ArrayGet*`, `getter`, at the index `at`, a vector
    /// array's divided back by 3: the index its own operand with `OP_CALL1H`, else stored to
    /// the getter's parameter, into the statement that made it when it is read once and that
    /// is the last; the value is the call's, live in `RETURN`.
    fn getter_call(
        &mut self,
        node: &Node,
        getter: Name,
        (mut at, of): (Name, ArrayOf),
        read: IndexRead,
    ) -> Name {
        if let ArrayOf::Wide(words) = of {
            return self.getter_block(node, getter, (at, words));
        }
        let mut fold = read == IndexRead::Once;
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
            fold = true;
        }
        let getter = Some(getter);
        if self.context_target(node).valid(Op::Call1h) {
            if at == Name::Return {
                self.live = None;
            }
            self.clobber();
            self.push(BodyStatement {
                a: getter,
                b: Some(at),
                ..BodyStatement::bare(Op::Call1h)
            });
        } else {
            let parameter = Some(Name::Parameter(0));
            if let Some(made) = self.made_last(at).filter(|_| fold) {
                made.c = parameter;
            } else {
                self.store(at, Name::Parameter(0));
            }
            self.clobber();
            self.push(BodyStatement {
                a: getter,
                ..BodyStatement::bare(Op::Call1)
            });
        }
        self.live = Some(of.words());
        Name::Return
    }

    /// FTE-13.12: an element of `words` words read by an array's `ArrayGet*`, `getter`, a word
    /// at a time into a block taken first, at the word index `at`: the index stored to the
    /// getter's parameter and read again for the next words, so never folded, each word's index
    /// `ADD_F` of the word into the parameter, or with `OP_CALL1H` each the call's own
    /// operand, and each call's value stored to its word.
    fn getter_block(&mut self, node: &Node, getter: Name, (at, words): (Name, u32)) -> Name {
        let getter = Some(getter);
        let by_operands = self.context_target(node).valid(Op::Call1h);
        if at == Name::Return {
            self.live = None;
        }
        let block = self.next();
        self.body.effects.push((block, Effect::Block(words)));
        let mut offset = 0.0_f32;
        for word in 0..words {
            if by_operands {
                let index = if word == 0 {
                    at
                } else {
                    self.made(Op::AddF, at, float_immediate(offset))
                };
                self.push(BodyStatement {
                    a: getter,
                    b: Some(index),
                    ..BodyStatement::bare(Op::Call1h)
                });
            } else {
                self.push(if word == 0 {
                    BodyStatement {
                        a: Some(at),
                        b: Some(Name::Parameter(0)),
                        ..BodyStatement::bare(Op::StoreF)
                    }
                } else {
                    BodyStatement {
                        op: Op::AddF,
                        a: Some(at),
                        b: Some(float_immediate(offset)),
                        c: Some(Name::Parameter(0)),
                    }
                });
                self.push(BodyStatement {
                    a: getter,
                    ..BodyStatement::bare(Op::Call1)
                });
            }
            self.push(BodyStatement {
                a: Some(Name::Return),
                b: Some(Name::MadeWord(block, word)),
                ..BodyStatement::bare(Op::StoreF)
            });
            offset += 1.0;
        }
        Name::Made(block)
    }

    /// FTEF-29.14: the call of the array `def`'s `ArraySet*` storing `stored` at the index
    /// `at` an update read the element at: the index, a vector array's divided back by 3,
    /// stored to the setter's first parameter, the value to its second by the element's size.
    fn setter_call(&mut self, def: DefId, (mut at, of): (Name, ArrayOf), stored: Name) {
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
        }
        if let Some(made) = self.made_last(at).filter(|_| of == ArrayOf::Vectors) {
            made.c = Some(Name::Parameter(0));
        } else {
            self.store(at, Name::Parameter(0));
        }
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(Name::Parameter(1)),
            ..BodyStatement::bare(of.store())
        });
        self.clobber();
        self.push(BodyStatement {
            a: Some(Name::ArraySet(def)),
            ..BodyStatement::bare(Op::Call2)
        });
    }

    /// FTEF-19.78: `a[i] = v` of an index that is no constant, or `a[i].m = v`, on a target
    /// with no opcode to store an array by: [`Self::accessor_index`], then the value, the
    /// index, a vector array's divided back by 3, stored to the setter's first parameter
    /// unless it folds, the value, converted to `to` when the assignment `node` converts it, to
    /// its second by its size `store`, then the call of `ArraySet*`. The assignment's value is
    /// the value stored; one still in `RETURN` that is `used` is copied before the call
    /// (FTE-18.13).
    fn array_set(
        &mut self,
        (node, target): (&Node, &Node),
        value: &Node,
        (store, used): (Op, ValueUse),
        to: Option<Etype>,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let element = if target.kind == Kind::Expr(Expr::Member) {
            self.only_child(target)?
        } else {
            target
        };
        let [base, index] = element.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        // FTEF-5.2: an element of a row is the array's, at the chain's index.
        let def = match base.kind {
            Kind::Expr(Expr::Name) => base.typed.def,
            Kind::Expr(Expr::Index) => self.root_def(base),
            _ => None,
        }
        .ok_or(gap)?;
        let by = [Op::Globaladdress, Op::GstorepF];
        if let Some(words) = self.wide_element(target, def, &by) {
            return self.wide_set(target, (def, index), value, words);
        }
        let of = self.accessed(target, def, &by).ok_or(gap)?;
        // A vector array's index counts words, then its setter's counts vectors.
        let at = self.accessor_index(target, index, of, gap)?;
        let mark = self.copies.len();
        let stored = self.value(value)?;
        // FTEF-29.21: a value of another type than the element's is converted first.
        let stored = match to {
            Some(to) => self.converted(node, value, stored, to, gap)?.0,
            None => stored,
        };
        let returned = at == Name::Return;
        let mut at = self.renamed(at, mark);
        if of == ArrayOf::Vectors {
            at = self.made(Op::DivF, at, float_immediate(VECTOR_WORDS_FLOAT));
        }
        // FTEF-31.35: with `OP_CALL1H` the index and the value are the call's own operands, a
        // value still in `RETURN` copied out of it first (`QCC_ClobberDef`) and the copy read.
        if self.context_target(target).valid(Op::Call1h) {
            let mark = self.copies.len();
            self.clobber();
            let stored = self.renamed(stored, mark);
            self.push(BodyStatement {
                op: Op::Call2h,
                a: Some(Name::ArraySet(def)),
                b: Some(at),
                c: Some(stored),
            });
            return Ok(stored);
        }
        if let Some(made) = self.made_last(at) {
            made.c = Some(Name::Parameter(0));
        } else {
            self.store(at, Name::Parameter(0));
            // An index that was a call's value is read, even from its copy, and the value
            // stored after it is no longer copied before the call.
            if returned {
                self.live = None;
            }
        }
        // FTEF-32.27: the value is the setter's second argument, stored by its size.
        let by_size = if store == Op::StoreV {
            Op::StoreV
        } else {
            of.store()
        };
        // FTE-18.13: the stored value is the assignment's, still live, which the call copies.
        let live = match (used, stored) {
            (ValueUse::Read, Name::Return) => {
                Some(if store == Op::StoreV { VECTOR_WORDS } else { 1 })
            }
            _ => self.live,
        };
        self.push(BodyStatement {
            a: Some(stored),
            b: Some(Name::Parameter(1)),
            ..BodyStatement::bare(by_size)
        });
        self.live = live;
        let mark = self.copies.len();
        self.clobber();
        self.push(BodyStatement {
            a: Some(Name::ArraySet(def)),
            ..BodyStatement::bare(Op::Call2)
        });
        Ok(self.renamed(stored, mark))
    }

    /// The words of `target`, an element of the array `def` at an index that is no constant,
    /// when it is a struct or a union of more than a vector's words on a target with no opcode
    /// `by` stores an array by (FTEF-32.25).
    fn wide_element(&self, target: &Node, def: DefId, by: &[Op]) -> Option<u32> {
        let opcodes = self.context_target(target);
        if target.kind != Kind::Expr(Expr::Index) || by.iter().any(|&op| opcodes.valid(op)) {
            return None;
        }
        let index = self.function.index;
        if index.def(def)?.ty == Type::Simple(SimpleType::Vector) {
            return None;
        }
        target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.shape_of(ty))
            .map(|shape| shape.words)
            .filter(|&words| words > VECTOR_WORDS)
    }

    /// FTEF-32.25, FTEF-19.78, FTEF-31.35: `a[i] = v` of a struct of `words` words, more than a
    /// vector's: the index scaled to its words, then the value the setter's argument in pieces,
    /// a slot each from the second, then the index stored to the first slot unless it is the
    /// call's own operand, and the call, which counts the slots.
    fn wide_set(
        &mut self,
        target: &Node,
        (def, index): (DefId, &Node),
        value: &Node,
        words: u32,
    ) -> Lowered<Name> {
        let gap = Gap::Store;
        let at = self.accessor_index(target, index, ArrayOf::Wide(words), gap)?;
        let mark = self.copies.len();
        let stored = self.value(value)?;
        if !matches!(stored, Name::Def(..) | Name::Made(_)) {
            return Err(gap.into());
        }
        let at = self.renamed(at, mark);
        let opcodes = self.context_target(target);
        let by_operands = opcodes.valid(Op::Call1h);
        let mut operand = [None; 2];
        let operands = if by_operands { operand.len() } else { 0 };
        self.wide_pieces(
            stored,
            (SETTER_VALUE_SLOT, operands),
            (words, opcodes),
            &mut operand,
        )?;
        if !by_operands {
            self.store(at, Name::Parameter(0));
        }
        if at == Name::Return {
            self.live = None;
        }
        self.clobber();
        let slots = usize::try_from(words.div_ceil(VECTOR_WORDS)).map_err(|_| gap)?;
        let calls = if by_operands {
            Op::CALLS_BY_OPERANDS
        } else {
            Op::CALLS
        };
        let call = *calls.get(slots.saturating_add(1)).ok_or(gap)?;
        self.push(BodyStatement {
            op: call,
            a: Some(Name::ArraySet(def)),
            b: by_operands.then_some(at),
            c: operand.get(SETTER_VALUE_SLOT).copied().flatten(),
        });
        Ok(stored)
    }

    /// A literal's immediate, or its string's bytes, which the writer places.
    fn literal(&mut self, node: &Node) -> Lowered<Name> {
        if let Some(bytes) = &node.typed.string {
            let index = u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
            self.body.strings.push(bytes.clone());
            return Ok(Name::String(StringIndex::new(index)));
        }
        let immediate = node.typed.constant.and_then(Constant::immediate);
        Ok(Name::Immediate(immediate.ok_or(Gap::Expr(Expr::Literal))?))
    }

    /// Whether the function returns no value.
    fn returns_void(&self) -> bool {
        self.function.ty.ret == Type::Simple(SimpleType::Void)
    }
}

/// The opcodes of `&&` and `||` a target may not have, which [`Fteqcc::logic`] chooses for.
const LOGIC: [Op; 8] = [
    Op::AndI,
    Op::AndFi,
    Op::AndIf,
    Op::AndAny,
    Op::OrI,
    Op::OrFi,
    Op::OrIf,
    Op::OrAny,
];

/// FTE-3.6: whether a constant condition is zero, `QCC_PR_ParseStatement`'s test of `if`: a
/// string's word is its offset in the string table, which no string has at 0; a float is
/// compared as one; anything else by its first word.
fn constant_zero(constant: Constant) -> bool {
    let [word, ..] = constant.words();
    match constant.const_type() {
        ConstType::String => false,
        ConstType::Float => f32::from_bits(word) == 0.0,
        _ => word == 0,
    }
}

/// Whether a float condition is a constant zero, which it is tested as with no statement; `None`
/// for a condition that is no constant float.
fn float_zero(condition: &Node) -> Option<bool> {
    let constant = condition.typed.constant?;
    if constant.const_type() != ConstType::Float {
        return None;
    }
    let [word, ..] = constant.words();
    Some(f32::from_bits(word) == 0.0)
}

/// Whether a value of type `from` is stored to a definition of type `to` as it is, with no
/// conversion: of the same type, a truth value to a float, whose words it is, or a function
/// to a function of any other signature, whose word it is.
fn as_stored(from: &Type, to: &Type) -> bool {
    from == to
        || matches!((from, to), (Type::Function(_), Type::Function(_)))
        || (matches!(from.fteqcc_scalar(), Some(CScalar::BFloat))
            && *to == Type::Simple(SimpleType::Float))
}

/// FTEF-27.21: the zero a null is stored from by `store`, of the store's size: a vector's, a
/// 64-bit integer's, else the integer 0.
const fn null_zero(store: Op) -> Name {
    let kind = match store {
        Op::StoreV => ImmediateKind::Vector,
        Op::StoreI64 => ImmediateKind::Int64,
        _ => ImmediateKind::Integer,
    };
    Name::Immediate(Immediate {
        kind,
        words: [0, 0, 0],
    })
}

/// Whether `op` is a store of one value to a definition of its type, with no conversion.
const fn plain_store(op: Op) -> bool {
    matches!(
        op,
        Op::StoreF | Op::StoreV | Op::StoreS | Op::StoreEnt | Op::StoreFld | Op::StoreFnc
    )
}

/// `OP_STORE_*` of a value of basic type `etype` to a definition (FTE-14.9).
const fn definition_store(etype: Etype) -> Option<Op> {
    match etype {
        Etype::Float => Some(Op::StoreF),
        Etype::Vector => Some(Op::StoreV),
        Etype::String => Some(Op::StoreS),
        Etype::Entity => Some(Op::StoreEnt),
        Etype::Field => Some(Op::StoreFld),
        Etype::Function => Some(Op::StoreFnc),
        Etype::Integer | Etype::Uint => Some(Op::StoreI),
        _ => None,
    }
}

/// FTEF-31.19: the `OP_LOADA_*` an element of basic type `etype` is read by; `None` for a type
/// read by more loads than one.
const fn array_load_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::Float => Op::LoadaF,
        Etype::Vector => Op::LoadaV,
        Etype::String => Op::LoadaS,
        Etype::Entity => Op::LoadaEnt,
        Etype::Field => Op::LoadaFld,
        Etype::Function => Op::LoadaFnc,
        Etype::Integer | Etype::Pointer => Op::LoadaI,
        _ => return None,
    })
}

/// FTEF-31.46: the `OP_GLOAD_*` an element of the word type `etype` is read by on
/// DarkPlaces' target; `None` for any other type.
const fn global_load_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::String => Op::GloadS,
        Etype::Float => Op::GloadF,
        Etype::Vector => Op::GloadV,
        Etype::Entity => Op::GloadEnt,
        Etype::Field => Op::GloadFld,
        Etype::Function => Op::GloadFnc,
        Etype::Pointer | Etype::Integer => Op::GloadI,
        _ => return None,
    })
}

/// FTEF-31.44: the `OP_GSTOREP_*` an element of the word type `etype` is stored by on
/// DarkPlaces' target; `None` for any other type.
const fn global_store_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::Float => Op::GstorepF,
        Etype::Vector => Op::GstorepV,
        Etype::Entity => Op::GstorepEnt,
        Etype::String => Op::GstorepS,
        Etype::Function => Op::GstorepFnc,
        Etype::Field => Op::GstorepFld,
        Etype::Integer | Etype::Uint | Etype::Pointer => Op::GstorepI,
        _ => return None,
    })
}

/// The one store of a value of basic type `etype` to a definition on `target`, its type's case
/// of `QCC_StoreToSRef`: `OP_STORE_I` written as `OP_STORE_F` where the target lacks it
/// (FTEF-27.9), a pointer's `OP_STORE_P`, a 64-bit integer's `OP_STORE_I64` where the target
/// has it; `None` for a type stored by more statements than one.
fn stored_by(target: &OpcodeTarget, etype: Etype) -> Option<Op> {
    match definition_store(etype) {
        Some(Op::StoreI) if !target.valid(Op::StoreI) => Some(Op::StoreF),
        Some(store) => Some(store),
        None if etype == Etype::Pointer => Some(Op::StoreP),
        None if matches!(etype, Etype::Int64 | Etype::Uint64) && target.valid(Op::StoreI64) => {
            Some(Op::StoreI64)
        }
        None => None,
    }
}

/// The integer shift a float shift `op` is emulated by (FTEF-27.27).
const fn integer_shift(op: Op) -> Option<Op> {
    match op {
        Op::LshiftF => Some(Op::LshiftI),
        Op::RshiftF => Some(Op::RshiftI),
        _ => None,
    }
}

/// FTEF-34.9, FTEF-24.2: `OP_LOAD_*` of a field of basic type `etype`: a variant's by
/// `OP_LOAD_FLD`, an integer's `OP_LOAD_I`, a pointer's `OP_LOAD_P` and a 64-bit value's
/// `OP_LOAD_I64`.
const fn field_load_op(etype: Option<Etype>) -> Option<Op> {
    match etype {
        Some(Etype::Integer | Etype::Uint) => Some(Op::LoadI),
        Some(Etype::Pointer) => Some(Op::LoadP),
        Some(Etype::Int64 | Etype::Uint64 | Etype::Double) => Some(Op::LoadI64),
        Some(Etype::Float) => Some(Op::LoadF),
        Some(Etype::Vector) => Some(Op::LoadV),
        Some(Etype::String) => Some(Op::LoadS),
        Some(Etype::Entity) => Some(Op::LoadEnt),
        Some(Etype::Field | Etype::Variant) => Some(Op::LoadFld),
        Some(Etype::Function) => Some(Op::LoadFnc),
        _ => None,
    }
}

/// Whether `node` is a truth value, `ev_boolean`, which a ternary does not convert
/// (FTEF-30.18).
fn is_truth(node: &Node) -> bool {
    node.typed
        .ty
        .as_ref()
        .and_then(Type::fteqcc_scalar)
        .is_some_and(CScalar::is_boolean)
}

/// The store of an argument to a parameter slot of basic type `etype`, by its size
/// (FTEF-32.27), a variant's by its three words (FTE-18.9).
const fn slot_store(etype: Etype) -> Option<Op> {
    match etype {
        Etype::Vector | Etype::Variant => Some(Op::StoreV),
        Etype::Float
        | Etype::String
        | Etype::Entity
        | Etype::Field
        | Etype::Function
        | Etype::Integer
        | Etype::Uint
        | Etype::Pointer => Some(Op::StoreF),
        _ => None,
    }
}

/// FTE-18.7: the default each parameter of `function` in `params` takes, after the arguments
/// a call of `callee` passes, with its slot, a slot each from `first`, and its store: the one
/// the function's definition reads when it is called by name, else its type's; `None` where one
/// is not covered.
fn defaults(
    index: &ModuleIndex,
    callee: &Node,
    function: &FunctionType,
    (params, first): (std::ops::Range<usize>, usize),
) -> Option<Vec<(Name, u8, Op)>> {
    let named = callee.kind == Kind::Expr(Expr::Name);
    let mut defaults = Vec::with_capacity(params.len());
    for (at, slot) in params.zip(first..) {
        let slot = u8::try_from(slot).ok()?;
        let param = u8::try_from(at).ok()?;
        let label = function.labels.0.get(at)?;
        let default = match (named, label.default_value) {
            (true, _) => Name::Default(param),
            (false, Some(value)) => Name::Immediate(value),
            (false, None) => return None,
        };
        let store = if function
            .params
            .get(at)
            .is_some_and(Type::is_variant_parameter)
        {
            Op::StoreV
        } else {
            slot_store(index.etype(function.params.get(at)?)?)?
        };
        defaults.push((default, slot, store));
    }
    Some(defaults)
}

/// The bytes of an alignment of `bits`, an 8- or 16-bit integer's or a struct of them, an
/// integer immediate (FTEF-31.12, FTEF-31.40).
fn element_bytes(bits: u32, gap: Gap) -> Lowered<Val> {
    let bytes = bits.checked_div(BYTE_BITS).ok_or(gap)?;
    let bytes = Constant::int(i32::try_from(bytes).map_err(|_| gap)?);
    Ok((Name::Immediate(bytes.immediate().ok_or(gap)?), Some(bytes)))
}

/// FTEF-31.8: `QCC_Eval_Int` of the constant index `constant`, when it is below `limit`.
fn element_index(constant: Constant, limit: u32) -> Option<u32> {
    let at = u32::try_from(constant.eval_int()?).ok()?;
    (at < limit).then_some(at)
}

/// FTEF-24.2: the word of a vector's component by its name, `x`, `y` and `z` or `r`, `g` and `b`.
fn vector_component(name: &str) -> Option<u32> {
    match name {
        "x" | "r" => Some(0),
        "y" | "g" => Some(1),
        "z" | "b" => Some(2),
        _ => None,
    }
}

/// FTEF-29.20, `storef_opcode`: the `OP_STOREF_*` of a field of basic type `etype`, by its
/// own kind; `OP_STOREF_I` for every kind held as integers.
const fn field_storef(etype: Option<Etype>) -> Option<Op> {
    match etype {
        Some(Etype::Float) => Some(Op::StorefF),
        Some(Etype::Vector) => Some(Op::StorefV),
        Some(Etype::String) => Some(Op::StorefS),
        Some(
            Etype::Entity
            | Etype::Field
            | Etype::Function
            | Etype::Pointer
            | Etype::Integer
            | Etype::Uint
            | Etype::Struct
            | Etype::Union
            | Etype::Enum
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double,
        ) => Some(Op::StorefI),
        Some(Etype::Void | Etype::Variant | Etype::Boolean) | None => None,
    }
}

/// The integer constant `value` as an operand, its immediate and its constant.
fn int_value(value: u32) -> Option<Val> {
    let constant = Constant::int(i32::from_le_bytes(value.to_le_bytes()));
    Some((Name::Immediate(constant.immediate()?), Some(constant)))
}

/// The store of the 8- or 16-bit integer `narrow` through a pointer, `OP_STOREP_I8` or
/// `OP_STOREP_I16` (FTEF-6.44).
const fn small_store_op(narrow: Bitfield) -> Op {
    if narrow.bits == BYTE_BITS {
        Op::StorepI8
    } else {
        Op::StorepI16
    }
}

/// The unsigned integer constant `value`, `QCC_MakeUIntConst`, as a value read.
fn uint_value(value: u32) -> Option<Val> {
    let constant = Constant::uint(value);
    Some((Name::Immediate(constant.immediate()?), Some(constant)))
}

/// The integer immediate `value`, when it is one.
fn int_immediate(value: u32) -> Option<Name> {
    i32::try_from(value).ok()?;
    Some(Name::Immediate(Immediate {
        kind: ImmediateKind::Integer,
        words: [value, 0, 0],
    }))
}

/// The float immediate `value`.
const fn float_immediate(value: f32) -> Name {
    Name::Immediate(Immediate {
        kind: ImmediateKind::Float,
        words: [value.to_bits(), 0, 0],
    })
}
