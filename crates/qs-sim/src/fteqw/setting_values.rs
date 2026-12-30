// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_SetCore

//! The numbers that the text of a setting has.

use core::array::from_fn;

use qc_builtins::engine_state::Cvars;

use crate::spawn::c_atof;

/// The settings that the client's side of FTEQW reads. One that nothing has made yet has the value
/// that FTEQW starts with, which the caller gives.
#[derive(Clone, Copy)]
pub(super) struct SettingValues<'c>(pub(super) &'c Cvars);

impl SettingValues<'_> {
    pub(super) fn number(self, name: &str, otherwise: f32) -> f32 {
        self.0.value(name).unwrap_or(otherwise)
    }

    pub(super) fn is_on(self, name: &str) -> bool {
        self.number(name, 1.0) != 0.0
    }

    /// `vec4`: a number for each word. The fourth is 1 when the text ends before it, and any other
    /// is 0.
    pub(super) fn numbers<const N: usize>(self, name: &str, otherwise: [f32; N]) -> [f32; N] {
        const FOURTH: usize = 3;
        let Some(text) = self.0.text(name) else {
            return otherwise;
        };
        let mut words = text.split_whitespace();
        from_fn(|at| match words.next() {
            Some(word) => c_atof(word.as_bytes()),
            None if at == FOURTH => 1.0,
            None => 0.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use qc_builtins::engine_state::Cvars;

    use super::SettingValues;

    /// The numbers of a setting with the text `text`.
    fn numbers<const N: usize>(text: &str) -> [f32; N] {
        let mut cvars = Cvars::default();
        cvars.create("light", text);
        SettingValues(&cvars).numbers("light", [9.0; N])
    }

    // spec FTENET-10.3: the setting of a light has its three parts and how far it reaches
    #[test]
    fn a_text_has_a_number_in_each_word() {
        assert_eq!(numbers("2 1 0.5 200"), [2.0, 1.0, 0.5, 200.0]);
        assert_eq!(numbers("2 1 0.5"), [2.0, 1.0, 0.5, 1.0]);
        assert_eq!(numbers("2"), [2.0, 0.0, 0.0, 1.0]);
        assert_eq!(numbers(""), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(numbers("2 1"), [2.0, 1.0, 0.0]);
    }

    #[test]
    fn a_setting_that_is_not_there_is_as_fteqw_starts_with_it() {
        let mut cvars = Cvars::default();
        let values = SettingValues(&cvars);
        assert_eq!(values.numbers("light", [9.0; 3]), [9.0; 3]);
        assert_eq!(values.number("light", 7.0).to_bits(), 7.0_f32.to_bits());
        assert!(values.is_on("light"));
        cvars.create("light", "0");
        assert!(!SettingValues(&cvars).is_on("light"));
    }
}
