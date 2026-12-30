// SPDX-License-Identifier: GPL-3.0-or-later

//! A map's release checklist (L-99, RELEASE-1, RELEASE-2): the checks of Ironwail's "Map
//! checklist" (`SV_PrintMapChecklist`) that `map.issues` does not make elsewhere, as issues a
//! mapper sees before any engine runs. The released BSP has no lightmap or no vis data; the
//! map has no intermission camera, the same entities on every skill, no music track, no title,
//! or more than one sky texture or one of another size.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use qc_edict::ed_new_string;
use qc_vm::convert::float_to_int;
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::{Entity, MapFile};
use qs_map_edit::MapGame as _;
use qs_map_edit::{BSP_EXTENSION, EntityIndex, EntityProblem, MapDocument, MapSource, QuickFix};
use qs_sim::spawn::{
    EDICT_SPAWNFLAG_NOT_EASY, EDICT_SPAWNFLAG_NOT_HARD, EDICT_SPAWNFLAG_NOT_MEDIUM,
    H2_SPAWNFLAG_NOT_EASY, H2_SPAWNFLAG_NOT_HARD, H2_SPAWNFLAG_NOT_MEDIUM, c_atof,
};

use crate::Workbench;

/// The extension of the pointfile qbsp writes beside a map that leaks.
const POINTFILE_EXTENSION: &str = "pts";
/// The flags that leave an entity out of easy, medium and hard, in that order, in Quake
/// (RELEASE-2.2).
const NOT_ON_SKILL: [i32; 3] = [
    EDICT_SPAWNFLAG_NOT_EASY,
    EDICT_SPAWNFLAG_NOT_MEDIUM,
    EDICT_SPAWNFLAG_NOT_HARD,
];
/// The same in Hexen II (RELEASE-2.7).
const HEXEN2_NOT_ON_SKILL: [i32; 3] = [
    H2_SPAWNFLAG_NOT_EASY,
    H2_SPAWNFLAG_NOT_MEDIUM,
    H2_SPAWNFLAG_NOT_HARD,
];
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
/// The song a Hexen II level is given (RELEASE-2.6): `demo1`'s, which every edition of the game has.
const HEXEN2_SONG: &str = "casa1";
/// The first music track, `track < 2` in `SV_PrintMapChecklist` (RELEASE-2.3).
const RELEASE_FIRST_TRACK: i32 = 2;
/// The last track the byte `SV_SendServerinfo` sends holds, `track > 255` (RELEASE-2.3).
const RELEASE_LAST_TRACK: i32 = 255;
/// The size a sky texture should be, `tex->width != 256 || tex->height != 128`
/// (RELEASE-1.4).
const RELEASE_SKY_SIZE: [u32; 2] = [256, 128];
/// The prefix of a sky texture's name, in any case (RELEASE-1.4).
const SKY_PREFIX: &[u8] = b"sky";
/// The bits of a character `Mod_SanitizeMapDescription` keeps, its colour bit cleared.
const CHARACTER_BITS: u8 = 0x7f;
/// The world's entity.
const WORLD: EntityIndex = EntityIndex::new(0);
/// The phrase every issue of the release checklist says, which tells them from `map.issues`'s
/// others.
pub const CHECKLIST: &str = "Ironwail's map checklist";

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

/// A sky texture the world model's surfaces use, by its name and size (RELEASE-1.4).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sky {
    name: String,
    size: [u32; 2],
}

/// What the released BSP holds of what the checklist reads (RELEASE-1).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shipped {
    lighting: Lump,
    visibility: Lump,
    /// Each texture slot the world model's surfaces use whose name begins with `sky`, once.
    skies: Vec<Sky>,
}

impl Shipped {
    /// What `bytes`, a BSP whose models are laid out as `maps`'s, holds; none when they do
    /// not read as one.
    fn read(bytes: &[u8], maps: BspFormat) -> Option<Self> {
        let bsp = Bsp::read_format(bytes, BspLoader::default(), maps, &[]).ok()?;
        let mut skies = Vec::new();
        let mut seen = Vec::new();
        // `Mod_FindUsedTextures`: each texture slot of the world model's surfaces, once.
        if let Some(world) = bsp.models.first() {
            let faces = bsp.faces.iter().skip(world.firstface).take(world.numfaces);
            for face in faces {
                let Some(slot) = bsp.texinfo.get(face.texinfo).and_then(|t| t.texture) else {
                    continue;
                };
                let Some(Some(texture)) = bsp.textures.get(slot) else {
                    continue;
                };
                if seen.contains(&slot) {
                    continue;
                }
                seen.push(slot);
                if texture
                    .name
                    .get(..SKY_PREFIX.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(SKY_PREFIX))
                {
                    skies.push(Sky {
                        name: String::from_utf8_lossy(&texture.name).into_owned(),
                        size: [texture.width, texture.height],
                    });
                }
            }
        }
        Some(Self {
            lighting: Lump::of(bsp.lighting.len()),
            visibility: Lump::of(bsp.visibility.len()),
            skies,
        })
    }

    /// No lightmap data (RELEASE-1.2), no vis data, which says the map leaks when `pointfile`
    /// is beside it (RELEASE-1.3), and more than one sky or one of another size (RELEASE-1.4).
    fn problems(&self, pointfile: Pointfile) -> Vec<EntityProblem> {
        let mut out = Vec::new();
        if self.lighting == Lump::Empty {
            out.push(Release::whole_map(&format!(
                "the map's released BSP has no lightmap data, so id's engine draws every \
                 surface at full brightness (`if (r_fullbright.value || \
                 !cl.worldmodel->lightdata)`): run light on it. {CHECKLIST} marks it (`lightmap \
                 data`)"
            )));
        }
        if self.visibility == Lump::Empty {
            out.push(Release::whole_map(&match pointfile {
                Pointfile::Beside => format!(
                    "the map's released BSP has no vis data and its pointfile is there: the \
                     map leaks, and vis needs it sealed. Without vis id's engine draws the whole \
                     level from everywhere (`// no vis info, so make all visible`). {CHECKLIST} \
                     marks it (`vis data (unsealed map?)`)"
                ),
                Pointfile::Absent => format!(
                    "the map's released BSP has no vis data, so id's engine draws the whole \
                     level from everywhere (`// no vis info, so make all visible`): run vis on \
                     it. {CHECKLIST} marks it (`vis data`)"
                ),
            }));
        }
        out.extend(self.sky_problem());
        out
    }

    /// More than one sky texture, or one of another size than 256 by 128 (RELEASE-1.4).
    fn sky_problem(&self) -> Option<EntityProblem> {
        let odd: Vec<String> = self
            .skies
            .iter()
            .filter(|sky| sky.size != RELEASE_SKY_SIZE)
            .map(|sky| {
                let [width, height] = sky.size;
                format!("{} is {width} by {height}", sky.name)
            })
            .collect();
        let count = self.skies.len();
        if count <= 1 && odd.is_empty() {
            return None;
        }
        let names: Vec<&str> = self.skies.iter().map(|sky| sky.name.as_str()).collect();
        let mut message = format!(
            "the map's released BSP has {count} sky texture{} ({})",
            if count == 1 { "" } else { "s" },
            names.join(", ")
        );
        if !odd.is_empty() {
            let _infallible = write!(message, ", not 256 by 128: {}", odd.join(", "));
        }
        let _infallible = write!(
            message,
            ". Of several skies \"only the last would get rendered in other engines\", and a sky \
             of another size \"could even crash older engines\", in Ironwail's comment. \
             {CHECKLIST} marks it (`compat: single 256 x 128 sky texture`)"
        );
        Some(Release::whole_map(&message))
    }
}

/// The file a released BSP was read from, as it was then: its path, when it was last written
/// and its length.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    /// The stamp of the file at `path` now; none when there is no file there.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)?;
        Some(Self {
            path: path.to_path_buf(),
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }
}

/// What the release checklist last read of a released BSP, kept while its file is unchanged so
/// that `map.issues` reads each BSP once (RELEASE-1.1).
#[derive(Clone, Debug, Default)]
pub(crate) struct ReleasedRead {
    read: Option<((Stamp, BspFormat), Option<Shipped>)>,
}

impl ReleasedRead {
    /// What the BSP released with `document` holds (RELEASE-1.1): its own bytes, in the
    /// format it was opened in, when it was opened from one, else the BSP of its name beside it,
    /// in `played`, the played game's format it is compiled in (H2-31.4), read again only when
    /// its file or that format has changed; none when there is none or it does not read.
    fn of(&mut self, document: &MapDocument, played: BspFormat) -> Option<Shipped> {
        let (path, maps) = match document.source() {
            MapSource::Bsp(_) => (document.path().to_path_buf(), document.maps()),
            MapSource::Map => (document.path().with_extension(BSP_EXTENSION), played),
        };
        let stamp = (Stamp::of(&path)?, maps);
        if let Some((kept, shipped)) = &self.read
            && *kept == stamp
        {
            return shipped.clone();
        }
        let shipped = match document.source() {
            MapSource::Bsp(bytes) => Shipped::read(bytes, maps),
            MapSource::Map => std::fs::read(&path)
                .ok()
                .and_then(|bytes| Shipped::read(&bytes, maps)),
        };
        self.read = Some((stamp, shipped.clone()));
        shipped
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
            format!(
                "the world has no music track: set its `sounds` to the CD track to play, as id's \
                 world.qc says (\"Set sounds to the cd track to play.\"). {CHECKLIST} marks it \
                 (`music track (worldspawn \"sounds\" field)`)"
            )
        } else if (RELEASE_FIRST_TRACK..=RELEASE_LAST_TRACK).contains(&track) {
            return None;
        } else {
            format!(
                "the world's music track is {track}: id's SV_SendServerinfo sends `sounds` as one \
                 byte, and track 1 is the CD's data. {CHECKLIST} marks it (`should \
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

/// The world's `message` as the map gives it, the level's title (RELEASE-2.4).
#[derive(Clone, Copy, Debug)]
struct Title<'a>(&'a [u8]);

impl Title<'_> {
    /// Whether `Mod_SanitizeMapDescription` leaves nothing of it once `ED_NewString` has read
    /// its escapes: every byte, its colour bit cleared, is a space, a newline or a carriage
    /// return, or a backslash followed by `n`, up to the end or a byte that is 0 once its colour
    /// bit is cleared, which ends the title it writes.
    fn is_blank(self) -> bool {
        let Self(text) = self;
        let read = ed_new_string(text);
        let mut rest = read.as_slice();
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

/// What the release checklist reads besides the map's entities: the released BSP, whether
/// the map's pointfile is beside it, and the map's name.
#[derive(Clone, Debug)]
pub(crate) struct Release {
    shipped: Option<Shipped>,
    pointfile: Pointfile,
    /// The map's file name without its extension, the title the quick fix writes.
    name: String,
    /// The format of the played game's maps, which says the key its title is read from.
    played: BspFormat,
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

    /// What the checklist reads of `document` besides its entities, its released BSP through
    /// `released`, compiled in the played game's format `played`.
    fn of(document: &MapDocument, (released, played): (&mut ReleasedRead, BspFormat)) -> Self {
        let path = document.path();
        let pointfile = if path.with_extension(POINTFILE_EXTENSION).is_file() {
            Pointfile::Beside
        } else {
            Pointfile::Absent
        };
        Self {
            shipped: released.of(document, played),
            pointfile,
            name: path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned()),
            played,
        }
    }

    /// The problem of `world`, at `line`, when the game finds no title in it: Quake's
    /// `message` once sanitized (RELEASE-2.4); Hexen II's `message` as a line of
    /// `strings.txt`, else its `netname` (RELEASE-2.5). The quick fix sets the key the game
    /// reads a written title from.
    fn title_problem(&self, world: Option<&Entity>, line: u32) -> Option<EntityProblem> {
        let value = |key: &[u8]| world.and_then(|world| world.value(key)).unwrap_or_default();
        let (key, message) = match self.played {
            BspFormat::Quake => {
                if !Title(value(b"message")).is_blank() {
                    return None;
                }
                (
                    "message",
                    format!(
                        "the world has no title: set its `message`, which the game shows as \
                         the level's name. {CHECKLIST} marks it (`map title (worldspawn \
                         \"message\" field)`)"
                    ),
                )
            }
            BspFormat::Hexen2 => {
                let line_of_strings = float_to_int(c_atof(value(b"message"))) > 0;
                if line_of_strings || !Title(value(b"netname")).is_blank() {
                    return None;
                }
                (
                    "netname",
                    "the world has no title: set its `netname`, which Hexen II shows as the \
                     level's name, or its `message` to a line of strings.txt by number"
                        .to_owned(),
                )
            }
        };
        Some(EntityProblem {
            entity: Some(WORLD),
            line,
            message,
            fix: Some(QuickFix::SetKey {
                entity: WORLD,
                key: key.to_owned(),
                value: self.name.clone(),
            }),
            point: None,
        })
    }

    /// The problem of a Hexen II level whose world names neither a song nor a CD track, the keys its
    /// engine reads (RELEASE-2.6).
    fn no_song(world: Option<&Entity>, line: u32) -> Option<EntityProblem> {
        let is_named = world.into_iter().flat_map(Entity::pairs).any(|pair| {
            let key = pair.key();
            (key.eq_ignore_ascii_case(b"MIDI") && !pair.value().is_empty())
                || (key.eq_ignore_ascii_case(b"CD") && c_atof(pair.value()) != 0.0)
        });
        (!is_named).then(|| EntityProblem {
            entity: Some(WORLD),
            line,
            message: "the world has no music: set its `MIDI` to the name of a song in the game's \
                      `midi` folder, as Hexen II's own levels do, or its `CD` to a track"
                .to_owned(),
            fix: Some(QuickFix::SetKey {
                entity: WORLD,
                key: "MIDI".to_owned(),
                value: HEXEN2_SONG.to_owned(),
            }),
            point: None,
        })
    }

    /// The release checklist's issues of `map` (RELEASE-1, RELEASE-2), each with a quick fix
    /// where one puts it right.
    pub(crate) fn problems(&self, map: &MapFile) -> Vec<EntityProblem> {
        let mut out = self
            .shipped
            .as_ref()
            .map_or_else(Vec::new, |shipped| shipped.problems(self.pointfile));
        let world = map.entities.first();
        let world_line = world.map_or(0, Entity::line);
        if !map
            .entities
            .iter()
            .any(|entity| entity.classname() == Some(INTERMISSION))
        {
            out.push(Self::whole_map(&format!(
                "no info_intermission: at the level's end id1's FindIntermission looks for one \
                 (`spot = find (world, classname, \"info_intermission\");`) and with none views \
                 the level from the player's start. {CHECKLIST} marks it (`info_intermission`)"
            )));
        }
        let not_on_skill = match self.played {
            BspFormat::Quake => NOT_ON_SKILL,
            BspFormat::Hexen2 => HEXEN2_NOT_ON_SKILL,
        };
        if Self::same_on_every_skill(map, not_on_skill) {
            let [easy, medium, hard] = not_on_skill;
            out.push(Self::whole_map(&format!(
                "every skill spawns the same entities: no entity has a spawnflag {easy}, \
                 {medium} or {hard} (not on easy, medium or hard) and nothing sets the skill. {CHECKLIST} marks \
                 it (`skill spawnflags/triggers`)"
            )));
        }
        out.extend(match self.played {
            BspFormat::Quake => Track::of(world).problem(world_line),
            BspFormat::Hexen2 => Self::no_song(world, world_line),
        });
        out.extend(self.title_problem(world, world_line));
        out
    }

    /// Whether every skill spawns as many entities as the others and no entity sets the skill
    /// (RELEASE-2.2), counted as Ironwail's `ED_LoadFromFile` does. `not_on_skill` has the flags
    /// that leave an entity out of easy, medium and hard.
    fn same_on_every_skill(map: &MapFile, not_on_skill: [i32; 3]) -> bool {
        let mut counts = [0_usize; NOT_ON_SKILL.len()];
        for entity in &map.entities {
            let Some(classname) = entity.classname() else {
                continue;
            };
            let flags = float_to_int(c_atof(entity.value(b"spawnflags").unwrap_or_default()));
            for (count, not_on) in counts.iter_mut().zip(not_on_skill) {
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
}

impl<L: crate::Loader> Workbench<L> {
    /// What the release checklist reads of the open map besides its entities and textures
    /// (L-99); none with no map open.
    pub(crate) fn release(&mut self) -> Option<Release> {
        let played = self.played_game().maps();
        let document = self.maps.map()?;
        Some(Release::of(document, (&mut self.map_work.released, played)))
    }
}

#[cfg(test)]
mod tests;
