// SPDX-License-Identifier: GPL-3.0-or-later

//! Types and parameters.

use super::{ArraySuffix, AstNode, Expr, child, children};
use crate::kind::SyntaxKind as K;
use crate::tree::{SyntaxNode, SyntaxToken};

ast_enum!(
    /// A type (QC-10).
    Type {
        /// `void`, `float`, `vector`, `string` or `entity`.
        Simple(SimpleType),
        /// `.T`.
        Field(FieldType),
        /// `T(...)`.
        Function(FunctionType),
        /// `T *` (FTEF-4.1).
        Pointer(PointerType),
    }
);

impl Type {
    /// The parameter list of a function type (QC-10.3); `None` for any other type.
    #[must_use]
    pub fn params(&self) -> Option<ParamList> {
        match self {
            Self::Function(func) => func.params(),
            Self::Simple(_) | Self::Field(_) | Self::Pointer(_) => None,
        }
    }
}

ast_node!(
    /// `void`, `float`, `vector`, `string` or `entity` (QC-10.1).
    SimpleType
);

impl SimpleType {
    /// For a reacc type word, which the type holds no token of (FTEF-35.6), the word: the
    /// token after the type, the one the parser read it from.
    #[must_use]
    pub fn reacc_word(&self) -> Option<SyntaxToken> {
        self.0.children().find(|n| n.kind() == K::ReaccType)?;
        let end = self.0.span().end;
        let root = self.0.ancestors().last()?;
        root.tokens()
            .find(|t| t.span().start >= end && !t.kind().is_trivia())
    }

    /// The keyword.
    #[must_use]
    pub(crate) fn keyword(&self) -> Option<SyntaxToken> {
        self.0.child_tokens().find(|t| t.kind().is_keyword())
    }

    /// The type's words as written, joined by a space: a vanilla keyword, the C type words
    /// (FTEF-2), `struct tag` (FTEF-6.1) or a type name a program defines (FTEF-7.2).
    #[must_use]
    pub fn text(&self) -> String {
        let words: Vec<String> = self
            .0
            .child_tokens()
            .filter(|t| !t.kind().is_trivia())
            .map(|t| t.text_lossless())
            .collect();
        words.join(" ")
    }

    /// Which type it is.
    #[must_use]
    pub fn kind(&self) -> Option<SimpleTypeKind> {
        match self.keyword()?.kind() {
            K::VoidKw => Some(SimpleTypeKind::Void),
            K::FloatKw => Some(SimpleTypeKind::Float),
            K::VectorKw => Some(SimpleTypeKind::Vector),
            K::StringKw => Some(SimpleTypeKind::String),
            K::EntityKw => Some(SimpleTypeKind::Entity),
            _ => None,
        }
    }
}

/// The five simple types (QC-10.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimpleTypeKind {
    /// `void`
    Void,
    /// `float`
    Float,
    /// `vector`
    Vector,
    /// `string`
    String,
    /// `entity`
    Entity,
}

ast_node!(
    /// `.T` (QC-10.2).
    FieldType
);

impl FieldType {
    /// The type of the field's value.
    #[must_use]
    pub fn inner(&self) -> Option<Type> {
        child(&self.0)
    }
}

ast_node!(
    /// `T(...)` (QC-10.3).
    FunctionType
);

impl FunctionType {
    /// The return type: a simple type in vanilla (QC-10.3), any type in FTEQCC (FTEF-15.2).
    #[must_use]
    pub fn return_type(&self) -> Option<Type> {
        child(&self.0)
    }

    /// The parameters.
    #[must_use]
    pub fn params(&self) -> Option<ParamList> {
        child(&self.0)
    }
}

ast_node!(
    /// `T *` (FTEF-4.1).
    PointerType
);

impl PointerType {
    /// The pointed-to type.
    #[must_use]
    pub fn inner(&self) -> Option<Type> {
        child(&self.0)
    }
}

ast_node!(
    /// The parameters of a function type.
    ParamList
);

impl ParamList {
    /// The parameters, in order; none for `(...)`. A `type ...` that ends the list is no
    /// parameter: it gives the variadic arguments' type (FTEF-15.3).
    pub fn params(&self) -> impl Iterator<Item = Param> {
        children(&self.0).filter(|param: &Param| param.syntax().token_of(K::Ellipsis).is_none())
    }

    /// Whether it is `(...)` (QC-10.4), or ends with `type ...` (FTEF-15.3).
    #[must_use]
    pub fn is_variadic(&self) -> bool {
        self.0.token_of(K::Ellipsis).is_some()
            || children(&self.0).any(|param: Param| param.syntax().token_of(K::Ellipsis).is_some())
    }

    /// FTEF-15.3: the name of the variadic arguments' count after `...`, `...count` or
    /// `string...count`, the one name the list holds outside a parameter.
    #[must_use]
    pub fn count_name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// The name id's `qcc` gives each parameter of a body defined with this list (QC-13.11):
    /// `pr_parm_names` once `PR_ParseType` has read the list. Each parameter's own type is read
    /// before its name is written, so a parameter of function type writes its parameters'
    /// names first, from index 0, and a later parameter's type can overwrite an earlier name.
    /// `None` where the last name written is missing.
    #[must_use]
    pub fn qcc_parm_names(&self) -> Vec<Option<SyntaxToken>> {
        let mut names = Vec::new();
        write_parm_names(self, &mut names);
        names.truncate(self.params().count());
        names
    }
}

ast_node!(
    /// One parameter.
    Param
);

impl Param {
    /// The parameter's type.
    #[must_use]
    pub fn ty(&self) -> Option<Type> {
        child(&self.0)
    }

    /// The array suffixes after its name (FTEF-15.3), in order.
    #[must_use]
    pub fn array_suffixes(&self) -> Vec<ArraySuffix> {
        children(&self.0).collect()
    }

    /// The parameter's name.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.token_of(K::Name)
    }

    /// The parameter's default value (FTE-18.2), if it has one.
    #[must_use]
    pub fn default_value(&self) -> Option<Expr> {
        child::<DefaultValue>(&self.0).and_then(|d| child(&d.0))
    }
}

ast_node!(
    /// A parameter's default value, `= e` (FTE-18.2).
    DefaultValue
);

/// `PR_ParseType`'s writes to `pr_parm_names` for the parameters of `list` (QC-13.11).
fn write_parm_names(list: &ParamList, names: &mut Vec<Option<SyntaxToken>>) {
    for (index, param) in list.params().enumerate() {
        if let Some(ty) = param.ty() {
            write_type_names(&ty, names);
        }
        if names.len() <= index {
            names.resize(index.saturating_add(1), None);
        }
        if let Some(slot) = names.get_mut(index) {
            *slot = param.name();
        }
    }
}

/// The writes reading `ty` makes: a field type's, through its value's type, and a function
/// type's, through its parameters.
fn write_type_names(ty: &Type, names: &mut Vec<Option<SyntaxToken>>) {
    match ty {
        Type::Field(field) => {
            if let Some(inner) = field.inner() {
                write_type_names(&inner, names);
            }
        }
        Type::Function(function) => {
            if let Some(list) = function.params() {
                write_parm_names(&list, names);
            }
        }
        Type::Simple(_) | Type::Pointer(_) => {}
    }
}
