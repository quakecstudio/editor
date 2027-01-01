// SPDX-License-Identifier: GPL-3.0-or-later

//! A zip archive's members, as the rerelease's `QuakeEX.kpf` holds its localization (FS-5.3,
//! FS-5.5): the central directory read once, then a member by name, stored or deflated (PKWARE
//! APPNOTE). Inflating is `miniz_oxide`'s; the container is read here. Every malformed input is
//! an error, never a panic.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_with_limit};
use qs_bytes::read_array;

/// Why a zip, or a member of it, could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// Reading the source failed: the error's kind and the system's message.
    Io {
        /// The kind of error.
        kind: io::ErrorKind,
        /// The system's message, such as "No such file or directory (os error 2)".
        message: String,
    },
    /// No end-of-central-directory record in the last 64 KiB.
    NotZip,
    /// A zip64 archive or member.
    Zip64,
    /// The central directory lies past the end of the file.
    CentralOutside,
    /// The central directory ends before its last record.
    CentralTruncated,
    /// The archive spans more than one disk.
    Multidisk,
    /// The member is encrypted, plainly or strongly.
    Encrypted,
    /// The member holds compressed patch data.
    Patch,
    /// The member's bytes do not have its stated CRC-32.
    Crc,
    /// The member's local header is not one.
    LocalHeader,
    /// The member's data ends before its stated compressed size.
    Truncated,
    /// The member's stated size does not fit in memory.
    TooLarge,
    /// The member inflates to more than its stated size.
    Larger,
    /// The member's deflate stream is corrupt.
    Corrupt,
    /// The member uses a method other than stored (0) or deflated (8).
    Method(u16),
    /// The member is not its stated size.
    Size,
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { message, .. } => f.write_str(message),
            Self::NotZip => f.write_str("not a zip file: no end of central directory"),
            Self::Zip64 => f.write_str("zip64 archives and members are not supported"),
            Self::CentralOutside => f.write_str("zip central directory lies outside the file"),
            Self::CentralTruncated => f.write_str("truncated zip central directory"),
            Self::Multidisk => f.write_str("multi-disk zip archives are not supported"),
            Self::Encrypted => f.write_str("encrypted zip members are not supported"),
            Self::Patch => f.write_str("zip members of patch data are not supported"),
            Self::Crc => f.write_str("zip member does not match its CRC-32"),
            Self::LocalHeader => f.write_str("bad zip local header"),
            Self::Truncated => f.write_str("truncated zip member"),
            Self::TooLarge => f.write_str("zip member too large"),
            Self::Larger => f.write_str("zip member is larger than its stated size"),
            Self::Corrupt => f.write_str("corrupt deflate data in zip member"),
            Self::Method(method) => {
                write!(
                    f,
                    "zip member uses an unsupported compression method ({method})"
                )
            }
            Self::Size => f.write_str("zip member is not its stated size"),
        }
    }
}

impl core::error::Error for ZipError {}

impl From<io::Error> for ZipError {
    fn from(error: io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

/// One member of a zip's central directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Member {
    name: String,
    /// The name's bytes, as the archive has them.
    stored_name: Vec<u8>,
    /// The bytes of the extra field.
    extra: Vec<u8>,
    /// The system the archive was made on, and the version of the format, `version made by`.
    made_by: u16,
    /// The date and the time of the file in the form MS-DOS keeps them.
    dos_date: u16,
    dos_time: u16,
    /// What the system the archive was made on kept about the file.
    attributes: u32,
    method: u16,
    flags: u16,
    compressed: u64,
    size: u64,
    offset: u64,
    crc: u32,
}

/// A zip archive: its central directory, read once, and the source to read members from.
#[derive(Debug)]
pub struct Zip<R> {
    source: R,
    index: Index,
}

/// A zip archive's central directory, without the source that its members are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Index {
    members: Vec<Member>,
}

/// The end-of-central-directory record's signature.
pub const EOCD: u32 = 0x0605_4b50;
/// A central directory record's signature.
pub const CENTRAL: u32 = 0x0201_4b50;
/// A local header's signature.
pub const LOCAL: u32 = 0x0403_4b50;
/// The end-of-central-directory record, without its comment.
const EOCD_SIZE: usize = 22;
/// The end-of-central-directory record's fields, by offset (APPNOTE 4.3.16): this disk, the
/// central directory's disk, its entries on this disk and in all, its size and its offset.
const EOCD_THIS_DISK: usize = 4;
const EOCD_CD_DISK: usize = 6;
const EOCD_ON_DISK: usize = 8;
const EOCD_COUNT: usize = 10;
const EOCD_CD_SIZE: usize = 12;
const EOCD_CD_OFFSET: usize = 16;
/// A central directory header's fields, by offset (APPNOTE 4.3.12): the flags, the method,
/// the CRC, the sizes, the name's, extra field's and comment's lengths, the local header's
/// offset and the name.
const CD_MADE_BY: usize = 4;
const CD_FLAGS: usize = 8;
const CD_METHOD: usize = 10;
const CD_DOS_TIME: usize = 12;
const CD_DOS_DATE: usize = 14;
const CD_CRC: usize = 16;
const CD_COMPRESSED: usize = 20;
const CD_SIZE: usize = 24;
const CD_NAME_LEN: usize = 28;
const CD_EXTRA_LEN: usize = 30;
const CD_COMMENT_LEN: usize = 32;
const CD_ATTRIBUTES: usize = 38;
const CD_OFFSET: usize = 42;
const CD_NAME: usize = 46;
/// A local header's name and extra field lengths, by offset (APPNOTE 4.3.7).
const LOCAL_NAME_LEN: usize = 26;
const LOCAL_EXTRA_LEN: usize = 28;
/// The compression methods read: stored and deflated (APPNOTE 4.4.5).
pub(crate) const STORED: u16 = 0;
pub const DEFLATED: u16 = 8;
/// A zip64 marker: a 16-bit count of all ones.
const ZIP64_COUNT: u16 = 0xffff;
/// zip's CRC-32, ISO 3309's reflected polynomial, and a byte's bits.
const CRC_POLYNOMIAL: u32 = 0xEDB8_8320;
const BYTE_BITS: u32 = 8;

/// The longest archive comment.
const MAX_COMMENT: usize = 0xffff;
/// A local header, without its name and extra field.
const LOCAL_SIZE: usize = 30;
/// The general-purpose flags miniz refuses: encryption (bit 0), patch data (5) and strong
/// encryption (6).
const ENCRYPTED: u16 = 1;
const PATCH: u16 = 1 << 5;
const STRONG: u16 = 1 << 6;

impl Index {
    /// Reads the central directory of the zip `source` holds.
    pub(crate) fn open<R: Read + Seek>(source: &mut R) -> Result<Self, ZipError> {
        let len = source.seek(SeekFrom::End(0))?;
        if len < u64::try_from(EOCD_SIZE).unwrap_or(u64::MAX) {
            return Err(ZipError::NotZip);
        }
        let tail_len = len.min(u64::try_from(EOCD_SIZE.saturating_add(MAX_COMMENT)).unwrap_or(len));
        source.seek(SeekFrom::Start(len.saturating_sub(tail_len)))?;
        let mut tail = Vec::new();
        source.take(tail_len).read_to_end(&mut tail)?;
        let at = (0..=tail.len().saturating_sub(EOCD_SIZE))
            .rev()
            .find(|&i| u32_at(&tail, i) == Some(EOCD))
            .ok_or(ZipError::NotZip)?;
        let this_disk = u16_at(&tail, at.saturating_add(EOCD_THIS_DISK)).unwrap_or_default();
        let cd_disk = u16_at(&tail, at.saturating_add(EOCD_CD_DISK)).unwrap_or_default();
        let on_disk = u16_at(&tail, at.saturating_add(EOCD_ON_DISK)).unwrap_or_default();
        let count = u16_at(&tail, at.saturating_add(EOCD_COUNT)).unwrap_or_default();
        // miniz: a disk number other than 0 is refused unless both are 1, and every entry
        // must be on this disk.
        if ((this_disk | cd_disk) != 0 && (this_disk != 1 || cd_disk != 1)) || on_disk != count {
            return Err(ZipError::Multidisk);
        }
        let cd_size = u32_at(&tail, at.saturating_add(EOCD_CD_SIZE)).unwrap_or_default();
        let cd_offset = u32_at(&tail, at.saturating_add(EOCD_CD_OFFSET)).unwrap_or_default();
        if count == ZIP64_COUNT || cd_size == u32::MAX || cd_offset == u32::MAX {
            return Err(ZipError::Zip64);
        }
        if u64::from(cd_offset).saturating_add(u64::from(cd_size)) > len {
            return Err(ZipError::CentralOutside);
        }
        source.seek(SeekFrom::Start(u64::from(cd_offset)))?;
        let mut cd = Vec::new();
        source.take(u64::from(cd_size)).read_to_end(&mut cd)?;
        let mut members = Vec::new();
        let mut at = 0_usize;
        for _ in 0..count {
            let bad = || ZipError::CentralTruncated;
            if u32_at(&cd, at) != Some(CENTRAL) {
                return Err(bad());
            }
            let word = |field: usize| u16_at(&cd, at.saturating_add(field)).ok_or_else(bad);
            let flags = word(CD_FLAGS)?;
            let method = u16_at(&cd, at.saturating_add(CD_METHOD)).ok_or_else(bad)?;
            let crc = u32_at(&cd, at.saturating_add(CD_CRC)).ok_or_else(bad)?;
            let compressed = u32_at(&cd, at.saturating_add(CD_COMPRESSED)).ok_or_else(bad)?;
            let size = u32_at(&cd, at.saturating_add(CD_SIZE)).ok_or_else(bad)?;
            let name_len =
                usize::from(u16_at(&cd, at.saturating_add(CD_NAME_LEN)).ok_or_else(bad)?);
            let extra_len =
                usize::from(u16_at(&cd, at.saturating_add(CD_EXTRA_LEN)).ok_or_else(bad)?);
            let comment_len =
                usize::from(u16_at(&cd, at.saturating_add(CD_COMMENT_LEN)).ok_or_else(bad)?);
            let offset = u32_at(&cd, at.saturating_add(CD_OFFSET)).ok_or_else(bad)?;
            let name_at = at.saturating_add(CD_NAME);
            let name = cd
                .get(name_at..name_at.saturating_add(name_len))
                .ok_or_else(bad)?;
            let extra_at = name_at.saturating_add(name_len);
            let extra = cd.get(extra_at..extra_at.saturating_add(extra_len));
            if [compressed, size, offset].contains(&u32::MAX) {
                return Err(ZipError::Zip64);
            }
            members.push(Member {
                name: String::from_utf8_lossy(name).into_owned(),
                stored_name: name.to_vec(),
                extra: extra.unwrap_or_default().to_vec(),
                made_by: word(CD_MADE_BY)?,
                dos_date: word(CD_DOS_DATE)?,
                dos_time: word(CD_DOS_TIME)?,
                attributes: u32_at(&cd, at.saturating_add(CD_ATTRIBUTES)).ok_or_else(bad)?,
                method,
                flags,
                compressed: u64::from(compressed),
                size: u64::from(size),
                offset: u64::from(offset),
                crc,
            });
            at = name_at
                .saturating_add(name_len)
                .saturating_add(extra_len)
                .saturating_add(comment_len);
        }
        Ok(Self { members })
    }

    /// Every member, in the central directory's order.
    pub(crate) fn members(&self) -> &[Member] {
        &self.members
    }

    /// The member [`Zip::read`] reads as `name`.
    fn find(&self, name: &str) -> Option<&Member> {
        let mut exact = self.members.iter();
        exact.find(|m| m.name == name).or_else(|| {
            let mut any_case = self.members.iter();
            any_case.find(|m| m.name.eq_ignore_ascii_case(name))
        })
    }
}

impl<R: Read + Seek> Zip<R> {
    /// Reads the central directory of the zip `source` holds.
    ///
    /// # Errors
    ///
    /// [`ZipError`] when the source cannot be read or holds no zip this reads.
    pub fn open(mut source: R) -> Result<Self, ZipError> {
        let index = Index::open(&mut source)?;
        Ok(Self { source, index })
    }

    /// Every member's name, in the central directory's order, directories included.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.members.iter().map(|member| member.name.as_str())
    }

    /// The bytes of the member called `name`, or `None` when the archive has no such member:
    /// one of exactly that name, else the first whose name matches it ignoring ASCII case, as
    /// miniz finds a member without `MZ_ZIP_FLAG_CASE_SENSITIVE`.
    ///
    /// # Errors
    ///
    /// [`ZipError`] when the member cannot be read or inflated, is not its stated size or CRC,
    /// or is encrypted or patch data.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, ZipError> {
        let member = self.index.find(name);
        member
            .map(|member| member.read(&mut self.source))
            .transpose()
    }
}

impl Member {
    /// Its bytes, read from the archive that `source` holds.
    pub(crate) fn read<R: Read + Seek>(&self, source: &mut R) -> Result<Vec<u8>, ZipError> {
        // "A directory or zero length file": miniz returns it, empty, before any other check.
        if self.compressed == 0 {
            return Ok(Vec::new());
        }
        if self.flags & ENCRYPTED != 0 || self.flags & STRONG != 0 {
            return Err(ZipError::Encrypted);
        }
        if self.flags & PATCH != 0 {
            return Err(ZipError::Patch);
        }
        source.seek(SeekFrom::Start(self.offset))?;
        let mut local = [0_u8; LOCAL_SIZE];
        source.read_exact(&mut local)?;
        if u32_at(&local, 0) != Some(LOCAL) {
            return Err(ZipError::LocalHeader);
        }
        let skip = u16_at(&local, LOCAL_NAME_LEN)
            .zip(u16_at(&local, LOCAL_EXTRA_LEN))
            .map_or_default(|(n, e)| u64::from(n).saturating_add(u64::from(e)));
        source.seek(SeekFrom::Current(i64::try_from(skip).unwrap_or_default()))?;
        let mut data = Vec::new();
        source.take(self.compressed).read_to_end(&mut data)?;
        if u64::try_from(data.len()).ok() != Some(self.compressed) {
            return Err(ZipError::Truncated);
        }
        let size = usize::try_from(self.size).map_err(|_| ZipError::TooLarge)?;
        let bytes = match self.method {
            STORED => data,
            DEFLATED => decompress_to_vec_with_limit(&data, size).map_err(|e| match e.status {
                TINFLStatus::HasMoreOutput => ZipError::Larger,
                _ => ZipError::Corrupt,
            })?,
            other => return Err(ZipError::Method(other)),
        };
        if bytes.len() != size {
            return Err(ZipError::Size);
        }
        if crc32(&bytes) != self.crc {
            return Err(ZipError::Crc);
        }
        Ok(bytes)
    }
}

/// The CRC-32 of zip (ISO 3309, the reflected polynomial `0xEDB88320`), which a member's
/// central directory record states of its uncompressed bytes.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..BYTE_BITS {
            // All ones when the low bit is set, else zero.
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (CRC_POLYNOMIAL & mask);
        }
    }
    !crc
}

/// The little-endian `u16` at `at`.
fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    read_array(bytes, at).map(u16::from_le_bytes)
}

/// The little-endian `u32` at `at`.
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    read_array(bytes, at).map(u32::from_le_bytes)
}

mod fteqw;
mod write;

pub use fteqw::Written;
pub use write::{NewMember, ZipWriteError, write_zip};

#[cfg(test)]
mod tests;
