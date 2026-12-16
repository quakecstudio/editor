// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's shots through `advance` (AGPLAY-1.2, AGPLAY-1.4) with weapons that fire, change and
//! are picked up as id's `weapons.qc` and `items.qc` have them: the nailgun fired, the rocket
//! launcher picked up, impulse 7 and attack held.

use serde_json::{Value, json};

use super::{Host, HostSpec};

/// id's `W_WeaponFrame`, `ImpulseCommands` and `W_Attack` for the two weapons (`weapons.qc`),
/// and a launcher touched as `weapon_touch` has it (`items.qc`): the nailgun shoots a nail every
/// 0.1 seconds it is held and is busy 0.2 after the last, the launcher a rocket every 0.8.
const ARMED: &str = "\
float IT_NAILGUN = 4;
float IT_ROCKET_LAUNCHER = 32;
.float attack_finished;
.float next_nail;
entity armed;
void() current_ammo = {
    if (self.weapon == IT_NAILGUN) self.currentammo = self.ammo_nails;
    else self.currentammo = self.ammo_rockets;
};
void() setup = {
    armed = self;
    self.items = IT_NAILGUN;
    self.weapon = IT_NAILGUN;
    self.ammo_nails = 30;
    current_ammo();
};
void() weapon_rocketlauncher = {
    armed.items = armed.items + IT_ROCKET_LAUNCHER;
    armed.ammo_rockets = armed.ammo_rockets + 5;
    armed.weapon = IT_ROCKET_LAUNCHER;
    armed.currentammo = armed.ammo_rockets;
};
void() attack = {
    if (self.weapon == IT_ROCKET_LAUNCHER) {
        if (self.ammo_rockets <= 0) return;
        self.attack_finished = time + 0.8;
        self.ammo_rockets = self.ammo_rockets - 1;
        return;
    }
    if (time < self.next_nail) return;
    self.next_nail = time + 0.1;
    self.attack_finished = time + 0.2;
    self.ammo_nails = self.ammo_nails - 1;
};
void() PlayerPostThink = {
    if (time < self.attack_finished) {
        if (self.weapon == IT_NAILGUN && self.button0) attack();
        current_ammo();
        return;
    }
    if (self.impulse == 7 && self.ammo_rockets > 0) self.weapon = IT_ROCKET_LAUNCHER;
    self.impulse = 0;
    if (self.button0) attack();
    current_ammo();
};
";

/// The rockets and nails the status bar shows after `input` and then `frames` frames, as
/// `game.act` sends them (AGPLAY-1.9).
fn act(host: &mut Host, input: &Value, frames: u32) -> [i64; 2] {
    host.call("input", input);
    let (ended, _) = host.call("advance", &json!({ "frames": frames }));
    assert_eq!(ended["end"], "done", "{ended}");
    let bar = &ended["state"]["bar"];
    [&bar["rockets"], &bar["nails"]].map(|ammo| ammo.as_i64().unwrap())
}

/// A host whose player fired the nailgun with attack held, then was let go for `rest` frames or
/// still holds it, and picked the rocket launcher up.
fn picked_up(rest: Option<u32>) -> Host {
    let mut host = Host::of(HostSpec {
        setup: ARMED,
        ..HostSpec::default()
    });
    host.call("advance", &json!({ "frames": 10 }));
    let [_, nails] = act(&mut host, &json!({ "buttons": ["attack"] }), 20);
    let (e, _) = host.call("advance", &json!({ "frames": 1 }));
    assert!(nails < 30, "the nailgun fired: {nails} {e}");
    if let Some(frames) = rest {
        act(&mut host, &json!({ "buttons": [] }), frames);
    }
    let [x, y, z] = host.origin();
    let keyvalues = json!([{ "key": "origin", "value": format!("{x} {y} {z}") }]);
    host.call(
        "entity/spawn",
        &json!({ "classname": "weapon_rocketlauncher", "keyvalues": keyvalues }),
    );
    host
}

/// Frames for the client to read a shot the frame before fired.
const READ: u32 = 2;
/// More frames than the nailgun is busy after its last nail, 0.2 seconds at 72 a second.
const NAILGUN_DONE: u32 = 16;

// spec AGPLAY-1.2, AGPLAY-1.4: after the nailgun fired and the launcher was picked up, attack held
// fires a rocket on its first frame, at once, after `impulse 7` or with it
#[test]
fn the_launcher_fires_on_the_first_frame_attack_is_held() {
    let impulse = (json!({ "buttons": [], "impulse": 7 }), 1);
    let first = (json!({ "buttons": ["attack"] }), READ);
    let both = (json!({ "buttons": ["attack"], "impulse": 7 }), READ);
    for sequence in [vec![&first], vec![&impulse, &first], vec![&both]] {
        let mut host = picked_up(Some(NAILGUN_DONE));
        let mut rockets = 5;
        for (input, frames) in &sequence {
            [rockets, _] = act(&mut host, input, *frames);
        }
        assert_eq!(rockets, 4, "{sequence:?}");
    }
}

// spec AGPLAY-1.2: attack still held from the nailgun as the launcher is picked up fires a rocket
// once the nailgun is done, and the launcher is then busy 0.8 seconds, so attack held for 3, 12 and
// 12 frames more fires no second
#[test]
fn attack_held_through_the_pickup_fires_the_first_rocket_then() {
    let mut host = picked_up(None);
    let attack = json!({ "buttons": ["attack"] });
    let [fired, _] = act(&mut host, &json!({}), NAILGUN_DONE);
    assert_eq!(fired, 4);
    for frames in [3, 12, 12] {
        assert_eq!(act(&mut host, &attack, frames)[0], 4, "{frames}");
    }
    let [second, _] = act(&mut host, &attack, 58);
    assert_eq!(second, 3);
}
