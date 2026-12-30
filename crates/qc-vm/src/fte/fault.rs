// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32, PR_HandleFault, PR_RunError, PR_EnterFunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_GlobalStringNoContents

//! The errors of FTE's virtual machine, each with FTE's own message (FTEVM-17).

use super::FteRun;
use super::operand::GlobalSlot;
use core::fmt;

use qc_edict::FTE_LOCALSTACK_SIZE;
use qc_types::{PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS};

/// `RESERVED_OFS`, the first global a program defines.
pub(super) const RESERVED_OFS: i32 = 28;

/// The width `PR_GlobalStringNoContents` pads a name to, before the one space it always adds.
const NAME_WIDTH: usize = 20;

/// An error that ends every run (FTEVM-17.1). The trailing newline of a message that has one in
/// the C is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FteFault {
    /// `Bad opcode %i` (FTEVM-3.2).
    BadOpcode {
        /// The opcode as the loader left it: all its bits set for a statement with an operand
        /// that is no global.
        opcode: i32,
    },
    /// A pointer that names nothing the opcode can reach (FTEVM-11, FTEVM-12).
    Pointer {
        /// The function the opcode is in.
        function: String,
        /// What the opcode tried.
        fault: PointerFault,
    },
    /// `bad array read in %s (index %i)` (FTEVM-13.3).
    ArrayRead {
        /// The function the opcode is in.
        function: String,
        /// The index.
        index: i32,
    },
    /// `array index out of bounds: %s[%d] (max %d)` (FTEVM-13.6).
    ArrayIndex {
        /// The array, as `PR_GlobalStringNoContents` names it.
        array: String,
        /// The index.
        index: i32,
        /// The last index; `None` for an array of vectors, whose message has none.
        last: Option<i32>,
    },
    /// `bad indexed global read in %s (%x >= %x)`, or `write` (FTEVM-13.4, FTEVM-13.5).
    IndexedGlobal {
        /// Whether the opcode reads or writes.
        access: Access,
        /// The function the opcode is in.
        function: String,
        /// The global asked for.
        slot: i32,
        /// How many globals there are.
        numglobals: usize,
    },
    /// `OP_GADDRESS not implemented (found in %s)` (FTEVM-13.7).
    GlobalAddress {
        /// The function the opcode is in.
        function: String,
    },
    /// `Progs boundcheck failed. Value is %i. Must be %u<=value<%u` (FTEVM-13.8).
    BoundCheck {
        /// The value checked.
        value: i32,
        /// The least it may be.
        least: u32,
        /// One more than the most it may be.
        end: u32,
    },
    /// `Progs pushed too much (%i bytes, %i parents, max %i)` (FTEVM-13.9).
    Pushed {
        /// Words the function has pushed.
        pushed: i32,
        /// Words its callers use.
        parents: i32,
    },
    /// `NULL function from qc (inside %s).` (FTEVM-15.3).
    NullFunction {
        /// The function the call is in.
        function: String,
    },
    /// `OP_CALL references invalid function in %s` (FTEVM-15.3).
    InvalidFunction {
        /// The function the call is in.
        function: String,
    },
    /// `Bad builtin call number - %i` (FTEVM-15.4).
    BadBuiltin {
        /// The builtin's number.
        number: i32,
    },
    /// `Stack Overflow in %s` (FTEVM-15.5).
    StackOverflow {
        /// The function called.
        function: String,
    },
    /// `Too many locals on resumtion of QC thread` (FTEVM-21.4).
    ThreadLocals,
    /// `Too large stack on resumtion of QC thread` (FTEVM-21.4).
    ThreadStack,
    /// `Thread stores incorrect locals count`: the function that forked had pushed memory
    /// (FTEVM-21.4).
    ThreadPushed,
    /// `OP_CASERANGE type not supported` (FTEVM-14.7).
    CaseRangeType,
}

/// Whether an opcode reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// It reads.
    Read,
    /// It writes.
    Write,
}

/// What a pointer opcode tried to do when its pointer named nothing it can reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerFault {
    /// `bad pointer read in %s (%#x)`: `OP_LOADP_ITOF` and `OP_LOADP_FTOI` (FTEVM-11.6).
    ConvertedRead {
        /// The address.
        address: i32,
    },
    /// `bad pointer read in %s (%i bytes into %s)`: a character or a short, the last part always
    /// a null pointer (FTEVM-11.5).
    SmallRead {
        /// The address.
        address: i32,
    },
    /// `bad pointer read in %s (from %#x)`: a slot or more (FTEVM-11.4).
    Read {
        /// The address.
        address: i32,
    },
    /// `bad pointer write in %s`: `OP_STOREP_IF` and `OP_STOREP_FI` (FTEVM-12.6).
    ConvertedWrite,
    /// `bad pointer write in %s (null pointer)`: a slot or two at address 0 (FTEVM-12.5).
    NullWrite,
    /// `bad pointer write in %s (%x >= %x)` (FTEVM-12.5).
    Write {
        /// The address.
        address: i32,
        /// The end of the program's memory.
        used: u32,
    },
}

impl PointerFault {
    /// The fault of a store of a slot or of two, which names a null pointer (FTEVM-12.5).
    pub(super) const fn slot_write(address: i32, used: u32) -> Self {
        if address == 0 {
            Self::NullWrite
        } else {
            Self::Write { address, used }
        }
    }
}

impl fmt::Display for FteFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadOpcode { opcode } => write!(f, "Bad opcode {opcode}"),
            Self::Pointer { function, fault } => match fault {
                PointerFault::ConvertedRead { address } => {
                    write!(f, "bad pointer read in {function} ({})", Hex(*address))
                }
                PointerFault::SmallRead { address } => write!(
                    f,
                    "bad pointer read in {function} ({address} bytes into (null))"
                ),
                PointerFault::Read { address } => {
                    write!(f, "bad pointer read in {function} (from {})", Hex(*address))
                }
                PointerFault::ConvertedWrite => write!(f, "bad pointer write in {function}"),
                PointerFault::NullWrite => {
                    write!(f, "bad pointer write in {function} (null pointer)")
                }
                PointerFault::Write { address, used } => {
                    write!(
                        f,
                        "bad pointer write in {function} ({address:x} >= {used:x})"
                    )
                }
            },
            Self::ArrayRead { function, index } => {
                write!(f, "bad array read in {function} (index {index})")
            }
            Self::ArrayIndex { array, index, last } => {
                write!(f, "array index out of bounds: {array}[{index}]")?;
                match last {
                    Some(last) => write!(f, " (max {last})"),
                    None => Ok(()),
                }
            }
            Self::IndexedGlobal {
                access,
                function,
                slot,
                numglobals,
            } => {
                let access = match access {
                    Access::Read => "read",
                    Access::Write => "write",
                };
                write!(
                    f,
                    "bad indexed global {access} in {function} ({slot:x} >= {numglobals:x})"
                )
            }
            Self::GlobalAddress { function } => {
                write!(f, "OP_GADDRESS not implemented (found in {function})")
            }
            Self::BoundCheck { value, least, end } => write!(
                f,
                "Progs boundcheck failed. Value is {value}. Must be {least}<=value<{end}"
            ),
            Self::Pushed { pushed, parents } => write!(
                f,
                "Progs pushed too much ({pushed} bytes, {parents} parents, max {FTE_LOCALSTACK_SIZE})"
            ),
            Self::NullFunction { function } => {
                write!(f, "NULL function from qc (inside {function}).")
            }
            Self::InvalidFunction { function } => {
                write!(f, "OP_CALL references invalid function in {function}")
            }
            Self::BadBuiltin { number } => write!(f, "Bad builtin call number - {number}"),
            Self::StackOverflow { function } => write!(f, "Stack Overflow in {function}"),
            Self::ThreadLocals => f.write_str("Too many locals on resumtion of QC thread"),
            Self::ThreadStack => f.write_str("Too large stack on resumtion of QC thread"),
            Self::ThreadPushed => f.write_str("Thread stores incorrect locals count"),
            Self::CaseRangeType => f.write_str("OP_CASERANGE type not supported"),
        }
    }
}

/// C's `%#x`, which puts no `0x` before a 0.
struct Hex(i32);

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            f.write_str("0")
        } else {
            write!(f, "{:#x}", self.0)
        }
    }
}

impl FteRun<'_, '_> {
    /// `PR_GlobalStringNoContents`: global slot `slot` and its name, padded (FTEVM-17.3).
    pub(super) fn global_name(&self, slot: GlobalSlot) -> String {
        let def = self.machine.global_at(self.progs, slot);
        let name = def
            .filter(|def| def.s_name != 0)
            .map(|def| self.name(def.s_name));
        described(self.machine.in_program(slot), name)
    }
}

/// Global slot `slot` of a program and its `name`, padded.
fn described(slot: i32, name: Option<String>) -> String {
    const AXES: [char; 3] = ['x', 'y', 'z'];
    let axis = |within: i32| {
        usize::try_from(within.checked_rem(i32::from(PROGS_PARM_SLOTS)).unwrap_or(0))
            .ok()
            .and_then(|axis| AXES.get(axis))
            .copied()
            .unwrap_or('x')
    };
    let (returned, parms) = (i32::from(PROGS_OFS_RETURN), i32::from(PROGS_OFS_PARM0));
    let line = if let Some(name) = name {
        format!("{slot}({name})")
    } else if (returned..parms).contains(&slot) {
        format!("{slot}(return_{})", axis(slot.wrapping_sub(returned)))
    } else if (parms..RESERVED_OFS).contains(&slot) {
        let within = slot.wrapping_sub(parms);
        let parm = within.checked_div(i32::from(PROGS_PARM_SLOTS)).unwrap_or(0);
        format!("{slot}(parm{parm}_{})", axis(within))
    } else {
        format!("{slot}(???)")
    };
    format!("{line:<NAME_WIDTH$} ")
}
