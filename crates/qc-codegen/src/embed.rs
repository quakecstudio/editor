// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, WriteSourceFiles
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcd_main.c, QC_encode, QC_encodecrc

//! What FTEQCC writes after the progs (FTEF-14.94, `WriteSourceFiles`): a zip of the files the
//! program embeds, found by scanning from the file's end, and with none the zip's end record
//! alone, "so noone will erroneously find something".

use miniz_oxide::deflate::compress_to_vec;
use qc_preproc::{BuildFile, FileKind};
use qs_vfs::zip::{CENTRAL, DEFLATED, EOCD, LOCAL, crc32};

/// `deflateInit2(&strm, 9, ...)`: the level FTEQCC deflates a file at.
const LEVEL: u8 = 9;

/// What follows the progs in the output file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Embedded {
    /// Nothing: id's `qcc` writes the progs alone.
    #[default]
    Nothing,
    /// FTEQCC's zip of these files, each with its kind, in the order the zip lists them, its
    /// source files only when `sources` is [`Sources::Written`].
    Zip {
        /// The files, the last added first.
        files: Vec<(FileKind, BuildFile)>,
        /// Whether the source files are written (FTEF-21.40).
        sources: Sources,
    },
}

/// Whether `WriteSourceFiles` writes the source files it kept (`FT_CODE`), `sourceaswell`
/// (FTEF-21.40): `debugtarget`, the `ftedebug` target's, or the `embedsrc` flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sources {
    /// `if (f->type == FT_CODE && !sourceaswell) continue;`: only the data files.
    #[default]
    Omitted,
    /// Every file.
    Written,
}

/// Why the embedded files could not be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedError {
    /// An offset, a size or the count does not fit the zip's field.
    TooLarge,
}

impl core::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the embedded files do not fit a zip"),
        }
    }
}

impl core::error::Error for EmbedError {}

impl Embedded {
    /// Appends what follows the progs to `out`, which holds the progs: for each file its local
    /// header, with no version, flags, time or date, its name and its deflated bytes, then its
    /// central directory header, each offset from the start of `out`, then the end record
    /// (FTEF-14.94).
    ///
    /// # Errors
    ///
    /// [`EmbedError::TooLarge`] when an offset, a size or the count does not fit the zip.
    pub fn append_to(&self, out: &mut Vec<u8>) -> Result<(), EmbedError> {
        let Self::Zip { files, sources } = self else {
            return Ok(());
        };
        let files: Vec<&BuildFile> = files
            .iter()
            .filter(|(kind, _)| *kind == FileKind::Data || *sources == Sources::Written)
            .map(|(_, file)| file)
            .collect();
        let fits = |n: usize| u32::try_from(n).map_err(|_| EmbedError::TooLarge);
        let short = |n: usize| u16::try_from(n).map_err(|_| EmbedError::TooLarge);
        let mut written = Vec::with_capacity(files.len());
        for file in &files {
            let header = fits(out.len())?;
            let crc = crc32(&file.bytes);
            let deflated = compress_to_vec(&file.bytes, LEVEL);
            let local = Header {
                crc,
                compressed: fits(deflated.len())?,
                size: fits(file.bytes.len())?,
                name: short(file.name.len())?,
            };
            put32(out, LOCAL);
            put16(out, 0); // minver
            local.put(out);
            put16(out, 0); // extradata length
            out.extend_from_slice(&file.name);
            out.extend_from_slice(&deflated);
            written.push((local, header));
        }
        let central = fits(out.len())?;
        for ((local, header), file) in written.iter().zip(&files) {
            put32(out, CENTRAL);
            put16(out, 0); // ourver
            put16(out, 0); // minver
            local.put(out);
            put16(out, 0); // extradata length
            put16(out, 0); // comment length
            put16(out, 0); // first disk number
            put16(out, 0); // internal file attribs
            put32(out, 0); // external file attribs
            put32(out, *header);
            out.extend_from_slice(&file.name);
        }
        let size = fits(out.len())?
            .checked_sub(central)
            .ok_or(EmbedError::TooLarge)?;
        let count = short(files.len())?;
        put32(out, EOCD);
        put16(out, 0); // this disk number
        put16(out, 0); // centraldir first disk
        put16(out, count);
        put16(out, count);
        put32(out, size);
        put32(out, central);
        put16(out, 0); // comment length
        Ok(())
    }
}

/// The fields a local and a central header share, from the general purpose flags on.
#[derive(Clone, Copy)]
struct Header {
    crc: u32,
    compressed: u32,
    size: u32,
    name: u16,
}

impl Header {
    /// The flags, the method, the time and date, the CRC, the sizes and the name's length.
    fn put(self, out: &mut Vec<u8>) {
        put16(out, 0); // general purpose flags
        put16(out, DEFLATED);
        put16(out, 0); // lastmodfiletime
        put16(out, 0); // lastmodfiledate
        put32(out, self.crc);
        put32(out, self.compressed);
        put32(out, self.size);
        put16(out, self.name);
    }
}

/// `misshort`: `value`, little-endian.
fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// `misint`: `value`, little-endian.
fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
