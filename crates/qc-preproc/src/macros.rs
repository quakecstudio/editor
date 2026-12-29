// SPDX-License-Identifier: GPL-3.0-or-later

//! The table of macros, and what a macro is.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qc_lexer::{Span, Token};

use super::fte_macro::Text;
use super::source::{FileId, FileSpan};

/// The macros defined, searched by name as FTEQCC's `compconstantstable` is (FTEF-14.73): by the
/// name as written, or under `-Fcaseinsens` in any case.
#[derive(Debug, Default)]
pub(super) struct MacroTable {
    /// Each macro under its name, in lower case when the table is searched in any case, with the
    /// spelling it was defined with.
    entries: HashMap<String, (String, Rc<Macro>, u64)>,
    /// How many macros have been added, which numbers the next: FTEQCC's `Hash_Add` puts it at
    /// the head of its bucket (FTEF-21.41).
    added: u64,
    any_case: bool,
    /// The module's fixed names (PRJ-5.19), which no `#define` or `#undef` changes.
    pub(super) fixed: HashSet<String>,
}

impl MacroTable {
    /// Searches the table in any case from now on, or not (`pHash_Get`). The built-in macros
    /// were added before the search was switched, to the buckets of the name as written, which
    /// the search in any case does not reach: none is found then (FTEF-14.73).
    pub(super) fn set_any_case(&mut self, on: bool) {
        self.any_case = on;
        if on {
            self.entries.clear();
        }
    }

    /// Defines a built-in macro, which `QCC_PR_BeginCompilation` adds with the search of the name
    /// as written: not found once the table is searched in any case.
    pub(super) fn insert_builtin(&mut self, name: &str, mac: Rc<Macro>) {
        if !self.any_case {
            self.insert(name.to_owned(), mac);
        }
    }

    pub(super) fn key<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.any_case && name.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(name.to_ascii_lowercase())
        } else {
            Cow::Borrowed(name)
        }
    }

    pub(super) fn get(&self, name: &str) -> Option<&Rc<Macro>> {
        self.entries.get(&*self.key(name)).map(|(_, mac, _)| mac)
    }

    pub(super) fn contains_key(&self, name: &str) -> bool {
        self.entries.contains_key(&*self.key(name))
    }

    /// Whether `name` is one of the module's fixed names (PRJ-5.19).
    pub(super) fn is_fixed(&self, name: &str) -> bool {
        // As the table searches now, which `caseinsensitive` may change after the names are
        // fixed (FTEF-14.73).
        if self.any_case {
            self.fixed
                .iter()
                .any(|fixed| fixed.eq_ignore_ascii_case(name))
        } else {
            self.fixed.contains(name)
        }
    }

    /// Defines `name`, replacing the macro a name of any case in the search named, unless it
    /// is fixed (PRJ-5.19).
    pub(super) fn insert(&mut self, name: String, mac: Rc<Macro>) {
        if !self.is_fixed(&name) {
            self.insert_module(name, mac);
        }
    }

    /// Defines the module's define `name` (PRJ-5.4), fixed or not.
    pub(super) fn insert_module(&mut self, name: String, mac: Rc<Macro>) {
        let order = self.added;
        self.added = self.added.wrapping_add(1);
        self.entries
            .insert(self.key(&name).into_owned(), (name, mac, order));
    }

    /// `#undef`: whether the table has the macro, and whether `name` is its spelling, which removes it.
    /// `QCC_PR_UndefineName` finds it with `pHash_Get` but removes it with `Hash_Remove`, which
    /// compares the name exactly and hashes it as written; a macro written in another case is
    /// kept, and one with an upper case letter is looked for in a bucket it is not in
    /// (FTEF-14.73).
    /// A fixed name is kept, defined or not, with no warning (PRJ-5.19).
    pub(super) fn remove(&mut self, name: &str) -> Undef {
        if self.is_fixed(name) {
            return Undef::Kept;
        }
        let key = self.key(name).into_owned();
        match self.entries.get(&key) {
            None => Undef::Absent,
            Some((spelling, _, _)) if spelling != name => Undef::Kept,
            Some(_) => {
                self.entries.remove(&key);
                Undef::Removed
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    /// The macros a file defined, each with the number it was added by.
    pub(super) fn defined(&self) -> Vec<DefinedMacro> {
        self.entries
            .values()
            .filter(|(_, mac, _)| mac.file != FileId::new(u32::MAX))
            .map(|(name, mac, order)| DefinedMacro {
                name: name.clone(),
                at: FileSpan {
                    file: mac.file,
                    span: mac.name_span,
                },
                order: *order,
            })
            .collect()
    }
}

/// A macro a file defined, as `QCC_DumpPreProcTags` reads `compconstantstable` once every file
/// is read (FTEF-21.41): a built-in or command-line macro, which has no `fromfile`, is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinedMacro {
    /// Its name as defined.
    pub name: String,
    /// Where its name is written.
    pub at: FileSpan,
    /// The number it was added to the table by, the last added the highest.
    pub order: u64,
}

/// What `#undef` did to the macro table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Undef {
    /// No macro has the name.
    Absent,
    /// A macro has it in another spelling, which `Hash_Remove` does not match, or the name is
    /// fixed (PRJ-5.19).
    Kept,
    /// The macro was removed.
    Removed,
}

#[derive(Debug)]
pub(super) struct Macro {
    /// The parameters' names, as bytes, for FTEQCC compares them bytewise (FTEF-14.23).
    pub(super) params: Option<Vec<Vec<u8>>>,
    /// Whether the parameter list ends in `...` (FTEF-14.5).
    pub(super) variadic: Variadic,
    pub(super) body: Body,
    pub(super) file: FileId,
    pub(super) name_span: Span,
    /// Under FTEQCC, `cnst->evil`: the body holds a directive (FTEF-14.46), so FTEQCC gives no
    /// "is not a macro parameter" warning for it (FTEF-14.78).
    pub(super) evil: bool,
    /// The text a module's define gives, whose tokens are at no file's bytes, so each token is
    /// spelled from it (PRJ-5.4); `None` for a macro a file defines.
    pub(super) spelled: Option<Rc<str>>,
}

/// Whether a macro's parameter list ends in `...`, taking the arguments after the named ones
/// (FTEF-14.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variadic {
    No,
    Yes,
}

/// A macro's body as each dialect keeps it.
#[derive(Debug)]
pub(super) enum Body {
    /// The vanilla dialect's: the body's tokens, each with the file it is in.
    Tokens(Vec<(FileId, Token)>),
    /// FTEQCC's: the text `QCC_PR_PreProcessor_Define` stored, an `#append`ed part included
    /// (FTEF-14.39, FTEF-14.24).
    Text(std::rc::Rc<Text>),
}

impl Macro {
    /// The body's tokens, under the vanilla dialect.
    pub(super) fn tokens(&self) -> &[(FileId, Token)] {
        match &self.body {
            Body::Tokens(tokens) => tokens,
            Body::Text(_) => &[],
        }
    }

    /// The body's stored text, under FTEQCC.
    pub(super) fn text(&self) -> Option<&std::rc::Rc<Text>> {
        match &self.body {
            Body::Text(text) => Some(text),
            Body::Tokens(_) => None,
        }
    }
}
