// SPDX-License-Identifier: GPL-3.0-or-later

//! Reporting errors and warnings, one error to a statement.

use qc_lexer::{Code, Diagnostic, Span};

use super::{FTEQCC_MAX_NAME, LIMIT_QCC_MAX_NAME, Parser};
use crate::kind::SyntaxKind as K;

/// The byte a character of a token's text stands for: the text holds each byte as the
/// character of its code (`Tok::text`).
pub(super) fn latin1_byte(c: char) -> u8 {
    u8::try_from(u32::from(c)).unwrap_or(b'?')
}

impl Parser<'_> {
    pub(super) fn error_at(&mut self, code: Code, message: impl Into<String>, span: Span) {
        if self.muted {
            return;
        }
        self.muted = true;
        self.errors.push(Diagnostic {
            code,
            message: message.into(),
            span,
        });
    }

    /// Reports a warning. A warning does not mute the errors after it, since it does not
    /// abandon the statement or declaration it is in. Past the nesting limit it is not
    /// reported: the rest of the statement or declaration is skipped (QC-27.16), and the
    /// constructs it unwinds through, which read nothing more, would each warn of the token
    /// after the skip at one place (QC-27.21, QCD-1.6).
    pub(super) fn warning_at(&mut self, code: Code, message: impl Into<String>, span: Span) {
        if self.too_deep {
            return;
        }
        self.errors.push(Diagnostic {
            code,
            message: message.into(),
            span,
        });
    }

    pub(super) fn error(&mut self, code: Code, message: impl Into<String>) {
        let span = self.current_span();
        self.error_at(code, message, span);
    }

    /// `PR_ParseName`'s error at the current token: id's "not a name" (QCD-3.1); FTEQCC's
    /// "\"TOKEN\" - not a name", or "unexpected EOF" at the end of the file (`QCC_PR_ParseName`,
    /// QCD-3.62).
    pub(super) fn not_a_name(&mut self) {
        let message = if self.fteqcc() && self.current().is_none() {
            "unexpected EOF".to_owned()
        } else {
            self.not_a_name_message(&self.found())
        };
        self.error(Code::E0201, message);
    }

    /// The text of [`Self::not_a_name`] for the token `token`.
    pub(super) fn not_a_name_message(&self, token: &str) -> String {
        if self.fteqcc() {
            format!("\"{token}\" - not a name")
        } else {
            "not a name".to_owned()
        }
    }

    /// `PR_Expect`'s error: "expected X, found Y" (QCD-3.4).
    pub(super) fn expected(&mut self, what: &str) {
        let message = format!("expected {what}, found {}", self.found());
        self.error(Code::E0204, message);
    }

    pub(super) fn expect(&mut self, kind: K, what: &str) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            self.expected(what);
            false
        }
    }

    /// Whether `name` is "name too long" to `PR_ParseName`, `strlen(pr_token) >= MAX_NAME-1`:
    /// id's `MAX_NAME` is 64 (QC-3.3), FTEQCC's 256 (FTEF-15.7).
    pub(super) fn too_long(&self, name: &str) -> bool {
        let max = if self.fteqcc() {
            FTEQCC_MAX_NAME
        } else {
            LIMIT_QCC_MAX_NAME
        };
        name.len() >= max.saturating_sub(1)
    }

    /// Reports an FTEQCC keyword construct used under the vanilla profile (QCD-6.10, E0510).
    ///
    /// The span is the construct's keyword. The FTEQCC dialect accepts the construct and
    /// never calls this; the vanilla dialect reports it once and then parses the construct
    /// the same way, so the tree keeps its shape (QCD-1.4).
    pub(super) fn extension(&mut self, name: &str, span: Span) {
        self.error_at(
            Code::E0510,
            format!("{name} is an FTEQCC extension, not in vanilla QuakeC"),
            span,
        );
    }
}
