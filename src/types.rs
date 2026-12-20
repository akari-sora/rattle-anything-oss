//! The value types that can cross the replay wire, and how the recording's JSON maps onto them.

use anyhow::{Result, anyhow, bail};
use serde_json::Value as Json;
use std::fmt;

/// A type of a parameter or a result, as the port sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Bool,
    Int { bits: u8, signed: bool },
    F32,
    F64,
    /// `&[u8]` as a parameter, `Vec<u8>` as a result.
    Bytes,
    /// `&str` as a parameter, `String` as a result.
    Str,
    /// Text as JavaScript holds it, in UTF-16 code units, which may have half of a pair alone:
    /// `&[u16]` as a parameter, `Vec<u16>` as a result.
    Utf16,
    Opt(Box<Ty>),
    /// `&[T]` as a parameter, `Vec<T>` as a result, with `T` as a result has it.
    List(Box<Ty>),
}

impl Ty {
    pub fn parse(text: &str) -> Result<Ty> {
        if let Some(inner) = text.strip_prefix("opt<").and_then(|rest| rest.strip_suffix('>')) {
            return Ok(Ty::Opt(Box::new(Ty::parse(inner)?)));
        }
        if let Some(inner) = text.strip_prefix("list<").and_then(|rest| rest.strip_suffix('>')) {
            return Ok(Ty::List(Box::new(Ty::parse(inner)?)));
        }
        Ok(match text {
            "bool" => Ty::Bool,
            "f32" => Ty::F32,
            "f64" => Ty::F64,
            "bytes" => Ty::Bytes,
            "str" => Ty::Str,
            "utf16" => Ty::Utf16,
            _ => {
                let (signed, digits) = match text.split_at_checked(1) {
                    Some(("i", digits)) => (true, digits),
                    Some(("u", digits)) => (false, digits),
                    _ => bail!("unknown type `{text}`"),
                };
                let bits: u8 = digits.parse().map_err(|_| anyhow!("unknown type `{text}`"))?;
                if !matches!(bits, 8 | 16 | 32 | 64) {
                    bail!("unknown type `{text}`");
                }
                Ty::Int { bits, signed }
            }
        })
    }

    /// The Rust (and Rattle dialect) type of a parameter.
    pub fn param_type(&self) -> String {
        match self {
            Ty::Bytes => "&[u8]".into(),
            Ty::Str => "&str".into(),
            Ty::Utf16 => "&[u16]".into(),
            Ty::Opt(inner) => format!("Option<{}>", inner.param_type()),
            Ty::List(inner) => format!("&[{}]", inner.result_type()),
            scalar => scalar.to_string(),
        }
    }

    /// The Rust (and Rattle dialect) type of a result.
    pub fn result_type(&self) -> String {
        match self {
            Ty::Bytes => "Vec<u8>".into(),
            Ty::Str => "String".into(),
            Ty::Utf16 => "Vec<u16>".into(),
            Ty::Opt(inner) => format!("Option<{}>", inner.result_type()),
            Ty::List(inner) => format!("Vec<{}>", inner.result_type()),
            scalar => scalar.to_string(),
        }
    }

    /// A name for the type inside a function's name, as in `take_list_i64`.
    pub fn ident(&self) -> String {
        match self {
            Ty::Opt(inner) => format!("opt_{}", inner.ident()),
            Ty::List(inner) => format!("list_{}", inner.ident()),
            scalar => scalar.to_string(),
        }
    }

    fn range(&self) -> Option<(i128, i128)> {
        match *self {
            Ty::Int { bits, signed: true } => Some((-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)),
            Ty::Int { bits, signed: false } => Some((0, (1i128 << bits) - 1)),
            _ => None,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Bool => write!(f, "bool"),
            Ty::Int { bits, signed } => write!(f, "{}{bits}", if *signed { 'i' } else { 'u' }),
            Ty::F32 => write!(f, "f32"),
            Ty::F64 => write!(f, "f64"),
            Ty::Bytes => write!(f, "bytes"),
            Ty::Str => write!(f, "str"),
            Ty::Utf16 => write!(f, "utf16"),
            Ty::Opt(inner) => write!(f, "opt<{inner}>"),
            Ty::List(inner) => write!(f, "list<{inner}>"),
        }
    }
}

/// A value of one of those types. Floats are kept as their bits.
#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    Int(i128),
    F32(u32),
    F64(u64),
    Bytes(Vec<u8>),
    Units(Vec<u16>),
    None,
    Some(Box<Value>),
    List(Vec<Value>),
}

impl Value {
    /// Reads a value of type `ty` from the recording's JSON, markers included.
    pub fn from_json(json: &Json, ty: &Ty) -> Result<Value> {
        match ty {
            Ty::Opt(inner) => {
                if json.is_null() || marker(json, "$undefined").is_some() {
                    Ok(Value::None)
                } else {
                    Ok(Value::Some(Box::new(Value::from_json(json, inner)?)))
                }
            }
            Ty::List(inner) => match json {
                Json::Array(items) => Ok(Value::List(items.iter().map(|item| Value::from_json(item, inner)).collect::<Result<_>>()?)),
                _ => bail!("{json} is not a list"),
            },
            Ty::Bool => json.as_bool().map(Value::Bool).ok_or_else(|| anyhow!("{json} is not a bool")),
            Ty::Int { .. } => {
                // Python's recordings mark an integer result as `{"$int": "123"}`, to tell it from a float.
                let number = if let Some(n) = json.as_i64() {
                    n as i128
                } else if let Some(n) = json.as_u64() {
                    n as i128
                } else if let Some(text) = marker(json, "$int").and_then(Json::as_str) {
                    text.parse::<i128>().map_err(|_| anyhow!("{json} does not fit any integer type"))?
                } else {
                    bail!("{json} is not an integer")
                };
                let (low, high) = ty.range().expect("an integer type has a range");
                if number < low || number > high {
                    bail!("{number} does not fit {ty}");
                }
                Ok(Value::Int(number))
            }
            Ty::F64 => Ok(Value::F64(float_from_json(json)?.to_bits())),
            Ty::F32 => Ok(Value::F32((float_from_json(json)? as f32).to_bits())),
            Ty::Bytes | Ty::Str => match json {
                Json::String(text) => Ok(Value::Bytes(text.as_bytes().to_vec())),
                _ if marker(json, "$utf16").is_some() => {
                    bail!("{json} is JavaScript text with half of a pair alone, which a `&str` can't hold: `init --utf16 FUNCTION` passes that function's text as UTF-16 units")
                }
                _ => bail!("{json} is not text this version can pass on"),
            },
            Ty::Utf16 => match json {
                Json::String(text) => Ok(Value::Units(text.encode_utf16().collect())),
                _ => {
                    let units = marker(json, "$utf16").and_then(Json::as_array).ok_or_else(|| anyhow!("{json} is not text"))?;
                    let units = units.iter().map(|unit| unit.as_u64().and_then(|unit| u16::try_from(unit).ok()));
                    Ok(Value::Units(units.collect::<Option<_>>().ok_or_else(|| anyhow!("{json} is not a list of UTF-16 units"))?))
                }
            },
        }
    }

    /// Reads an argument as a C caller passes it: an integer beyond the parameter's type is
    /// converted as a C cast converts it, by keeping its low bits. Rust Anything's C driver records
    /// such calls, so a replay has to pass the same value.
    pub fn from_json_as_c(json: &Json, ty: &Ty) -> Result<Value> {
        if let Ty::Int { bits, signed } = *ty {
            let number = if let Some(n) = json.as_i64() {
                n as i128
            } else if let Some(n) = json.as_u64() {
                n as i128
            } else {
                bail!("{json} is not an integer")
            };
            let low = number & ((1i128 << bits) - 1);
            let wrapped = if signed && low >= (1i128 << (bits - 1)) { low - (1i128 << bits) } else { low };
            return Ok(Value::Int(wrapped));
        }
        Value::from_json(json, ty)
    }

    /// The wire form: one tab-free, newline-free field.
    pub fn encode(&self) -> String {
        match self {
            Value::Bool(b) => if *b { "1" } else { "0" }.into(),
            Value::Int(n) => n.to_string(),
            Value::F32(bits) => format!("{bits:08x}"),
            Value::F64(bits) => format!("{bits:016x}"),
            Value::Bytes(bytes) => hex(bytes),
            Value::Units(units) => units.iter().map(|unit| format!("{unit:04x}")).collect(),
            Value::None => "~".into(),
            Value::Some(inner) => format!("={}", inner.encode()),
            // The count comes first, so that an empty list and a list of one empty text differ.
            Value::List(items) => format!("{}[{}]", items.len(), items.iter().map(Value::encode).collect::<Vec<_>>().join(",")),
        }
    }

    pub fn decode(field: &str, ty: &Ty) -> Result<Value> {
        let mut at = 0;
        let value = Value::take(field, &mut at, ty)?;
        if at != field.len() {
            bail!("`{field}` goes on after a {ty}");
        }
        Ok(value)
    }

    /// Reads one value from `text` at `at`, and moves `at` past it. Inside a list, a value ends at `,` or `]`.
    fn take(text: &str, at: &mut usize, ty: &Ty) -> Result<Value> {
        let rest = &text[*at..];
        match ty {
            Ty::Opt(inner) => {
                if rest.starts_with('~') {
                    *at += 1;
                    Ok(Value::None)
                } else if rest.starts_with('=') {
                    *at += 1;
                    Ok(Value::Some(Box::new(Value::take(text, at, inner)?)))
                } else {
                    bail!("`{rest}` is not an optional value")
                }
            }
            Ty::List(inner) => {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                let count: usize = rest[..digits].parse().map_err(|_| anyhow!("`{rest}` is not a list"))?;
                if !rest[digits..].starts_with('[') {
                    bail!("`{rest}` is not a list");
                }
                *at += digits + 1;
                let mut items = Vec::new();
                for index in 0..count {
                    if index > 0 {
                        if !text[*at..].starts_with(',') {
                            bail!("a list of {count} ends early in `{text}`");
                        }
                        *at += 1;
                    }
                    items.push(Value::take(text, at, inner)?);
                }
                if !text[*at..].starts_with(']') {
                    bail!("a list of {count} does not close in `{text}`");
                }
                *at += 1;
                Ok(Value::List(items))
            }
            scalar => {
                let end = rest.find([',', ']']).unwrap_or(rest.len());
                *at += end;
                Value::decode_scalar(&rest[..end], scalar)
            }
        }
    }

    fn decode_scalar(field: &str, ty: &Ty) -> Result<Value> {
        match ty {
            Ty::Opt(_) | Ty::List(_) => unreachable!("`take` reads these itself"),
            Ty::Bool => match field {
                "0" => Ok(Value::Bool(false)),
                "1" => Ok(Value::Bool(true)),
                _ => bail!("`{field}` is not a bool"),
            },
            Ty::Int { .. } => {
                let number: i128 = field.parse().map_err(|_| anyhow!("`{field}` is not an integer"))?;
                let (low, high) = ty.range().expect("an integer type has a range");
                if number < low || number > high {
                    bail!("{number} does not fit {ty}");
                }
                Ok(Value::Int(number))
            }
            Ty::F32 if field.len() == 8 => Ok(Value::F32(u32::from_str_radix(field, 16)?)),
            Ty::F64 if field.len() == 16 => Ok(Value::F64(u64::from_str_radix(field, 16)?)),
            Ty::F32 | Ty::F64 => bail!("`{field}` is not a float's bits"),
            Ty::Bytes | Ty::Str => Ok(Value::Bytes(unhex(field)?)),
            Ty::Utf16 => {
                let bytes = unhex(field)?;
                if !bytes.len().is_multiple_of(2) {
                    bail!("`{field}` is not a row of UTF-16 units");
                }
                Ok(Value::Units(bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect()))
            }
        }
    }

    /// Whether two values are the same answer. Any NaN equals any NaN; `-0.0` differs from `0.0`.
    pub fn matches(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::F32(a), Value::F32(b)) => a == b || (f32::from_bits(*a).is_nan() && f32::from_bits(*b).is_nan()),
            (Value::F64(a), Value::F64(b)) => a == b || (f64::from_bits(*a).is_nan() && f64::from_bits(*b).is_nan()),
            (Value::Bytes(a), Value::Bytes(b)) => a == b,
            (Value::Units(a), Value::Units(b)) => a == b,
            (Value::None, Value::None) => true,
            (Value::Some(a), Value::Some(b)) => a.matches(b),
            (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.matches(b)),
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(n) => write!(f, "{n}"),
            Value::F32(bits) => write!(f, "{:?}", f32::from_bits(*bits)),
            Value::F64(bits) => write!(f, "{:?}", f64::from_bits(*bits)),
            Value::Bytes(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => write!(f, "{text:?}"),
                Err(_) => write!(f, "0x{}", hex(bytes)),
            },
            Value::Units(units) => match String::from_utf16(units) {
                Ok(text) => write!(f, "{text:?}"),
                Err(_) => write!(f, "{:?} (UTF-16 units {units:?})", String::from_utf16_lossy(units)),
            },
            Value::None => write!(f, "null"),
            Value::Some(inner) => write!(f, "{inner}"),
            Value::List(items) => write!(f, "[{}]", items.iter().map(Value::to_string).collect::<Vec<_>>().join(", ")),
        }
    }
}

fn marker<'a>(json: &'a Json, key: &str) -> Option<&'a Json> {
    match json {
        Json::Object(map) if map.len() == 1 => map.get(key),
        _ => None,
    }
}

fn float_from_json(json: &Json) -> Result<f64> {
    if let Some(text) = marker(json, "$num").and_then(Json::as_str) {
        return Ok(match text {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            "-0" => -0.0,
            _ => bail!("unknown number marker `{text}`"),
        });
    }
    // Python's recordings mark a float whose value is whole as `{"$float": "100.0"}`, to tell it from an integer.
    if let Some(text) = marker(json, "$float").and_then(Json::as_str) {
        return text.parse::<f64>().map_err(|_| anyhow!("unknown float `{text}`"));
    }
    json.as_f64().ok_or_else(|| anyhow!("{json} is not a number"))
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn unhex(text: &str) -> Result<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        bail!("`{text}` is not hex");
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| anyhow!("`{text}` is not hex")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn types_round_trip_as_text() {
        for text in ["bool", "i8", "u32", "i64", "f32", "f64", "bytes", "str", "opt<bytes>", "opt<i64>"] {
            assert_eq!(Ty::parse(text).unwrap().to_string(), text);
        }
        assert!(Ty::parse("i7").is_err());
        assert!(Ty::parse("opt<").is_err());
    }

    #[test]
    fn values_round_trip_on_the_wire() {
        let cases = [
            (json!(true), "bool", "1"),
            (json!(-5), "i32", "-5"),
            (json!(18446744073709551615u64), "u64", "18446744073709551615"),
            (json!(1.5), "f64", "3ff8000000000000"),
            (json!({"$num": "-0"}), "f64", "8000000000000000"),
            (json!("a\tb"), "bytes", "610962"),
            (json!(""), "opt<bytes>", "="),
            (json!(null), "opt<bytes>", "~"),
            (json!({"$undefined": true}), "opt<str>", "~"),
        ];
        for (json, ty, wire) in cases {
            let ty = Ty::parse(ty).unwrap();
            let value = Value::from_json(&json, &ty).unwrap();
            assert_eq!(value.encode(), wire, "{json} as {ty}");
            assert!(Value::decode(wire, &ty).unwrap().matches(&value));
        }
    }

    #[test]
    fn javascript_text_crosses_as_units() {
        let ty = Ty::parse("utf16").unwrap();
        assert_eq!((ty.param_type(), ty.result_type(), ty.ident()), ("&[u16]".to_string(), "Vec<u16>".to_string(), "utf16".to_string()));
        let plain = Value::from_json(&json!("aé😀"), &ty).unwrap();
        assert_eq!(plain.encode(), "006100e9d83dde00");
        assert!(Value::decode(&plain.encode(), &ty).unwrap().matches(&plain));
        assert_eq!(plain.to_string(), "\"aé😀\"");
        // Half of a pair alone, which only JavaScript's text can hold.
        let half = Value::from_json(&json!({"$utf16": [55357]}), &ty).unwrap();
        assert_eq!(half.encode(), "d83d");
        assert!(!half.matches(&plain));
        assert!(half.to_string().contains("UTF-16 units [55357]"));
        assert!(Value::from_json(&json!({"$utf16": [70000]}), &ty).is_err());
        assert!(Value::decode("d83", &ty).is_err());
        // A `&str` can't hold it, and the refusal says what to do.
        let refusal = Value::from_json(&json!({"$utf16": [55357]}), &Ty::Str).unwrap_err().to_string();
        assert!(refusal.contains("--utf16"), "{refusal}");
        let list = Ty::parse("list<opt<utf16>>").unwrap();
        let value = Value::from_json(&json!(["a", null, ""]), &list).unwrap();
        assert_eq!(value.encode(), "3[=0061,~,=]");
        assert!(Value::decode("3[=0061,~,=]", &list).unwrap().matches(&value));
    }

    #[test]
    fn lists_round_trip_on_the_wire() {
        let cases = [
            (json!([]), "list<i64>", "0[]"),
            (json!([1, -2, 3]), "list<i64>", "3[1,-2,3]"),
            (json!([[1, 2], [], [3]]), "list<list<i64>>", "3[2[1,2],0[],1[3]]"),
            (json!([""]), "list<str>", "1[]"),
            (json!(["a", "", "bc"]), "list<str>", "3[61,,6263]"),
            (json!([1.5, {"$num": "NaN"}]), "list<f64>", "2[3ff8000000000000,7ff8000000000000]"),
            (json!([null, 5]), "list<opt<i64>>", "2[~,=5]"),
            (json!([1]), "opt<list<i64>>", "=1[1]"),
            (json!([{"$int": "9223372036854775807"}]), "list<i64>", "1[9223372036854775807]"),
        ];
        for (json, ty, wire) in cases {
            let ty = Ty::parse(ty).unwrap();
            let value = Value::from_json(&json, &ty).unwrap();
            assert_eq!(value.encode(), wire, "{json} as {ty}");
            assert!(Value::decode(wire, &ty).unwrap().matches(&value), "{wire} as {ty}");
        }
        let ints = Ty::parse("list<i64>").unwrap();
        for bad in ["[1]", "2[1]", "1[1,2]", "1[1]x", "1[1", "x[1]"] {
            assert!(Value::decode(bad, &ints).is_err(), "{bad}");
        }
        assert_eq!(ints.param_type(), "&[i64]");
        assert_eq!(Ty::parse("list<list<str>>").unwrap().result_type(), "Vec<Vec<String>>");
        assert_eq!(Ty::parse("opt<list<str>>").unwrap().param_type(), "Option<&[String]>");
    }

    #[test]
    fn pythons_markers_keep_integers_and_floats_apart() {
        let float = Ty::F64;
        assert!(Value::from_json(&json!({"$float": "100.0"}), &float).unwrap().matches(&Value::F64(100.0f64.to_bits())));
        let int = Ty::parse("i64").unwrap();
        assert!(Value::from_json(&json!({"$float": "100.0"}), &int).is_err(), "a float is no answer for an integer");
        assert!(Value::from_json(&json!({"$int": "18446744073709551616"}), &int).is_err(), "too large for the type");
    }

    #[test]
    fn integers_out_of_range_are_refused() {
        assert!(Value::from_json(&json!(256), &Ty::parse("u8").unwrap()).is_err());
        assert!(Value::from_json(&json!(-1), &Ty::parse("u32").unwrap()).is_err());
        assert!(Value::from_json(&json!(1.5), &Ty::parse("i32").unwrap()).is_err());
        assert!(Value::decode("4294967296", &Ty::parse("u32").unwrap()).is_err());
    }

    #[test]
    fn c_arguments_keep_their_low_bits() {
        let int = Ty::parse("i32").unwrap();
        let cases = [(json!(9223372036854775807i64), -1i128), (json!(2147483648u32), -2147483648), (json!(-2147483649i64), 2147483647), (json!(7), 7)];
        for (json, want) in cases {
            assert!(Value::from_json_as_c(&json, &int).unwrap().matches(&Value::Int(want)), "{json}");
        }
        let long = Ty::parse("i64").unwrap();
        assert!(Value::from_json_as_c(&json!(18446744073709551615u64), &long).unwrap().matches(&Value::Int(-1)));
        let unsigned = Ty::parse("u8").unwrap();
        assert!(Value::from_json_as_c(&json!(-1), &unsigned).unwrap().matches(&Value::Int(255)));
    }

    #[test]
    fn nan_matches_nan_but_zero_keeps_its_sign() {
        let ty = Ty::F64;
        let nan = Value::from_json(&json!({"$num": "NaN"}), &ty).unwrap();
        assert!(nan.matches(&Value::F64(f64::NAN.to_bits() | 1)));
        let zero = Value::from_json(&json!(0.0), &ty).unwrap();
        let minus_zero = Value::from_json(&json!({"$num": "-0"}), &ty).unwrap();
        assert!(!zero.matches(&minus_zero));
    }
}
