// SPDX-License-Identifier: GPL-3.0-or-later

//! Units as types: an angle in [`Degrees`], a length of time in [`Seconds`], a vector of three
//! floats, [`Vec3`], or of three doubles, [`DVec3`], and a box of two corners, [`Bounds`]. Each
//! is written to JSON as the bare number or array, so a command's parameters and results keep
//! their shape.

mod bounds;
mod dvec3;
mod vec3;

pub use bounds::{Bounds, Corner, DBounds};
pub use dvec3::DVec3;
pub use vec3::{Axis, Vec3};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An angle in degrees.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
#[schemars(inline)]
pub struct Degrees(f32);

impl Degrees {
    /// `degrees` degrees.
    #[must_use]
    pub const fn new(degrees: f32) -> Self {
        Self(degrees)
    }

    /// The degrees.
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }

    /// The angle in radians.
    #[must_use]
    pub fn to_radians(self) -> f32 {
        self.0.to_radians()
    }
}

/// A length of time in seconds.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
#[schemars(inline)]
pub struct Seconds(f64);

impl Seconds {
    /// `seconds` seconds.
    #[must_use]
    pub const fn new(seconds: f64) -> Self {
        Self(seconds)
    }

    /// The seconds.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::{Degrees, Seconds};

    #[test]
    fn each_unit_gives_back_its_number() {
        assert_eq!(Degrees::new(90.0).get(), 90.0);
        assert_eq!(Seconds::new(0.5).get(), 0.5);
        assert_eq!(Degrees::default().get(), 0.0);
        assert_eq!(Seconds::default().get(), 0.0);
    }

    #[test]
    fn degrees_turn_into_radians() {
        assert!((Degrees::new(180.0).to_radians() - std::f32::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn each_unit_is_a_bare_number_in_json() {
        assert_eq!(serde_json::to_string(&Degrees::new(45.0)).unwrap(), "45.0");
        assert_eq!(serde_json::to_string(&Seconds::new(1.5)).unwrap(), "1.5");
        assert_eq!(
            serde_json::from_str::<Degrees>("45").unwrap(),
            Degrees::new(45.0)
        );
        assert_eq!(
            serde_json::from_str::<Seconds>("2").unwrap(),
            Seconds::new(2.0)
        );
    }
}
