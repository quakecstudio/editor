# qs-sound

Mixes the game's sounds. It decides which sounds play, how loud each is in each ear, and adds them up into the
numbers that a loudspeaker needs. It also plays the music.

It does not open the loudspeaker. The mixed sound goes to an `Output`, and [`qs-game`](../qs-game/README.md) has the
real one.

- **Layer:** L4 bridges.
- **Spec sections:** [`sound.md`](../../docs/spec/engine/sound.md), RRE-3 of
  [`rerelease.md`](../../docs/spec/engine/rerelease.md), and H2-18 of [`hexen2.md`](../../docs/spec/hexen2.md).
- **Ported from:** id's `snd_dma.c`, `snd_mix.c` and `snd_mem.c`, and FTEQW's `snd_dma.c` and `snd_mix.c`.

## Three words to know

- The **`SoundTable`** knows each sound by name, and holds its samples. `precache` loads one.
- A **channel** is one sound that is playing. There is a fixed number of them, so a new sound can push out an old one.
- The **`Mixer`** holds the channels. `start_sound` and `stop_sound` do what their names say.

## One frame

`Mixer::update` runs once for each frame of the game:

1. The sounds of water and sky get louder or softer, by the part of the map that you are in.
2. Each channel's loudness in each ear is worked out from where you are and which way you face.
3. The channels are added up. It mixes a little further than the time that has passed, so that the sound never runs
   out.

`take_output` then gives the new samples.

## Music

| Place | What it plays |
| --- | --- |
| `music.rs` | Which file a CD track's number stands for, and the tracks of a CD image |
| `ogg.rs` | The rerelease's `.ogg` files, read with the `symphonia` library |
| `midi.rs` | Hexen II's songs. The `rustysynth` library plays them with the instruments in `assets/GeneralUser-GS.sf2` |

A MIDI file is checked before `rustysynth` sees it, because a bad one can make that library fail or ask for gigabytes
of memory.

## The rules of FTEQW

A mixer is made with `SoundRules::Id` or `SoundRules::Fteqw`. Under FTEQW's rules, there is a channel for every sound that
plays, a sound can follow its entity, and a program can change a sound while it plays. These channels are in `fteqw.rs`.

The rest is in `sfx.rs`, which has the sounds, `mixer.rs` and `output.rs`.

## Tests

The sums are C's, with its ways of cutting off fractions, so the mixed sound can be compared with id's engine sample
for sample. `cargo xtask fuzz qs-ogg` and `cargo xtask fuzz qs-midi` feed the music readers random bytes.
