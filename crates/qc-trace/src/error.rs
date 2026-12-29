// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a trace could not be made or read.

use std::fmt;

/// Why a trace could not be built or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TraceError {
    /// The header's numbers break TRACE-2.3.
    BadHeader,
    /// The version is not [`TRACE_VERSION`] (TRACE-2.2).
    UnsupportedVersion(u32),
    /// The binary stream does not start with [`TRACE_MAGIC`] (TRACE-5.7).
    BadMagic,
    /// The binary stream ends inside the header or a record; the offset is where the
    /// unfinished item starts (TRACE-5.7).
    Truncated {
        /// Byte offset of the header or record that is cut short.
        offset: usize,
    },
    /// A uvar is longer than 5 bytes, does not fit in 32 bits or is not minimal (TRACE-5.2).
    BadUvar {
        /// Byte offset of the uvar.
        offset: usize,
    },
    /// A record starts with an unknown tag byte (TRACE-5.7).
    UnknownTag {
        /// Byte offset of the tag.
        offset: usize,
        /// The tag byte.
        tag: u8,
    },
    /// A step's builtin flag byte is neither 0x00 nor 0x01 (TRACE-5.7).
    BadBuiltinFlag {
        /// Byte offset of the flag.
        offset: usize,
    },
    /// An opcode is above 65535 (TRACE-5.7).
    OpcodeOutOfRange(u32),
    /// A change set lists a slot twice (TRACE-3.2).
    DuplicateChange,
    /// A decoded change set is not in the order of TRACE-3.3.
    ChangesOutOfOrder,
    /// Text contains a NUL byte (TRACE-5.3, TRACE-4.8).
    NulInText,
    /// Text, or one list of a change set, has more than `u32::MAX` items, which a uvar count
    /// cannot hold (TRACE-5.3, TRACE-5.5).
    TooLong,
    /// A line of the JSON form breaks TRACE-6; `line` counts from 1.
    Json {
        /// The line number, from 1.
        line: usize,
        /// What is wrong with it.
        fault: JsonFault,
    },
}

/// What is wrong with a line of the JSON form (TRACE-6, TRACE-6.6).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JsonFault {
    /// The text does not end with a line feed (TRACE-6.1).
    NoFinalLineFeed,
    /// The text has no header line (TRACE-6.1).
    MissingHeader,
    /// A line is empty (TRACE-6.1).
    BlankLine,
    /// A line is JSON but not an object (TRACE-6.1).
    NotAnObject,
    /// A line is not JSON (TRACE-6.1); the parser's message.
    InvalidJson(String),
    /// A key the line's type requires is absent (TRACE-6.6).
    MissingKey(&'static str),
    /// A key the line's type does not have (TRACE-6.6).
    UnknownKey(String),
    /// A key's value is not a string (TRACE-6.6).
    NotAString(&'static str),
    /// A key's value is not an integer from 0 to `u32::MAX` (TRACE-6.6).
    NotAU32(&'static str),
    /// A key's value is not a 32-bit signed integer (TRACE-6.6).
    NotAnI32(&'static str),
    /// A key's value is not 8 lowercase hex digits (TRACE-6.4).
    NotBits(&'static str),
    /// A key's value is not escaped text (TRACE-6.5).
    NotEscapedText(&'static str),
    /// The header's `trace` is not `qc-trace` (TRACE-6.2).
    NotQcTrace,
    /// A record's `t` names none of TRACE-6.3's records.
    UnknownRecordType(String),
    /// `globals` or `fields` is not an array (TRACE-6.3).
    NotAnArray(&'static str),
    /// A global change is not `[slot, bits]` (TRACE-6.3).
    GlobalNotAPair,
    /// A global change's slot is not a `u32` (TRACE-6.6).
    GlobalSlotOutOfRange,
    /// A global change's bits are not 8 lowercase hex digits (TRACE-6.4).
    GlobalBitsMalformed,
    /// A field change is not `[edict, field, bits]` (TRACE-6.3).
    FieldNotATriple,
    /// A field change's edict is not a `u32` (TRACE-6.6).
    EdictOutOfRange,
    /// A field change's field slot is not a `u32` (TRACE-6.6).
    FieldSlotOutOfRange,
    /// A field change's bits are not 8 lowercase hex digits (TRACE-6.4).
    FieldBitsMalformed,
}

impl fmt::Display for JsonFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFinalLineFeed => f.write_str("the last line has no line feed"),
            Self::MissingHeader => f.write_str("missing header"),
            Self::BlankLine => f.write_str("blank line"),
            Self::NotAnObject => f.write_str("not a JSON object"),
            Self::InvalidJson(message) => write!(f, "invalid JSON: {message}"),
            Self::MissingKey(key) => write!(f, "missing key `{key}`"),
            Self::UnknownKey(key) => write!(f, "unknown key `{key}`"),
            Self::NotAString(key) => write!(f, "`{key}` is not a string"),
            Self::NotAU32(key) => write!(f, "`{key}` is not an integer from 0 to 4294967295"),
            Self::NotAnI32(key) => write!(f, "`{key}` is not a 32-bit signed integer"),
            Self::NotBits(key) => write!(f, "`{key}` is not 8 lowercase hex digits"),
            Self::NotEscapedText(key) => write!(f, "`{key}` is not escaped text"),
            Self::NotQcTrace => f.write_str("`trace` is not \"qc-trace\""),
            Self::UnknownRecordType(name) => write!(f, "unknown record type `{name}`"),
            Self::NotAnArray(key) => write!(f, "`{key}` is not an array"),
            Self::GlobalNotAPair => f.write_str("a global change is not [slot, bits]"),
            Self::GlobalSlotOutOfRange => f.write_str("a global slot is out of range"),
            Self::GlobalBitsMalformed => f.write_str("a global's bits are malformed"),
            Self::FieldNotATriple => f.write_str("a field change is not [edict, field, bits]"),
            Self::EdictOutOfRange => f.write_str("an edict number is out of range"),
            Self::FieldSlotOutOfRange => f.write_str("a field slot is out of range"),
            Self::FieldBitsMalformed => f.write_str("a field's bits are malformed"),
        }
    }
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHeader => write!(f, "trace header numbers are inconsistent (TRACE-2.3)"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported trace version {v}"),
            Self::BadMagic => write!(f, "not a binary trace: bad magic"),
            Self::Truncated { offset } => write!(f, "trace ends inside the item at byte {offset}"),
            Self::BadUvar { offset } => write!(f, "malformed uvar at byte {offset}"),
            Self::UnknownTag { offset, tag } => {
                write!(f, "unknown record tag 0x{tag:02x} at byte {offset}")
            }
            Self::BadBuiltinFlag { offset } => write!(f, "bad builtin flag at byte {offset}"),
            Self::OpcodeOutOfRange(op) => write!(f, "opcode {op} is above 65535"),
            Self::DuplicateChange => write!(f, "a change set lists a slot twice"),
            Self::ChangesOutOfOrder => write!(f, "a change set is out of order"),
            Self::NulInText => write!(f, "text contains a NUL byte"),
            Self::TooLong => write!(f, "text or change list is longer than a uvar can count"),
            Self::Json { line, fault } => write!(f, "JSON trace line {line}: {fault}"),
        }
    }
}

impl std::error::Error for TraceError {}
