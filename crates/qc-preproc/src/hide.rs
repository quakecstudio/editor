// SPDX-License-Identifier: GPL-3.0-or-later

//! The macros a token may not name again, because it came from their own expansion (QC-9.5).

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// The names a token may no longer expand to: the macros whose expansion produced it.
pub(super) type Hide = Option<Rc<HideNode>>;

/// One macro name's counter of the live hide-set nodes that name it, one counter per name in
/// [`Run::live`], so the counter also stands for the name. A name no live node names is in no
/// token's hide set, so [`hidden`] answers without walking the set (QC-9.17).
pub(super) type Live = Rc<Cell<usize>>;

pub(super) struct HideNode {
    /// The macro this node hides, as its counter.
    live: Live,
    next: Hide,
}

impl Drop for HideNode {
    fn drop(&mut self) {
        self.live.set(self.live.get().saturating_sub(1));
        // QC-9.17: the nodes only this one holds are unlinked in a loop, not by the recursive
        // drop of `next`, which would take one stack frame per nested expansion.
        let mut next = self.next.take();
        while let Some(node) = next {
            next = Rc::try_unwrap(node)
                .ok()
                .and_then(|mut node| node.next.take());
        }
    }
}

pub(super) fn hidden(live: &HashMap<String, Live>, hide: &Hide, name: &str) -> bool {
    let Some(mut node) = hide.as_deref() else {
        return false;
    };
    let Some(count) = live.get(name).filter(|count| count.get() != 0) else {
        return false;
    };
    loop {
        if Rc::ptr_eq(&node.live, count) {
            return true;
        }
        let Some(next) = node.next.as_deref() else {
            return false;
        };
        node = next;
    }
}

pub(super) fn hide_with(hide: &Hide, live: &Live) -> Hide {
    live.set(live.get().saturating_add(1));
    Some(Rc::new(HideNode {
        live: Rc::clone(live),
        next: hide.clone(),
    }))
}
