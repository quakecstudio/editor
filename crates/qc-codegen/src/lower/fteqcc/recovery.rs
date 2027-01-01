// SPDX-License-Identifier: GPL-3.0-or-later

//! Going back to where a statement started, when it is left out.

use qc_sema::tree::Node;

use super::Fteqcc;
use super::call_value::CallValue;
use super::function::RetLocal;
use super::gap::Lowered;
use crate::lower::{BodyMark, Recovery};

/// How far a body's lowering has got, to go back to when a statement is left out: the body's
/// lists and the lowering's own state.
struct Mark {
    body: BodyMark,
    copies: usize,
    returned: Option<CallValue>,
    live: Option<CallValue>,
    unfreed: Option<CallValue>,
    not_of_return: Option<CallValue>,
    /// The loops' `break`s and `continue`s, each loop's.
    loops: Vec<(usize, usize)>,
    /// The `case`s of each `switch`.
    switches: Vec<usize>,
    ret_local: RetLocal,
    labels: usize,
    gotos: usize,
}

impl Fteqcc<'_, '_> {
    /// [`Self::statement_of`] `node`; one it cannot lower is left out when its recovery says
    /// so, what it made of it dropped.
    pub(super) fn statement(&mut self, node: &Node) -> Lowered<()> {
        let mark = (self.recovery == Recovery::LeaveOut).then(|| self.mark());
        match (self.statement_of(node), mark) {
            (Err(_), Some(mark)) => {
                self.rewind(mark);
                Ok(())
            }
            (lowered, _) => lowered,
        }
    }

    /// How far the lowering has got.
    fn mark(&self) -> Mark {
        Mark {
            body: self.body.mark(),
            copies: self.copies.len(),
            returned: self.returned,
            live: self.live,
            unfreed: self.unfreed,
            not_of_return: self.not_of_return,
            loops: (self.loops.iter())
                .map(|l| (l.breaks.len(), l.continues.len()))
                .collect(),
            switches: self.switches.iter().map(Vec::len).collect(),
            ret_local: self.ret_local,
            labels: self.labels.len(),
            gotos: self.gotos.len(),
        }
    }

    /// Drops what the lowering made after `mark`.
    fn rewind(&mut self, mark: Mark) {
        self.body.rewind(mark.body);
        self.copies.truncate(mark.copies);
        self.returned = mark.returned;
        self.live = mark.live;
        self.unfreed = mark.unfreed;
        self.not_of_return = mark.not_of_return;
        self.loops.truncate(mark.loops.len());
        for (each, (breaks, continues)) in self.loops.iter_mut().zip(mark.loops) {
            each.breaks.truncate(breaks);
            each.continues.truncate(continues);
        }
        self.switches.truncate(mark.switches.len());
        for (cases, len) in self.switches.iter_mut().zip(mark.switches) {
            cases.truncate(len);
        }
        self.ret_local = mark.ret_local;
        self.labels.truncate(mark.labels);
        self.gotos.truncate(mark.gotos);
    }
}
