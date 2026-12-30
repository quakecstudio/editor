// SPDX-License-Identifier: GPL-3.0-or-later

//! The directives and pragmas that decide which files are read.

use qc_lexer::{Code, Dialect, Directive, Pragma};
use qc_preproc::{FteEvent, Loader, cond, normalize, pragma_include_dir};

use super::cursor::Base;
use super::find::{IncludeDir, Marked};
use super::line::{com_parse_words, first_name, quoted};
use super::{Builder, Via, dir_of, lossy, text};

impl<L: Loader> Builder<'_, L> {
    /// Acts on what the FTEQCC reader of the innermost file met, or ends the file (PRJ-5.13).
    pub(super) fn fte_event(&mut self, event: Option<FteEvent>) {
        let Some(event) = event else {
            self.stack.pop();
            return;
        };
        match event {
            FteEvent::Code => {
                if let Some(unit) = self.unit().filter(|unit| self.listing.contains(unit)) {
                    self.graph.in_place.insert(unit);
                }
            }
            FteEvent::Include { name, line } => {
                self.bring_in(&lossy(Some(&name)), line, Via::Include)
            }
            FteEvent::ListEntry { name, line } => {
                self.listing.extend(self.unit());
                self.bring_in(&lossy(Some(&name)), line, Via::IncludeList);
            }
            FteEvent::Output { name, .. } => {
                if let Some(cursor) = self.stack.last() {
                    let path = dir_of(&cursor.path).join(lossy(Some(&name)));
                    self.graph.declared_output = Some(normalize(&path));
                }
            }
            FteEvent::BuildFile { name, .. } => {
                let path = normalize(&self.graph.dir.join(lossy(Some(&name))));
                if let Ok((_, bytes)) = self.files.open_whole(self.loader, &path) {
                    self.graph.build_files.insert(path, bytes);
                }
            }
            FteEvent::Listed { name, line } => {
                self.bring_in(&lossy(Some(&name)), line, Via::Listed)
            }
            FteEvent::Error {
                code,
                message,
                line,
            } => {
                if let Some(file) = self.stack.last().map(|cursor| cursor.path.clone()) {
                    self.report(code, message.to_owned(), &file, line);
                }
            }
            FteEvent::Pragma { name, text, .. } => self.pragma(&lossy(Some(&name)), &text),
            FteEvent::UnclosedList { line } => {
                if let Some(cursor) = self.stack.last() {
                    let file = cursor.path.clone();
                    let message = "#includelist without #endlist".to_owned();
                    self.report(Code::E0406, message, &file, line);
                }
            }
        }
    }

    pub(super) fn directive(&mut self, name: &str, operand: &[u8], line: u32) {
        let Some(cursor) = self.stack.last_mut() else {
            return;
        };
        let parent = cursor.taking();
        let directive = Directive::from_word(name);
        match directive {
            Some(Directive::Ifdef | Directive::Ifndef) => {
                let defined = first_name(operand).is_some_and(|n| self.state.is_defined(&n));
                cursor
                    .conds
                    .open(defined == (directive == Some(Directive::Ifdef)), ());
            }
            Some(Directive::If) => {
                let value = parent
                    && cond::eval(
                        &lossy(Some(operand)),
                        &|n| self.state.value(n).map(str::to_owned),
                        self.dialect,
                    );
                cursor.conds.open(value, ());
            }
            Some(Directive::Elif | Directive::Elifdef | Directive::Elifndef) => {
                let state = &self.state;
                let dialect = self.dialect;
                cursor.conds.elif(|| match directive {
                    Some(Directive::Elif) => cond::eval(
                        &lossy(Some(operand)),
                        &|n| state.value(n).map(str::to_owned),
                        dialect,
                    ),
                    _ => {
                        let defined = first_name(operand).is_some_and(|n| state.is_defined(&n));
                        defined == (directive == Some(Directive::Elifdef))
                    }
                });
            }
            Some(Directive::Else) => cursor.conds.otherwise(),
            Some(Directive::Endif) => {
                cursor.conds.close();
            }
            _ if !parent => {}
            Some(Directive::Define) => {
                if let Some(macro_name) = first_name(operand) {
                    let body = operand
                        .trim_ascii_start()
                        .get(macro_name.len()..)
                        .unwrap_or_default();
                    self.state
                        .define(macro_name, lossy(Some(body.trim_ascii())));
                }
            }
            Some(Directive::Undef) => {
                if let Some(macro_name) = first_name(operand) {
                    self.state.undefine(&macro_name);
                }
            }
            Some(Directive::Include) => {
                if let Some(path) = quoted(operand) {
                    cursor.pending.push_back((path, line, Via::Include));
                }
            }
            Some(Directive::IncludeList) => cursor.include_list = Some(line),
            Some(Directive::EndList) => cursor.include_list = None,
            Some(Directive::Output) => {
                if let Some(path) = quoted(operand) {
                    self.graph.declared_output = Some(normalize(&dir_of(&cursor.path).join(path)));
                }
            }
            Some(Directive::Pragma) => {
                let operand = operand.trim_ascii_start();
                let len = operand
                    .iter()
                    .take_while(|b| !matches!(b, b' ' | b'\t' | b'('))
                    .count();
                let name = lossy(operand.get(..len));
                self.pragma(&name, operand.get(len..).unwrap_or_default());
            }
            // The rest choose no file and no side of a block.
            Some(
                Directive::Append
                | Directive::Eof
                | Directive::Error
                | Directive::Warning
                | Directive::Message
                | Directive::Copyright
                | Directive::Package
                | Directive::Pack
                | Directive::ForceCrc
                | Directive::Merge
                | Directive::DataFile,
            )
            | None => {}
        }
    }

    /// The pragmas of PRJ-5.6 to PRJ-5.9: the pragma `name`, with the text `args` after it.
    fn pragma(&mut self, name: &str, args: &[u8]) {
        let Some(cursor) = self.stack.last() else {
            return;
        };
        let (args, _, _) = com_parse_words(args, b"", false, None);
        // FTEF-14.70: FTEQCC joins an include directory to the file being compiled and marks
        // that file with `#pragma once`; GMQCC's reading uses the file holding it (PRJ-5.12).
        let (marked, marked_name) = if self.dialect == Dialect::Fteqcc {
            (&cursor.unit, cursor.unit_name.as_ref())
        } else {
            (&cursor.path, cursor.name.as_ref())
        };
        let here = dir_of(marked);
        match Pragma::from_word(name.as_bytes()) {
            Some(Pragma::ProgsDat) => {
                if let Some(path) = args.first() {
                    self.graph.declared_output = Some(normalize(&here.join(path)));
                }
            }
            Some(Pragma::SourceFile) => {
                for name in args {
                    let path = normalize(&self.root_dir.join(name));
                    if !self.graph.sourcefiles.contains(&path) {
                        self.graph.sourcefiles.push(path);
                    }
                }
            }
            Some(Pragma::IncludeDir) => {
                if let Some(dir) = args.first() {
                    // FTEF-14.70: the token with a `/`, joined to the file being compiled.
                    let (name, path) = match marked_name {
                        Some(base) => {
                            let name = text(&pragma_include_dir(dir.as_bytes(), base.as_bytes()));
                            let path = self.open_path(&name);
                            (Some(name), path)
                        }
                        None => (None, normalize(&here.join(dir))),
                    };
                    // A directory given again finds nothing that it did not find the first time,
                    // and a file read many times gives its directory each time (PRJ-5.8).
                    let dir = IncludeDir { name, path };
                    if !self.include_dirs.contains(&dir) {
                        self.include_dirs.push(dir);
                    }
                }
            }
            Some(Pragma::Once) => {
                self.once.insert(Marked::of(marked_name, marked));
            }
            // FTEF-12.18: `autoprototype = *msg?!!atoi(msg):true;`. FTEQCC reads a list-form
            // `progs.src` with its preprocessor, so the pragma there holds for the module.
            Some(Pragma::Autoproto) if matches!(cursor.base, Base::Progs { .. }) => {
                let on = args
                    .first()
                    .is_none_or(|n| cond::fte_atoi(n.as_bytes()) != 0);
                self.graph.autoproto = Some(on);
            }
            // The rest name no file (PRJ-5.6 to PRJ-5.9), as does `autoproto` in a source file
            // or a `progs.src` that is not a list.
            Some(
                Pragma::Autoproto
                | Pragma::DontCompileThisFile
                | Pragma::Copyright
                | Pragma::Compress
                | Pragma::ForceCrc
                | Pragma::Framerate
                | Pragma::File
                | Pragma::Line
                | Pragma::Noref
                | Pragma::Nosave
                | Pragma::DefaultStatic
                | Pragma::Wrasm
                | Pragma::Optimise
                | Pragma::Optimize
                | Pragma::Target
                | Pragma::ProgsSrc
                | Pragma::Opcode
                | Pragma::Keyword
                | Pragma::Flag
                | Pragma::Warning,
            )
            | None => {}
        }
    }
}
