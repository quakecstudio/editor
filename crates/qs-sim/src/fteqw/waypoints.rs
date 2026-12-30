// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, WayNet_TokenizeLine, WayNet_Begin, WayNet_FindNearestNode, Route_GuessCost, Route_Process, Route_Completed

//! The waypoints of a map, which a file beside it has, and the way through them from one to
//! another (FTEBI-42).

use qs_bytes::read_array;
use qs_units::Vec3;

use crate::spawn::{ParseRules, c_atof, c_atoi};
use crate::user_commands::tokenize;

/// `LF_DESTINATION`: the flag of the place that the program asked the way to.
const DESTINATION: u32 = 0x8000_0000;
/// The radius of the two ends of a route.
const END_RADIUS: f32 = 32.0;
/// How far above the ground the re-release's waypoints are used.
const ABOVE_GROUND: f32 = 24.0;
/// The hint of a link that has none.
const NO_HINT: u16 = 0xffff;
/// The corners of a link's hint, and the most of them.
const HINT_POINTS: usize = 3;
const LATE_HINT_POINTS: usize = 4;
/// The versions of a file of the re-release of Quake that have more than the first had.
const WITH_FLOAT: u32 = 16;
const WITH_ENTITY: u32 = 14;
const WITH_ENTITY_NUMBER: u32 = 15;
/// The version of Quake II's from which a hint has a corner more.
const WITH_LATE_HINT: u32 = 6;
/// The words of a waypoint's line, and of a link's.
const RADIUS_WORD: usize = 3;
const LINKS_WORD: usize = 4;

/// A waypoint of a network, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WaypointId(usize);

/// A way from a waypoint to another.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Link {
    to: WaypointId,
    cost: f32,
    flags: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Waypoint {
    origin: Vec3,
    /// How far from it one still counts as at it.
    radius: f32,
    links: Vec<Link>,
}

/// One place of a route, as `nodeslist_t` has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoutePlace {
    origin: Vec3,
    flags: u32,
    radius: f32,
}

impl RoutePlace {
    /// Its bytes in a program's memory.
    pub(super) fn bytes(self) -> Vec<u8> {
        let [x, y, z] = self.origin.get().map(f32::to_le_bytes);
        [x, y, z, self.flags.to_le_bytes(), self.radius.to_le_bytes()].concat()
    }
}

/// From where to where a program asks the way.
#[derive(Clone, Copy, Debug)]
pub(super) struct Journey {
    pub(super) start: Vec3,
    pub(super) end: Vec3,
    /// The links with one of these flags are not used.
    pub(super) denied: u32,
}

impl Journey {
    /// What the program gets when there is no way: the two ends alone.
    pub(super) fn without_way(&self) -> Vec<RoutePlace> {
        [(self.end, DESTINATION), (self.start, 0)]
            .map(|(origin, flags)| RoutePlace {
                origin,
                flags,
                radius: 0.0,
            })
            .to_vec()
    }
}

/// `struct waypointnetwork_s`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Network(Vec<Waypoint>);

/// How the search came to a waypoint.
#[derive(Clone, Copy, Debug)]
struct Reached {
    cost: f32,
    /// The waypoint before it and the flags of the link; `None` for the first.
    from: Option<(WaypointId, u32)>,
}

/// A waypoint that the search has still to go on from, and what the whole way costs at least.
#[derive(Clone, Copy, Debug)]
struct Open {
    at: WaypointId,
    guess: f32,
}

impl Network {
    /// The names of the files that may have the waypoints of the map `world`, the first that there
    /// is before the others (FTEBI-42.1).
    pub(super) fn file_names(world: &str) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(name) = world.strip_prefix("maps/") {
            let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
            names.push(format!("data/{name}.way"));
            names.push(format!("bots/navigation/{name}.nav"));
        }
        names.push(format!("{world}.way"));
        names
    }

    /// The network of a file. One that is damaged has no waypoints.
    pub(super) fn read(file: &[u8], rules: ParseRules) -> Self {
        match NavFormat::of(file) {
            Some(format) => format.read(file).unwrap_or_default(),
            None => Self::read_lines(file, rules),
        }
    }

    /// The network of a text (FTEBI-42.2).
    fn read_lines(text: &[u8], rules: ParseRules) -> Self {
        let file_text = text.split(|byte| *byte == 0).next().unwrap_or_default();
        // The end of the last line begins no other.
        let text = file_text.strip_suffix(b"\n").unwrap_or(file_text);
        let mut lines = text.split(|byte| *byte == b'\n').map(|line| {
            let words = tokenize(line, rules).argv;
            move |n: usize| words.get(n).cloned()
        });
        let count = lines
            .next()
            .and_then(|line| line(0))
            .map_or(0, |word| c_atoi(&word));
        let count = usize::try_from(count).unwrap_or(0);
        // The ends of the lines that are not the waypoints' own. A file that does not end its last
        // line has one link less.
        let parts = file_text.split(|byte| *byte == b'\n').count();
        let mut most_links = parts.saturating_sub(2).saturating_sub(count);
        let mut waypoints = Vec::new();
        while waypoints.len() < count
            && let Some(line) = lines.next()
        {
            if line(0).is_none() {
                continue;
            }
            let number = |n| line(n).map_or(0.0, |word| c_atof(&word));
            let links = line(LINKS_WORD).map_or(0, |word| c_atoi(&word));
            let links = usize::try_from(links).unwrap_or(0).min(most_links);
            let links: Vec<Link> = lines
                .by_ref()
                .take(links)
                .filter_map(|line| {
                    let to = usize::try_from(c_atoi(&line(0)?));
                    Some(Link {
                        // No network has a waypoint of the last number.
                        to: WaypointId(to.unwrap_or(usize::MAX)),
                        cost: line(1).map_or(0.0, |word| c_atof(&word)).max(0.0),
                        flags: line(2).map_or(0, |word| c_atoi(&word)).cast_unsigned(),
                    })
                })
                .collect();
            most_links = most_links.saturating_sub(links.len());
            waypoints.push(Waypoint {
                origin: Vec3::new(number(0), number(1), number(2)),
                radius: number(RADIUS_WORD),
                links,
            });
        }
        Self(waypoints)
    }

    pub(super) fn origin(&self, id: WaypointId) -> Option<Vec3> {
        Some(self.0.get(id.0)?.origin)
    }

    /// Every waypoint, the nearest to `point` first, and whether `point` is within its radius
    /// (FTEBI-42.4).
    pub(super) fn by_distance(&self, point: Vec3) -> Vec<(WaypointId, Nearness)> {
        let mut sorted: Vec<(WaypointId, f32)> = self
            .0
            .iter()
            .enumerate()
            .map(|(n, waypoint)| {
                let apart = waypoint.origin - point;
                let distance = apart.dot(apart);
                let within = waypoint.radius * waypoint.radius;
                let distance = if distance < within {
                    distance - within
                } else {
                    distance
                };
                (WaypointId(n), distance)
            })
            .collect();
        sorted.sort_by(|(_, a), (_, b)| a.total_cmp(b));
        let nearness = |distance| {
            if distance > 0.0 {
                Nearness::Outside
            } else {
                Nearness::Within
            }
        };
        sorted
            .into_iter()
            .map(|(id, distance)| (id, nearness(distance)))
            .collect()
    }

    /// `Route_Process`: the cheapest way from `first` to `last`, the end of `journey` first
    /// (FTEBI-42.5).
    pub(super) fn route(
        &self,
        journey: &Journey,
        first: WaypointId,
        last: WaypointId,
    ) -> Option<Vec<RoutePlace>> {
        let mut reached: Vec<Option<Reached>> = vec![None; self.0.len()];
        *reached.get_mut(first.0)? = Some(Reached {
            cost: 0.0,
            from: None,
        });
        // The cheapest is the last.
        let mut open = vec![Open {
            at: first,
            guess: 0.0,
        }];
        while let Some(Open { at, .. }) = open.pop() {
            if at == last {
                return self.places(journey, &reached, last);
            }
            let so_far = reached.get(at.0).copied().flatten()?.cost;
            for link in &self.0.get(at.0)?.links {
                if link.flags & journey.denied != 0 {
                    continue;
                }
                let cost = so_far + link.cost;
                // A link to a waypoint that is not there leads nowhere.
                let (Some(known), Some(origin)) =
                    (reached.get_mut(link.to.0), self.origin(link.to))
                else {
                    continue;
                };
                if known.is_some_and(|known| cost >= known.cost) {
                    continue;
                }
                *known = Some(Reached {
                    cost,
                    from: Some((at, link.flags)),
                });
                let guess = cost + (journey.end - origin).length();
                let listed = open.iter().position(|other| other.at == link.to);
                let place = if let Some(listed) = listed {
                    if open.get(listed).is_some_and(|other| guess >= other.guess) {
                        continue;
                    }
                    open.remove(listed);
                    let cheaper = open.iter().skip(listed);
                    let passed = cheaper.take_while(|other| other.guess > guess).count();
                    listed.saturating_add(passed)
                } else {
                    let dearer = open.iter().rposition(|other| guess <= other.guess);
                    dearer.map_or(0, |dearer| dearer.saturating_add(1))
                };
                open.insert(place, Open { at: link.to, guess });
            }
        }
        None
    }

    /// `Route_Completed`.
    fn places(
        &self,
        journey: &Journey,
        reached: &[Option<Reached>],
        last: WaypointId,
    ) -> Option<Vec<RoutePlace>> {
        let end = |origin, flags| RoutePlace {
            origin,
            flags,
            radius: END_RADIUS,
        };
        let mut places = vec![end(journey.end, DESTINATION)];
        let mut at = Some(last);
        while let Some(id) = at {
            let waypoint = self.0.get(id.0)?;
            let from = reached.get(id.0).copied().flatten()?.from;
            places.push(RoutePlace {
                origin: waypoint.origin,
                flags: from.map_or(0, |(_, flags)| flags),
                radius: waypoint.radius,
            });
            at = from.map(|(before, _)| before);
        }
        places.push(end(journey.start, 0));
        Some(places)
    }
}

/// Whether a point is within a waypoint's radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Nearness {
    Within,
    Outside,
}

/// The formats of the waypoints that the re-releases' own bots use, with their versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavFormat {
    /// `NAV2`, of Quake.
    Nav2(u32),
    /// `NAV3`, of Quake II.
    Nav3(u32),
}

impl NavFormat {
    const NAV2_VERSIONS: core::ops::RangeInclusive<u32> = 12..=17;
    const NAV3_VERSIONS: core::ops::RangeInclusive<u32> = 2..=6;

    fn of(file: &[u8]) -> Option<Self> {
        let mut reader = Reader { file, at: 0 };
        let magic: [u8; 4] = reader.next()?;
        let version = reader.long()?;
        match &magic {
            b"NAV2" if Self::NAV2_VERSIONS.contains(&version) => Some(Self::Nav2(version)),
            b"NAV3" if Self::NAV3_VERSIONS.contains(&version) => Some(Self::Nav3(version)),
            _ => None,
        }
    }

    /// Whether the file has what Quake's have from `version` on. Quake II's are all later.
    fn is_since(self, version: u32) -> bool {
        match self {
            Self::Nav2(own) => own >= version,
            Self::Nav3(_) => true,
        }
    }

    fn hint_points(self) -> usize {
        match self {
            Self::Nav3(WITH_LATE_HINT..) => LATE_HINT_POINTS,
            Self::Nav2(_) | Self::Nav3(_) => HINT_POINTS,
        }
    }

    /// The network of a file; `None` when the file is damaged (FTEBI-42.3).
    fn read(self, file: &[u8]) -> Option<Network> {
        let mut reader = Reader { file, at: 0 };
        let [_magic, _version] = [reader.long()?, reader.long()?];
        let [node_count, link_count, hint_count] = [reader.long()?, reader.long()?, reader.long()?];
        if self.is_since(WITH_FLOAT) {
            reader.float()?;
        }
        let mut nodes = Vec::new();
        for _ in 0..node_count {
            let [_flags, count, first, radius] = [
                reader.short()?,
                reader.short()?,
                reader.short()?,
                reader.short()?,
            ];
            let first = usize::from(first);
            let own = first..first.saturating_add(usize::from(count));
            nodes.push((own, f32::from(radius)));
        }
        let mut origins = Vec::new();
        for _ in 0..node_count {
            origins.push(reader.point()? + Vec3::new(0.0, 0.0, ABOVE_GROUND));
        }
        let mut links = Vec::new();
        for _ in 0..link_count {
            let [to, kind, hint] = [reader.short()?, reader.short()?, reader.short()?];
            if hint != NO_HINT && u32::from(hint) >= hint_count {
                return None;
            }
            let to = WaypointId(usize::from(to));
            links.push((to, *origins.get(to.0)?, 1_u32.wrapping_shl(kind.into())));
        }
        for _ in 0..hint_count {
            for _ in 0..self.hint_points() {
                reader.point()?;
            }
        }
        for _ in 0..reader.long()? {
            if u32::from(reader.short()?) >= link_count {
                return None;
            }
            let [_mins, _maxs] = [reader.point()?, reader.point()?];
            if self.is_since(WITH_ENTITY) {
                reader.long()?;
            }
            if self.is_since(WITH_ENTITY) && !self.is_since(WITH_ENTITY_NUMBER) {
                reader.long()?;
            }
        }
        if reader.at != file.len() {
            return None;
        }
        nodes
            .into_iter()
            .zip(origins)
            .map(|((own, radius), origin)| {
                let link = |&(to, there, flags): &(WaypointId, Vec3, u32)| Link {
                    to,
                    cost: (there - origin).length(),
                    flags,
                };
                Some(Waypoint {
                    origin,
                    radius,
                    links: links.get(own)?.iter().map(link).collect(),
                })
            })
            .collect::<Option<_>>()
            .map(Network)
    }
}

/// The numbers of a file, in their order.
struct Reader<'f> {
    file: &'f [u8],
    at: usize,
}

impl Reader<'_> {
    fn next<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = read_array(self.file, self.at)?;
        self.at = self.at.saturating_add(N);
        Some(bytes)
    }

    fn short(&mut self) -> Option<u16> {
        self.next().map(u16::from_le_bytes)
    }

    fn long(&mut self) -> Option<u32> {
        self.next().map(u32::from_le_bytes)
    }

    fn float(&mut self) -> Option<f32> {
        self.next().map(f32::from_le_bytes)
    }

    fn point(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.float()?, self.float()?, self.float()?))
    }
}

#[cfg(test)]
mod tests;
