// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: an entity that is not there fails the test"
)]

use std::rc::Rc;

use qc_edict::EdictNumber;
use qs_mdl::animated::{Blend, BoneSpace};
use qs_sim::protocol::fteqw::EntityState;
use qs_units::Vec3;

use super::{Seen, Track, TrackSettings, Tracks};
use crate::client::fteqw::entities::SentEntities;
use crate::entity::LerpSettings;

const NUMBER: EdictNumber = EdictNumber::new(3);

fn entity() -> EntityState {
    EntityState {
        entity: NUMBER,
        model: 2,
        ..EntityState::default()
    }
}

fn at(x: f32) -> EntityState {
    EntityState {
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
    fn told(&mut self, time: f32, entities: &[EntityState]) {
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
    fn knowing(first: EntityState, next: EntityState) -> Self {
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
    let start = client.show(1.05).origin.x();
    let middle = client.show(1.1).origin.x();
    let end = client.show(2.0).origin.x();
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
    client.told(1.2, &[at(10.0)]);
    client.show(1.2);
    client.told(1.3, &[at(10.0)]);
    assert!(near(client.show(1.5).origin.x(), 10.0));
}

// spec FTENET-9.1: angles go the shorter way round
#[test]
fn an_entity_turns_the_shorter_way() {
    let facing = |yaw: f32| EntityState {
        angles: [0.0, yaw, 0.0],
        ..entity()
    };
    let mut client = Client::knowing(facing(350.0), facing(10.0));
    client.show(1.05);
    let [_, yaw, _] = client.show(1.08).angles;
    assert!((-10.0..10.0).contains(&yaw), "{yaw}");
}

// spec FTENET-9.2: a new entity, one that went far, one that turned far, one with another model and
// one that teleports are at their new places at once
#[test]
fn an_entity_jumps() {
    let first = at(0.0);
    for next in [
        at(300.0),
        EntityState {
            angles: [0.0, 90.0, 0.0],
            ..at(10.0)
        },
        EntityState {
            model: 4,
            ..at(10.0)
        },
        EntityState {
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
        assert_eq!(track.origin, next.origin, "{next:?}");
        assert_eq!(track.angles, next.angles);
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
    assert!(near(client.show(1.3).origin.x(), 50.0));
}

// spec FTENET-9.3: an entity that steps takes as long as its last step did
#[test]
fn a_monster_steps() {
    let step = |x: f32| EntityState {
        render_flags: 1,
        ..at(x)
    };
    let mut client = Client::knowing(step(0.0), step(16.0));
    client.show(1.1);
    client.told(1.2, &[step(32.0)]);
    // The step to 32 is known from 1.1 on, and the one before it took 0.1.
    let x = client.show(1.15).origin.x();
    assert!(x > 16.5 && x < 31.5, "{x}");
    assert!(near(client.show(1.2).origin.x(), 32.0));
}

// spec FTENET-9.4: a player is where the server's latest message has it
#[test]
fn a_player_is_at_its_latest_place() {
    let player = |x: f32| EntityState {
        movetype: 3,
        ..at(x)
    };
    let mut client = Client::knowing(player(0.0), player(10.0));
    let track = client.show(1.01);
    assert!(near(track.origin.x(), 10.0));
    assert!(near(track.last_origin.x(), 0.0));
}

fn framed(frame: u16) -> EntityState {
    EntityState { frame, ..entity() }
}

fn blends(track: &Track, now: f32) -> [Blend; 2] {
    let shown = track.animation(now, LerpSettings::default());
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
    let again = EntityState {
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
    let both = |base_bone: u8| EntityState {
        base_bone,
        base_frame: 7,
        ..framed(1)
    };
    let shown = |sent: EntityState| {
        let track = Client::knowing(sent.clone(), sent).show(1.1);
        let shown = track.animation(1.1, LerpSettings::default());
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
    let bone = |x: i16| EntityState {
        bones: Rc::new([[x, 0, 0, 0, 0, 0, -32767]]),
        ..entity()
    };
    let mut client = Client::knowing(bone(0), bone(640));
    let track = client.show(1.05);
    let shown = track.animation(1.05, LerpSettings::default());
    let placed = shown.state().placed.unwrap();
    assert_eq!(placed.space, BoneSpace::Relative);
    let [bone] = placed.bones else {
        assert_eq!(placed.bones.len(), 1);
        return;
    };
    assert!(near(bone.place().x(), 5.0), "{bone:?}");
    assert!(near(bone.columns()[0].x(), 1.0));
}
