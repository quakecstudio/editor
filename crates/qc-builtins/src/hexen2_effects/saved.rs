// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_effect.c, SV_SaveEffects, SV_LoadEffects

//! The effects as a saved game's file has them.

use qs_bytes::stdio::{Conversion, Scan, format_f};

use super::effect::EffectParams;
use super::shape::{COMPONENTS, EffectShape};
use super::{Effects, H2_MAX_EFFECTS};

impl Effects {
    /// `SV_SaveEffects` (H2-15.1, H2-15.2): `Effects: <count>`, then for each slot holding an
    /// effect, in order, `Effect: <slot> <type> <expire_time>: ` and its fields.
    ///
    /// # Errors
    ///
    /// [`EffectsFileError::BadType`] for a slot whose type has no layout.
    pub fn save(&self) -> Result<String, EffectsFileError> {
        let held = self.slots.iter().filter(|slot| slot.kind != 0).count();
        let mut text = EffectsText(format!("Effects: {held}\n"));
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.kind == 0 {
                continue;
            }
            text.int(format_args!("Effect: {index} {}", slot.kind), End::Space);
            text.float(slot.expire_time, End::Nothing);
            text.0.push_str(": ");
            text.params(slot.params.ok_or(EffectsFileError::BadType)?);
        }
        Ok(text.0)
    }

    /// `SV_LoadEffects` (H2-15.3 to H2-15.5): every slot cleared, then the count and each
    /// effect read from `scan`.
    ///
    /// # Errors
    ///
    /// [`EffectsFileError`] as `Host_Error` would stop the load.
    pub fn load(scan: &mut Scan<'_>) -> Result<Self, EffectsFileError> {
        let mut effects = Self::default();
        let total = match scan.scanf(b"Effects: %d\n").as_slice() {
            [Conversion::Int(total)] => *total,
            _ => return Err(EffectsFileError::Unreadable),
        };
        let total = usize::try_from(total)
            .ok()
            .filter(|&total| total <= H2_MAX_EFFECTS)
            .ok_or(EffectsFileError::BadCount)?;
        for _ in 0..total {
            let index = match scan.scanf(b"Effect: %d ").as_slice() {
                [Conversion::Int(index)] => *index,
                _ => return Err(EffectsFileError::Unreadable),
            };
            let slot = usize::try_from(index)
                .ok()
                .and_then(|index| effects.slots.get_mut(index))
                .ok_or(EffectsFileError::BadIndex)?;
            let header = scan.scanf(b"%d %f: ");
            let mut reader = EffectsReader {
                scan,
                failed: header.len() != 2,
            };
            // The type is an `int`: one past a byte is no type's.
            let kind = match header.first() {
                Some(Conversion::Int(kind)) => u8::try_from(*kind).ok(),
                _ => Some(slot.kind),
            };
            if let Some(Conversion::Float(expire_time)) = header.get(1) {
                slot.expire_time = *expire_time;
            }
            let (kind, shape) = kind
                .and_then(|kind| Some((kind, EffectShape::of(kind)?)))
                .ok_or(EffectsFileError::BadType)?;
            let params = reader.params(shape);
            if reader.failed {
                return Err(EffectsFileError::Unreadable);
            }
            slot.kind = kind;
            slot.params = Some(params);
        }
        Ok(effects)
    }
}

/// Why `SV_SaveEffects` or `SV_LoadEffects` stopped (H2-15.1 to H2-15.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectsFileError {
    /// `"%s: bad type"`: a slot or a read entry whose type has no layout.
    BadType,
    /// `"Error while loading effects."`: a count, an index or a field that does not read.
    Unreadable,
    /// `"%s: bad numeffects"`: a count below 0 or above `MAX_EFFECTS`.
    BadCount,
    /// `"%s: bad index"`: an index outside the slots.
    BadIndex,
}

impl core::fmt::Display for EffectsFileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::BadType => "bad type",
            Self::Unreadable => "Error while loading effects.",
            Self::BadCount => "bad numeffects",
            Self::BadIndex => "bad index",
        })
    }
}

impl core::error::Error for EffectsFileError {}

/// What ends a field `SV_SaveEffects` writes: a space, or the line's end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Space,
    Line,
    Nothing,
}

impl End {
    const fn text(self) -> &'static str {
        match self {
            Self::Space => " ",
            Self::Line => "\n",
            Self::Nothing => "",
        }
    }
}

/// `SV_SaveEffects`' text as it is written.
struct EffectsText(String);

impl EffectsText {
    /// `fprintf(FH, "%f<end>", value)`.
    fn float(&mut self, value: f32, end: End) {
        self.0.push_str(&format_f(f64::from(value)));
        self.0.push_str(end.text());
    }

    /// `%f ` of each component.
    fn vector(&mut self, value: [f32; 3]) {
        for component in value {
            self.float(component, End::Space);
        }
    }

    /// The origin's three components, the last ended by `end`.
    fn origin(&mut self, [x, y, z]: [f32; 3], end: End) {
        self.float(x, End::Space);
        self.float(y, End::Space);
        self.float(z, end);
    }

    /// `fprintf(FH, "%d<end>", value)`, or `%u` of an unsigned one.
    fn int(&mut self, value: impl core::fmt::Display, end: End) {
        self.0.push_str(&value.to_string());
        self.0.push_str(end.text());
    }

    /// What `SV_SaveEffects` writes after an effect's header (H2-15.2).
    pub(super) fn params(&mut self, params: EffectParams) {
        match params {
            EffectParams::Rain {
                min_org,
                max_org,
                e_size,
                dir,
                color,
                count,
                wait,
            } => {
                for v in [min_org, max_org, e_size, dir] {
                    self.vector(v);
                }
                self.int(color, End::Space);
                self.int(count, End::Space);
                self.float(wait, End::Line);
            }
            EffectParams::Snow {
                min_org,
                max_org,
                flags,
                dir,
                count,
            } => {
                self.vector(min_org);
                self.vector(max_org);
                self.int(flags, End::Space);
                self.vector(dir);
                // "a linefeed is missing here. not adding it so as not to break existing saves."
                self.int(count, End::Space);
            }
            EffectParams::Fountain {
                pos,
                angle,
                movedir,
                color,
                count,
            } => {
                for v in [pos, angle, movedir] {
                    self.vector(v);
                }
                self.int(color, End::Space);
                self.int(count, End::Line);
            }
            EffectParams::Quake { origin, radius } => {
                self.vector(origin);
                self.float(radius, End::Line);
            }
            EffectParams::Smoke {
                origin,
                velocity,
                framelength,
                frame,
            } => {
                self.vector(origin);
                self.vector(velocity);
                // Protocol 19 is above PROTOCOL_RAVEN_111: the mission pack's frame is written.
                self.float(framelength, End::Space);
                self.float(frame, End::Line);
            }
            EffectParams::Burst { origin } | EffectParams::TeleporterBody { origin, .. } => {
                self.origin(origin, End::Line);
            }
            EffectParams::GravityWell {
                origin,
                color,
                lifetime,
            } => {
                // "%f" then "%d" then "%f\n": no space parts them.
                self.origin(origin, End::Nothing);
                self.int(color, End::Nothing);
                self.float(lifetime, End::Line);
            }
            EffectParams::Missile {
                origin,
                velocity,
                angle,
                avelocity,
            } => {
                for v in [origin, velocity, angle, avelocity] {
                    self.vector(v);
                }
            }
            EffectParams::Chunk {
                origin,
                kind,
                src_vel,
                count,
            } => {
                self.vector(origin);
                self.int(kind, End::Space);
                self.vector(src_vel);
                self.int(count, End::Space);
            }
        }
    }
}

/// How `SV_LoadEffects` reads one effect's fields: each `fscanf` of one conversion, any that
/// does not store a value counted (`err += fscanf(...) != 1`).
struct EffectsReader<'s, 'a> {
    scan: &'s mut Scan<'a>,
    failed: bool,
}

impl EffectsReader<'_, '_> {
    /// `fscanf(FH, format, &value)` of a `%f`, 0 when it fails.
    fn float(&mut self, format: &[u8]) -> f32 {
        match self.scan.scanf(format).as_slice() {
            [Conversion::Float(value)] => *value,
            _ => {
                self.failed = true;
                0.0
            }
        }
    }

    /// Three `%f ` reads.
    fn vector(&mut self) -> [f32; 3] {
        [(); COMPONENTS].map(|()| self.float(b"%f "))
    }

    /// An origin: `%f `, `%f ` and the last with `last`.
    fn origin(&mut self, last: &[u8]) -> [f32; 3] {
        let x = self.float(b"%f ");
        let y = self.float(b"%f ");
        [x, y, self.float(last)]
    }

    /// `fscanf(FH, format, &value)` of a `%d`, 0 when it fails.
    fn int(&mut self, format: &[u8]) -> i32 {
        match self.scan.scanf(format).as_slice() {
            [Conversion::Int(value)] => *value,
            _ => {
                self.failed = true;
                0
            }
        }
    }

    /// `fscanf(FH, "%u ", &u)` stored as `u & 0xff`.
    fn byte(&mut self) -> u8 {
        match self.scan.scanf(b"%u ").as_slice() {
            [Conversion::Unsigned(value)] => value.to_le_bytes()[0],
            _ => {
                self.failed = true;
                0
            }
        }
    }

    /// A smoke's frame length and frame (H2-15.4): `%f`, then one byte; a line's end means the
    /// 1.11 layout, frame 0, every line end after it passed over; anything else, the end of the
    /// file included, is followed by ` %f\n`, the byte itself lost.
    fn smoke_frame(&mut self) -> (f32, f32) {
        let framelength = self.float(b"%f");
        let eol = |byte: u8| byte == b'\n' || byte == b'\r';
        match self.scan.getc() {
            Some(byte) if eol(byte) => {
                while let Some(next) = self.scan.getc() {
                    if !eol(next) {
                        self.scan.ungetc(Some(next));
                        break;
                    }
                }
                (framelength, 0.0)
            }
            _ => (framelength, self.float(b" %f\n")),
        }
    }

    /// The fields `SV_LoadEffects` reads for `shape` (H2-15.3, H2-15.4).
    pub(super) fn params(&mut self, shape: EffectShape) -> EffectParams {
        match shape {
            EffectShape::Rain => EffectParams::Rain {
                min_org: self.vector(),
                max_org: self.vector(),
                e_size: self.vector(),
                dir: self.vector(),
                color: self.int(b"%d "),
                count: self.int(b"%d "),
                wait: self.float(b"%f\n"),
            },
            EffectShape::Snow => EffectParams::Snow {
                min_org: self.vector(),
                max_org: self.vector(),
                flags: self.int(b"%d "),
                dir: self.vector(),
                count: self.int(b"%d "),
            },
            EffectShape::Fountain => EffectParams::Fountain {
                pos: self.vector(),
                angle: self.vector(),
                movedir: self.vector(),
                color: self.int(b"%d "),
                count: self.int(b"%d\n"),
            },
            EffectShape::Quake => EffectParams::Quake {
                origin: self.vector(),
                radius: self.float(b"%f\n"),
            },
            EffectShape::Smoke | EffectShape::MissionSmoke => {
                let origin = self.vector();
                let velocity = self.vector();
                let (framelength, frame) = self.smoke_frame();
                EffectParams::Smoke {
                    origin,
                    velocity,
                    framelength,
                    frame,
                }
            }
            EffectShape::Burst | EffectShape::RiderDeath => EffectParams::Burst {
                origin: self.origin(b"%f\n"),
            },
            EffectShape::GravityWell => EffectParams::GravityWell {
                origin: self.origin(b"%f"),
                color: self.int(b"%d"),
                lifetime: self.float(b"%f\n"),
            },
            // Only the origin is saved; the rest of a cleared slot is 0.
            EffectShape::TeleporterBody => EffectParams::TeleporterBody {
                origin: self.origin(b"%f\n"),
                velocity: [0.0; COMPONENTS],
                skin: 0.0,
            },
            EffectShape::Missile => EffectParams::Missile {
                origin: self.vector(),
                velocity: self.vector(),
                angle: self.vector(),
                avelocity: self.vector(),
            },
            EffectShape::Chunk => EffectParams::Chunk {
                origin: self.vector(),
                kind: self.byte(),
                src_vel: self.vector(),
                count: self.byte(),
            },
        }
    }
}
