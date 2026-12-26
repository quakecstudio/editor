// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fmt::Write as _;

use proptest::collection::vec;
use proptest::prelude::*;

use super::{Differs, MapChange};
use crate::{Entity, Item, MapFile};

/// A map whose entities have the pairs and brushes that these numbers name, each entity's text
/// ending in as many spaces as its first.
fn map(entities: &[Vec<u8>]) -> MapFile {
    let mut text = String::new();
    for items in entities {
        text.push_str("{\n");
        for item in items {
            if item % 2 == 0 {
                writeln!(text, "\"key\" \"{item}\"").unwrap();
            } else {
                writeln!(
                    text,
                    "{{\n( {item} 0 0 ) ( 0 1 0 ) ( 1 0 0 ) wall 0 0 0 1 1\n}}"
                )
                .unwrap();
            }
        }
        let first = usize::from(items.first().copied().unwrap_or_default());
        writeln!(text, "{}}}", " ".repeat(first)).unwrap();
    }
    text.push_str(&"\n".repeat(entities.len()));
    MapFile::parse(text.as_bytes()).unwrap()
}

proptest! {
    // No spec statement: ADR-0035: what is kept of an edit gives both states of the map back, any number of
    // times
    #[test]
    fn a_change_goes_from_either_state_to_the_other(
        before in vec(vec(0_u8..6, 0..6), 0..6),
        after in vec(vec(0_u8..6, 0..6), 0..6),
    ) {
        let (before, after) = (map(&before), map(&after));
        let mut now = after.clone();
        let mut change = MapChange::between(&before, &after);
        for _ in 0..2 {
            change.swap(&mut now);
            prop_assert_eq!(&now, &before);
            change.swap(&mut now);
            prop_assert_eq!(&now, &after);
        }
        prop_assert_eq!(now.to_bytes(), after.to_bytes());
    }
}

/// How many pairs and brushes `change` keeps.
fn kept(change: &MapChange) -> usize {
    let entities = change.entities.0.iter();
    entities
        .map(|(_, differs)| match differs {
            Differs::Run { other, .. } => other.iter().map(|entity| entity.items.len()).sum(),
            Differs::Within(entity) => {
                let items = entity.items.0.iter();
                items
                    .map(|(_, differs)| match differs {
                        Differs::Run { other, .. } => other.len(),
                        Differs::Within(never) => match *never {},
                    })
                    .sum::<usize>()
            }
        })
        .sum()
}

// No spec statement: ADR-0035: of a world of 200 brushes, only those changed or taken out are kept, wherever
// they are, and nothing of one put in
#[test]
fn only_what_an_edit_changed_is_kept() {
    let world: Vec<u8> = (0..200).collect();
    let before = map(&[world, vec![1]]);
    let new = |n: u8| -> Entity { map(&[vec![n]]).entities.remove(0) };
    let part = |n: u8| -> Item { new(n).items.remove(0) };
    let edited = |edit: &dyn Fn(&mut Vec<Item>)| {
        let mut after = before.clone();
        edit(&mut after.entities[0].items);
        kept(&MapChange::between(&before, &after))
    };
    assert_eq!(edited(&|_| {}), 0);
    assert_eq!(edited(&|world| world[120] = part(201)), 1);
    let both = |world: &mut Vec<Item>| (world[10], world[190]) = (part(201), part(203));
    assert_eq!(edited(&both), 2);
    let out = |world: &mut Vec<Item>| drop([world.remove(150), world.remove(20)]);
    assert_eq!(edited(&out), 2);
    assert_eq!(edited(&|world| world.insert(70, part(201))), 0);
    let mut after = before.clone();
    after.entities.insert(1, new(3));
    assert_eq!(kept(&MapChange::between(&before, &after)), 0, "an entity");
}
