// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler, QCC_FindBestInclude

//! The directives that name files: `#include`, `#includelist`, `#merge` and `#datafile`.

use crate::fte_directive::scan::LineEnd;
use crate::fte_directive::state::Position;
use crate::fte_directive::word::Fault;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use qc_lexer::{Code, Dialect};

use super::graph::{FileStart, Lists};
use super::load::qcc_cached_text;
use super::lossy;
use super::paths::{include_candidates, join_paths, lexical_name};
use super::scan::{EOF_IN_COMMENT, Junk, WhiteStop, byte_at, skip_to_end_of_line};
use super::state::{Bytes, Resume};
use super::word::{WORD_TOO_LONG, simple_get_token, too_long};
use crate::fte_keywords::KeywordEdit;
use crate::fte_tables::FteFlag;
use crate::run::{OpenList, Run};
use crate::{BuildFile, FileKind, FileSpan, Loader, Preprocessor};

/// PRJ-5.18: the C preprocessor's limit on nested `#include`s, GCC's: "We impose an arbitrary
/// limit of 200 levels, to avoid runaway recursion."
const CPP_MAX_INCLUDE_DEPTH: usize = 200;

impl<L: Loader> Preprocessor<L> {
    /// An `#includelist` whose `#` is at `hash` and whose list starts at `from`, as
    /// `QCC_PR_Precompiler` reads it (FTEF-14.41): words, each after white space read as
    /// `QCC_PR_LexWhitespace(false)` reads it, which runs the directives at the starts of its
    /// lines, up to the word `#endlist`, whose line ends the list. The words name files the
    /// project graph compiles (PRJ-5.3). At the end of the text, reached or made by a directive
    /// in the list, "#includelist without #endlist". With [`Lists::InPlace`] the files are read
    /// next, in their order (PRJ-6.9).
    pub(super) fn fte_include_list(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        (from, position): (usize, Position),
    ) -> Resume {
        let text = bytes.bytes();
        let reading = bytes.reading();
        let mut at = from;
        let mut names = VecDeque::new();
        loop {
            let next = match self.fte_whitespace(run, bytes, at) {
                Ok(next) => Some(next),
                Err(WhiteStop::Ended) => None,
                // FTEF-14.67: the compile's error is the comment's, and the list ends with it.
                Err(WhiteStop::Unclosed(open)) => {
                    let span = reading.place(open..open.saturating_add(2));
                    run.report(Code::E0501, EOF_IN_COMMENT, span);
                    return Resume::End;
                }
            };
            let word = next.map(|next| (next, simple_get_token(text, next)));
            match word {
                Some((next, (Some(word), stop))) if text.get(word.clone()) == Some(b"#endlist") => {
                    let end = skip_to_end_of_line(text, stop, Junk::Checked);
                    let resume = end.resume(run, &reading, next);
                    let read = run.lists == Lists::InPlace
                        && position == Position::Line
                        && matches!(bytes, Bytes::File(..));
                    if read {
                        run.open_lists.push(OpenList {
                            depth: run.cursors.len(),
                            names,
                            unit: run.unit.clone(),
                        });
                        self.next_listed(run);
                    }
                    return resume;
                }
                Some((next, (Some(word), stop))) if too_long(Some(&word)) => {
                    let span = reading.place(next..stop);
                    run.report(Code::E0121, WORD_TOO_LONG, span);
                    return Resume::End;
                }
                Some((_, (Some(word), stop))) => {
                    let name = text.get(word.clone()).unwrap_or_default().to_vec();
                    names.push_back((name, reading.place(word)));
                    at = stop;
                    if text.get(at) == Some(&b'\r') {
                        at = at.saturating_add(1);
                    }
                }
                Some((_, (None, stop))) if byte_at(text, stop).is_some() => {
                    at = stop.saturating_add(1);
                }
                // "eof in includelist".
                Some((_, (None, _))) | None => {
                    let span = reading.place(hash..from.max(hash.saturating_add(1)));
                    run.report(Code::E0406, "#includelist without #endlist", span);
                    return Resume::End;
                }
            }
        }
    }

    /// Opens the next file of the innermost list read in place, when every file above the list's
    /// own is read, as `QCC_Include` compiles it: it is `compilingfile` while it is read. One that
    /// cannot be read is passed over, as the project graph reports it (PRJ-5.3).
    pub(crate) fn next_listed(&mut self, run: &mut Run) {
        while let Some(list) = run
            .open_lists
            .last_mut()
            .filter(|list| list.depth == run.cursors.len())
        {
            let Some((name, at)) = list.names.pop_front() else {
                run.unit = std::mem::take(&mut list.unit);
                run.open_lists.pop();
                return;
            };
            run.unit.clone_from(&list.unit);
            if let Ok(found) = self.find_include(run, &name, at) {
                let unit = found.0.clone();
                if self.read_included(run, found, (at, FileStart::Compiled)) {
                    run.unit = unit;
                    return;
                }
            }
        }
    }

    /// `#include` whose `#` is at `hash` in `bytes`, met at `position`, with its name and its
    /// line's end as they were read.
    pub(super) fn fte_include_line(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        (name, end): (Result<Vec<u8>, Fault>, LineEnd),
        position: Position,
    ) -> Resume {
        let reading = bytes.reading();
        let at = reading.place(hash..end.at.max(hash.saturating_add(1)));
        let name = match name {
            Ok(name) => name,
            Err(fault) => {
                run.report(Code::E0113, fault.message(), at);
                return Resume::At(end.at);
            }
        };
        let resume = end.resume(run, &reading, hash);
        // `if (!*newfile) return;`: an empty name includes nothing, anywhere.
        if name.is_empty() {
            return resume;
        }
        if position == Position::Line && matches!(bytes, Bytes::File(..)) {
            self.fte_include(run, &name, at);
        } else {
            let message = "#include where this profile does not follow it";
            run.report(Code::E0121, message, at);
        }
        resume
    }

    /// `#include` of `name`, at `at` (FTEF-14.40): `QCC_FindBestInclude(msg, compilingfile,
    /// false)` names the first file that loads of the name joined to the file being compiled and
    /// then to each include directory, and the file is read next, unless a `#pragma once`
    /// marked that name. `name` is not empty. Under GMQCC the name is joined first to the file
    /// the directive is in, as `ftepp_include_find` tries `ftepp->includename` before
    /// `ftepp->itemname` (PRJ-5.12).
    pub(super) fn fte_include(&mut self, run: &mut Run, name: &[u8], at: FileSpan) {
        match self.find_include(run, name, at) {
            Ok(found) => {
                self.read_included(run, found, (at, FileStart::Included));
            }
            Err(message) => run.report(Code::E0111, message, at),
        }
    }

    /// The first file that loads of those `name`, written at `at`, may name: its name, its path
    /// and its bytes; or why there is none.
    fn find_include(
        &mut self,
        run: &Run,
        name: &[u8],
        at: FileSpan,
    ) -> Result<(Vec<u8>, PathBuf, Vec<u8>), String> {
        let mut names = include_candidates(name, &run.unit, &self.fte.include_dirs);
        if self.dialect == Dialect::Gmqcc
            && let Some(cursor) = run.cursors.iter().rev().find(|c| c.file == at.file)
        {
            let here = join_paths(name, &cursor.read_as);
            let path = self.open_path(Path::new(&lossy(&here)));
            let known = names
                .iter()
                .any(|name| self.open_path(Path::new(&lossy(name))) == path);
            if !known {
                names.insert(0, here);
            }
        }
        let mut first_error = None;
        let mut found = None;
        for candidate in &names {
            let path = self.open_path(Path::new(&lossy(candidate)));
            match self.file_rules.open(&mut self.loader, &path) {
                Ok((path, text)) => {
                    found = Some((candidate.clone(), path, text));
                    break;
                }
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        found.ok_or_else(|| {
            let shown = lossy(names.first().map_or_default(Vec::as_slice));
            let reason = first_error.map_or_default(|e| e.to_string());
            format!("cannot include {shown}: {reason}")
        })
    }

    /// Reads the file `full` at `path`, of the bytes `text`, next, brought in at `at` and starting
    /// as `start` says. Returns whether it is read: a file marked by `#pragma once` is not, nor
    /// one that is open.
    fn read_included(
        &mut self,
        run: &mut Run,
        (full, path, text): (Vec<u8>, PathBuf, Vec<u8>),
        (at, start): (FileSpan, FileStart),
    ) -> bool {
        // PRJ-5.9: `#pragma once` marks the file; PRJ-5.17: under GMQCC by the file a name
        // reaches, `"../teams.qh"` as Xonotic writes it among them.
        if self.fte.once.contains(&self.once_name(full.clone())) {
            return false;
        }
        // PRJ-5.18: under GMQCC a file already open is read again inside itself, as the C
        // preprocessor reads it, up to its nesting limit.
        let recursive = match self.dialect {
            Dialect::Gmqcc => run.cursors.len() >= CPP_MAX_INCLUDE_DEPTH,
            _ => run.cursors.iter().any(|c| c.path == path),
        };
        if recursive {
            let message = format!("recursive #include of {}", path.display());
            run.report(Code::E0112, message, at);
            return false;
        }
        // FTEF-21.40: `QCC_LoadFile` keeps the file it reads for the zip after the progs.
        let cached = BuildFile {
            name: full.clone(),
            bytes: qcc_cached_text(text.clone()),
        };
        run.out.embedded.push((FileKind::Code, cached));
        let included = self.add_source(run, path.clone(), text, start);
        let cursor = self.cursor(included, path, full, start.text_start());
        run.cursors.push(cursor);
        true
    }

    /// The bytes of the file `name` names, as `externs->ReadFile(filename, ...)` opens it from
    /// FTEQCC's working directory (FTEF-14.93, FTEF-14.94); `None` when it cannot be read.
    fn build_file(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let path = self.open_path(Path::new(&lossy(name)));
        self.file_rules
            .open_whole(&mut self.loader, &path)
            .ok()
            .map(|(_, bytes)| bytes)
    }

    /// `#merge "NAME"`, whose line is `place` (FTEF-14.93): the progs it reads, kept at the next
    /// token, from which `wrap` and `weak` are on; `None` when it is refused, which, as
    /// `QCC_Error`, stops the compile.
    pub(super) fn merge(&mut self, run: &mut Run, name: Vec<u8>, place: FileSpan) -> Option<()> {
        // `QCC_Error (ERR_COULDNTOPENFILE, "Couldn't open file %s", filename)`.
        let Some(bytes) = self.build_file(&name) else {
            let message = format!("Couldn't open file {}", lossy(&name));
            run.report(Code::E0121, message, place);
            return None;
        };
        let file = BuildFile { name, bytes };
        if let Err(refusal) = file.merged_progs() {
            run.report(Code::E0121, refusal.message(&lossy(&file.name)), place);
            return None;
        }
        // `keyword_weak = true; keyword_wrap = true;`
        let set = [FteFlag::WrapKeyword, FteFlag::WeakKeyword];
        for flag in set {
            self.fte.flags.set(flag, true);
        }
        let edit = KeywordEdit::of_flags(&set, self.fte.keywords());
        let index = run.out.tokens.len();
        run.out.keywords.push((index, edit));
        run.out.merges.push((index, file, place));
        Some(())
    }

    /// `#datafile "NAME"`, whose line is `place` (FTEF-14.94): the file it adds to the output;
    /// `None` when it cannot be read, which, as `externs->Abort`, stops the compile.
    pub(super) fn data_file(
        &mut self,
        run: &mut Run,
        name: Vec<u8>,
        place: FileSpan,
    ) -> Option<()> {
        // `externs->Abort("failed to find file %s", filename)`.
        let Some(bytes) = self.build_file(&name) else {
            let message = format!("failed to find file {}", lossy(&name));
            run.report(Code::E0121, message, place);
            return None;
        };
        run.out
            .embedded
            .push((FileKind::Data, BuildFile { name, bytes }));
        Some(())
    }

    /// The name `#pragma once` marks and `#pragma includedir` joins its directory to: the file
    /// being compiled (FTEF-14.70), or under GMQCC the file holding the pragma (PRJ-5.12).
    /// The name a `#pragma once` mark is kept and looked up by: as written (PRJ-5.9), and under
    /// GMQCC the file it reaches (PRJ-5.17).
    pub(super) fn once_name(&self, name: Vec<u8>) -> Vec<u8> {
        match self.dialect {
            Dialect::Gmqcc => lexical_name(&name),
            _ => name,
        }
    }

    pub(super) fn pragma_base(&self, run: &Run, bytes: &Bytes) -> Vec<u8> {
        let holding = match bytes {
            Bytes::File(file, _) if self.dialect == Dialect::Gmqcc => {
                run.cursors.iter().rev().find(|c| c.file == *file)
            }
            Bytes::File(..) | Bytes::Chunk(..) => None,
        };
        holding.map_or_else(|| run.unit.clone(), |cursor| cursor.read_as.clone())
    }
}
