// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Random programs over every opcode FTE's virtual machine runs (FTEVM-3.1).
//!
//! A program has every opcode once, in a random order, each on operands of the kind it takes
//! (`operands`): globals of random values, and the results of the statements before it. Jumps,
//! switches and calls come as a few statements each that go forward, so a program always ends.
//! The operands stay where C says what happens: a float in a whole number's range where one is
//! changed to the other, a 64-bit divisor that is not 0, a shift below the number's width.
//!
//! A [`Style::Wild`] program also gives some statements an entity, a field, a pointer, a string, a
//! function or an index that is not one, which is where FTE warns or stops (FTEVM-17).
//!
//! The same seed always makes the same program.

use std::collections::BTreeMap;

use qc_progs::{Format, Function, Op, Statement};
use qc_types::Slot;
use qc_vm::ServerState;

use super::{InitValue, LAST_FIELD, Place, Program, SELF, TIME, Tables, words};

/// Whether every operand of a program is what its opcode takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Each is.
    Sound,
    /// Some are not (the module's documentation).
    Wild,
}

/// What an operand is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Not read.
    None,
    /// Any 32 bits.
    Any,
    Float,
    /// A float in the range of a whole number.
    SafeFloat,
    /// A float from 0 up, in the range of a whole number.
    CountFloat,
    /// A float that is an index of a small array.
    IndexFloat,
    Whole,
    /// A whole number from 0 to 3.
    Index,
    /// A whole number from 0 to 3 that may be any other in a wild program.
    Offset,
    /// How far to shift, below 32.
    Shift,
    /// Where a bit field is and how long, as `OP_BITEXTEND_I` takes it.
    Bitfield,
    Vector,
    String,
    /// Any entity.
    Entity,
    /// An entity but the world.
    Writable,
    /// A field of one slot.
    Field,
    /// A field with room for three slots.
    WideField,
    Function,
    Long,
    /// A 64-bit number that divides: not 0 and not -1.
    Divisor,
    Double,
    /// A double in the range of a 64-bit number.
    SafeDouble,
    /// A double from 0 up, in the range of a 64-bit number.
    CountDouble,
    /// A pointer with room for eight slots.
    Pointer,
    /// One into the program's own memory, which no temporary string's is.
    OwnPointer,
    /// A pointer to floats in the range of a whole number.
    SafePointer,
    /// The number of a global, with room for three slots.
    Global,
    /// An array whose last index is in the slot before it.
    Array,
    /// The same of vectors.
    VectorArray,
    /// A slot a function's local stack pointer goes to.
    Pushed,
    /// A frame, `OP_CSTATE`'s.
    Frame,
}

/// The kinds of operand a wild program replaces.
const WILD: [Kind; 11] = [
    Kind::Entity,
    Kind::Writable,
    Kind::Field,
    Kind::WideField,
    Kind::String,
    Kind::Pointer,
    Kind::OwnPointer,
    Kind::Index,
    Kind::Offset,
    Kind::Global,
    Kind::Function,
];

/// Slots of a program's globals.
const NUM_GLOBALS: u32 = 700;
/// The first slot after id's system globals.
const FIRST_FREE: i32 = 92;
/// The result of a call and the first parameters.
const RETURN: i32 = 1;
const PARM0: i32 = 4;
/// The slots of a parameter, and how many parameters there are.
const PARM_SLOTS: usize = 3;
const PARMS: usize = 8;
/// Entities of a program.
const EDICTS: u32 = 5;
/// The values of each kind a program has.
const VALUES: usize = 5;
/// The slots of each area a pointer names.
const AREA_SLOTS: i32 = 12;
/// How often a wild program replaces an operand, in a hundred.
const WILD_PERCENT: u32 = 12;
/// The first of the fields a program has for itself, id's 105 before them.
const FIRST_FIELD: u32 = 60;
/// The magnitude a [`Kind::SafeFloat`] stays under.
const SAFE_FLOAT: u32 = 1 << 20;

/// The first of the values [`Maker::spoil`] makes, which are far from 0. As a field or an index of
/// a pointer, FTE multiplies them by 4 before it looks at them, and so takes them for good ones and
/// reads or writes memory of its own (FTEVM-18.1, FTEVM-18.2).
const HUGE: usize = 5;

/// The functions of a program.
const ENTRY: i32 = 1;
const CALLEE: i32 = 2;
const COUNT_BUILTIN: i32 = 3;
const RUN_BUILTIN: i32 = 4;
const TEMP_BUILTIN: i32 = 5;

/// A small deterministic generator (xorshift64*).
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    /// One that a small seed starts well away from 0.
    const fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    const fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let [_, _, _, _, bytes @ ..] = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
        u32::from_le_bytes(bytes)
    }

    /// A number below `n`, or 0 when `n` is.
    fn below(&mut self, n: u32) -> u32 {
        self.next().checked_rem(n).unwrap_or(0)
    }

    fn percent(&mut self, chance: u32) -> bool {
        self.below(100) < chance
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
        let index = usize::try_from(self.below(count)).unwrap_or(0);
        items.get(index).copied()
    }

    /// `items` in a random order.
    fn shuffle<T>(&mut self, items: &mut [T]) {
        for last in (1..items.len()).rev() {
            let count = u32::try_from(last).unwrap_or(u32::MAX).saturating_add(1);
            items.swap(last, usize::try_from(self.below(count)).unwrap_or(0));
        }
    }

    /// A whole number, often one at an edge.
    fn whole(&mut self) -> i32 {
        match self.below(4) {
            0 => self
                .pick(&[0, 1, -1, 2, 255, 256, 65535, -32768, i32::MAX, i32::MIN])
                .unwrap_or(0),
            1 => self.next().cast_signed(),
            _ => self.below(200).cast_signed().wrapping_sub(100),
        }
    }

    fn long(&mut self) -> i64 {
        match self.below(4) {
            0 => self
                .pick(&[0, 1, -1, i64::MAX, i64::MIN, 1 << 32, u32::MAX.into()])
                .unwrap_or(0),
            1 => (i64::from(self.next()) << 32) | i64::from(self.next()),
            _ => i64::from(self.whole()),
        }
    }

    /// A float in the range of a whole number, a quarter of them with a part after the point.
    fn safe_float(&mut self) -> f32 {
        let whole = self.below(SAFE_FLOAT);
        let [a, b, c, _] = whole.to_le_bytes();
        let value = f32::from(u16::from_le_bytes([a, b])) + f32::from(c) * 65536.0;
        let value = match self.below(4) {
            0 => value / 16.0,
            1 => 0.0,
            _ => value,
        };
        if self.percent(50) { -value } else { value }
    }

    fn float(&mut self) -> f32 {
        match self.below(6) {
            0 => self
                .pick(&[0.0, -0.0, 1.0, -1.0, 1e38, -1e38, 1e-40, f32::INFINITY])
                .unwrap_or(0.0),
            _ => self.safe_float(),
        }
    }

    fn double(&mut self) -> f64 {
        match self.below(6) {
            0 => self
                .pick(&[0.0, -0.0, 1e300, -1e300, 1e-310, 1e39, f64::INFINITY])
                .unwrap_or(0.0),
            _ => self.safe_double(),
        }
    }

    fn safe_double(&mut self) -> f64 {
        f64::from(self.safe_float()) * 1024.0 + f64::from(self.safe_float()) / 1024.0
    }
}

/// What the operands of `op` are, or `None` for one that comes as several statements or not at
/// all.
#[expect(
    clippy::too_many_lines,
    reason = "one table of what each of FTE's opcodes takes"
)]
const fn operands(op: Op) -> Option<[Kind; 3]> {
    use Kind::{
        Any, Array, Bitfield, CountDouble, CountFloat, Divisor, Double, Entity, Field, Float,
        Frame, Function, Global, Index, IndexFloat, Long, None as No, Offset, OwnPointer, Pointer,
        Pushed, SafeDouble, SafeFloat, SafePointer, Shift, String, Vector, VectorArray, Whole,
        WideField, Writable,
    };
    Some(match op {
        Op::MulF
        | Op::DivF
        | Op::AddF
        | Op::SubF
        | Op::EqF
        | Op::NeF
        | Op::LeF
        | Op::GeF
        | Op::LtF
        | Op::GtF
        | Op::AndF
        | Op::OrF
        | Op::Rand2 => [Float, Float, Float],
        Op::MulV | Op::EqV | Op::NeV => [Vector, Vector, Float],
        Op::AddV | Op::SubV | Op::Randv2 => [Vector, Vector, Vector],
        Op::MulFv => [Float, Vector, Vector],
        Op::MulVf | Op::DivVf => [Vector, Float, Vector],
        Op::MulIv => [Whole, Vector, Vector],
        Op::MulVi => [Vector, Whole, Vector],
        Op::EqS | Op::NeS => [String, String, Float],
        Op::EqE | Op::NeE => [Entity, Entity, Float],
        Op::EqFnc | Op::NeFnc => [Function, Function, Float],
        Op::LoadF | Op::LoadS | Op::LoadEnt | Op::LoadFld | Op::LoadFnc | Op::LoadI | Op::LoadP => {
            [Entity, Field, Any]
        }
        Op::LoadV | Op::LoadI64 => [Entity, WideField, Any],
        Op::Address => [Writable, Field, Any],
        Op::StorefF | Op::StorefS | Op::StorefI => [Writable, Field, Any],
        Op::StorefV | Op::StorefI64 => [Writable, WideField, Any],
        Op::StoreF
        | Op::StoreS
        | Op::StoreEnt
        | Op::StoreFld
        | Op::StoreFnc
        | Op::StoreI
        | Op::StoreP => [Any, Any, No],
        Op::StoreV => [Vector, Vector, No],
        Op::StoreI64 => [Long, Long, No],
        Op::StoreIf => [Whole, Float, No],
        Op::StoreFi => [SafeFloat, Whole, No],
        Op::StorepF
        | Op::StorepS
        | Op::StorepEnt
        | Op::StorepFld
        | Op::StorepFnc
        | Op::StorepI
        | Op::StorepI8
        | Op::StorepI16
        | Op::StorepV
        | Op::StorepI64 => [Any, Pointer, Index],
        Op::StorepC | Op::StorepFi => [SafeFloat, Pointer, Index],
        Op::StorepIf => [Whole, Pointer, Index],
        Op::NotF => [Float, No, Float],
        Op::NotV => [Vector, No, Float],
        Op::NotS => [String, No, Float],
        Op::NotEnt => [Entity, No, Float],
        Op::NotFnc => [Function, No, Float],
        Op::BitandF | Op::BitorF => [SafeFloat, SafeFloat, SafeFloat],
        Op::MulstoreF | Op::DivstoreF | Op::AddstoreF | Op::SubstoreF => [Float, Float, No],
        Op::MulstoreVf => [Float, Vector, No],
        Op::AddstoreV | Op::SubstoreV => [Vector, Vector, No],
        Op::BitsetstoreF | Op::BitclrstoreF => [SafeFloat, SafeFloat, No],
        Op::MulstorepF | Op::DivstorepF | Op::AddstorepF | Op::SubstorepF => {
            [Float, OwnPointer, Float]
        }
        Op::MulstorepVf => [Float, OwnPointer, Vector],
        Op::AddstorepV | Op::SubstorepV => [Vector, OwnPointer, Vector],
        Op::BitsetstorepF | Op::BitclrstorepF => [SafeFloat, SafePointer, No],
        Op::FetchGblF | Op::FetchGblS | Op::FetchGblE | Op::FetchGblFnc => [Array, IndexFloat, Any],
        Op::FetchGblV => [VectorArray, IndexFloat, Any],
        Op::State => [Float, Function, No],
        Op::Cstate | Op::Cwstate => [Frame, Frame, No],
        Op::Thinktime => [Writable, Float, No],
        Op::Rand0 => [No, No, Float],
        Op::Rand1 => [Float, No, Float],
        Op::Randv0 => [No, No, Vector],
        Op::Randv1 => [Vector, No, Vector],
        Op::AddI
        | Op::SubI
        | Op::MulI
        | Op::DivI
        | Op::SubS
        | Op::DivU
        | Op::BitandI
        | Op::BitorI
        | Op::BitxorI
        | Op::EqI
        | Op::NeI
        | Op::LeI
        | Op::GeI
        | Op::LtI
        | Op::GtI
        | Op::LeU
        | Op::LtU
        | Op::AndI
        | Op::OrI => [Whole, Whole, Whole],
        Op::AddPiw => [Whole, Whole, Whole],
        Op::LshiftI | Op::RshiftI | Op::RshiftU => [Whole, Shift, Whole],
        Op::BitextendI | Op::BitextendU | Op::BitcopyI => [Whole, Bitfield, Whole],
        Op::AddFi | Op::SubFi | Op::MulFi | Op::DivFi => [Float, Whole, Float],
        Op::AddIf | Op::SubIf | Op::MulIf | Op::DivIf => [Whole, Float, Float],
        Op::LeFi | Op::GeFi | Op::LtFi | Op::GtFi | Op::EqFi | Op::NeFi | Op::AndFi | Op::OrFi => {
            [Float, Whole, Whole]
        }
        Op::LeIf | Op::GeIf | Op::LtIf | Op::GtIf | Op::EqIf | Op::NeIf | Op::AndIf | Op::OrIf => {
            [Whole, Float, Whole]
        }
        Op::AddSf | Op::BitandIf | Op::BitorIf => [Whole, SafeFloat, Whole],
        Op::BitandFi | Op::BitorFi => [SafeFloat, Whole, Whole],
        Op::NotI => [Whole, No, Whole],
        Op::ConvItof | Op::ConvUf => [Whole, No, Float],
        Op::ConvFtoi => [SafeFloat, No, Whole],
        Op::ConvFu => [CountFloat, No, Whole],
        Op::ConvUi64 | Op::ConvIi64 => [Whole, No, Long],
        Op::ConvI64i => [Long, No, Whole],
        Op::ConvFd => [Float, No, Double],
        Op::ConvDf => [Double, No, Float],
        Op::ConvI64f | Op::ConvU64f => [Long, No, Float],
        Op::ConvFi64 => [SafeFloat, No, Long],
        Op::ConvFu64 => [CountFloat, No, Long],
        Op::ConvI64d | Op::ConvU64d => [Long, No, Double],
        Op::ConvDi64 => [SafeDouble, No, Long],
        Op::ConvDu64 => [CountDouble, No, Long],
        Op::LoadpItof => [OwnPointer, No, Float],
        Op::LoadpFtoi => [SafePointer, No, Whole],
        Op::Globaladdress => [Any, Offset, Any],
        Op::LoadaF
        | Op::LoadaV
        | Op::LoadaS
        | Op::LoadaEnt
        | Op::LoadaFld
        | Op::LoadaFnc
        | Op::LoadaI
        | Op::LoadaI64 => [Any, Offset, Any],
        Op::LoadpF
        | Op::LoadpV
        | Op::LoadpS
        | Op::LoadpEnt
        | Op::LoadpFld
        | Op::LoadpFnc
        | Op::LoadpI
        | Op::LoadpI64
        | Op::LoadpU8
        | Op::LoadpI8
        | Op::LoadpU16
        | Op::LoadpI16 => [Pointer, Index, Any],
        Op::LoadpC => [Pointer, IndexFloat, Float],
        Op::GstorepI
        | Op::GstorepF
        | Op::GstorepEnt
        | Op::GstorepFld
        | Op::GstorepS
        | Op::GstorepFnc
        | Op::GstorepV => [Any, Global, No],
        Op::GloadI
        | Op::GloadF
        | Op::GloadFld
        | Op::GloadEnt
        | Op::GloadS
        | Op::GloadFnc
        | Op::GloadV => [Global, No, Any],
        Op::Push => [Index, No, Pushed],
        Op::AddI64 | Op::SubI64 | Op::MulI64 | Op::BitandI64 | Op::BitorI64 | Op::BitxorI64 => {
            [Long, Long, Long]
        }
        Op::DivI64 | Op::DivU64 => [Long, Divisor, Long],
        Op::LshiftI64i | Op::RshiftI64i | Op::RshiftU64i => [Long, Shift, Long],
        Op::LeI64 | Op::LtI64 | Op::EqI64 | Op::NeI64 | Op::LeU64 | Op::LtU64 => {
            [Long, Long, Whole]
        }
        Op::AddD | Op::SubD | Op::MulD | Op::DivD => [Double, Double, Double],
        Op::LeD | Op::LtD | Op::EqD | Op::NeD => [Double, Double, Whole],
        _ => return None,
    })
}

/// How many slots a value of `kind` takes, room after it included.
const fn width(kind: Kind) -> i32 {
    match kind {
        Kind::Long | Kind::Divisor | Kind::Double | Kind::SafeDouble | Kind::CountDouble => 2,
        Kind::Vector | Kind::Any => 3,
        _ => 1,
    }
}

/// A program being made.
struct Maker {
    rng: Rng,
    style: Style,
    calls_carry: bool,
    globals: Vec<Slot>,
    initial: Vec<(Place, InitValue)>,
    /// The slots that hold a value of each kind, which a statement may read; a result goes to one
    /// as well.
    pools: BTreeMap<Kind, Vec<i32>>,
    /// The slots that hold a value of each kind [`WILD`] names that is not one.
    wild: BTreeMap<Kind, Vec<i32>>,
    next: i32,
}

impl Maker {
    /// The next `slots` free globals.
    const fn take(&mut self, slots: i32) -> i32 {
        let slot = self.next;
        self.next = self.next.wrapping_add(slots);
        slot
    }

    /// Stores `bits` in the file's globals.
    fn set(&mut self, slot: i32, bits: u32) {
        if let Some(cell) = usize::try_from(slot)
            .ok()
            .and_then(|slot| self.globals.get_mut(slot))
        {
            *cell = Slot::from_bits(bits);
        }
    }

    /// Stores a value each virtual machine works out for itself.
    fn start_as(&mut self, slot: i32, value: InitValue) {
        if let Ok(slot) = u32::try_from(slot) {
            self.initial.push((Place::Global(slot), value));
        }
    }

    /// One more global of `kind`, holding `words`.
    fn value(&mut self, kind: Kind, words: &[u32]) -> i32 {
        let slot = self.take(width(kind).max(i32::try_from(words.len()).unwrap_or(1)));
        for (at, word) in (slot..).zip(words) {
            self.set(at, *word);
        }
        self.pools.entry(kind).or_default().push(slot);
        slot
    }

    /// A global of `kind`; in a wild program, now and then one that holds no such value.
    fn operand(&mut self, kind: Kind) -> i32 {
        if self.style == Style::Wild
            && let Some(wild) = self.wild.get(&kind)
            && self.rng.percent(WILD_PERCENT)
        {
            return self.rng.pick(wild).unwrap_or(0);
        }
        let pool = self.pools.get(&kind).map_or_default(Vec::as_slice);
        self.rng.pick(pool).unwrap_or(0)
    }

    /// The globals every kind of value is in.
    fn fill(&mut self, tables: &mut Tables) {
        for _ in 0..VALUES {
            let float = self.rng.float().to_bits();
            self.value(Kind::Float, &[float]);
            let float = self.rng.safe_float();
            self.value(Kind::SafeFloat, &[float.to_bits()]);
            let float = self.rng.safe_float().abs().to_bits();
            self.value(Kind::CountFloat, &[float]);
            let whole = self.rng.whole().cast_unsigned();
            self.value(Kind::Whole, &[whole]);
            let shift = self.rng.below(32);
            self.value(Kind::Shift, &[shift]);
            // The first bit in the low byte and the length in the next, inside 32 together.
            let first = self.rng.below(31);
            let length = self
                .rng
                .below(31_u32.saturating_sub(first))
                .saturating_add(1);
            self.value(Kind::Bitfield, &[first | (length << 8)]);
            let vector = [(); 3].map(|()| self.rng.float().to_bits());
            self.value(Kind::Vector, &vector);
            let any = [(); 3].map(|()| self.rng.whole().cast_unsigned());
            self.value(Kind::Any, &any);
            let long = self.rng.long();
            self.value(Kind::Long, &words(long.cast_unsigned()));
            let divisor = i64::from(self.rng.next()).saturating_add(2);
            self.value(Kind::Divisor, &words(divisor.cast_unsigned()));
            let double = self.rng.double();
            self.value(Kind::Double, &words(double.to_bits()));
            let double = self.rng.safe_double();
            self.value(Kind::SafeDouble, &words(double.to_bits()));
            self.value(Kind::CountDouble, &words(double.abs().to_bits()));
        }
        for index in 0..4_u8 {
            let slot = self.value(Kind::Index, &[index.into()]);
            self.pools.entry(Kind::Offset).or_default().push(slot);
            self.value(Kind::IndexFloat, &[f32::from(index).to_bits()]);
            self.value(Kind::Frame, &[(f32::from(index) + 3.0).to_bits()]);
        }
        for text in ["", "a", "ab", "abc", "zebra", "\u{e9}t\u{e9}"] {
            let offset = tables.string(text.as_bytes());
            self.value(Kind::String, &[offset.cast_unsigned()]);
        }
        for entity in 0..EDICTS {
            let slot = self.value(Kind::Entity, &[entity]);
            if entity != 0 {
                self.pools.entry(Kind::Writable).or_default().push(slot);
            }
        }
        for field in FIRST_FIELD..FIRST_FIELD.saturating_add(8) {
            self.value(Kind::Field, &[field]);
            self.value(Kind::WideField, &[field]);
        }
        self.value(Kind::Field, &[LAST_FIELD]);
        for function in [0, CALLEE, COUNT_BUILTIN, TEMP_BUILTIN] {
            self.value(Kind::Function, &[function.cast_unsigned()]);
        }
        // Three elements after the last index, and room for a vector past the last of them.
        let array = self.take(8);
        self.set(array, 3);
        self.pools.insert(Kind::Array, vec![array.wrapping_add(1)]);
        let array = self.take(16);
        self.set(array, 3);
        self.pools
            .insert(Kind::VectorArray, vec![array.wrapping_add(1)]);
        self.point(tables);
        if self.style == Style::Wild {
            self.spoil();
        }
    }

    /// The pointers, and the globals they and `OP_GSTOREP_*` write to.
    fn point(&mut self, tables: &mut Tables) {
        let area = self.take(AREA_SLOTS);
        for _ in 0..VALUES {
            let to = area.wrapping_add(self.rng.below(3).cast_signed());
            let global = self.take(1);
            self.set(global, to.cast_unsigned());
            self.pools.entry(Kind::Global).or_default().push(global);
        }
        let mut pointers = vec![
            InitValue::Global(area.cast_unsigned()),
            InitValue::Field(1, FIRST_FIELD),
            InitValue::Field(3, FIRST_FIELD.saturating_add(1)),
        ];
        let room = tables.room();
        pointers.push(InitValue::Bits(room));
        pointers.push(InitValue::Bits(room.saturating_add(1)));
        for pointer in pointers {
            let slot = self.value(Kind::Pointer, &[0]);
            self.pools.entry(Kind::OwnPointer).or_default().push(slot);
            self.start_as(slot, pointer);
        }
        // Where OP_PUSH and the temporary string's builtin put a pointer of their own.
        for kind in [Kind::Pushed, Kind::Pushed, Kind::String] {
            let slot = self.value(kind, &[0]);
            self.start_as(slot, InitValue::Global(area.cast_unsigned()));
            self.pools.entry(Kind::Pointer).or_default().push(slot);
        }
        for _ in 0..2 {
            let float = self.rng.safe_float().to_bits();
            let safe = self.take(1);
            self.set(safe, float);
            let slot = self.value(Kind::SafePointer, &[0]);
            self.start_as(slot, InitValue::Global(safe.cast_unsigned()));
        }
    }

    /// Values of each kind that are not one.
    fn spoil(&mut self) {
        let end = InitValue::Field(EDICTS.saturating_sub(1), LAST_FIELD);
        let values = [
            InitValue::Bits(u32::MAX),
            InitValue::Bits(0x7FFF_FFFF),
            InitValue::Bits(0x8000_0000),
            InitValue::Bits(0x8000_0400),
            InitValue::Bits(0xC000_0001),
            InitValue::Bits(NUM_GLOBALS),
            InitValue::Bits(LAST_FIELD.saturating_add(1)),
            InitValue::Bits(EDICTS),
            InitValue::Bits(599),
            InitValue::Bits(0),
            InitValue::Bits(3),
            InitValue::Bits(5),
            end,
        ];
        let slots: Vec<i32> = values
            .into_iter()
            .map(|value| {
                let slot = self.take(1);
                self.start_as(slot, value);
                slot
            })
            .collect();
        for kind in WILD {
            let skipped = match kind {
                Kind::Field | Kind::WideField | Kind::Index => HUGE,
                _ => 0,
            };
            let slots = slots.iter().skip(skipped).copied().collect();
            self.wild.insert(kind, slots);
        }
    }

    /// One statement of `op`, when it stands alone.
    fn statement(&mut self, op: Op) -> Option<Statement> {
        let [a, b, c] = operands(op)?.map(|kind| self.operand(kind));
        Some(statement(op, a, b, c))
    }

    /// A statement that shows which way a jump went.
    fn mark(&mut self) -> Statement {
        let (from, to) = (self.operand(Kind::Whole), self.operand(Kind::Whole));
        statement(Op::StoreI, from, to, 0)
    }

    /// `op` jumping over one statement or not.
    fn branch(&mut self, op: Op) -> Vec<Statement> {
        let kind = match op {
            Op::IfS | Op::IfnotS => Kind::String,
            Op::IfF | Op::IfnotF => Kind::Float,
            _ => Kind::Any,
        };
        let jump = match op {
            Op::Goto => statement(op, 2, 0, 0),
            _ => statement(op, self.operand(kind), 2, 0),
        };
        vec![jump, self.mark(), self.mark()]
    }

    /// `op` and the cases after it.
    fn switch(&mut self, op: Op) -> Vec<Statement> {
        let kind = match op {
            Op::SwitchF => Kind::Float,
            Op::SwitchV => Kind::Vector,
            Op::SwitchS => Kind::String,
            Op::SwitchE => Kind::Entity,
            Op::SwitchFnc => Kind::Function,
            _ => Kind::Whole,
        };
        // The cases, then a mark for each and one for no case.
        let mut code = vec![statement(op, self.operand(kind), 1, 0)];
        for _ in 0..3 {
            code.push(statement(Op::Case, self.operand(kind), 5, 0));
        }
        code.push(if op == Op::SwitchS {
            statement(Op::Case, self.operand(kind), 5, 0)
        } else {
            statement(Op::Caserange, self.operand(kind), self.operand(kind), 5)
        });
        for _ in 0..6 {
            code.push(self.mark());
        }
        code
    }

    /// A call by `op`, with what its function takes in the first parameter.
    fn call(&mut self, op: Op) -> Vec<Statement> {
        let arguments = op.call().map_or(0, |(arguments, _)| arguments);
        let mut callees = vec![CALLEE, COUNT_BUILTIN];
        if arguments > 0 {
            callees.extend([RUN_BUILTIN, TEMP_BUILTIN]);
        }
        let callee = self.rng.pick(&callees).unwrap_or(CALLEE);
        let first = match callee {
            RUN_BUILTIN => self.constant(CALLEE),
            TEMP_BUILTIN => self.operand(Kind::String),
            _ => self.operand(Kind::Any),
        };
        let function = if self.style == Style::Wild && self.rng.percent(WILD_PERCENT) {
            self.operand(Kind::Function)
        } else {
            self.constant(callee)
        };
        let carries = Op::CALLS_BY_OPERANDS.contains(&op) || self.calls_carry;
        let mut code = Vec::new();
        for parm in (PARM0..).step_by(PARM_SLOTS).take(PARMS).skip(1) {
            let value = self.operand(Kind::Any);
            code.push(statement(Op::StoreV, value, parm, 0));
        }
        if carries {
            code.push(statement(op, function, first, self.operand(Kind::Any)));
        } else {
            code.push(statement(Op::StoreI, first, PARM0, 0));
            code.push(statement(op, function, 0, 0));
        }
        if callee == TEMP_BUILTIN && function == self.constant(callee) {
            let slot = self.pools.get(&Kind::String).and_then(|slots| slots.last());
            code.push(statement(Op::StoreS, RETURN, slot.copied().unwrap_or(0), 0));
        }
        code
    }

    /// The global that holds the function `function`.
    fn constant(&self, function: i32) -> i32 {
        FUNCTIONS_AT.wrapping_add(function)
    }

    /// The statements of `op`, one or several.
    fn snippet(&mut self, op: Op) -> Vec<Statement> {
        if op.call().is_some() {
            return self.call(op);
        }
        match op {
            Op::IfI | Op::IfnotI | Op::IfF | Op::IfnotF | Op::IfS | Op::IfnotS | Op::Goto => {
                self.branch(op)
            }
            Op::SwitchF | Op::SwitchV | Op::SwitchS | Op::SwitchE | Op::SwitchFnc | Op::SwitchI => {
                self.switch(op)
            }
            Op::Boundcheck => {
                let value = self.operand(Kind::Index);
                vec![statement(op, value, 4, 0)]
            }
            _ => self.statement(op).into_iter().collect(),
        }
    }
}

/// The globals that hold each function of the program start here.
const FUNCTIONS_AT: i32 = FIRST_FREE;

/// One statement.
const fn statement(op: Op, a: i32, b: i32, c: i32) -> Statement {
    Statement {
        op: op.statement_number() as u32,
        a,
        b,
        c,
    }
}

/// The program `seed` makes.
#[must_use]
pub fn generate(seed: u64, style: Style) -> Program {
    let mut rng = Rng::new(seed);
    let calls_carry = rng.percent(20);
    let mut tables = Tables::new();
    let mut maker = Maker {
        rng,
        style,
        calls_carry,
        globals: vec![Slot::ZERO; usize::try_from(NUM_GLOBALS).unwrap_or(0)],
        initial: vec![
            (Place::Global(SELF), InitValue::Entity(1)),
            (Place::Global(TIME), InitValue::Bits(1.5_f32.to_bits())),
        ],
        pools: BTreeMap::new(),
        wild: BTreeMap::new(),
        next: FUNCTIONS_AT,
    };
    for function in 0..=TEMP_BUILTIN {
        let slot = maker.take(1);
        maker.set(slot, function.cast_unsigned());
    }
    // The two functions' own parameters and locals.
    let entry_locals = maker.take(8);
    let callee_locals = maker.take(12);
    maker.fill(&mut tables);

    let mut ops: Vec<Op> = Op::ALL.into_iter().collect();
    maker.rng.shuffle(&mut ops);
    let mut code = vec![Statement::default()];
    for op in &ops {
        code.extend(maker.snippet(*op));
    }
    code.push(statement(Op::Done, 0, 0, 0));
    let callee_first = i32::try_from(code.len()).unwrap_or(0);
    for op in ops.iter().take(40).filter(|op| operands(**op).is_some()) {
        code.extend(maker.statement(*op));
    }
    let pushes = [Kind::Index, Kind::None, Kind::Pushed].map(|kind| maker.operand(kind));
    let [words, _, pushed] = pushes;
    code.push(statement(Op::Push, words, 0, pushed));
    code.push(statement(Op::Return, maker.operand(Kind::Vector), 0, 0));

    let format = maker
        .rng
        .pick(&[Format::V6, Format::Fte16, Format::Fte32])
        .unwrap_or(Format::Fte32);
    let builtin = |number: i32| Function {
        first_statement: number.wrapping_neg(),
        ..Function::default()
    };
    let functions = vec![
        Function::default(),
        Function {
            first_statement: 1,
            parm_start: entry_locals,
            locals: 8,
            ..Function::default()
        },
        Function {
            first_statement: callee_first,
            parm_start: callee_locals,
            locals: 12,
            numparms: 3,
            parm_size: [1, 3, 1, 0, 0, 0, 0, 0],
            ..Function::default()
        },
        builtin(7),
        builtin(2),
        builtin(3),
    ];
    let server = if maker.rng.percent(20) {
        ServerState::Loading
    } else {
        ServerState::Active
    };
    Program {
        file: tables.program(format, code, functions, maker.globals),
        edicts: EDICTS,
        server,
        entry: ENTRY,
        initial: maker.initial,
    }
}
