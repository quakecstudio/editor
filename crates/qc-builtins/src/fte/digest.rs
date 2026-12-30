// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_digest_internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/sha1.c, CalcHashInt, hashfunc_terminate_uint

//! The digests a program can ask for (FTEBI-13).

use md5::Md5;
use qs_bytes::crc::crc_block;
use sha1_smol::Sha1;
use sha2::digest::Digest;
use sha2::{Sha224, Sha256, Sha384, Sha512};

/// The digest of `bytes` that FTE knows as `name`, in lowercase hexadecimal; `None` for another name.
pub(crate) fn digest(name: &[u8], bytes: &[u8]) -> Option<Vec<u8>> {
    Some(match name {
        b"MD4" => hex(&md4::Md4::digest(bytes)),
        b"MD5" => hex(&Md5::digest(bytes)),
        b"SHA1" => hex(&Sha1::from(bytes).digest().bytes()),
        b"SHA2-224" | b"SHA224" => hex(&Sha224::digest(bytes)),
        b"SHA2-256" | b"SHA256" => hex(&Sha256::digest(bytes)),
        b"SHA2-384" | b"SHA384" => hex(&Sha384::digest(bytes)),
        b"SHA2-512" | b"SHA512" => hex(&Sha512::digest(bytes)),
        // `CRC16_Finish` puts the low byte first.
        b"CRC16" => hex(&crc_block(bytes).to_le_bytes()),
        _ => return None,
    })
}

/// `CalcHashInt` of the MD4 digest: its four numbers in one.
#[must_use]
pub fn md4_number(bytes: &[u8]) -> u32 {
    let digest = md4::Md4::digest(bytes);
    let (words, _) = digest.as_chunks();
    words
        .iter()
        .fold(0, |number, word| number ^ u32::from_le_bytes(*word))
}

fn hex(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .flat_map(|byte| format!("{byte:02x}").into_bytes())
        .collect()
}
