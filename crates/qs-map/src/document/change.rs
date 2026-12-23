// SPDX-License-Identifier: GPL-3.0-or-later

//! What differs between two states of a map, kept without the rest of it: an undo step of a map
//! edit (ADR-0035). It goes down to single keys and brushes, as nearly all of a map's brushes are the
//! world's.

use core::convert::Infallible;
use core::mem;

use super::{Entity, Item, MapFile};

/// A part of a map, in a list of its kind.
trait Part: Clone + PartialEq {
    /// What differs inside two parts at the same place.
    type Within: core::fmt::Debug;

    /// What makes `now` into `other`, when less than all of `other` need be kept.
    fn within(other: &Self, now: &Self) -> Option<Self::Within>;

    /// Swaps this part with the state that `within` keeps.
    fn swap(&mut self, within: &mut Self::Within);
}

impl Part for Item {
    type Within = Infallible;

    fn within(_: &Self, _: &Self) -> Option<Infallible> {
        None
    }

    fn swap(&mut self, within: &mut Infallible) {
        match *within {}
    }
}

/// What differs inside an entity.
#[derive(Debug)]
struct EntityChange {
    /// The other entity with nothing in it: its text besides its pairs and brushes.
    frame: Entity,
    items: ListChange<Item>,
}

impl Part for Entity {
    type Within = EntityChange;

    fn within(other: &Self, now: &Self) -> Option<EntityChange> {
        Some(EntityChange {
            frame: Self {
                leading: other.leading.clone(),
                items: Vec::new(),
                closing: other.closing.clone(),
                line: other.line,
            },
            items: ListChange::between(&other.items, &now.items),
        })
    }

    fn swap(&mut self, within: &mut EntityChange) {
        let mut items = mem::take(&mut self.items);
        mem::swap(self, &mut within.frame);
        within.items.swap(&mut items);
        self.items = items;
    }
}

/// How a run of a list differs from the other state's.
#[derive(Debug)]
enum Differs<T: Part> {
    /// So many parts are there now, and `other` in the other state.
    Run { now: usize, other: Vec<T> },
    /// One part, by what differs inside it.
    Within(T::Within),
}

/// What differs between two states of a list: each run that differs, after so many parts that do
/// not.
#[derive(Debug)]
struct ListChange<T: Part>(Vec<(usize, Differs<T>)>);

impl<T: Part> ListChange<T> {
    /// What makes `now` into `other`.
    fn between(other: &[T], now: &[T]) -> Self {
        let mut changes = Vec::new();
        let (mut other, mut now) = (other, now);
        let mut same = 0_usize;
        while let (Some((was, others)), Some((is, rest))) = (other.split_first(), now.split_first())
        {
            if was == is {
                same = same.saturating_add(1);
                (other, now) = (others, rest);
                continue;
            }
            // Parts put in or taken out are told from changed ones by how much longer a list is: only so
            // many can have been.
            let more = now.len().saturating_sub(other.len());
            let fewer = other.len().saturating_sub(now.len());
            let differs = if let Some(put_in) = found(now, was, more) {
                now = now.get(put_in..).unwrap_or_default();
                Differs::Run {
                    now: put_in,
                    other: Vec::new(),
                }
            } else if let Some(taken_out) = found(other, is, fewer) {
                let (out, left) = other.split_at_checked(taken_out).unwrap_or_default();
                other = left;
                Differs::Run {
                    now: 0,
                    other: out.to_vec(),
                }
            } else {
                (other, now) = (others, rest);
                T::within(was, is).map_or_else(
                    || Differs::Run {
                        now: 1,
                        other: vec![was.clone()],
                    },
                    Differs::Within,
                )
            };
            changes.push((mem::take(&mut same), differs));
        }
        if !other.is_empty() || !now.is_empty() {
            let run = Differs::Run {
                now: now.len(),
                other: other.to_vec(),
            };
            changes.push((same, run));
        }
        changes.shrink_to_fit();
        Self(changes)
    }

    /// Swaps `list` with the state that this keeps.
    fn swap(&mut self, list: &mut Vec<T>) {
        let mut parts = mem::take(list).into_iter();
        for (same, differs) in &mut self.0 {
            list.extend(parts.by_ref().take(*same));
            match differs {
                Differs::Run { now, other } => {
                    let run: Vec<T> = parts.by_ref().take(*now).collect();
                    // Where the run ends in the other state is counted in its parts.
                    *now = other.len();
                    list.extend(mem::replace(other, run));
                }
                Differs::Within(within) => list.extend(parts.next().map(|mut part| {
                    part.swap(within);
                    part
                })),
            }
        }
        list.extend(parts);
    }
}

/// Where `part` is among the first of `list`, at most `most` parts on.
fn found<T: PartialEq>(list: &[T], part: &T, most: usize) -> Option<usize> {
    list.iter()
        .take(most.saturating_add(1))
        .position(|other| other == part)
}

/// What differs between two states of a map, to go from either to the other (ADR-0035).
#[derive(Debug)]
pub struct MapChange {
    entities: ListChange<Entity>,
    /// The other state's text after the last entity, when it differs.
    trailing: Option<Vec<u8>>,
}

impl MapChange {
    /// What makes `now` into `other`.
    #[must_use]
    pub fn between(other: &MapFile, now: &MapFile) -> Self {
        Self {
            entities: ListChange::between(&other.entities, &now.entities),
            trailing: (other.trailing != now.trailing).then(|| other.trailing.clone()),
        }
    }

    /// Makes `map` into the other state, and keeps what makes that into `map` again. `map` must be the
    /// state that this was made for, or that the last swap left.
    pub fn swap(&mut self, map: &mut MapFile) {
        self.entities.swap(&mut map.entities);
        if let Some(trailing) = &mut self.trailing {
            mem::swap(trailing, &mut map.trailing);
        }
    }
}

#[cfg(test)]
mod tests;
