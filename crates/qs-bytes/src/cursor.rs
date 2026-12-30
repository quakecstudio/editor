// SPDX-License-Identifier: GPL-3.0-or-later

//! A place in a C string.

/// A text being read, which ends in a 0 that can be read any number of times.
#[derive(Clone, Copy, Debug)]
pub struct Cursor<'a> {
    pub text: &'a [u8],
    pub at: usize,
}

impl Cursor<'_> {
    /// The byte `ahead` places on, 0 past the end.
    #[must_use]
    pub fn peek(&self, ahead: usize) -> u8 {
        let at = self.at.saturating_add(ahead);
        self.text.get(at).copied().unwrap_or(0)
    }

    /// Goes `bytes` on, no further than the end.
    pub fn skip(&mut self, bytes: usize) {
        self.at = self.at.saturating_add(bytes).min(self.text.len());
    }

    /// The next byte, which it goes past.
    pub fn take(&mut self) -> u8 {
        let byte = self.peek(0);
        self.skip(1);
        byte
    }
}
