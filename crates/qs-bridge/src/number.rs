// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE's numbers as the bridge writes them (BRIDGE-5.1).

use qc_types::{Number, NumberType};
use serde_json::{Value, json};

/// `number` as a bridge value: its type's name and the number.
#[must_use]
pub fn number_to_json(number: Number) -> Value {
    let value = match number {
        Number::Integer(value) => json!(value),
        Number::Uint(value) => json!(value),
        Number::Int64(value) => json!(value),
        Number::Uint64(value) => json!(value),
        Number::Double(value) => json!(value),
    };
    json!({ "type": number.kind().name(), "value": value })
}

/// The number of type `kind` that `value` is, `None` when it is not a number of that type.
#[must_use]
pub fn number_from_json(kind: NumberType, value: &Value) -> Option<Number> {
    Some(match kind {
        NumberType::Integer => Number::Integer(i32::try_from(value.as_i64()?).ok()?),
        NumberType::Uint => Number::Uint(u32::try_from(value.as_u64()?).ok()?),
        NumberType::Int64 => Number::Int64(value.as_i64()?),
        NumberType::Uint64 => Number::Uint64(value.as_u64()?),
        NumberType::Double => Number::Double(value.as_f64()?),
    })
}

#[cfg(test)]
mod tests {
    use super::{Number, NumberType, json, number_from_json, number_to_json};

    // spec BRIDGE-5.1: each of FTE's numbers is its type's name and a number, read back the same at
    // the ends of its range
    #[test]
    fn each_number_reads_back() {
        for number in [
            Number::Integer(i32::MIN),
            Number::Uint(u32::MAX),
            Number::Int64(i64::MIN),
            Number::Uint64(u64::MAX),
            Number::Double(0.1),
        ] {
            let written = number_to_json(number);
            assert_eq!(written.get("type"), Some(&json!(number.kind().name())));
            assert_eq!(
                written
                    .get("value")
                    .and_then(|value| number_from_json(number.kind(), value)),
                Some(number)
            );
        }
    }

    // spec BRIDGE-5.1: a value outside its type's range, or with a fraction, is not of the type
    #[test]
    fn a_number_of_another_type_does_not_read() {
        for (kind, value) in [
            (NumberType::Integer, json!(2_147_483_648_i64)),
            (NumberType::Integer, json!(1.5)),
            (NumberType::Uint, json!(-1)),
            (NumberType::Uint, json!(4_294_967_296_i64)),
            (NumberType::Uint64, json!(-1)),
            (NumberType::Double, json!("1")),
        ] {
            assert_eq!(number_from_json(kind, &value), None, "{kind:?} {value}");
        }
    }
}
