// SPDX-License-Identifier: GPL-3.0-or-later

//! How a bot goes back to the foes that it left alive.

use qs_sim::{Body, EdictNumber};
use qs_units::Vec3;

use super::Hunt;
use crate::tests::{body, view};

/// Where the foe, edict 3, stands in these tests.
const THERE: Vec3 = Vec3::from_array([200.0, 0.0, 0.0]);

/// A look by a bot at the middle of the room at the foe with this `health`, which it sees or not as
/// `seen` says; whether a foe died.
fn looks(hunt: &mut Hunt, health: f32, seen: &[usize]) -> bool {
    let foe = Body {
        health,
        ..body(3, THERE)
    };
    let bodies = [body(2, Vec3::ZERO), foe];
    hunt.look(&view(&bodies[0], &bodies, seen, 0.0))
}

/// The edicts that the bot could go back to.
fn quarries(hunt: &Hunt) -> Vec<usize> {
    hunt.quarries()
        .iter()
        .map(|foe| foe.edict.index())
        .collect()
}

// spec BOT-4.30: a bot goes back to a foe that it has seen and that is alive, and once the level has
// begun again, to each, though not to another that took a dead one's edict
#[test]
fn a_foe_is_gone_back_to_while_it_is_alive() {
    let mut hunt = Hunt::default();
    assert!(!looks(&mut hunt, 100.0, &[]));
    assert_eq!(quarries(&hunt), [0; 0], "it has not seen it");
    assert!(!looks(&mut hunt, 100.0, &[3]));
    assert_eq!(quarries(&hunt), [3]);
    assert!(looks(&mut hunt, 0.0, &[]), "it died");
    assert!(!looks(&mut hunt, 0.0, &[]), "once");
    assert_eq!(quarries(&hunt), [0; 0]);
    assert!(!looks(&mut hunt, 100.0, &[]));
    assert_eq!(quarries(&hunt), [0; 0], "one that it has not seen");
    hunt.level_begins_again();
    assert_eq!(quarries(&hunt), [3], "it is where it was");
}

// spec BOT-4.30: a bot goes to the foe itself where it knows a way, else to where it saw it from, and to
// neither with a way to none
#[test]
fn a_foe_out_of_reach_is_fought_from_where_it_was_seen() {
    let mut hunt = Hunt::default();
    let foe = EdictNumber::new(3);
    let _ = looks(&mut hunt, 100.0, &[3]);
    let goes = |hunt: &mut Hunt, there, in_sight| {
        let quarries = hunt.quarries().into_iter();
        let length = hunt.goes_back(quarries.map(|quarry| (quarry, there, in_sight)));
        (length, hunt.way_to(foe).map(|at| at.x()))
    };
    let found = goes(&mut hunt, Some(200.0), Some(0.0));
    assert_eq!(found, (Some((foe, 200.0)), Some(200.0)));
    let found = goes(&mut hunt, None, Some(8.0));
    assert_eq!(found, (Some((foe, 8.0)), Some(0.0)));
    assert_eq!(goes(&mut hunt, None, None).0, None);
}

// spec BOT-4.30: a foe given up is not gone back to, though it is seen, until the level does; one
// that was not where it was looked for is, once it is seen
#[test]
fn a_foe_given_up_is_left_alone() {
    let mut hunt = Hunt::default();
    let _ = looks(&mut hunt, 100.0, &[3]);
    hunt.gives_up(EdictNumber::new(3));
    let _ = looks(&mut hunt, 100.0, &[3]);
    assert_eq!(quarries(&hunt), [0; 0]);
    hunt.level_begins_again();
    assert_eq!(quarries(&hunt), [3]);
    hunt.loses(EdictNumber::new(3));
    assert_eq!(quarries(&hunt), [0; 0]);
    hunt.level_begins_again();
    assert_eq!(quarries(&hunt), [3], "where it was first");
    hunt.loses(EdictNumber::new(3));
    // As a bot does with each goal that it is done with.
    hunt.gives_up(EdictNumber::new(3));
    let _ = looks(&mut hunt, 100.0, &[3]);
    assert_eq!(quarries(&hunt), [3]);
}

// spec NAV-6.23, BOT-4.30: a bot that goes into traps now goes back again to a foe that it had no way
// to, and not to one that it came to in vain
#[test]
fn a_foe_behind_a_trap_is_gone_back_to_again() {
    let mut hunt = Hunt::default();
    let _ = looks(&mut hunt, 100.0, &[3]);
    for (there, again) in [(None, vec![3]), (Some(200.0), vec![])] {
        let found = hunt.quarries().into_iter();
        let _ = hunt.goes_back(found.map(|quarry| (quarry, there, Some(8.0))));
        hunt.loses(EdictNumber::new(3));
        hunt.goes_on(301.0);
        hunt.takes_up_unreached();
        assert_eq!(quarries(&hunt), again, "though it hunted in vain for long");
    }
}

// spec NAV-6.23, BOT-4.30: a bot that has hunted in vain for five minutes goes back again, once it goes into
// traps, to a foe that it knew no way to at all, and not to one that it had a way to
#[test]
fn a_foe_with_no_way_to_it_begins_the_hunt_anew() {
    for (there, again) in [(None, vec![3]), (Some(200.0), vec![])] {
        let mut hunt = Hunt::default();
        let _ = looks(&mut hunt, 100.0, &[3]);
        let found = hunt.quarries().into_iter();
        let _ = hunt.goes_back(found.map(|quarry| (quarry, there, None)));
        hunt.goes_on(301.0);
        assert_eq!(quarries(&hunt), [0; 0]);
        hunt.takes_up_unreached();
        assert_eq!(quarries(&hunt), again);
    }
}

// spec NAV-6.23, BOT-4.30: the same of a foe that it meets only when the five minutes are over
#[test]
fn a_foe_met_after_the_hunt_begins_it_anew() {
    let mut hunt = Hunt::default();
    hunt.goes_on(301.0);
    let _ = looks(&mut hunt, 100.0, &[3]);
    assert_eq!(quarries(&hunt), [0; 0]);
    hunt.takes_up_unreached();
    assert_eq!(quarries(&hunt), [3]);
}

// spec BOT-4.30: after five minutes with none killed the bot goes back to no foe, and a kill begins them
// anew
#[test]
fn a_hunt_in_vain_ends() {
    let mut hunt = Hunt::default();
    let _ = looks(&mut hunt, 100.0, &[3]);
    hunt.goes_on(299.0);
    hunt.slays();
    hunt.goes_on(300.0);
    assert_eq!(quarries(&hunt), [3]);
    hunt.goes_on(1.0);
    assert_eq!(quarries(&hunt), [0; 0]);
    assert_eq!(hunt.way_to(EdictNumber::new(3)), None);
    assert!(hunt.has_slain());
    assert!(!hunt.has_slain(), "it has looked since");
}

// spec BOT-4.30: a bot in the air keeps in mind where it last stood and saw the foe; when the level begins
// again, the foe is where it was at first, and the bot goes to where it first stood and saw it
#[test]
fn a_foe_is_not_fought_from_the_air() {
    let mut hunt = Hunt::default();
    let on_ground = body(2, Vec3::ZERO).flags;
    let far = THERE + Vec3::new(0.0, 500.0, 0.0);
    let mut sees = |from: f32, flags: f32, at: Vec3| {
        let me = Body {
            flags,
            ..body(2, Vec3::new(from, 0.0, 0.0))
        };
        let bodies = [me, body(3, at)];
        hunt.look(&view(&bodies[0], &bodies, &[3], 0.0));
        let quarry = hunt.quarries().first().copied();
        quarry.and_then(|quarry| Some(quarry.seen_from?.x().to_bits()))
    };
    assert_eq!(sees(5.0, 0.0, THERE), None, "not yet");
    assert_eq!(sees(10.0, on_ground, far), Some(10.0_f32.to_bits()));
    assert_eq!(sees(20.0, 0.0, far), Some(10.0_f32.to_bits()));
    assert_eq!(sees(200.0, on_ground, far), Some(200.0_f32.to_bits()));
    hunt.level_begins_again();
    let first = hunt.quarries();
    let first = first.first().map(|foe| (foe.at, foe.seen_from));
    let stood = Vec3::new(10.0, 0.0, 0.0);
    assert_eq!(first, Some((THERE, Some(stood))));
}

// spec BOT-4.30: a bot that came back to a foe looks all round for it, by as much as its view has turned
// there, and from the start once it has moved, for another foe, once it has seen that one, and when the
// level begins again
#[test]
fn a_foe_is_looked_for_all_round() {
    let foe = EdictNumber::new(3);
    let mut hunt = Hunt::default();
    let begins: [fn(&mut Hunt); 5] = [
        |_| {},
        Hunt::moves,
        |hunt| assert!(hunt.looks_round(EdictNumber::new(4), 0.0), "another foe"),
        |hunt| assert!(!looks(hunt, 100.0, &[3]), "it is seen"),
        Hunt::level_begins_again,
    ];
    for begin in begins {
        begin(&mut hunt);
        assert!(hunt.looks_round(foe, 170.0));
        assert!(hunt.looks_round(foe, 170.0), "it has not turned");
        assert!(hunt.looks_round(foe, -100.0), "90 degrees on");
        assert!(hunt.looks_round(foe, -11.0), "179 degrees on");
        assert!(
            !hunt.looks_round(foe, -10.0),
            "it sees half of the circle at once"
        );
    }
}
