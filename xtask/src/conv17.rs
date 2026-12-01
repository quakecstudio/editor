// SPDX-License-Identifier: GPL-3.0-or-later

//! The CONV-17 rules a parser can check (`docs/conventions.md`, "Type design (CONV-17)",
//! P5-18), part of `cargo xtask conventions`:
//!
//! - **bool argument:** a function or method in a shipped crate or app that takes a `bool`
//!   parameter, where a closed set of choices belongs in an enum;
//! - **String error:** a function in a library crate (layers L0 to L7) that returns
//!   `Result<_, String>`, where an error enum belongs;
//! - **free function on a type:** a free function (not in an `impl` or trait) whose first
//!   parameter is a type the crate defines, by value or by reference, where a method belongs
//!   ("Behaviour that reads one type is a method on it");
//! - **bare ID:** a visible struct field, or a parameter of a visible function, named as an ID
//!   or a counted place (`id`, `index`, `entity`, `edict`, `slot`, `revision`, or ending
//!   `_id`, `_index`, `_slot`, `_edict`) and typed as a raw integer, where a newtype belongs
//!   ("Newtypes for IDs and units"); a function of one parameter returning `Self` in the
//!   `impl` of a one-field tuple struct is the newtype's constructor, where it takes its
//!   integer;
//! - **magic number:** a numeric literal in a function's body, other than 0, 1 and 2, where a
//!   named constant belongs; constants, statics, types (`[u8; 16]`), patterns and macro
//!   arguments are not read. Listed once per function and value, so a new value in a listed
//!   function still fails.
//!
//! Test code is left out: `tests.rs`, `*_tests.rs` and `fixtures.rs` files, files under a
//! `tests` directory, and items under `#[cfg(test)]` or `#[test]`. Each violation that existed
//! when the check came is listed in [`BASELINE`], by file and qualified name rather than line,
//! so editing a file does not move it; the check fails on a violation not listed and on a listed
//! one that no longer exists, so the list only shrinks as P5-19's refactors land. A new entry
//! is a reviewed exception and carries its reason.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use syn::{
    Attribute, Fields, FnArg, ImplItem, Item, Pat, ReturnType, Signature, TraitItem, Type,
    Visibility,
};

use crate::Report;
use crate::layers::assignments;

/// The baseline of existing violations, under the repository root.
pub(crate) const BASELINE: &str = "docs/audits/conv-17-baseline.tsv";

/// Which rule a violation breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    /// A `bool` parameter.
    BoolArgument,
    /// A `Result<_, String>` return type in a library crate.
    StringError,
    /// A free function whose first parameter is a type of its own crate.
    FreeFnOnType,
    /// A visible field or parameter that names an ID and is a raw integer.
    BareId,
    /// A numeric literal in a function body that is not a named constant.
    MagicNumber,
    /// A second inherent `impl` of one type in one module of a file: its methods belong in the
    /// first.
    SplitImpl,
}

impl Rule {
    const fn name(self) -> &'static str {
        match self {
            Self::BoolArgument => "bool-argument",
            Self::StringError => "string-error",
            Self::FreeFnOnType => "free-fn-on-type",
            Self::BareId => "bare-id",
            Self::MagicNumber => "magic-number",
            Self::SplitImpl => "split-impl",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "bool-argument" => Some(Self::BoolArgument),
            "string-error" => Some(Self::StringError),
            "free-fn-on-type" => Some(Self::FreeFnOnType),
            "bare-id" => Some(Self::BareId),
            "magic-number" => Some(Self::MagicNumber),
            "split-impl" => Some(Self::SplitImpl),
            _ => None,
        }
    }
}

/// One violation: the rule, the file under the root and the item's qualified name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Violation {
    pub(crate) rule: Rule,
    pub(crate) file: String,
    pub(crate) item: String,
}

impl Violation {
    fn line(&self) -> String {
        format!("{}\t{}\t{}", self.rule.name(), self.file, self.item)
    }
}

/// Whether a crate's code is held to which rules: by its layer in `layers.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A library crate, layers L0 to L7: both rules.
    Library,
    /// An app: every rule but string-error.
    App,
}

/// Checks the source against the baseline, recording each problem in `report`.
pub(crate) fn check(root: &Path, report: &mut Report) -> Result<(), String> {
    let found: BTreeSet<Violation> = violations(root)?.into_iter().collect();
    let baseline = read_baseline(root)?;
    let mut ok = true;
    for violation in found.difference(&baseline) {
        ok = false;
        let what = match violation.rule {
            Rule::BoolArgument => "takes a bool; pass an enum (CONV-17)",
            Rule::StringError => "returns Result<_, String>; return an error enum (CONV-17)",
            Rule::FreeFnOnType => {
                "is a free function on a type of its crate; make it a method (CONV-17)"
            }
            Rule::BareId => "is an ID as a raw integer; give it a named type (CONV-17)",
            Rule::MagicNumber => "is a magic number; name it as a constant (CONV-17)",
            Rule::SplitImpl => {
                "has a second impl block here; put its methods in the first (CONV-17)"
            }
        };
        report.record(
            false,
            format!("{}: {} {what}", violation.file, violation.item),
        );
    }
    for stale in baseline.difference(&found) {
        ok = false;
        report.record(
            false,
            format!(
                "{BASELINE}: `{}` no longer matches the code; remove the line",
                stale.line()
            ),
        );
    }
    if ok {
        report.record(
            true,
            format!(
                "CONV-17: no violation beyond the {} in {BASELINE}",
                baseline.len()
            ),
        );
    }
    Ok(())
}

/// Every violation in the shipped crates and apps, sorted.
pub(crate) fn violations(root: &Path) -> Result<Vec<Violation>, String> {
    let layers = assignments(root)?;
    let mut out = Vec::new();
    for parent in ["crates", "apps"] {
        let Ok(entries) = fs::read_dir(root.join(parent)) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let Some(name) = package_name(&dir) else {
                continue;
            };
            let kind = match layers.iter().find(|(crate_name, _)| *crate_name == name) {
                Some((_, layer)) if layer.starts_with('L') => Kind::Library,
                Some((_, layer)) if layer == "apps" => Kind::App,
                _ => continue,
            };
            let files = rust_files(&dir.join("src"));
            let mut parsed_files = Vec::new();
            let mut test_files = BTreeSet::new();
            for file in files {
                let relative = file
                    .strip_prefix(root)
                    .unwrap_or(&file)
                    .to_string_lossy()
                    .replace('\\', "/");
                let source = fs::read_to_string(&file).map_err(|e| format!("{relative}: {e}"))?;
                let parsed = syn::parse_file(&source).map_err(|e| format!("{relative}: {e}"))?;
                test_files.extend(test_module_files(&file, &parsed.items));
                parsed_files.push((file, relative, parsed));
            }
            parsed_files.retain(|(file, _, _)| !test_files.contains(file));
            // The types the crate defines, for the free-function rule, and its newtypes, for
            // the bare-ID rule.
            let mut local = BTreeSet::new();
            let mut newtypes = BTreeSet::new();
            let mut modules = BTreeSet::new();
            for (_, _, parsed) in &parsed_files {
                local_types(&parsed.items, &mut local, &mut newtypes);
                module_names(&parsed.items, &mut modules);
            }
            for (_, relative, parsed) in &parsed_files {
                let mut scan = Scan {
                    file: relative,
                    kind,
                    local: &local,
                    foreign: foreign_imports(&parsed.items),
                    modules: &modules,
                    newtypes: &newtypes,
                    in_newtype: false,
                    impls: BTreeSet::new(),
                    out: &mut out,
                };
                scan.items(&parsed.items, "");
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// The baseline file's entries; an empty set when it does not exist.
fn read_baseline(root: &Path) -> Result<BTreeSet<Violation>, String> {
    let Ok(text) = fs::read_to_string(root.join(BASELINE)) else {
        return Ok(BTreeSet::new());
    };
    let mut out = BTreeSet::new();
    for (number, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let (Some(rule), Some(file), Some(item)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(format!(
                "{BASELINE}:{}: want rule, file and item",
                number.saturating_add(1)
            ));
        };
        let rule = Rule::parse(rule).ok_or_else(|| {
            format!(
                "{BASELINE}:{}: unknown rule {rule}",
                number.saturating_add(1)
            )
        })?;
        out.insert(Violation {
            rule,
            file: file.to_owned(),
            item: item.to_owned(),
        });
    }
    Ok(out)
}

/// Shrinks the baseline to the violations the code still has, keeping its comments and adding
/// nothing, so a new violation can never be written into it by the command; with no baseline
/// yet, writes every violation. Returns the entries the file now holds.
pub(crate) fn write_baseline(root: &Path) -> Result<usize, String> {
    let found: BTreeSet<Violation> = violations(root)?.into_iter().collect();
    let path = root.join(BASELINE);
    let text = if let Ok(old) = fs::read_to_string(&path) {
        let found_lines: BTreeSet<String> = found.iter().map(Violation::line).collect();
        let mut kept = String::new();
        for line in old.lines() {
            // An entry is its first three fields; comments and blank lines stay.
            let entry: String = line.splitn(4, '\t').take(3).collect::<Vec<_>>().join("\t");
            let is_entry = !line.is_empty() && !line.starts_with('#');
            if !is_entry || found_lines.contains(&entry) {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        kept
    } else {
        let mut text = String::from(
            "# CONV-17 violations that existed when cargo xtask conventions began checking them\n\
             # (P5-18): rule, file, item. Only shrinks: cargo xtask conv17-baseline removes a\n\
             # line when its item is fixed (P5-19) and never adds one. A line added by hand is a\n\
             # reviewed exception, such as listed code moved or renamed; say why in a comment above it.\n",
        );
        for violation in &found {
            text.push_str(&violation.line());
            text.push('\n');
        }
        text
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{BASELINE}: {e}"))?;
    }
    fs::write(&path, text).map_err(|e| format!("{BASELINE}: {e}"))?;
    Ok(read_baseline(root)?.len())
}

/// The package name in `dir/Cargo.toml`.
fn package_name(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    let table: toml::Table = toml::from_str(&text).ok()?;
    table
        .get("package")?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

/// The `.rs` files under `dir` that are not test code, sorted.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" {
                    pending.push(path);
                }
            } else if name.ends_with(".rs")
                && name != "tests.rs"
                && name != "fixtures.rs"
                && !name.ends_with("_tests.rs")
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// A walk over one file's items.
struct Scan<'a> {
    file: &'a str,
    kind: Kind,
    /// The names of the types the crate defines.
    local: &'a BTreeSet<String>,
    /// The names this file imports from other crates, which shadow a local type of the same
    /// name and name the crate a path starts from.
    foreign: BTreeSet<String>,
    /// The names of the crate's modules, which a path to a local type may start from.
    modules: &'a BTreeSet<String>,
    /// The names of its one-field tuple structs.
    newtypes: &'a BTreeSet<String>,
    /// Whether the items being read are in the `impl` of one of [`Scan::newtypes`].
    in_newtype: bool,
    /// The types an inherent `impl` with no attribute has been read for, by module.
    impls: BTreeSet<String>,
    out: &'a mut Vec<Violation>,
}

impl Scan<'_> {
    fn items(&mut self, items: &[Item], prefix: &str) {
        for item in items {
            match item {
                Item::Fn(f) if !is_test(&f.attrs) => {
                    self.signature(&f.sig, prefix, visible(&f.vis));
                    self.free_function(&f.sig, prefix);
                    self.body(&f.block, &format!("{prefix}{}", f.sig.ident));
                }
                Item::Struct(st) if !is_test(&st.attrs) => {
                    if let Fields::Named(fields) = &st.fields {
                        for field in &fields.named {
                            if let Some(name) = &field.ident
                                && visible(&field.vis)
                                && names_an_id(&name.to_string())
                                && is_raw_integer(&field.ty)
                            {
                                self.push(Rule::BareId, &format!("{prefix}{}.{name}", st.ident));
                            }
                        }
                    }
                }
                Item::Mod(m) if !is_test(&m.attrs) => {
                    if let Some((_, inner)) = &m.content {
                        // A module sees its own imports, not its parent's.
                        let outer = core::mem::replace(&mut self.foreign, foreign_imports(inner));
                        self.items(inner, &format!("{prefix}{}::", m.ident));
                        self.foreign = outer;
                    }
                }
                Item::Impl(i) if !is_test(&i.attrs) => {
                    let owner = format!("{prefix}{}::", type_name(&i.self_ty));
                    // A block under a `cfg` is kept apart on purpose; a doc or a lint
                    // expectation is not a reason to split one.
                    let conditional = i.attrs.iter().any(|attr| {
                        attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr")
                    });
                    if i.trait_.is_none()
                        && !conditional
                        && !self.impls.insert(format!("{prefix}{}", impl_key(i)))
                    {
                        self.push(Rule::SplitImpl, owner.trim_end_matches("::"));
                    }
                    self.in_newtype = self.newtypes.contains(&type_name(&i.self_ty));
                    for inner in &i.items {
                        // A trait impl's signature is the trait's, checked where the trait is
                        // declared; only its body is the impl's own.
                        if let ImplItem::Fn(f) = inner
                            && !is_test(&f.attrs)
                        {
                            if i.trait_.is_none() {
                                self.signature(&f.sig, &owner, visible(&f.vis));
                            }
                            self.body(&f.block, &format!("{owner}{}", f.sig.ident));
                        }
                    }
                    self.in_newtype = false;
                }
                Item::Trait(t) if !is_test(&t.attrs) => {
                    let owner = format!("{prefix}{}::", t.ident);
                    for inner in &t.items {
                        if let TraitItem::Fn(f) = inner {
                            self.signature(&f.sig, &owner, visible(&t.vis));
                            if let Some(block) = &f.default {
                                self.body(block, &format!("{owner}{}", f.sig.ident));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn signature(&mut self, sig: &Signature, prefix: &str, shown: bool) {
        let item = format!("{prefix}{}", sig.ident);
        let constructs = self.in_newtype
            && sig.inputs.len() == 1
            && matches!(&sig.output, ReturnType::Type(_, ty) if is_named(ty, "Self"));
        if shown && !constructs {
            for input in &sig.inputs {
                if let FnArg::Typed(typed) = input
                    && let Pat::Ident(name) = &*typed.pat
                    && names_an_id(&name.ident.to_string())
                    && is_raw_integer(&typed.ty)
                {
                    self.push(Rule::BareId, &format!("{item}({})", name.ident));
                }
            }
        }
        let takes_bool = sig.inputs.iter().any(|input| match input {
            FnArg::Typed(typed) => is_named(&typed.ty, "bool"),
            FnArg::Receiver(_) => false,
        });
        if takes_bool {
            self.push(Rule::BoolArgument, &item);
        }
        if self.kind == Kind::Library
            && let ReturnType::Type(_, ty) = &sig.output
            && string_error(ty)
        {
            self.push(Rule::StringError, &item);
        }
    }

    /// Each magic number in the body of `item`.
    fn body(&mut self, block: &syn::Block, item: &str) {
        let mut literals = Literals::default();
        syn::visit::Visit::visit_block(&mut literals, block);
        for value in literals.found {
            self.push(Rule::MagicNumber, &format!("{item}:{value}"));
        }
    }

    /// A free function that reads one of the crate's own types: its first parameter is one, by
    /// value or by reference, or a later one is a reference to one. A later one by value, a
    /// mode such as an enum's variant, does not make it the type's.
    fn free_function(&mut self, sig: &Signature, prefix: &str) {
        let on_type = sig.inputs.iter().enumerate().any(|(n, input)| {
            let FnArg::Typed(arg) = input else {
                return false;
            };
            let mut ty = &*arg.ty;
            if n > 0 && !matches!(ty, Type::Reference(_)) {
                return false;
            }
            while let Type::Reference(reference) = ty {
                ty = &reference.elem;
            }
            let Type::Path(path) = ty else {
                return false;
            };
            let segments = &path.path.segments;
            let from_another_crate = segments.first().is_some_and(|first| {
                let first = first.ident.to_string();
                self.foreign.contains(&first)
                    || (segments.len() > 1
                        && !self.modules.contains(&first)
                        && !matches!(first.as_str(), "crate" | "self" | "super" | "Self"))
            });
            path.qself.is_none()
                && !from_another_crate
                && segments
                    .last()
                    .is_some_and(|last| self.local.contains(&last.ident.to_string()))
        });
        if on_type {
            self.push(Rule::FreeFnOnType, &format!("{prefix}{}", sig.ident));
        }
    }

    fn push(&mut self, rule: Rule, item: &str) {
        self.out.push(Violation {
            rule,
            file: self.file.to_owned(),
            item: item.to_owned(),
        });
    }
}

/// The numeric literals of a body that are magic numbers, by their value as written in base
/// 10 with no suffix; types, items and patterns inside the body are not read.
#[derive(Default)]
struct Literals {
    found: BTreeSet<String>,
}

impl<'ast> syn::visit::Visit<'ast> for Literals {
    fn visit_expr_lit(&mut self, expr: &'ast syn::ExprLit) {
        let value = match &expr.lit {
            syn::Lit::Int(int) => int.base10_digits().to_owned(),
            syn::Lit::Float(float) => float.base10_digits().to_owned(),
            _ => return,
        };
        let trivial = matches!(value.as_str(), "0" | "1" | "2" | "0.0" | "1.0" | "2.0");
        if !trivial {
            self.found.insert(value);
        }
    }

    fn visit_type(&mut self, _: &'ast Type) {}

    fn visit_item(&mut self, _: &'ast Item) {}

    fn visit_pat(&mut self, _: &'ast Pat) {}
}

/// The names a module's `use` items bring in from other crates: each one's last name, the name
/// it is renamed to, or for `self` in a group the module it names, when its path does not start
/// at `crate`, `self` or `super`; an `as _` import brings in no name.
fn foreign_imports(items: &[Item]) -> BTreeSet<String> {
    fn walk(tree: &syn::UseTree, parent: Option<&syn::Ident>, out: &mut BTreeSet<String>) {
        match tree {
            syn::UseTree::Path(path) => walk(&path.tree, Some(&path.ident), out),
            syn::UseTree::Name(name) if name.ident == "self" => {
                if let Some(parent) = parent {
                    out.insert(parent.to_string());
                }
            }
            syn::UseTree::Name(name) => {
                out.insert(name.ident.to_string());
            }
            syn::UseTree::Rename(rename) if rename.rename != "_" => {
                out.insert(rename.rename.to_string());
            }
            syn::UseTree::Group(group) => {
                for tree in &group.items {
                    walk(tree, parent, out);
                }
            }
            syn::UseTree::Rename(_) | syn::UseTree::Glob(_) => {}
        }
    }
    let mut out = BTreeSet::new();
    for item in items {
        if let Item::Use(item) = item {
            let foreign = match &item.tree {
                syn::UseTree::Path(path) => {
                    !matches!(path.ident.to_string().as_str(), "crate" | "self" | "super")
                }
                _ => true,
            };
            if foreign {
                walk(&item.tree, None, &mut out);
            }
        }
    }
    out
}

/// The names of the modules `items` declare, nested ones included.
fn module_names(items: &[Item], out: &mut BTreeSet<String>) {
    for item in items {
        if let Item::Mod(m) = item {
            out.insert(m.ident.to_string());
            if let Some((_, inner)) = &m.content {
                module_names(inner, out);
            }
        }
    }
}

/// The structs, enums and unions `items` define (an alias may name a foreign type, which takes
/// no method), in any module but a test one, and which of them are one-field tuple structs.
fn local_types(items: &[Item], out: &mut BTreeSet<String>, newtypes: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Struct(s) if !is_test(&s.attrs) => {
                out.insert(s.ident.to_string());
                if matches!(&s.fields, Fields::Unnamed(fields) if fields.unnamed.len() == 1) {
                    newtypes.insert(s.ident.to_string());
                }
            }
            Item::Enum(e) if !is_test(&e.attrs) => {
                out.insert(e.ident.to_string());
            }
            Item::Union(u) if !is_test(&u.attrs) => {
                out.insert(u.ident.to_string());
            }
            Item::Mod(m) if !is_test(&m.attrs) => {
                if let Some((_, inner)) = &m.content {
                    local_types(inner, out, newtypes);
                }
            }
            _ => {}
        }
    }
}

/// Whether an item is seen outside its module: any `pub`, `pub(crate)` or `pub(super)`.
const fn visible(vis: &Visibility) -> bool {
    !matches!(vis, Visibility::Inherited)
}

/// Whether `name` names an ID or a counted place (the bare-id rule).
fn names_an_id(name: &str) -> bool {
    matches!(
        name,
        "id" | "index" | "entity" | "edict" | "slot" | "revision"
    ) || ["_id", "_index", "_slot", "_edict"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// Whether `ty` is a raw integer, or an `Option` of one.
fn is_raw_integer(ty: &Type) -> bool {
    const INTEGERS: [&str; 12] = [
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
    ];
    let Type::Path(path) = ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    if path.qself.is_none()
        && path.path.segments.len() == 1
        && INTEGERS.contains(&&*last.ident.to_string())
    {
        return true;
    }
    if last.ident == "Option"
        && let syn::PathArguments::AngleBracketed(args) = &last.arguments
        && let Some(syn::GenericArgument::Type(inner)) = args.args.first()
    {
        return is_raw_integer(inner);
    }
    false
}

/// Whether the attributes mark test code: `#[test]`, or a `#[cfg(...)]` that names `test`,
/// such as `cfg(test)` or `cfg(any(test, feature = "x"))`.
fn is_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && attr.parse_args::<syn::Meta>().is_ok_and(|meta| match meta {
                    syn::Meta::Path(path) => path.is_ident("test"),
                    syn::Meta::List(list) => list
                        .tokens
                        .to_string()
                        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .any(|word| word == "test"),
                    syn::Meta::NameValue(_) => false,
                }))
    })
}

/// The files of `src` that a `#[cfg(test)] mod name;` declares, `name.rs` or `name/mod.rs`
/// beside the declaring file (or in its own module directory), so they are left out.
fn test_module_files(file: &Path, items: &[Item]) -> Vec<PathBuf> {
    let Some(dir) = file.parent() else {
        return Vec::new();
    };
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned());
    let own = match stem.as_deref() {
        Some("lib" | "main" | "mod") | None => dir.to_path_buf(),
        Some(stem) => dir.join(stem),
    };
    let mut out = Vec::new();
    for item in items {
        if let Item::Mod(m) = item
            && m.content.is_none()
            && is_test(&m.attrs)
        {
            let name = m.ident.to_string();
            out.push(own.join(format!("{name}.rs")));
            out.push(own.join(&name).join("mod.rs"));
        }
    }
    out
}

/// Whether `ty` is the plain type `name`.
fn is_named(ty: &Type, name: &str) -> bool {
    match ty {
        Type::Path(path) => path.qself.is_none() && path.path.is_ident(name),
        _ => false,
    }
}

/// Whether `ty` is `Result<_, String>`.
fn string_error(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    if last.ident != "Result" {
        return false;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return false;
    };
    let types: Vec<&Type> = args
        .args
        .iter()
        .filter_map(|arg| match arg {
            syn::GenericArgument::Type(ty) => Some(ty),
            _ => None,
        })
        .collect();
    types.get(1).is_some_and(|error| {
        matches!(error, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "String"))
    })
}

/// The name an `impl`'s self type is listed by: its last path segment.
fn type_name(ty: &Type) -> String {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map_or_else(String::new, |s| s.ident.to_string()),
        Type::Reference(reference) => type_name(&reference.elem),
        _ => String::from("_"),
    }
}

/// What makes two inherent `impl`s one block: the type with its generic arguments, each
/// lifetime as `'_`, each of the impl's type and const parameters by its place, and each bound
/// those parameters and the `where` clause put on them. `Setting<T>` and `Setting<f32>` are
/// two types, `Parser<'a>` and `Parser<'_>` one, `Wrap<T>` and `Wrap<U>` one, `Set<T>` and
/// `Set<T: Ord>` two.
fn impl_key(i: &syn::ItemImpl) -> String {
    let params: Vec<String> = i
        .generics
        .params
        .iter()
        .filter_map(|param| match param {
            syn::GenericParam::Type(t) => Some(t.ident.to_string()),
            syn::GenericParam::Const(c) => Some(c.ident.to_string()),
            syn::GenericParam::Lifetime(_) => None,
        })
        .collect();
    let mut key = type_key(&i.self_ty, &params);
    for param in &i.generics.params {
        if let syn::GenericParam::Type(t) = param {
            key.push_str(&bounds_key(&t.ident.to_string(), &t.bounds, &params));
        }
    }
    if let Some(clause) = &i.generics.where_clause {
        for predicate in &clause.predicates {
            if let syn::WherePredicate::Type(p) = predicate {
                key.push_str(&bounds_key(
                    &type_key(&p.bounded_ty, &params),
                    &p.bounds,
                    &params,
                ));
            }
        }
    }
    key
}

/// A type as [`impl_key`] compares it, each of the impl's `params` by its place.
fn type_key(ty: &Type, params: &[String]) -> String {
    let Type::Path(path) = ty else {
        return type_name(ty);
    };
    let Some(last) = path.path.segments.last() else {
        return String::new();
    };
    let name = last.ident.to_string();
    if path.path.segments.len() == 1
        && let Some(place) = params.iter().position(|p| *p == name)
    {
        return format!("#{place}");
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return name;
    };
    let args: Vec<String> = args
        .args
        .iter()
        .map(|arg| match arg {
            syn::GenericArgument::Lifetime(_) => "'_".to_owned(),
            syn::GenericArgument::Type(ty) => type_key(ty, params),
            syn::GenericArgument::Const(syn::Expr::Lit(lit)) => match &lit.lit {
                syn::Lit::Int(int) => int.base10_digits().to_owned(),
                _ => "?".to_owned(),
            },
            syn::GenericArgument::Const(syn::Expr::Path(p)) => p
                .path
                .get_ident()
                .and_then(|ident| params.iter().position(|q| ident == q))
                .map_or_else(|| "?".to_owned(), |place| format!("#{place}")),
            _ => "?".to_owned(),
        })
        .collect();
    format!("{name}<{}>", args.join(","))
}

/// The traits `bounds` put on `on`, by their last names, sorted.
fn bounds_key(
    on: &str,
    bounds: &syn::punctuated::Punctuated<syn::TypeParamBound, syn::token::Plus>,
    params: &[String],
) -> String {
    let mut traits: Vec<String> = bounds
        .iter()
        .filter_map(|bound| match bound {
            syn::TypeParamBound::Trait(t) => t.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        })
        .collect();
    if traits.is_empty() {
        return String::new();
    }
    traits.sort();
    let on = params
        .iter()
        .position(|p| p == on)
        .map_or_else(|| on.to_owned(), |place| format!("#{place}"));
    format!(" {on}: {}", traits.join("+"))
}

#[cfg(test)]
mod tests;
