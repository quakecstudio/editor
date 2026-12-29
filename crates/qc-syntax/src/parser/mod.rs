// SPDX-License-Identifier: GPL-3.0-or-later

//! The recursive-descent parser.
//!
//! The grammar is id's: `PR_ParseDefs`, `PR_ParseType`, `PR_ParseImmediateStatements`,
//! `PR_ParseState`, `PR_ParseStatement`, `PR_Expression`, `PR_Term` and
//! `PR_ParseFunctionCall` in `qcc/pr_comp.c` and `qcc/pr_lex.c`, as `docs/spec/language.md`
//! states it (QC-10, QC-11, QC-13, QC-14, QC-15). The parser is written from the spec, not
//! ported: it builds a tree instead of emitting statements, and where `qcc` gives up on a
//! declaration after an error, it recovers locally and keeps going (QCD-1.4).
//!
//! Recovery rests on two rules that never change how a correct program parses:
//!
//! - A declaration-shaped line at column 0 (a type word followed by a name, a parameter list
//!   and a name, or a `.`) cannot start a statement, so inside a function body it is taken as
//!   the start of the next declaration and closes the body.
//! - After an error, tokens are skipped to the end of the statement or declaration (`;` at
//!   brace depth 0), to a `}` that closes the block, or to such a declaration line.
//!
//! Only the first error of each statement or declaration is reported, as `qcc` reports one
//! before abandoning it (QC-24.2); the rest would be consequences of it.

mod declaration;
mod expression;
mod file;
mod fte;
mod initializer;
mod loops;
mod precedence;
mod reacc;
mod recover;
mod report;
mod statement;
mod structure;
mod term;
mod tokens;
mod types;
mod words;

use qc_lexer::{Diagnostic, Dialect, Span};
use qc_preproc::{CompilerFlags, KeywordEdit, Keywords};

pub use reacc::ReaccBlock;

use crate::flags::{self, Block};
use crate::input::{Input, Text, Tok};
use crate::kind::SyntaxKind as K;
use crate::tree::{Builder, GreenNode};

/// How deep statements, types and expressions may nest (QC-27.15).
///
/// `QC_MAX_NESTING` in `docs/spec/language.md`.
pub const QC_MAX_NESTING: usize = 256;

/// Most parameters a function type may have.
///
/// `LIMIT_MAX_PARMS` in `docs/spec/limits.md`, `MAX_PARMS` in `qcc/qcc.h`. More is an error
/// (QC-27.7).
pub const LIMIT_MAX_PARMS: usize = 8;

/// `qcc`'s name buffer, `MAX_NAME` in `qcc/qcc.h`: a name of `LIMIT_QCC_MAX_NAME - 1` bytes or
/// more is "name too long" (QC-3.3, LIMIT-7.2).
pub const LIMIT_QCC_MAX_NAME: usize = 64;

/// FTEQCC's name buffer, `#define MAX_NAME 256` in FTEQCC's `qcc.h`: under an FTEQCC dialect a
/// name of `FTEQCC_MAX_NAME - 1` bytes or more is "name too long" (FTEF-15.7).
pub(crate) const FTEQCC_MAX_NAME: usize = 256;

/// What a parse leaves: the tree, every diagnostic in source order, the keywords each token
/// was read with and the types the file declares.
pub(crate) struct Finished {
    pub(crate) green: GreenNode,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) keywords: Vec<(usize, Keywords)>,
    pub(crate) after: Before,
}

/// What the files before one in its module leave its parse: FTEQCC reads a module as one
/// stream, so the types they declared name types in it (FTEF-16.2), and the reacc block they
/// left open goes on in it (FTEF-35.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Before {
    /// The types the files declared.
    pub types: Vec<DeclaredTypeName>,
    /// The reacc block open at their end.
    pub reacc: ReaccBlock,
}

/// A type a file declared, as a later file of the module is parsed with it (FTEF-16.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredTypeName {
    /// The name as written.
    pub name: String,
    /// Whether it names a function type.
    pub kind: DeclaredTypeKind,
}

/// What a declared type's name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredTypeKind {
    /// A value type: a struct, class, enum, accessor or a typedef of a value.
    Value,
    /// A function type: a typedef of one, or of C's function pointer (FTEF-7.5).
    Function,
}

/// A type the program declared (FTEF-20.14, FTEF-7.5).
#[derive(Clone, Debug)]
struct DeclaredType {
    name: String,
    /// The blocks it was declared in, 0 at file level: a body's type is seen to the end of its
    /// block (FTEF-20.15).
    depth: usize,
    /// Whether it is a function type: a typedef of one, or of C's function pointer.
    function: bool,
}

pub(crate) struct Parser<'a> {
    input: Input<'a>,
    dialect: Dialect,
    pos: usize,
    emitted: usize,
    last_end: usize,
    builder: Builder,
    errors: Vec<Diagnostic>,
    muted: bool,
    depth: usize,
    /// Whether the nesting limit was passed in the current statement, declaration or member,
    /// so no construct in it opens another level until the next one starts (QC-27.16): the
    /// levels it unwinds through would otherwise go on wrapping what they hold, and the tree
    /// would grow past the limit after all.
    too_deep: bool,
    /// How many statements, declarations or members are being read, one inside another: past
    /// the nesting limit those inside the outermost are skipped with it (QC-27.16).
    open_items: usize,
    /// Whether the rest of the statement or declaration that went past the nesting limit was
    /// skipped (QC-27.16), so the constructs it unwinds through read nothing more.
    rest_skipped: bool,
    /// FTEQCC's `qcc_usefulstatement`: whether a call, an assignment or a prefix `++` or `--`
    /// has been read since the flag was last cleared (FTEF-18.25).
    useful: bool,
    /// The labels read since the end of the last function, FTEQCC's `pr_labels`
    /// (FTEF-18.23).
    labels: Vec<String>,
    /// How many function bodies the current token is in, `pr_scope` set when one is.
    bodies: usize,
    /// How many blocks the current token is in.
    block_depth: usize,
    /// The names of the parameters of the last parameter list read, each with whether its type
    /// is a function's, which `QCC_PR_ParseImmediateStatements` defines when a body follows
    /// (FTEF-20.4).
    params: Vec<(String, bool)>,
    /// The keywords in force at the current token (FTEF-20.17).
    keywords: Keywords,
    /// The preprocessor's changes to them, each from the byte it holds from, and how many of
    /// them are in [`Self::keywords`].
    edits: Vec<(usize, KeywordEdit)>,
    applied: usize,
    /// The keywords from each byte on, as the parser read them: its starting keywords, each of
    /// [`Self::edits`] and each change a definition made (FTEF-20.4).
    keyword_marks: Vec<(usize, Keywords)>,
    /// The compiler flags from each byte on, as the input was lexed with them (FTEF-21.1).
    flags: Vec<(usize, CompilerFlags)>,
    /// The types the program defined so far, each with whether a function's body defined it,
    /// which only that body sees: `QCC_TypeForName` finds a typedef in the scope it was made
    /// in (FTEF-20.14), and whether it is a function type, whose definitions take a body
    /// (FTEF-7.5).
    types: Vec<DeclaredType>,
    /// Whether the base type last read is a declared type of function type (FTEF-7.5).
    type_function: bool,
    /// The `extern` blocks read, in the order they ended (FTEF-21.17).
    blocks: Vec<Block>,
    /// The bytes, in increasing order, strings start at that FTEQCC's lexer did not read into
    /// the string before them: it joins only the parts written in one text, not a macro's string
    /// and the one beside it (FTEF-21.17).
    seams: Vec<usize>,
    /// How many `extern` blocks with a `{` the current token is in, whose `}` recovery stops at.
    open_blocks: usize,
    /// Whether the expression being read is the operand of `!` or `~`, FTEQCC's
    /// `EXPR_WARN_ABOVE_1` (FTEF-21.6).
    unary_not: bool,
    /// Whether the declarators being read define types, after a `typedef` (FTEF-7.3).
    in_typedef: bool,
    /// Whether a body that lost its `}` ended at a declaration line (FTEF-18.27), so what
    /// follows it in the declaration is the next declaration's, not read as its declarators.
    recovering: bool,
    /// Whether the type last read had a `*` or a parameter list after its base.
    type_derived: bool,
    /// How many parameter lists the declaration's type last read took (FTEF-18.15).
    type_lists: usize,
    /// Whether the member just read is a bitfield, which a `,` does not go on with.
    after_bitfield: bool,
    /// Whether the struct member being read is `static` or `virtual`, a global of the struct's
    /// that takes a body or value (FTEF-6.7).
    member_global: bool,
    /// Whether the struct member being read has a function type, whose body a `{` starts.
    member_function: bool,
    /// The class whose members are being read.
    class_name: Option<String>,
    /// For each token, the index of the `}` that pairs with the innermost `{` open before it,
    /// `None` when that `{` never closes: one pass over the tokens, so that a body that
    /// lost its `}` is told apart in constant time at each declaration line (FTEF-18.34).
    brace_close: Vec<Option<usize>>,
    /// The reacc block open, `accglobalsblock` (FTEF-35.4).
    reacc: ReaccBlock,
}

/// For each token index, the index of the `}` pairing with the innermost `{` still open
/// before it. A `}` with no `{` open closes nothing.
fn brace_closes(tokens: &[Tok]) -> Vec<Option<usize>> {
    let mut open_at: Vec<Option<usize>> = Vec::with_capacity(tokens.len().saturating_add(1));
    let mut close_of: Vec<Option<usize>> = vec![None; tokens.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (i, tok) in tokens.iter().enumerate() {
        open_at.push(stack.last().copied());
        match tok.kind {
            K::LBrace => stack.push(i),
            K::RBrace => {
                if let Some(open) = stack.pop()
                    && let Some(slot) = close_of.get_mut(open)
                {
                    *slot = Some(i);
                }
            }
            _ => {}
        }
    }
    open_at.push(stack.last().copied());
    open_at
        .into_iter()
        .map(|open| open.and_then(|o| close_of.get(o).copied().flatten()))
        .collect()
}

impl<'a> Parser<'a> {
    pub(crate) fn new(
        input: Input<'a>,
        dialect: Dialect,
        edits: &[(usize, KeywordEdit)],
        flags: &[(usize, CompilerFlags)],
        seams: &[usize],
        before: &Before,
    ) -> Self {
        let brace_close = brace_closes(&input.tokens);
        let mut parser = Self {
            input,
            dialect,
            pos: 0,
            emitted: 0,
            last_end: 0,
            builder: Builder::default(),
            errors: Vec::new(),
            muted: false,
            useful: false,
            labels: Vec::new(),
            depth: 0,
            too_deep: false,
            open_items: 0,
            rest_skipped: false,
            bodies: 0,
            block_depth: 0,
            params: Vec::new(),
            keywords: Keywords::default(),
            edits: edits.to_vec(),
            applied: 0,
            keyword_marks: Vec::new(),
            flags: flags.to_vec(),
            types: before
                .types
                .iter()
                .map(|t| DeclaredType {
                    name: t.name.clone(),
                    depth: 0,
                    function: t.kind == DeclaredTypeKind::Function,
                })
                .collect(),
            blocks: Vec::new(),
            seams: seams.to_vec(),
            open_blocks: 0,
            unary_not: false,
            in_typedef: false,
            recovering: false,
            type_derived: false,
            type_lists: 0,
            after_bitfield: false,
            member_global: false,
            member_function: false,
            type_function: false,
            class_name: None,
            brace_close,
            reacc: before.reacc,
        };
        parser.sync_keywords();
        parser
    }

    /// The `extern` blocks read (FTEF-21.17).
    pub(crate) fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The spans of the tokens of a preprocessor's text that were lexed with other flags than
    /// `preprocessor`, the flags the preprocessor lexed them with, those of an `extern` block
    /// (FTEF-21.17); their lexical errors and warnings become the parser's.
    pub(crate) fn relexed(&mut self, preprocessor: &[(usize, CompilerFlags)]) -> Vec<Span> {
        let spans: Vec<Span> = self
            .input
            .tokens
            .iter()
            .map(|t| t.span)
            .filter(|span| {
                qc_lexer::LexFlags::at(&self.input.flags, span.start)
                    != CompilerFlags::at(preprocessor, span.start).lex()
            })
            .collect();
        let within = |d: &Diagnostic| {
            spans.iter().any(|span| {
                span.start <= d.span.start
                    && d.span.start < span.end.max(span.start.saturating_add(1))
            })
        };
        let lexical = std::mem::take(&mut self.input.lexical);
        self.errors.extend(lexical.into_iter().filter(within));
        spans
    }

    /// The tree, every diagnostic, lexical ones included, in source order, and the keywords
    /// each token was read with.
    pub(crate) fn finish(mut self) -> Finished {
        let mut diagnostics = self.input.diagnostics;
        diagnostics.extend(self.errors);
        diagnostics.sort_by_key(|d| d.span.start);
        self.keyword_marks
            .dedup_by(|later, earlier| later.1 == earlier.1);
        // A body's types end with its block (FTEF-20.15); the file's own carry on.
        let types = self
            .types
            .iter()
            .filter(|t| t.depth == 0)
            .map(|t| DeclaredTypeName {
                name: t.name.clone(),
                kind: if t.function {
                    DeclaredTypeKind::Function
                } else {
                    DeclaredTypeKind::Value
                },
            })
            .collect();
        Finished {
            green: self.builder.finish(),
            diagnostics,
            keywords: self.keyword_marks,
            after: Before {
                types,
                reacc: self.reacc,
            },
        }
    }

    /// Whether the parser is in an FTEQCC dialect, so the FTEQCC constructs (FTE-2 to FTE-16)
    /// are parsed rather than rejected.
    fn fteqcc(&self) -> bool {
        self.dialect.has_fteqcc_extensions()
    }

    /// The parse of a text's last pass, this parser's, which read it with the `extern` blocks
    /// `blocks`.
    pub(crate) fn into_parse(
        mut self,
        text: Text,
        edits: &[(usize, qc_preproc::FlagEdit)],
        blocks: &[Block],
        marks: Vec<(usize, CompilerFlags)>,
        lex: Vec<(usize, qc_lexer::LexFlags)>,
    ) -> crate::Parse {
        let relexed = if text == Text::Preprocessed && !blocks.is_empty() {
            self.relexed(&flags::marks(edits, &[], flags::Reading::Lexed))
        } else {
            Vec::new()
        };
        let Finished {
            green,
            diagnostics,
            keywords,
            after,
        } = self.finish();
        crate::Parse {
            green,
            diagnostics,
            flags: marks,
            lex,
            keywords,
            after,
            relexed,
        }
    }
}
