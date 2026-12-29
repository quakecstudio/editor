// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the typed tree: a node's children, what it stands for, and its type's words.

use qc_progs::OpcodeTarget;
use qc_sema::tree::{Expr, Kind, Node, NodeId};
use qc_sema::{Bitfield, CScalar, Etype, SimpleType, StructShape, Type};

use super::Fteqcc;
use super::gap::Lowered;
use super::sizes::{BYTE_BITS, SHORT_BITS, VECTOR_WORDS};
use crate::Internal;

/// Whether a value of type `from` is stored to a definition of type `to` as it is, with no
/// conversion: of the same type, a truth value to a float, whose words it is, or a function
/// to a function of any other signature, whose word it is.
pub(super) fn as_stored(from: &Type, to: &Type) -> bool {
    from == to
        || matches!((from, to), (Type::Function(_), Type::Function(_)))
        || (matches!(from.fteqcc_scalar(), Some(CScalar::BFloat))
            && *to == Type::Simple(SimpleType::Float))
}

/// Whether `node` is a truth value, `ev_boolean`, which a ternary does not convert
/// (FTEF-30.18).
pub(super) fn is_truth(node: &Node) -> bool {
    node.typed
        .ty
        .as_ref()
        .and_then(Type::fteqcc_scalar)
        .is_some_and(CScalar::is_boolean)
}

impl<'t> Fteqcc<'t, '_> {
    /// The node `id` of the tree.
    pub(super) fn node(&self, id: NodeId) -> Result<&'t Node, Internal> {
        self.tree.node(id).ok_or(Internal::Unlowered)
    }

    /// The only child of `node`.
    pub(super) fn only_child(&self, node: &Node) -> Result<&'t Node, Internal> {
        match node.children.as_slice() {
            [child] => self.node(*child),
            _ => Err(Internal::Unlowered),
        }
    }

    /// The expression `node` holds inside any parentheses.
    pub(super) fn unparenthesised(&self, node: &'t Node) -> Lowered<&'t Node> {
        let mut node = node;
        while node.kind == Kind::Expr(Expr::Paren) {
            node = self.only_child(node)?;
        }
        Ok(node)
    }

    /// The indexed value of an element, `base` its node: a definition's name in parentheses
    /// is the definition (FTEF-31.50); an element or a field in parentheses stays one, since
    /// it is read first (FTEF-31.27, FTE-9.3).
    pub(super) fn index_base(&self, base: NodeId) -> Lowered<&'t Node> {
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
    pub(super) fn same_type(&self, ty: Option<&Type>, param: &Type) -> bool {
        let Some(ty) = ty else {
            return true;
        };
        let base = |ty| self.function.index.alias(ty).unwrap_or(ty);
        matches!((ty, param), (Type::Unknown, _) | (_, Type::Unknown)) || base(ty) == base(param)
    }

    /// The output target at `node`'s start (FTEF-25).
    pub(super) fn context_target(&self, node: &Node) -> OpcodeTarget {
        self.tree.context().target_at(node.span.start)
    }

    /// FTEF-2.12: the bitfield an 8- or 16-bit integer `node` is read as at bit 0 of its word,
    /// through a typedef too; `None` for a value of any other type.
    pub(super) fn narrow(&self, node: &Node) -> Option<Bitfield> {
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

    /// FTEF-10.15: the words of a value of the accessor type `ty`, `ev_accessor` of its base's
    /// words, which `QCC_StoreToSRef` has no case of and copies by its size; `None` for any
    /// other type.
    pub(super) fn accessor_words(&self, ty: &Type) -> Option<u32> {
        self.function
            .index
            .record(ty)
            .filter(|record| record.number == Etype::ACCESSOR_NUMBER)
            .map(|record| record.words)
    }

    /// `QCC_StoreToSRef`'s `default:`: whether a value of type `ty` is copied by its size,
    /// word by word: a struct, a union, an enum, a variant, a double, or an 8- or 16-bit
    /// integer (FTEF-6.31, FTEF-2.12).
    pub(super) fn copied_by_size(&self, ty: &Type) -> bool {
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

    /// FTEF-31.7: the words an array's element of type `ty` takes, `t->size`: a vector's 3, a
    /// struct's or a union's as it is laid out, and a word for any other type covered; `None`
    /// for one not covered yet.
    pub(super) fn element_words(&self, ty: Option<&Type>) -> Option<u32> {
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
    pub(super) fn narrow_shape(&self, ty: Option<&Type>) -> Option<&StructShape> {
        self.function
            .index
            .struct_shape(ty?)
            .filter(|shape| shape.bits != 0)
    }

    /// The layout of the struct or union `ty` as it is written, when the model lays it out in
    /// whole words.
    pub(super) fn shape_of(&self, ty: &Type) -> Option<&StructShape> {
        self.function
            .index
            .struct_shape(ty)
            .filter(|shape| shape.bits == 0)
    }

    /// The type of `element`, a definition or an element of an array a definition names, as
    /// the definition is written: the type a struct's or a union's layout is kept by.
    pub(super) fn element_type<'a>(&'a self, element: &'a Node) -> Option<&'a Type> {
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

    /// Whether the function returns no value.
    pub(super) fn returns_void(&self) -> bool {
        self.function.ty.ret == Type::Simple(SimpleType::Void)
    }

    /// Whether `sizeof` `node` takes a type, not an expression.
    pub(super) fn of_type(&self, node: &Node) -> Lowered<bool> {
        for &child in &node.children {
            if matches!(self.node(child)?.kind, Kind::Expr(_)) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
