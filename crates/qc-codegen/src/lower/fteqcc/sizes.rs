// SPDX-License-Identifier: GPL-3.0-or-later

//! The sizes the lowering counts in: a word's bits and bytes, a vector's words, the engine's
//! parameter slots.

/// The parameter slots the engine copies a call's arguments to (FTEF-32.26); a parameter past
/// them is copied by the body's first statements.
pub(super) const ENGINE_SLOTS: u32 = 8;

/// The bits of a word.
pub(super) const WORD_BITS: u32 = 32;

/// The bits of a byte, which `OP_BITEXTEND_*`'s operand holds the width in and the offset
/// above (`(bitofs<<8)|bits`).
pub(super) const BYTE_BITS: u32 = 8;

/// The bits of a 16-bit integer.
pub(super) const SHORT_BITS: u32 = 16;

/// The words `OP_STORE_I64` copies.
pub(super) const PAIR_WORDS: u32 = 2;

/// The words of a vector, which `OP_STORE_V` copies.
pub(super) const VECTOR_WORDS: u32 = 3;

/// The bytes of a word, `VMWORDSIZE`, that `OP_ADD_PIW` scales its index by (FTEF-27.24).
pub(super) const WORD_BYTES: u32 = 4;

/// [`VECTOR_WORDS`] as the count of a vector constructor's components (FTEF-30.7).
pub(super) const VECTOR_COMPONENTS: usize = 3;

/// The parameter slots a variadic function's `__va_list` holds, past its named ones
/// (FTE-18.6).
pub(super) const VA_SLOTS: u8 = 24;
