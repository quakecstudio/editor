// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: an entity that is not there fails the test"
)]

use std::rc::Rc;

use qc_edict::EdictNumber;
use qs_mdl::animated::{Blend, BoneSpace};
use qs_units::Vec3;

use super::{Seen, Track, TrackSettings, Tracks};
use crate::fteqw::deltas::SentEntities;
use crate::fteqw::sent::SentEntity;

const NUMBER: EdictNumber = EdictNumber::new(3);

fn entity() -> SentEntity {
    SentEntity {
        entity: NUMBER,
        model: 2,
        ..SentEntity::default()
    }
}

fn at(x: f32) -> SentEntity {
    SentEntity {
        origin: Vec3::new(x, 0.0, 0.0),
        ..entity()
    }
}

/// A client that shows one entity.
#[derive(Default)]
struct Client {
    tracks: Tracks,
    before: SentEntities,
    latest: SentEntities,
}

impl Client {
    /// The server's message for `time`.
    fn told(&mut self, time: f32, entities: &[SentEntity]) {
        let next = self.latest.then(time, entities);
        self.before = core::mem::replace(&mut self.latest, next);
    }

    /// The frame at `now`.
    fn show(&mut self, now: f32) -> Track {
        let messages = [&self.before, &self.latest];
        self.tracks.advance(messages, now, TrackSettings::default());
        self.tracks.see(NUMBER);
        self.tracks.get(NUMBER).unwrap().clone()
    }

    /// One that has known the entity since 1.0, and is told of `next` for 1.1.
    fn knowing(first: SentEntity, next: SentEntity) -> Self {
        let mut client = Self::default();
        client.told(1.0, &[first]);
        client.show(1.0);
        client.told(1.1, &[next]);
        client
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// spec FTENET-9.1: an entity goes from its last place to its new one, and is there at the end
#[test]
fn an_entity_moves_between_two_places() {
    let mut client = Client::knowing(at(0.0), at(10.0));
    let start = client.show(1.05).shifted.origin.x();
    let middle = client.show(1.1).shifted.origin.x();
    let end = client.show(2.0).shifted.origin.x();
    assert!(
        near(start, 0.0) && middle > start && middle < 10.0,
        "{middle}"
    );
    assert!(near(end, 10.0));
}

// spec FTENET-9.1: an entity that the next message says nothing of stops where it was going
#[test]
fn an_entity_rests_at_its_place() {
    let mut client = Client::knowing(at(0.0), at(10.0));
    client.show(1.1);
    client.told(1.2, &[]);
    client.show(1.2);
    client.told(1.3, &[]);
    assert!(near(client.show(1.5).shifted.origin.x(), 10.0));
}

// spec FTENET-9.1: angles go the shorter way round
#[test]
fn an_entity_turns_the_shorter_way() {
    let facing = |yaw: f32| SentEntity {
        angles: [0.0, yaw, 0.0],
        ..entity()
    };
    let mut client = Client::knowing(facing(350.0), facing(10.0));
    client.show(1.05);
    let [_, yaw, _] = client.show(1.08).shifted.angles;
    assert!((-10.0..10.0).contains(&yaw), "{yaw}");
}

// spec FTENET-9.2: a new entity, one that went far, one that turned far, one with another model and
// one that teleports are at their new places at once
#[test]
fn an_entity_jumps() {
    let first = at(0.0);
    for next in [
        at(300.0),
        SentEntity {
            angles: [0.0, 90.0, 0.0],
            ..at(10.0)
        },
        SentEntity {
            model: 4,
            ..at(10.0)
        },
        SentEntity {
            effects: 1 << 21,
            ..at(10.0)
        },
    ] {
        let mut client = Client::knowing(first.clone(), next.clone());
        client.tracks.advance(
            [&client.before, &client.latest],
            1.01,
            TrackSettings::default(),
        );
        let track = client.tracks.get(NUMBER).unwrap();
        assert_eq!(track.shifted.origin, next.origin, "{next:?}");
        assert_eq!(track.shifted.angles, next.angles);
        assert_eq!(track.last_origin, next.origin);
        assert_eq!(track.seen, Seen::New);
    }
}

// spec FTENET-9.2: an entity that has come again is new
#[test]
fn an_entity_comes_again() {
    let mut client = Client::knowing(at(0.0), at(10.0));
    client.show(1.1);
    client.before = SentEntities::default();
    client.latest = SentEntities::default();
    let messages = [&client.before, &client.latest];
    client
        .tracks
        .advance(messages, 1.2, TrackSettings::default());
    assert!(client.tracks.get(NUMBER).is_none());
    client.told(1.3, &[at(50.0)]);
    assert!(near(client.show(1.3).shifted.origin.x(), 50.0));
}

// spec FTENET-9.3: an entity that steps takes as long as its last step did
#[test]
fn a_monster_steps() {
    let step = |x: f32| SentEntity {
        render_flags: 1,
        ..at(x)
    };
    let mut client = Client::knowing(step(0.0), step(16.0));
    client.show(1.1);
    client.told(1.2, &[step(32.0)]);
    // The step to 32 is known from 1.1 on, and the one before it took 0.1.
    let x = client.show(1.15).shifted.origin.x();
    assert!(x > 16.5 && x < 31.5, "{x}");
    assert!(near(client.show(1.2).shifted.origin.x(), 32.0));
}

// spec FTENET-9.4: a player is where the server's latest message has it
#[test]
fn a_player_is_at_its_latest_place() {
    let player = |x: f32| SentEntity {
        movetype: 3,
        ..at(x)
    };
    let mut client = Client::knowing(player(0.0), player(10.0));
    let track = client.show(1.01);
    assert!(near(track.shifted.origin.x(), 10.0));
    assert!(near(track.last_origin.x(), 0.0));
}

fn framed(frame: u16) -> SentEntity {
    SentEntity { frame, ..entity() }
}

fn blends(track: &Track, now: f32) -> [Blend; 2] {
    let shown = track.shown(now);
    let [to, from, ..] = shown.state().regular.blends;
    [to, from]
}

// spec FTENET-9.5: a new frame takes over from the last one in the time that the last one was there
#[test]
fn a_frame_changes() {
    let mut client = Client::knowing(framed(1), framed(2));
    let track = client.show(1.1);
    let [to, from] = blends(&track, 1.15);
    assert_eq!((to.animation, from.animation), (2, 1));
    assert!(near(to.weight, 0.5) && near(from.weight, 0.5), "{to:?}");
    assert!(near(to.time, 0.05) && near(from.time, 0.15));
    let [to, from] = blends(&track, 1.3);
    assert!(near(to.weight, 1.0) && near(from.weight, 0.0));
}

// spec FTENET-9.5: the flag 1048576 of `effects` starts the same frame again when it changes
#[test]
fn a_frame_starts_again() {
    let again = SentEntity {
        effects: 1 << 20,
        ..framed(1)
    };
    let mut client = Client::knowing(framed(1), again);
    let track = client.show(1.1);
    let [to, from] = blends(&track, 1.1);
    assert_eq!((to.animation, from.animation), (1, 1));
    assert!(near(to.time, 0.0) && near(from.time, 0.0));
}

// spec FTENET-9.5: the first bones show an animation of their own
#[test]
fn the_first_bones_have_their_own_frame() {
    let both = |base_bone: u8| SentEntity {
        base_bone,
        base_frame: 7,
        ..framed(1)
    };
    let shown = |sent: SentEntity| {
        let track = Client::knowing(sent.clone(), sent).show(1.1);
        let shown = track.shown(1.1);
        let state = shown.state();
        let [[base, ..], [regular, ..]] = [state.base.blends, state.regular.blends];
        (base.animation, regular.animation, state.base_bones)
    };
    assert_eq!(shown(both(5)), (7, 1, 5));
    assert_eq!(shown(both(0)), (7, 1, 0));
}

// spec FTENET-9.6: the bones that the server moves go from their last places to their new ones
#[test]
fn the_servers_bones_move() {
    let bone = |x: i16| SentEntity {
        bones: Rc::new([[x, 0, 0, 0, 0, 0, -32767]]),
        ..entity()
    };
    let mut client = Client::knowing(bone(0), bone(640));
    let track = client.show(1.05);
    let shown = track.shown(1.05);
    let placed = shown.state().placed.unwrap();
    assert_eq!(placed.space, BoneSpace::Relative);
    let [bone] = placed.bones else {
        assert_eq!(placed.bones.len(), 1);
        return;
    };
    assert!(near(bone.place().x(), 5.0), "{bone:?}");
    assert!(near(bone.columns()[0].x(), 1.0));
}
