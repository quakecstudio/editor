// SPDX-License-Identifier: GPL-3.0-or-later

//! A map's release checklist (L-99, RELEASE-1, RELEASE-2): the checks of Ironwail's "Map
//! checklist" (`SV_PrintMapChecklist`) that `map.issues` does not make elsewhere, as issues a
//! mapper sees before any engine runs. The released BSP has no lightmap or no vis data; the
//! map has no intermission camera, the same entities on every skill, no music track, no title,
//! or more than one sky texture or one of another size.

use std::fmt::Write as _;

use qc_vm::convert::float_to_int;
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Entity, MapFile};
use qs_map_edit::textures::TextureSources;
use qs_map_edit::{EntityIndex, EntityProblem, MapDocument, MapSource, QuickFix};
use qs_sim::spawn::c_atof;

use crate::Workbench;

/// The extension of a compiled map.
const BSP_EXTENSION: &str = "bsp";
/// The extension of the pointfile qbsp writes beside a map that leaks.
const POINTFILE_EXTENSION: &str = "pts";
/// `SPAWNFLAG_NOT_EASY`, `SPAWNFLAG_NOT_MEDIUM` and `SPAWNFLAG_NOT_HARD`, id's `server.h`, in
/// the order of the skills they leave an entity out of (RELEASE-2.2).
const NOT_ON_SKILL: [i32; 3] = [256, 512, 1024];
/// The classnames Ironwail's `ED_IsSkillSelector` takes for setting the skill (RELEASE-2.2).
const SKILL_SETTERS: [&[u8]; 2] = [b"trigger_setskill", b"target_setskill"];
/// The classname whose `message` sets the skill when it is a `skill` command (RELEASE-2.2).
const INFO_COMMAND: &[u8] = b"info_command";
/// The command an `info_command`'s `message` starts with to set the skill.
const SKILL_COMMAND: &[u8] = b"skill";
/// The classname of the level's end camera (RELEASE-2.1).
const INTERMISSION: &[u8] = b"info_intermission";
/// The classname Ironwail counts only among the skills (RELEASE-2.2).
const CHANGELEVEL: &[u8] = b"trigger_changelevel";
/// The first music track, `track < 2` in `SV_PrintMapChecklist` (RELEASE-2.3).
const RELEASE_FIRST_TRACK: i32 = 2;
/// The last track the byte `SV_SendServerinfo` sends holds, `track > 255` (RELEASE-2.3).
const RELEASE_LAST_TRACK: i32 = 255;
/// The size a sky texture should be, `tex->width != 256 || tex->height != 128`
/// (RELEASE-2.5).
const RELEASE_SKY_SIZE: [u32; 2] = [256, 128];
/// The prefix of a sky texture's name, in any case (RELEASE-2.5).
const SKY_PREFIX: &[u8] = b"sky";
/// The bits of a character `Mod_SanitizeMapDescription` keeps, its colour bit cleared.
const CHARACTER_BITS: u8 = 0x7f;
/// The world's entity.
const WORLD: EntityIndex = EntityIndex::new(0);

/// Whether a BSP lump holds anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lump {
    Empty,
    Held,
}

impl Lump {
    const fn of(bytes: usize) -> Self {
        if bytes == 0 { Self::Empty } else { Self::Held }
    }
}

/// Whether qbsp's pointfile is beside the BSP, which it writes when the map leaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointfile {
    Beside,
    Absent,
}

/// What the released BSP holds of what the checklist reads (RELEASE-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shipped {
    lighting: Lump,
    visibility: Lump,
    pointfile: Pointfile,
}

impl Shipped {
    /// The BSP released with `document` (RELEASE-1.1): its own bytes when it was opened from
    /// one, else the BSP of its name beside it; none when there is none or it does not read.
    fn of(document: &MapDocument) -> Option<Self> {
        let path = document.path();
        let beside;
        let bytes = match document.source() {
            MapSource::Bsp(bytes) => bytes.as_slice(),
            MapSource::Map => {
                beside = std::fs::read(path.with_extension(BSP_EXTENSION)).ok()?;
                beside.as_slice()
            }
        };
        let counts = Bsp::read(bytes, BspLoader::default()).ok()?.counts();
        let pointfile = if path.with_extension(POINTFILE_EXTENSION).is_file() {
            Pointfile::Beside
        } else {
            Pointfile::Absent
        };
        Some(Self {
            lighting: Lump::of(counts.lighting),
            visibility: Lump::of(counts.visibility),
            pointfile,
        })
    }

    /// No lightmap data (RELEASE-1.2), then no vis data (RELEASE-1.3).
    fn problems(self) -> Vec<EntityProblem> {
        let mut out = Vec::new();
        if self.lighting == Lump::Empty {
            out.push(Release::whole_map(
                "the map's released BSP has no lightmap data, so id's engine draws every \
                 surface at full brightness (`if (r_fullbright.value || \
                 !cl.worldmodel->lightdata)`): run light on it. Ironwail's map checklist marks \
                 it (`lightmap data`)",
            ));
        }
        if self.visibility == Lump::Empty {
            out.push(Release::whole_map(match self.pointfile {
                Pointfile::Beside => {
                    "the map's released BSP has no vis data and its pointfile is there: the \
                     map leaks, and vis needs it sealed. Without vis id's engine draws the whole \
                     level from everywhere (`// no vis info, so make all visible`). Ironwail's \
                     map checklist marks it (`vis data (unsealed map?)`)"
                }
                Pointfile::Absent => {
                    "the map's released BSP has no vis data, so id's engine draws the whole \
                     level from everywhere (`// no vis info, so make all visible`): run vis on \
                     it. Ironwail's map checklist marks it (`vis data`)"
                }
            }));
        }
        out
    }
}

/// The world's `sounds`, made an integer: the music track (RELEASE-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Track(i32);

impl Track {
    /// `(int)qcvm->edicts->v.sounds`, the key read as `ED_ParseEpair` reads a float.
    fn of(world: Option<&Entity>) -> Self {
        let value = world
            .and_then(|world| world.value(b"sounds"))
            .unwrap_or_default();
        Self(float_to_int(c_atof(value)))
    }

    /// The issue it gives, with the fix that sets the first music track; none for a track
    /// from 2 to 255.
    fn problem(self, line: u32) -> Option<EntityProblem> {
        let Self(track) = self;
        let message = if track == 0 {
            "the world has no music track: set its `sounds` to the CD track to play, as id's \
             world.qc says (\"Set sounds to the cd track to play.\"). Ironwail's map checklist \
             marks it (`music track (worldspawn \"sounds\" field)`)"
                .to_owned()
        } else if (RELEASE_FIRST_TRACK..=RELEASE_LAST_TRACK).contains(&track) {
            return None;
        } else {
            format!(
                "the world's music track is {track}: id's SV_SendServerinfo sends `sounds` as one \
                 byte, and track 1 is the CD's data. Ironwail's map checklist marks it (`should \
                 be between 2 and 255`)"
            )
        };
        Some(EntityProblem {
            entity: Some(WORLD),
            line,
            message,
            fix: Some(QuickFix::SetKey {
                entity: WORLD,
                key: "sounds".to_owned(),
                value: format!("{RELEASE_FIRST_TRACK}"),
            }),
            point: None,
        })
    }
}

/// The world's `message`, the level's title (RELEASE-2.4).
#[derive(Clone, Copy, Debug)]
struct Title<'a>(&'a [u8]);

impl Title<'_> {
    /// Whether `Mod_SanitizeMapDescription` leaves nothing of it: every byte, its colour bit
    /// cleared, is a space, a newline or a carriage return, or a backslash followed by `n`, up
    /// to the end or a byte that is 0 once its colour bit is cleared, which ends the title it
    /// writes.
    fn is_blank(self) -> bool {
        let Self(mut rest) = self;
        while let Some((&byte, tail)) = rest.split_first() {
            match byte & CHARACTER_BITS {
                0 => return true,
                b' ' | b'\n' | b'\r' => rest = tail,
                b'\\' if tail.first() == Some(&b'n') => rest = tail.get(1..).unwrap_or_default(),
                _ => return false,
            }
        }
        true
    }
}

/// What the release checklist reads besides the map and its textures: the released BSP and
/// the map's name.
#[derive(Clone, Debug)]
pub(crate) struct Release {
    shipped: Option<Shipped>,
    /// The map's file name without its extension, the title the quick fix writes.
    name: String,
}

impl Release {
    /// A problem with the whole map, with no fix.
    fn whole_map(message: &str) -> EntityProblem {
        EntityProblem {
            entity: None,
            line: 0,
            message: message.to_owned(),
            fix: None,
            point: None,
        }
    }

    /// What the checklist reads of `document` besides its entities.
    pub(crate) fn of(document: &MapDocument) -> Self {
        let name = document
            .path()
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        Self {
            shipped: Shipped::of(document),
            name,
        }
    }

    /// The release checklist's issues of `map`, its textures' sizes from `sources` (RELEASE-1,
    /// RELEASE-2), each with a quick fix where one puts it right.
    pub(crate) fn problems(&self, map: &MapFile, sources: &TextureSources) -> Vec<EntityProblem> {
        let mut out = self.shipped.map_or_else(Vec::new, Shipped::problems);
        let world = map.entities.first();
        let world_line = world.map_or(0, Entity::line);
        if !map
            .entities
            .iter()
            .any(|entity| entity.classname() == Some(INTERMISSION))
        {
            out.push(Self::whole_map(
                "no info_intermission: at the level's end id1's FindIntermission looks for one \
                 (`spot = find (world, classname, \"info_intermission\");`) and with none views \
                 the level from the player's start. Ironwail's map checklist marks it \
                 (`info_intermission`)",
            ));
        }
        if Self::same_on_every_skill(map) {
            out.push(Self::whole_map(
                "every skill spawns the same entities: no entity has a spawnflag 256, 512 or \
                 1024 (not on easy, medium or hard) and nothing sets the skill. Ironwail's map \
                 checklist marks it (`skill spawnflags/triggers`)",
            ));
        }
        out.extend(Track::of(world).problem(world_line));
        if Title(
            world
                .and_then(|world| world.value(b"message"))
                .unwrap_or_default(),
        )
        .is_blank()
        {
            out.push(EntityProblem {
                entity: Some(WORLD),
                line: world_line,
                message: "the world has no title: set its `message`, which the game shows as \
                          the level's name. Ironwail's map checklist marks it (`map title \
                          (worldspawn \"message\" field)`)"
                    .to_owned(),
                fix: Some(QuickFix::SetKey {
                    entity: WORLD,
                    key: "message".to_owned(),
                    value: self.name.clone(),
                }),
                point: None,
            });
        }
        out.extend(Self::sky_problem(map, sources));
        out
    }

    /// Whether every skill spawns as many entities as the others and no entity sets the skill
    /// (RELEASE-2.2), counted as Ironwail's `ED_LoadFromFile` does.
    fn same_on_every_skill(map: &MapFile) -> bool {
        let mut counts = [0_usize; NOT_ON_SKILL.len()];
        for entity in &map.entities {
            let Some(classname) = entity.classname() else {
                continue;
            };
            let flags = float_to_int(c_atof(entity.value(b"spawnflags").unwrap_or_default()));
            for (count, not_on) in counts.iter_mut().zip(NOT_ON_SKILL) {
                if flags & not_on == 0 {
                    *count = count.saturating_add(1);
                }
            }
            if classname != CHANGELEVEL && Self::sets_skill(entity, classname) {
                return false;
            }
        }
        let [easy, medium, hard] = counts;
        easy == medium && medium == hard
    }

    /// Ironwail's `ED_IsSkillSelector`: a `trigger_setskill` or `target_setskill`, or an
    /// `info_command` whose `message` reads as `sscanf (..., "skill %d", &skill) == 1`.
    fn sets_skill(entity: &Entity, classname: &[u8]) -> bool {
        if SKILL_SETTERS.contains(&classname) {
            return true;
        }
        if classname != INFO_COMMAND {
            return false;
        }
        let Some(rest) = entity
            .value(b"message")
            .and_then(|message| message.strip_prefix(SKILL_COMMAND))
        else {
            return false;
        };
        // The format's space and `%d` each skip any white space, then an optional sign.
        let rest = rest.trim_ascii_start();
        let rest = rest
            .strip_prefix(b"-")
            .or_else(|| rest.strip_prefix(b"+"))
            .unwrap_or(rest);
        rest.first().is_some_and(u8::is_ascii_digit)
    }

    /// The names of the sky textures the faces of `map` use, each once in lower case
    /// (RELEASE-2.5).
    fn skies(map: &MapFile) -> Vec<Vec<u8>> {
        let mut names = Vec::new();
        for entity in &map.entities {
            for brush in entity.brushes() {
                for face in &brush.faces {
                    let name = face.texture().to_ascii_lowercase();
                    if name.starts_with(SKY_PREFIX) && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    }

    /// More than one sky texture, or one of another size than 256 by 128 (RELEASE-2.5).
    fn sky_problem(map: &MapFile, sources: &TextureSources) -> Option<EntityProblem> {
        let skies = Self::skies(map);
        let odd: Vec<String> = skies
            .iter()
            .filter_map(|name| {
                let size @ [width, height] = sources.size(&String::from_utf8_lossy(name))?;
                (size != RELEASE_SKY_SIZE)
                    .then(|| format!("{} is {width} by {height}", String::from_utf8_lossy(name)))
            })
            .collect();
        if skies.len() <= 1 && odd.is_empty() {
            return None;
        }
        let names: Vec<String> = skies
            .iter()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect();
        let mut message = format!(
            "{} sky texture{} ({})",
            skies.len(),
            if skies.len() == 1 { "" } else { "s" },
            names.join(", ")
        );
        if !odd.is_empty() {
            let _infallible = write!(message, ", not 256 by 128: {}", odd.join(", "));
        }
        message.push_str(
            ". Of several skies \"only the last would get rendered in other engines\", and a sky \
             of another size \"could even crash older engines\", in Ironwail's comment on its map \
             checklist (`compat: single 256 x 128 sky texture`)",
        );
        Some(Self::whole_map(&message))
    }
}

impl<L: crate::Loader> Workbench<L> {
    /// What the release checklist reads of the open map besides its entities and textures
    /// (L-99); none with no map open.
    pub(crate) fn release(&mut self) -> Option<Release> {
        self.map().map(Release::of)
    }
}

#[cfg(test)]
mod tests;
