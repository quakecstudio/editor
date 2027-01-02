// SPDX-License-Identifier: GPL-3.0-or-later

//! The sounds of an FTE program, heard by the host's player (FTEBI-26, SND-7).

use qc_progs::Engine;

use super::{Headless, HostSpec, Install, Pass};
use crate::load::{ClientLink, Startup};
use crate::window::FRAME;

/// The frames after which the entity hums and has not moved yet.
const BEFORE: usize = 36;
/// The frames after which the entity has moved.
const AFTER: usize = 108;

/// A program whose player has a thing at its left that is at its right after a second. `$hum` is
/// the call that starts the hum, of the thing (`self`) or of the player (`self.owner`), when the player
/// is in the game: until then, it is sent no sound.
macro_rules! humming {
    ($hum:literal) => {
        concat!(
            "void(entity e, string m) setmodel = #3;\n",
            "entity() spawn = #14;\n",
            "string(string s) precache_hum = #19;\n",
            "void(entity e, float channel, string sample, float volume, float attenuation, ",
            "float rate, float flags) hum = #8;\n",
            "void() cross = { setorigin(self, '0 -300 0'); };\n",
            "void() start = { self.think = cross; self.nextthink = time + 1; ",
            $hum,
            " };\n",
            "void() setup = {\n",
            "    entity thing = spawn();\n",
            "    setmodel(thing, \"progs/player.mdl\");\n",
            "    setorigin(thing, '0 300 0');\n",
            "    thing.owner = self;\n",
            "    thing.think = start;\n",
            "    thing.nextthink = time + 0.1;\n",
            "    precache_hum(\"hum.wav\");\n",
            "};\n",
        )
    };
}

/// A sound of a quarter of a second, as loud all the way.
fn hum() -> Vec<u8> {
    let rate = 11025_i32.to_le_bytes();
    let samples = vec![200; 2756];
    let length = i32::try_from(samples.len()).unwrap().to_le_bytes();
    let one = 1_i16.to_le_bytes();
    let bits = 8_i16.to_le_bytes();
    let parts: [&[u8]; 11] = [
        b"RIFF\0\0\0\0WAVEfmt ",
        &16_i32.to_le_bytes(),
        &one,
        &one,
        &rate,
        &rate,
        &one,
        &bits,
        b"data",
        &length,
        &samples,
    ];
    parts.concat()
}

/// How loud the left and the right ear hear the host of a program in its first second and after
/// it, with the settings `config`.
fn heard(setup: &'static str, config: &str) -> [[u64; 2]; 2] {
    let spec = HostSpec {
        setup,
        pragma: "#pragma target fte\n",
        engine: Some(Engine::Fteqw),
        ..HostSpec::QUAKE
    };
    let install = Install::new(spec);
    std::fs::create_dir_all(install.0.join("id1/sound")).unwrap();
    std::fs::write(install.0.join("id1/sound/hum.wav"), hum()).unwrap();
    std::fs::write(install.0.join("id1/quake.rc"), config).unwrap();
    let mut args = install.args(spec);
    // The sound of a script's run is kept.
    args.view_script = Some(Vec::new());
    let mut world = Headless::new(args.first_map(Startup::Script).unwrap(), None);
    world.seat_players(Vec::new(), ClientLink::Connected);
    let mut realtime = 0.0;
    let mut offscreen = None;
    [BEFORE, AFTER].map(|frames| {
        for _ in 0..frames {
            realtime += FRAME;
            let pass = args.host_frame(&mut world, &mut offscreen, realtime);
            assert_eq!(pass, Pass::Ran);
        }
        let samples = world.level.audio.take_captured();
        let loudness = |ear: usize| {
            let of_ear = samples.iter().skip(ear).step_by(2);
            of_ear.map(|s| u64::from(s.unsigned_abs())).sum::<u64>()
        };
        [loudness(0), loudness(1)]
    })
}

// spec FTEBI-26.4, SND-7.5: a sound of the program goes with its entity when it is told to
#[test]
fn a_sound_follows_its_entity() {
    let follows = humming!("hum(self, 1, \"hum.wav\", 1, 1, 0, 66);");
    let [before, after] = heard(follows, "");
    assert!(before[0] > before[1], "{before:?}");
    assert!(after[1] > after[0], "{after:?}");
    let stays = humming!("hum(self, 1, \"hum.wav\", 1, 1, 0, 2);");
    let [before, after] = heard(stays, "");
    assert!(before[0] > before[1], "{before:?}");
    assert!(after[0] > after[1], "{after:?}");
}

// spec SND-7.4: the player's own sound has a volume of its own, whoever else is heard
#[test]
fn a_players_own_sound_has_its_volume() {
    let own = humming!("hum(self.owner, 1, \"hum.wav\", 1, 1, 0, 2);");
    let [usual, _] = heard(own, "");
    assert_eq!(usual[0], usual[1]);
    assert!(usual[0] > 0);
    let [off, _] = heard(own, "set s_localvolume 0\n");
    assert_eq!(off, [0, 0]);
    let others = humming!("hum(self, 1, \"hum.wav\", 1, 1, 0, 2);");
    let [other, _] = heard(others, "set s_localvolume 0\n");
    assert!(other[0] > 0);
}
