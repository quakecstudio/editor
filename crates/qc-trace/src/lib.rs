// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared VM trace format: what happened in each QuakeC statement a VM executed.
//!
//! `qc-vm`'s trace hook and the id VM oracle each write this format independently, and the
//! differential runner compares the two traces statement by statement. This crate holds the
//! trace's data model, the compact binary form ([`encode`], [`decode`]) and the JSON debug form
//! ([`to_json`], [`from_json`]), and the rules for reading engine-specific values. The format
//! is `docs/spec/trace.md` (TRACE-1 to TRACE-7); it is a format of this project, not a port.

mod binary;
mod error;
mod json;
mod record;

#[cfg(test)]
mod tests;

pub use binary::{decode, encode, encode_header};
pub use error::{JsonFault, TraceError};
pub use json::{from_json, header_to_json, to_json};
pub use record::{
    Changes, FieldChange, GlobalChange, Header, Record, Step, StringValue, Text, Trace,
};

/// The trace format version.
///
/// `TRACE_VERSION` in TRACE-2.
pub const TRACE_VERSION: u32 = 1;

/// The four bytes a binary trace starts with: `QCTR`.
///
/// `TRACE_MAGIC` in TRACE-5.
pub const TRACE_MAGIC: [u8; 4] = *b"QCTR";

/// Bytes in a binary trace's header: the magic and six words.
///
/// `TRACE_HEADER_SIZE` in TRACE-5.
pub const TRACE_HEADER_SIZE: usize = 28;

/// Most bytes a uvar may take: 32 bits in groups of 7.
///
/// `TRACE_UVAR_MAX_BYTES` in TRACE-5.
pub const TRACE_UVAR_MAX_BYTES: usize = 5;

/// Tag byte of a run record (TRACE-5.6).
pub const TRACE_TAG_RUN: u8 = 0x01;
/// Tag byte of a step record (TRACE-5.6).
pub const TRACE_TAG_STEP: u8 = 0x02;
/// Tag byte of an exit record (TRACE-5.6).
pub const TRACE_TAG_EXIT: u8 = 0x03;
/// Tag byte of an error record (TRACE-5.6).
pub const TRACE_TAG_ERROR: u8 = 0x04;
/// Tag byte of a string record (TRACE-5.6).
pub const TRACE_TAG_STRING: u8 = 0x05;
/// Tag byte of a frame record (TRACE-5.8).
pub const TRACE_TAG_FRAME: u8 = 0x06;
