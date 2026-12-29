// SPDX-License-Identifier: GPL-3.0-or-later

//! A file: its declarations one after another, and `extern` blocks of them.

use qc_lexer::Code;
use qc_preproc::Keyword;

use super::Parser;
use super::recover::Scope;
use super::report::latin1_byte;
use crate::flags::{Block, Linkage};
use crate::kind::SyntaxKind as K;

/// Where a declaration is, which decides what its declarators define (FTEF-20.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Site {
    /// At file level: each declarator is a global definition.
    File,
    /// In a function body: each declarator is a local definition.
    Body,
    /// In a class body: each declarator is a member, which `QCC_PR_DummyDef` does not name.
    Member,
}

impl Site {
    /// Where a declaration here recovers: inside a block, which stops at the block's `}`.
    pub(super) const fn scope(self) -> Scope {
        match self {
            Self::File => Scope::File,
            Self::Body | Self::Member => Scope::Block,
        }
    }
}

impl Parser<'_> {
    /// A whole file: declarations, and the trivia and directives around them (QC-11.1).
    pub(crate) fn source_file(&mut self) {
        self.builder.start_node(K::SourceFile);
        while self.current().is_some() {
            self.start_item();
            let before = self.pos;
            self.item();
            self.end_item();
            if self.pos == before {
                self.bump_error();
            }
        }
        self.flush();
        self.finish_node();
    }

    /// One file-level item, what `QCC_PR_ParseDefs` reads at file level: a declaration or one of
    /// the FTEQCC dialect's file-level constructs.
    fn item(&mut self) {
        if self.fteqcc() && !self.defs_start() {
            // FTE-17.3, FTEF-21.17: `QCC_PR_ParseDefs` skips any `;` and then reads a definition.
            return;
        }
        // FTEF-35.3 to FTEF-35.5: under `acc`, reacc's `CodeSys` and blocks come first.
        if self.fteqcc() && self.reacc_defs() {
            return;
        }
        if self.fteqcc() && self.at_extern_block() {
            // FTEF-21.17: `extern` and a string, as the first qualifier.
            self.extern_block(Site::File);
        } else if self.fteqcc() && self.at_typedef() {
            self.typedef_decl(Site::File);
        } else if self.fteqcc() && self.at_enum_body() {
            self.enum_decl();
        } else if self.fteqcc() && self.at_class() {
            // FTEF-9.1: a class, or its forward declaration, after any qualifiers.
            self.class_decl();
        } else if self.fteqcc() && self.at_accessor() {
            // FTEF-10.1: an accessor type.
            self.accessor_decl();
        } else if self.fteqcc()
            && self.at_struct_keyword(0)
            && (self.nth(1).is_some_and(|t| t.kind == K::LBrace)
                || (self.nth(1).is_some_and(|t| t.kind == K::Name)
                    && self
                        .nth(2)
                        .is_some_and(|t| matches!(t.kind, K::LBrace | K::Semicolon | K::Colon))))
        {
            // FTEF-6.1: a named struct or union, or its forward declaration.
            self.struct_decl();
        } else if self.starts_declaration() {
            self.declaration();
        } else {
            let message = format!("\"{}\" is not a type", self.found());
            self.error(Code::E0203, message);
            self.recover_past(Scope::File);
        }
    }

    /// Whether an `extern` block starts here (FTEF-21.17): `extern`, with its keyword, then a
    /// string, `if (!hadmodifier && pr_token_type == tt_immediate &&
    /// pr_immediate_type==type_string)`, so only as the first qualifier.
    pub(super) fn at_extern_block(&self) -> bool {
        self.at_extern_block_at(0)
    }

    /// [`Self::at_extern_block`] at the token `n` ahead.
    pub(super) fn at_extern_block_at(&self, n: usize) -> bool {
        self.kw(n, Keyword::Extern)
            && self
                .nth(n.saturating_add(1))
                .is_some_and(|t| t.kind == K::StringLit)
    }

    /// The start of one `QCC_PR_ParseDefs`: its `while (QCC_PR_CheckToken(";"))`, then a
    /// definition, which the end of the text is not, the error `QCC_PR_ParseType` gives
    /// (FTEF-21.17, `"" is not a type`). False, with the error reported, when none follows. A `}`
    /// is no definition either, but its error, `"}" is not a type`, is the one the definition's
    /// own parse gives.
    fn defs_start(&mut self) -> bool {
        while self.at(K::Semicolon) {
            self.bump();
        }
        if self.current().is_some() {
            return true;
        }
        let message = format!("\"{}\" is not a type", self.found());
        self.error(Code::E0203, message);
        false
    }

    /// `extern "C" { ... }`, `extern "C"` and one definition, and the same for `"QC"` and any
    /// other string (FTEF-21.17), at `site`: the string's parts joined, as `QCC_PR_LexString`
    /// joins them, and compared in any case up to the first NUL. The flags it sets hold from the
    /// token after the string to the token after the one that follows the block, as FTEQCC
    /// lexed them; the block is recorded for the pass that lexes the text with them. Each block
    /// is one level of nesting (FTEF-18.32).
    pub(super) fn extern_block(&mut self, site: Site) {
        self.nested(|parser| parser.extern_block_inner(site));
    }

    fn extern_block_inner(&mut self, site: Site) {
        self.start_node(K::ExternBlock);
        if !self.at_extern_block() {
            // `local extern "C" ...`: `QCC_PR_ParseStatement` reads `local` and then
            // `QCC_PR_ParseDefs`, whose first qualifier is the `extern`.
            self.bump();
        }
        self.bump();
        let mut text = Vec::new();
        let mut first = true;
        while let Some(tok) = self.current().filter(|t| {
            t.kind == K::StringLit && (first || self.seams.binary_search(&t.span.start).is_err())
        }) {
            first = false;
            text.extend(tok.text.chars().map(latin1_byte));
            self.bump();
        }
        let linkage = Linkage::of(&text);
        let start = self.current_span().start;
        if self.at(K::LBrace) {
            self.bump();
            self.open_blocks = self.open_blocks.saturating_add(1);
            loop {
                if self.at(K::RBrace) {
                    self.bump();
                    break;
                }
                if self.current().is_none() {
                    // `if (pr_token_type == tt_eof) { QCC_PR_Expect ("}"); break; }`
                    self.expected("}");
                    break;
                }
                let before = self.pos;
                self.outermost_item(|parser| parser.block_item(site));
                if self.pos == before {
                    self.bump_error();
                }
            }
            self.open_blocks = self.open_blocks.saturating_sub(1);
        } else {
            // `QCC_PR_ParseDefs(NULL, false);`
            self.block_item(site);
        }
        // The token after the block's last is lexed before the flags are restored, and read
        // after.
        let lookahead = self.current_span().start;
        let end = self
            .nth(1)
            .map_or(self.input.source.len(), |t| t.span.start);
        self.blocks.push(Block {
            start,
            lookahead,
            end,
            linkage,
        });
        self.finish_node();
    }

    /// One definition of an `extern` block at `site`: an item at file level, a local definition
    /// in a body (FTEF-21.17).
    fn block_item(&mut self, site: Site) {
        if !self.defs_start() {
            return;
        }
        match site {
            Site::File => self.item(),
            Site::Body | Site::Member => {
                if self.at_extern_block() {
                    self.extern_block(site);
                } else if self.fteqcc() && self.at_typedef() {
                    // `QCC_PR_ParseDefs` reads `typedef` among the qualifiers (FTEF-21.14).
                    self.typedef_decl(site);
                } else {
                    self.local_decl(false);
                }
            }
        }
    }

    /// Whether the current token starts a top-level declaration. Vanilla: a `.` or a type
    /// keyword (QC-11.1). FTEQCC also starts one at a `const`/`var`/`nosave` qualifier
    /// (FTE-10 to FTE-12) or at a user-defined type name followed by a name (FTE-14.2), such
    /// as `poseInfo poses[]`.
    fn starts_declaration(&self) -> bool {
        let Some(tok) = self.current() else {
            return false;
        };
        if matches!(tok.kind, K::Dot | K::DotDot) || self.at_field_ellipsis(0) {
            return true;
        }
        if tok.kind == K::LBracket && self.fteqcc() {
            return self.fte_starts_declaration();
        }
        if tok.kind != K::Name {
            return false;
        }
        if self.type_word(0).is_some() {
            return true;
        }
        if !self.fteqcc() {
            return false;
        }
        // FTEF-15.1: at file level every declaration starts with its qualifiers and a type,
        // and a name that is no statement word may be a type the program defines.
        self.fte_starts_declaration()
    }
}
