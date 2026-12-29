// SPDX-License-Identifier: GPL-3.0-or-later

//! Macro expansion in the vanilla dialect (QC-9.4, QC-9.5), which works on tokens.

use std::fmt::Write as _;
use std::rc::Rc;

use qc_lexer::{Code, Punct, Token, TokenKind};

use super::Preprocessor;
use super::hide::{Hide, Live, hidden, hide_with};
use super::macros::Macro;
use super::output::{Expansion, ExpansionId, PpToken};
use super::run::{FTE_MAX_EXPANDED_TOKENS, Guard, Item, Place, Run};
use super::source::{FileSpan, Loader};

/// What [`Preprocessor::collect_args`] read of a vanilla macro's arguments (QC-9.10): every token
/// but the closing `)`, the arguments, and the `)`, `None` when the text ends first.
struct CollectedArgs {
    collected: Vec<Item>,
    args: Vec<Vec<Item>>,
    close: Option<Item>,
}

impl<L: Loader> Preprocessor<L> {
    /// Expands `item` if it names a macro it may expand to (QC-9.4, QC-9.10), or in an FTEQCC
    /// dialect a built-in constant (FTEF-14.82), which [`Self::fte_try_expand`] does. Returns
    /// the item when it is not replaced. A use past the bound on a file's expansions (QC-9.18)
    /// is left as written, with `E0120` the first time.
    pub(super) fn try_expand(&mut self, run: &mut Run, item: Item) -> Option<Item> {
        if self.dialect.has_fteqcc_extensions() {
            return self.fte_try_expand(run, item);
        }
        let TokenKind::Name(name) = &item.tok.kind else {
            return Some(item);
        };
        let Guard::HideSets(live) = &run.guard else {
            return Some(item);
        };
        if hidden(live, &item.hide, name) {
            return Some(item);
        }
        let Some(mac) = self.macros.get(name).cloned() else {
            return Some(item);
        };
        let name = name.clone();
        let mut use_span = item.tok.span;
        let mut args = Vec::new();
        // What a use that is not expanded after all gives back, its arguments read.
        let mut collected_back = Vec::new();
        if let Some(params) = &mac.params {
            let open = match self.next_item(run) {
                Some(next) if next.tok.kind == TokenKind::Punct(Punct::LParen) => next,
                Some(next) => {
                    run.pending.push(next);
                    return Some(item);
                }
                None => return Some(item),
            };
            let read = self.collect_args(run, open);
            let mut collected = read.collected;
            args = read.args;
            let Some(close) = read.close else {
                run.report(
                    Code::E0117,
                    format!("unterminated argument list for macro {name}"),
                    item.tok.span,
                );
                run.pending.extend(collected.into_iter().rev());
                return Some(item);
            };
            if params.is_empty() && args.len() == 1 && args.first().is_some_and(Vec::is_empty) {
                args.clear();
            }
            if close.tok.span.file == use_span.file
                && close.tok.span.span.end >= use_span.span.start
            {
                use_span.span.end = close.tok.span.span.end;
            }
            collected.push(close);
            if args.len() != params.len() {
                let message = format!(
                    "macro {name} expects {} arguments, found {}",
                    params.len(),
                    args.len()
                );
                run.report(Code::E0116, message, use_span);
                run.pending.extend(collected.into_iter().rev());
                return Some(item);
            }
            collected_back = collected;
        }
        let Guard::HideSets(lives) = &mut run.guard else {
            return Some(item);
        };
        let live = Rc::clone(lives.entry(name.clone()).or_default());
        let hide = hide_with(&item.hide, &live);
        let id = ExpansionId::new(self.expansions.len());
        let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
        let result = (!run.expanded.over_bound())
            .then(|| Self::substitute(&mac, &args, id, (&hide, &live), limit))
            .flatten();
        let Some(result) = result else {
            run.expanded.tokens = FTE_MAX_EXPANDED_TOKENS;
            run.expanded.report(use_span, &mut run.out.diagnostics);
            run.pending.extend(collected_back.into_iter().rev());
            return Some(item);
        };
        run.expanded.expansions = run.expanded.expansions.saturating_add(1);
        run.expanded.tokens = run.expanded.tokens.saturating_add(result.len());
        self.expansions.push(Expansion {
            name,
            use_span,
            definition: FileSpan {
                file: mac.file,
                span: mac.name_span,
            },
            parent: item.tok.expansion,
        });
        run.pending.extend(result.into_iter().rev());
        None
    }

    /// The tokens of an argument, `items`, as the expansion `id` writes them, each as it
    /// touches the one before it (QC-9.16), with a hide set made from `live`.
    fn argument_pieces(items: &[Item], id: ExpansionId, live: &Live) -> Vec<Item> {
        let mut pieces: Vec<Item> = Vec::with_capacity(items.len());
        let mut before: Option<&Item> = None;
        for a in items {
            let follows = before
                .filter(|before| a.tok.touches(&before.tok))
                .and_then(|_| pieces.last().map(|item| item.tok.span));
            pieces.push(Item {
                tok: PpToken {
                    kind: a.tok.kind.clone(),
                    span: a.tok.span,
                    expansion: Some(id),
                    spelling: a.tok.spelling.clone(),
                    follows,
                },
                hide: hide_with(&a.hide, live),
                place: Place::File,
            });
            before = Some(a);
        }
        pieces
    }

    /// The body of `mac` with its parameters replaced by `args` (QC-9.4) in the vanilla
    /// dialect: a body token follows the one before it where the two touch in the body, an
    /// argument's tokens follow each other as they touch, and an argument stays apart from the
    /// body (QC-9.16). `None`, with nothing written, when it would hold more than `limit`
    /// tokens (QC-9.18): each body token is one and each parameter its argument's. Under
    /// FTEQCC [`Self::fte_try_expand`] writes the expansion.
    fn substitute(
        mac: &Macro,
        args: &[Vec<Item>],
        id: ExpansionId,
        (hide, live): (&Hide, &Live),
        limit: usize,
    ) -> Option<Vec<Item>> {
        let params = mac.params.as_deref().unwrap_or_default();
        let param_of = |token: &Token| match &token.kind {
            TokenKind::Name(n) => params.iter().position(|p| p.as_slice() == n.as_bytes()),
            _ => None,
        };
        let size = mac.tokens().iter().fold(0_usize, |size, (_, token)| {
            let written = param_of(token).map_or(1, |arg| args.get(arg).map_or(0, Vec::len));
            size.saturating_add(written)
        });
        if size > limit {
            return None;
        }
        let mut result: Vec<Item> = Vec::with_capacity(size);
        let mut last_in_body: Option<FileSpan> = None;
        let mut after_argument = false;
        for (file, token) in mac.tokens() {
            let here = FileSpan {
                file: *file,
                span: token.span,
            };
            let touches = !after_argument
                && last_in_body
                    .is_some_and(|last| last.file == here.file && last.span.end == here.span.start);
            last_in_body = Some(here);
            if let Some(arg) = param_of(token) {
                let items = args.get(arg).map_or_default(Vec::as_slice);
                result.extend(Self::argument_pieces(items, id, live));
                after_argument = true;
                continue;
            }
            after_argument = false;
            let follows = touches
                .then(|| result.last().map(|item| item.tok.span))
                .flatten();
            result.push(Item {
                tok: PpToken {
                    kind: token.kind.clone(),
                    span: here,
                    expansion: Some(id),
                    spelling: mac
                        .spelled
                        .as_ref()
                        .and_then(|text| text.get(token.span.range()))
                        .map(str::to_owned),
                    follows,
                },
                hide: hide.clone(),
                place: Place::File,
            });
        }
        Some(result)
    }

    /// Reads a vanilla function-like macro's arguments after its `(`, `open`, up to the matching
    /// `)` (QC-9.10).
    fn collect_args(&mut self, run: &mut Run, open: Item) -> CollectedArgs {
        let mut read = CollectedArgs {
            collected: vec![open],
            args: Vec::new(),
            close: None,
        };
        let mut depth = 0_usize;
        let mut current = Vec::new();
        loop {
            let Some(item) = self.next_item(run) else {
                return read;
            };
            match item.tok.kind {
                TokenKind::Punct(Punct::RParen) if depth == 0 => {
                    read.args.push(current);
                    read.close = Some(item);
                    return read;
                }
                TokenKind::Punct(Punct::Comma) if depth == 0 => {
                    read.args.push(std::mem::take(&mut current));
                }
                TokenKind::Punct(Punct::LParen) => {
                    depth = depth.saturating_add(1);
                    current.push(item.clone());
                }
                TokenKind::Punct(Punct::RParen) => {
                    depth = depth.saturating_sub(1);
                    current.push(item.clone());
                }
                _ => current.push(item.clone()),
            }
            read.collected.push(item);
        }
    }
}

/// `bytes` as a QuakeC string literal, the spelling of a string an FTEQCC expansion made
/// (QC-9.16, FTEF-14.31, FTEF-14.74): `"`, `\`, a line break and a carriage return escaped,
/// and a byte of 0x80 or more written as `\x` and its two hex digits, which an FTEQCC string
/// reads back as that byte (FTEF-13.11), so the spelling is UTF-8 and reads back as `bytes`.
pub(super) fn quote_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_add(2));
    out.push('"');
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            0x80..=0xff => _ = write!(out, "\\x{b:02x}"),
            _ => out.push(char::from(b)),
        }
    }
    out.push('"');
    out
}
