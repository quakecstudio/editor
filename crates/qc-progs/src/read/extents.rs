// SPDX-License-Identifier: GPL-3.0-or-later

//! Where each table lies in the file, checked against the file's length.

use core::ops::Range;

use super::error::ReadError;
use qc_types::Slot;

use crate::TableId;
use crate::records::{
    Format, FteHeader, Function, Header, PROGS_FTE_HEADER_SIZE, PROGS_FTE_LINE_SIZE, Record,
};

/// Where each table lies in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Extents {
    pub(super) statements: Range<usize>,
    pub(super) global_defs: Range<usize>,
    pub(super) field_defs: Range<usize>,
    pub(super) functions: Range<usize>,
    pub(super) strings: Range<usize>,
    pub(super) globals: Range<usize>,
    pub(super) line_numbers: Option<Range<usize>>,
    pub(super) bodyless: Range<usize>,
}

impl Extents {
    /// Every table `header` and `fte_header` place in the file `bytes`, checked in the order of
    /// PROGS-15.5 and PROGS-21.9.
    pub(super) fn of(
        bytes: &[u8],
        header: &Header,
        format: Format,
        fte_header: Option<&FteHeader>,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            statements: extent(
                bytes,
                TableId::Statements,
                header.ofs_statements,
                header.numstatements,
                format.statement_size(),
            )?,
            global_defs: extent(
                bytes,
                TableId::GlobalDefs,
                header.ofs_globaldefs,
                header.numglobaldefs,
                format.def_size(),
            )?,
            field_defs: extent(
                bytes,
                TableId::FieldDefs,
                header.ofs_fielddefs,
                header.numfielddefs,
                format.def_size(),
            )?,
            functions: extent(
                bytes,
                TableId::Functions,
                header.ofs_functions,
                header.numfunctions,
                Function::size(format),
            )?,
            strings: extent(
                bytes,
                TableId::Strings,
                header.ofs_strings,
                header.numstrings,
                1,
            )?,
            globals: extent(
                bytes,
                TableId::Globals,
                header.ofs_globals,
                header.numglobals,
                Slot::size(format),
            )?,
            line_numbers: fte_line_numbers(bytes, fte_header, header.numstatements)?,
            bodyless: fte_bodyless(bytes, fte_header)?,
        })
    }
}

/// PROGS-15.2: the bytes `count * size` from `offset`, if they are inside the file.
fn extent(
    bytes: &[u8],
    table: TableId,
    offset: i32,
    count: i32,
    size: usize,
) -> Result<Range<usize>, ReadError> {
    let out_of_bounds = ReadError::TableOutOfBounds { table };
    let start = usize::try_from(offset).map_err(|_| out_of_bounds)?;
    let count = usize::try_from(count).map_err(|_| out_of_bounds)?;
    let end = count
        .checked_mul(size)
        .and_then(|len| start.checked_add(len))
        .ok_or(out_of_bounds)?;
    if end > bytes.len() {
        return Err(out_of_bounds);
    }
    Ok(start..end)
}

/// PROGS-19.2, PROGS-19.6 and PROGS-21.4: the version 7 header and its layout.
pub(super) fn fte_layout(
    bytes: &[u8],
    format: Format,
) -> Result<(Format, Option<FteHeader>), ReadError> {
    if !format.has_fte_header() {
        return Ok((format, None));
    }
    let fte = FteHeader::decode(bytes).ok_or(ReadError::TooShort {
        len: bytes.len(),
        needed: PROGS_FTE_HEADER_SIZE,
    })?;
    let format = [Format::Fte16, Format::Fte32, Format::Uhexen2]
        .into_iter()
        .find(|format| format.secondary_version() == Some(fte.secondaryversion))
        .ok_or(ReadError::UnsupportedFteLayout {
            secondaryversion: fte.secondaryversion,
        })?;
    if fte.blockscompressed != 0 {
        return Err(ReadError::Compressed {
            blockscompressed: fte.blockscompressed,
        });
    }
    Ok((format, Some(fte)))
}

/// PROGS-21.1: the line number table, present when `ofslinenums` is not 0.
fn fte_line_numbers(
    bytes: &[u8],
    fte: Option<&FteHeader>,
    numstatements: i32,
) -> Result<Option<Range<usize>>, ReadError> {
    let Some(fte) = fte.filter(|fte| fte.ofslinenums != 0) else {
        return Ok(None);
    };
    let offset = i32::try_from(fte.ofslinenums).unwrap_or(-1);
    extent(
        bytes,
        TableId::LineNumbers,
        offset,
        numstatements,
        PROGS_FTE_LINE_SIZE,
    )
    .map(Some)
}

/// PROGS-21.2: `numbodylessfuncs` NUL-terminated names from `ofsbodylessfuncs`.
fn fte_bodyless(bytes: &[u8], fte: Option<&FteHeader>) -> Result<Range<usize>, ReadError> {
    let Some(fte) = fte else {
        return Ok(0..0);
    };
    let out_of_bounds = ReadError::TableOutOfBounds {
        table: TableId::BodylessFunctions,
    };
    let start = usize::try_from(fte.ofsbodylessfuncs).map_err(|_| out_of_bounds)?;
    let mut end = start;
    for _ in 0..fte.numbodylessfuncs {
        let tail = bytes.get(end..).ok_or(out_of_bounds)?;
        let len = tail
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(out_of_bounds)?;
        end = end
            .checked_add(len)
            .and_then(|end| end.checked_add(1))
            .ok_or(out_of_bounds)?;
    }
    if end > bytes.len() {
        return Err(out_of_bounds);
    }
    Ok(start..end)
}
