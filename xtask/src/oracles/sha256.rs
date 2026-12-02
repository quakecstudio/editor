// SPDX-License-Identifier: GPL-3.0-or-later

//! SHA-256 (FIPS 180-4), to check the fetched sources against `oracles/sources.toml`.
//!
//! Written here because the workspace has no hashing crate and this is its only use: a
//! checksum of downloaded files, not a security boundary of the shipped app.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// SHA-256 fed in pieces, so a file of any size is hashed without holding it whole.
pub(crate) struct Sha256 {
    h: [u32; 8],
    /// Bytes of a block not yet compressed, fewer than 64.
    pending: Vec<u8>,
    /// Bytes fed so far.
    len: u64,
}

/// Bytes in a block.
const BLOCK: usize = 64;
/// Where the length goes in the last block.
const LENGTH_AT: usize = 56;
/// Bits in a byte.
const BYTE_BITS: u64 = 8;
/// Bytes read from a file at a time.
const READ_CHUNK: usize = 1 << 20;

impl Sha256 {
    pub(crate) const fn new() -> Self {
        Self {
            h: H0,
            pending: Vec::new(),
            len: 0,
        }
    }

    /// Feeds `data`.
    pub(crate) fn update(&mut self, data: &[u8]) {
        self.len = self
            .len
            .wrapping_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
        self.pending.extend_from_slice(data);
        let (blocks, _) = self.pending.as_chunks::<BLOCK>();
        let whole = blocks.len().saturating_mul(BLOCK);
        for block in blocks {
            compress(&mut self.h, block);
        }
        self.pending.drain(..whole);
    }

    /// The digest of everything fed, as 64 lowercase hex digits.
    pub(crate) fn hex(mut self) -> String {
        let bit_length = self.len.wrapping_mul(BYTE_BITS);
        let mut tail = core::mem::take(&mut self.pending);
        tail.push(0x80);
        while tail.len() % BLOCK != LENGTH_AT {
            tail.push(0);
        }
        tail.extend_from_slice(&bit_length.to_be_bytes());
        for block in tail.as_chunks::<BLOCK>().0 {
            compress(&mut self.h, block);
        }
        self.h.iter().fold(String::new(), |mut joined, word| {
            _ = write!(joined, "{word:08x}");
            joined
        })
    }

    /// The digest of the file at `path`, read a piece at a time.
    pub(crate) fn of_file(path: &Path) -> io::Result<String> {
        let mut file = File::open(path)?;
        let mut hasher = Self::new();
        let mut buf = vec![0_u8; READ_CHUNK];
        loop {
            let read = file.read(&mut buf)?;
            let Some(piece) = buf.get(..read).filter(|piece| !piece.is_empty()) else {
                return Ok(hasher.hex());
            };
            hasher.update(piece);
        }
    }
}

/// The SHA-256 of `data`, as 64 lowercase hex digits.
pub(crate) fn hex_digest(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.hex()
}

fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0_u32; 64];
    for (slot, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
        *slot = u32::from_be_bytes(*bytes);
    }
    for t in 16_usize..64 {
        let at = |back: usize| w.get(t.wrapping_sub(back)).copied().unwrap_or(0);
        let (w15, w2) = (at(15), at(2));
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        let value = at(16).wrapping_add(s0).wrapping_add(at(7)).wrapping_add(s1);
        if let Some(slot) = w.get_mut(t) {
            *slot = value;
        }
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for (k, wt) in K.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(*k)
            .wrapping_add(*wt);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *slot = slot.wrapping_add(value);
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::{Sha256, hex_digest};
    use crate::test_dirs::fresh;

    // FIPS 180-4 examples (NIST CSRC "SHA256.pdf" and "SHA2_Additional.pdf").
    #[test]
    fn known_digests() {
        assert_eq!(
            hex_digest(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex_digest(&[0x61; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    // Lengths around the 55/56/64-byte padding boundaries, against the same function's
    // incremental property: a different byte changes the digest.
    #[test]
    fn padding_boundaries_differ() {
        for len in [55_usize, 56, 57, 63, 64, 65, 119, 120] {
            let a = vec![0_u8; len];
            let mut b = a.clone();
            if let Some(last) = b.last_mut() {
                *last = 1;
            }
            assert_ne!(hex_digest(&a), hex_digest(&b), "length {len}");
            assert_eq!(hex_digest(&a).len(), 64);
        }
    }

    // Fed in pieces that split blocks anywhere, the digest is the one of the whole.
    #[test]
    fn pieces_hash_as_the_whole() {
        let data: Vec<u8> = (0..300_u32)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        for split in [0_usize, 1, 55, 63, 64, 65, 128, 299, 300] {
            let (a, b) = data.split_at(split);
            let mut hasher = Sha256::new();
            hasher.update(a);
            hasher.update(&[]);
            hasher.update(b);
            assert_eq!(hasher.hex(), hex_digest(&data), "split at {split}");
        }
    }

    // A file hashes as its bytes; a missing one is an error.
    #[test]
    fn a_file_hashes_as_its_bytes() {
        let dir = fresh("sha256-file");
        let path = dir.join("data");
        let data = vec![7_u8; super::READ_CHUNK + 3];
        std::fs::write(&path, &data).unwrap();
        assert_eq!(Sha256::of_file(&path).unwrap(), hex_digest(&data));
        assert!(Sha256::of_file(&dir.join("missing")).is_err());
    }
}
