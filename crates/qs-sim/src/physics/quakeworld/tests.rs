// SPDX-License-Identifier: GPL-3.0-or-later

use qs_units::Vec3;

use super::SNAP_LENGTH;

// spec QW-6.6: Length sums the squares in float and takes the root in double, stored as a float,
// so a move of exactly 1/64 is not past the pusher's snap and the next float up is
#[test]
fn length_sums_in_float_and_roots_in_double() {
    assert_eq!(Vec3::new(3.0, 4.0, 0.0).length(), 5.0);
    assert_eq!(Vec3::new(0.0, 0.0, -2.0).length(), 2.0);
    // 0.1 squared three times sums in float to 0.030000001, whose root rounds to 0.17320508.
    assert_eq!(Vec3::splat(0.1).length(), 0.173_205_08);
    let edge = 1.0_f32 / 64.0;
    assert!(f64::from(Vec3::new(edge, 0.0, 0.0).length()) <= SNAP_LENGTH);
    assert!(f64::from(Vec3::new(edge.next_up(), 0.0, 0.0).length()) > SNAP_LENGTH);
}
