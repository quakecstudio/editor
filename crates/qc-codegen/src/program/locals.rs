// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_GetTemp, QCC_FinaliseTemps, QCC_RemapLockedTemps
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_UnmarshalLocals

//! Where a function's parameters, locals and temporaries are, under FTEQCC. They take virtual
//! offsets while the body is compiled, and real ones after every global of the module.

use std::collections::HashSet;

use super::Program;
use crate::Internal;

/// The first virtual offset of a function's block of private locals (FTE-21.9): parameters,
/// locals and temporaries take offsets from here while the body is compiled, and real ones,
/// after every global, static and immediate, when the module's blocks are laid out.
pub(super) const BLOCK_BASE: u32 = 1 << 20;

/// The virtual offsets a closed block keeps until the module's blocks are laid out: its own
/// range, so no two functions' definitions or temporaries share a virtual offset.
const BLOCK_SPAN: u32 = 1 << 16;

/// The first virtual offset of the module's shared temporaries (FTE-21.8), just below every
/// block's and above every global the module may have while any wait: real ones, after every
/// block, when they are laid out.
pub(super) const SHARED_BASE: u32 = BLOCK_BASE - (1 << 16);

/// The first virtual offset of the open block's locked temporaries (FTE-21.8): above its
/// parameters and locals while its body is compiled, moved after them when it closes.
pub(super) const LOCKED_BASE: u32 = BLOCK_BASE + (1 << 15);

/// A function's block of private locals while its body is compiled (FTE-21.9).
#[derive(Debug)]
pub(super) struct Block {
    /// The next virtual offset.
    pub(super) next: u32,
    /// The next virtual offset of its locked temporaries (FTE-21.8).
    locked_next: u32,
    /// The first definition made since the block opened.
    defs_from: usize,
    /// The first statement made since the block opened.
    statements_from: usize,
    /// The words written to the block's offsets, to be stored once they are real.
    pub(super) inits: Vec<(u32, Vec<u32>)>,
}

/// Where `QCC_UnmarshalLocals` lays the blocks of locals out (FTEF-21.46): `eog`, the private
/// blocks from there, `onum`, and the shared ones from there to `biggest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaidLocals {
    /// `eog`: the globals before every block.
    pub(crate) after_globals: u32,
    /// `onum`: the end of the private blocks, where every shared one starts.
    pub(crate) after_private: u32,
    /// `biggest`: the end of the longest shared block.
    pub(crate) end: u32,
}

impl LaidLocals {
    /// `"%i shared locals, %i private, %i total\n"`: `biggest - onum`, `onum - eog` and
    /// `numpr_globals-eog`, `numpr_globals` being `biggest`.
    pub(crate) fn printed(self) -> String {
        format!(
            "{} shared locals, {} private, {} total\n",
            self.end.saturating_sub(self.after_private),
            self.after_private.saturating_sub(self.after_globals),
            self.end.saturating_sub(self.after_globals)
        )
    }
}

/// Whether a function's block of locals is its own or overlaps every other shared one
/// (`pr_scope->privatelocals`, FTEF-21.34).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locals {
    /// Its own words, after the globals.
    Private,
    /// The words every shared block starts at, after the private blocks, which `allowuninit`
    /// allows: its definitions are not recorded.
    Shared,
}

/// A function's block of private locals, closed and waiting for its real offsets
/// (FTE-21.9).
#[derive(Debug)]
pub(super) struct PendingBlock {
    /// The function record whose `parm_start` the block becomes.
    record: usize,
    /// The definitions made while the block was open.
    defs: std::ops::Range<usize>,
    /// The statements made while the block was open.
    statements: std::ops::Range<usize>,
    /// The block's words.
    len: u32,
    /// The words written to the block's offsets while it was open.
    inits: Vec<(u32, Vec<u32>)>,
    /// The first virtual offset the block holds while it waits.
    virtual_base: u32,
    /// Whether its words are its own.
    locals: Locals,
}

/// Where the locals and temporaries of the functions are, before and after they are laid out.
#[derive(Debug, Default)]
pub(crate) struct LocalsLayout {
    /// The block of the function whose body is being compiled, under FTEQCC (FTE-21.9).
    pub(super) open: Option<Block>,
    /// The blocks closed so far, laid out by [`Program::resolve_blocks`] (FTE-21.9).
    pub(super) pending: Vec<PendingBlock>,
    /// Where [`Program::resolve_blocks`] laid the blocks out, which `verbose` prints
    /// (FTEF-21.46); `None` before.
    pub(crate) laid: Option<LaidLocals>,
    /// The module's shared temporaries, each its virtual offset and words, in the order they
    /// were made, laid out by [`Program::resolve_shared_temps`] (FTE-21.8).
    pub(super) shared: Vec<(u32, u32)>,
    /// The statement operands that name a shared temporary: the statement and the operand,
    /// 0 for `a`, 1 for `b`, 2 for `c`.
    pub(super) shared_sites: Vec<(usize, u8)>,
    /// The places of the definitions of shared blocks' locals, which have no record
    /// (FTEF-21.34).
    pub(crate) unrecorded: HashSet<usize>,
}

impl Program {
    /// FTE-21.8: a locked temporary of `words` words, in the open block after its locals once
    /// it closes, else the next globals; returns its first offset.
    pub(crate) fn locked_temp(&mut self, words: u32) -> Result<u32, Internal> {
        let Some(block) = &mut self.locals.open else {
            return self.allocate_global(words);
        };
        let ofs = block.locked_next;
        block.locked_next = ofs.checked_add(words).ok_or(Internal::TooLarge)?;
        if block.locked_next > BLOCK_BASE + BLOCK_SPAN {
            return Err(Internal::TooLarge);
        }
        Ok(ofs)
    }

    /// FTE-21.8: operand `operand` (0 `a`, 1 `b`, 2 `c`) of the last statement names a shared
    /// temporary, which [`Program::resolve_shared_temps`] gives its real offset.
    pub(crate) fn mark_shared(&mut self, operand: u8) {
        let at = self.statements.len().saturating_sub(1);
        self.locals.shared_sites.push((at, operand));
    }

    /// FTE-21.8: the module's shared temporaries so far, each its virtual offset and words.
    pub(crate) fn shared_temps(&self) -> &[(u32, u32)] {
        &self.locals.shared
    }

    /// FTE-21.8: a new shared temporary of `words` words after the last, `QCC_GetTemp`'s
    /// `tempsused += size`; returns its virtual offset.
    pub(crate) fn shared_temp(&mut self, words: u32) -> Result<u32, Internal> {
        let ofs = match self.locals.shared.last() {
            Some(&(ofs, size)) => ofs.checked_add(size).ok_or(Internal::TooLarge)?,
            None => SHARED_BASE,
        };
        if ofs.checked_add(words).is_none_or(|end| end > BLOCK_BASE) {
            return Err(Internal::TooLarge);
        }
        self.locals.shared.push((ofs, words));
        Ok(ofs)
    }

    /// FTE-21.8: `QCC_FinaliseTemps`: lays the shared temporaries out after every global,
    /// static, immediate and block made so far, each statement operand among them taking its
    /// real offset.
    pub(crate) fn resolve_shared_temps(&mut self) -> Result<(), Internal> {
        let len = match self.locals.shared.last() {
            Some(&(ofs, size)) => ofs
                .checked_add(size)
                .and_then(|end| end.checked_sub(SHARED_BASE))
                .ok_or(Internal::TooLarge)?,
            None => return Ok(()),
        };
        let base = self.allocate_global(len)?;
        // Only the operands that name one: another operand that holds a number in their range,
        // a jump's offset or a bound, is not a global.
        for (at, operand) in core::mem::take(&mut self.locals.shared_sites) {
            let statement = self.statements.get_mut(at).ok_or(Internal::NoDefinition)?;
            let field = match operand {
                0 => &mut statement.a,
                1 => &mut statement.b,
                _ => &mut statement.c,
            };
            let real = u32::try_from(*field)
                .ok()
                .and_then(|ofs| ofs.checked_sub(SHARED_BASE))
                .and_then(|o| o.checked_add(base))
                .ok_or(Internal::TooLarge)?;
            *field = i32::try_from(real).map_err(|_| Internal::TooLarge)?;
        }
        self.locals.shared.clear();
        Ok(())
    }

    /// FTE-21.9: opens the block of private locals of the function whose body follows: until
    /// [`Program::close_block`], a local, a parameter or a temporary takes a virtual offset.
    pub(crate) fn open_block(&mut self) {
        self.locals.open = Some(Block {
            next: BLOCK_BASE,
            locked_next: LOCKED_BASE,
            defs_from: self.store.defs().len(),
            statements_from: self.statements.len(),
            inits: Vec::new(),
        });
    }

    /// FTE-21.9: closes the open block as the one of function `record`, to be laid out with
    /// the module's others; returns its words, the record's `locals`.
    pub(crate) fn close_block(&mut self, record: usize, locals: Locals) -> Result<u32, Internal> {
        let mut block = self.locals.open.take().ok_or(Internal::NoDefinition)?;
        // FTE-21.8: the locked temporaries follow the parameters and locals, as
        // `QCC_RemapLockedTemps` makes them locals at the function's end.
        let locked = block
            .locked_next
            .checked_sub(LOCKED_BASE)
            .ok_or(Internal::TooLarge)?;
        if locked > 0 {
            let to = block.next;
            for statement in self
                .statements
                .get_mut(block.statements_from..)
                .ok_or(Internal::NoDefinition)?
            {
                for operand in [&mut statement.a, &mut statement.b, &mut statement.c] {
                    if let Ok(ofs) = u32::try_from(*operand)
                        && (LOCKED_BASE..block.locked_next).contains(&ofs)
                    {
                        let real = ofs
                            .checked_sub(LOCKED_BASE)
                            .and_then(|o| o.checked_add(to))
                            .ok_or(Internal::TooLarge)?;
                        *operand = i32::try_from(real).map_err(|_| Internal::TooLarge)?;
                    }
                }
            }
            block.next = to.checked_add(locked).ok_or(Internal::TooLarge)?;
        }
        let len = block
            .next
            .checked_sub(BLOCK_BASE)
            .ok_or(Internal::TooLarge)?;
        if len > BLOCK_SPAN {
            return Err(Internal::TooLarge);
        }
        // The block moves to a range of its own, so the next body's block, which starts at
        // the same virtual offset, shares none with it.
        let slot = u32::try_from(self.locals.pending.len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(Internal::TooLarge)?;
        let virtual_base = slot
            .checked_mul(BLOCK_SPAN)
            .and_then(|o| o.checked_add(BLOCK_BASE))
            .ok_or(Internal::TooLarge)?;
        // `if (st->op == OP_GLOBALADDRESS && st->a.sym->scope && !st->a.sym->isstatic) error =
        // true;`: the address of one of its locals keeps the block private.
        let statements = block.statements_from..self.statements.len();
        let addressed = self.statements.get(statements.clone()).is_some_and(|code| {
            code.iter().any(|statement| {
                usize::try_from(statement.op)
                    .is_ok_and(|op| op == qc_progs::Op::Globaladdress.number())
                    && u32::try_from(statement.a)
                        .is_ok_and(|a| (BLOCK_BASE..block.next).contains(&a))
            })
        });
        let locals = if addressed { Locals::Private } else { locals };
        let mut pending = PendingBlock {
            record,
            defs: block.defs_from..self.store.defs().len(),
            statements,
            len,
            inits: block.inits,
            virtual_base,
            locals,
        };
        self.relocate_block(&mut pending, BLOCK_BASE, virtual_base)?;
        self.locals.pending.push(pending);
        Ok(len)
    }

    /// Moves the offsets of `block`'s definitions, statement operands and pending words from
    /// `from` up to `to`; an offset below `from` is not the block's.
    fn relocate_block(
        &mut self,
        block: &mut PendingBlock,
        from: u32,
        to: u32,
    ) -> Result<(), Internal> {
        let relocate = |ofs: u32| -> Result<u32, Internal> {
            if ofs < from {
                return Ok(ofs);
            }
            ofs.checked_sub(from)
                .and_then(|o| o.checked_add(to))
                .ok_or(Internal::TooLarge)
        };
        for place in block.defs.clone() {
            let ofs = self.store.def(place).ok_or(Internal::NoDefinition)?.ofs;
            let moved = relocate(ofs)?;
            self.store.update(place, |def| def.ofs = moved);
        }
        // A jump's operand is an offset among the statements, not a global (QC-22).
        let relocate_operand = |operand: i32| -> Result<i32, Internal> {
            let Ok(ofs) = u32::try_from(operand) else {
                return Ok(operand);
            };
            i32::try_from(relocate(ofs)?).map_err(|_| Internal::TooLarge)
        };
        for statement in self
            .statements
            .get_mut(block.statements.clone())
            .ok_or(Internal::NoDefinition)?
        {
            statement.a = relocate_operand(statement.a)?;
            statement.b = relocate_operand(statement.b)?;
            statement.c = relocate_operand(statement.c)?;
        }
        for (ofs, _) in &mut block.inits {
            *ofs = relocate(*ofs)?;
        }
        Ok(())
    }

    /// FTE-21.9: the block closed as function `from`'s becomes function `to`'s, as a wrap
    /// moves the record of the body it wraps to the end (FTEF-15.11).
    pub(crate) fn rekey_block(&mut self, from: usize, to: usize) {
        for block in &mut self.locals.pending {
            if block.record == from {
                block.record = to;
            }
        }
    }

    /// FTE-21.9: `QCC_UnmarshalLocals`: lays out every closed block after every global,
    /// static and immediate made so far, in the order of the function records: each block's
    /// definitions and statement operands take their real offsets and its record its
    /// `parm_start`.
    pub(crate) fn resolve_blocks(&mut self) -> Result<(), Internal> {
        let mut pending = std::mem::take(&mut self.locals.pending);
        pending.sort_by_key(|block| block.record);
        let (private, shared): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|block| block.locals == Locals::Private);
        let after_globals = self.next_global()?;
        for block in private {
            let base = self.allocate_global(block.len)?;
            self.place_block(block, base)?;
        }
        // FTEF-21.34: "these functions don't have any initialisation issues, allowing us to
        // merge them": each shared block starts where the private ones end, and the globals
        // end after the longest.
        let base = self.next_global()?;
        let mut end = base;
        for block in shared {
            end = end.max(base.checked_add(block.len).ok_or(Internal::TooLarge)?);
            let from = block.virtual_base;
            let to = from.checked_add(block.len).ok_or(Internal::TooLarge)?;
            for place in block.defs.clone() {
                if self
                    .store
                    .def(place)
                    .is_some_and(|def| (from..to).contains(&def.ofs))
                {
                    self.locals.unrecorded.insert(place);
                }
            }
            let words = usize::try_from(end).map_err(|_| Internal::TooLarge)?;
            self.store.grow_globals(words);
            self.place_block(block, base)?;
        }
        self.locals.laid = Some(LaidLocals {
            after_globals,
            after_private: base,
            end,
        });
        Ok(())
    }

    /// Lays `block` out from global offset `base`: its offsets, its record's `parm_start` and
    /// the words written to it.
    fn place_block(&mut self, mut block: PendingBlock, base: u32) -> Result<(), Internal> {
        let from = block.virtual_base;
        self.relocate_block(&mut block, from, base)?;
        let record = self
            .functions
            .get_mut(block.record)
            .ok_or(Internal::NoDefinition)?;
        record.parm_start = i32::try_from(base).map_err(|_| Internal::TooLarge)?;
        for (ofs, words) in block.inits {
            self.set_words(ofs, &words)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qc_progs::Statement;

    use super::{BLOCK_BASE, Locals, SHARED_BASE};
    use crate::Internal;
    use crate::program::Program;

    // spec FTE-21.8: the shared temporaries are laid out after every global made so far, each
    // operand marked as naming one taking its real offset; any other keeps its own, whatever
    // its number, and a module with none lays out nothing
    #[test]
    fn shared_temporaries_are_laid_out_after_the_globals() {
        let mut program = Program::new();
        program.resolve_shared_temps().unwrap();
        let globals = program.globals().len();
        assert_eq!(program.shared_temp(1).unwrap(), SHARED_BASE);
        assert_eq!(program.shared_temp(3).unwrap(), SHARED_BASE + 1);
        let shared = i32::try_from(SHARED_BASE).unwrap();
        program.statements.push(Statement {
            op: 1,
            a: shared + 1,
            b: shared,
            c: shared,
        });
        program.mark_shared(0);
        program.mark_shared(2);
        program.resolve_shared_temps().unwrap();
        let base = i32::try_from(globals).unwrap();
        let statement = program.statements.last().unwrap();
        assert_eq!(
            (statement.a, statement.b, statement.c),
            (base + 1, shared, base),
            "only the operands marked"
        );
        assert_eq!(program.globals().len(), globals + 4);
        assert!(program.shared_temps().is_empty());
    }

    // spec FTE-21.8, FTE-21.9: a locked temporary is laid out after the block's locals, even one
    // declared after it
    #[test]
    fn locked_temporaries_follow_the_locals() {
        let mut program = Program::new();
        program.open_block();
        let a = program.allocate(1).unwrap();
        let locked = program.locked_temp(1).unwrap();
        let b = program.allocate(1).unwrap();
        for ofs in [a, b, locked] {
            let ofs = i32::try_from(ofs).unwrap();
            program.statements.push(Statement {
                op: 1,
                a: ofs,
                b: 0,
                c: 0,
            });
        }
        assert_eq!(
            program.close_block(0, Locals::Private).unwrap(),
            3,
            "two locals and the locked one"
        );
        let at: Vec<i32> = program.statements.iter().skip(1).map(|s| s.a).collect();
        let differences: Vec<i32> = at.iter().map(|ofs| ofs - at.first().unwrap()).collect();
        assert_eq!(differences, [0, 1, 2], "{at:?}");
    }

    // spec FTE-21.8: the shared temporaries end below the first block's virtual offset, and
    // while any wait the globals stay below theirs
    #[test]
    fn shared_temporaries_and_globals_keep_to_their_ranges() {
        let mut program = Program::new();
        program.shared_temp(BLOCK_BASE - SHARED_BASE).unwrap();
        assert_eq!(program.shared_temp(1), Err(Internal::TooLarge));
        let room = SHARED_BASE - u32::try_from(program.globals().len()).unwrap();
        assert_eq!(program.allocate_global(room + 1), Err(Internal::TooLarge));
        assert!(program.allocate_global(room).is_ok());
    }
}
