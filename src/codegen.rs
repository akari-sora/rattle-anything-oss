//! The files that `init` writes: the port's crate with its stubs, and the replay program.
//!
//! The replay program and the stubs are ordinary Rust without any crate but `std`, which is also
//! what Rattle's Rust dialect reads from a `.rs` file. So one text builds with Rattle, for the
//! verdict, and with rustc, as a stand-in on a machine that has no Rattle toolchain.

use crate::types::Ty;
use crate::unit::{Export, Unit};
use anyhow::Result;


/// `port/src/lib.rt`: a plain Rattle root, so that the port below it is confined and can do no IO.
pub fn port_root(unit: &Unit) -> String {
    format!(
        "//! The crate of the port of `{original}`.\n\
         //!\n\
         //! This root is plain Rattle and says nothing of IO, so the dialect file below it can't print,\n\
         //! read a file or reach the recording. Contracts go in `.rt` files beside `port.rs`.\n\
         \n\
         #![targets(\"x86_64-linux\")]\n\
         \n\
         pub mod port;\n",
        original = unit.original
    )
}

/// `port/src/port.rs`: one stub for each export. Written once, and then it is the port's author's.
pub fn port_stubs(unit: &Unit) -> Result<String> {
    let mut out = format!(
        "//! The port of `{original}`.\n\
         //!\n\
         //! Replace each `panic!` with the port of its function. Use the standard library alone: no\n\
         //! other crate, no `unsafe` and no `extern`. A panic ends the replay of that case, and the\n\
         //! case then counts as a mismatch unless the original crashed there too.\n",
        original = unit.original
    );
    for export in &unit.exports {
        out.push('\n');
        out.push_str(&stub(unit, export)?);
    }
    Ok(out)
}

fn stub(unit: &Unit, export: &Export) -> Result<String> {
    let mut out = String::new();
    let what = export.prototype.as_ref().map(|prototype| format!("`{prototype}`")).unwrap_or_else(|| format!("`{}`", export.name));
    let place = export.origin.clone().unwrap_or_else(|| unit.original.clone());
    out.push_str(&format!("/// Port of {what} (`{place}`).\n"));
    let types = export.param_types()?;
    for (param, ty) in export.params.iter().zip(&types) {
        if unit.language == "c" && *ty == Ty::Opt(Box::new(Ty::Bytes)) {
            out.push_str(&format!(
                "///\n/// `{}`: the bytes of the C string, without its NUL; `None` for a null pointer.\n",
                param.name
            ));
        }
    }
    if export.fallible {
        out.push_str("///\n/// Return `Err` where the original throws, with the error's class before a colon.\n");
    }
    let params: Vec<String> =
        export.params.iter().zip(&types).map(|(param, ty)| format!("{}: {}", rust_name(&param.name), ty.param_type())).collect();
    let returns = export.return_type()?.result_type();
    let returns = if export.fallible { format!("Result<{returns}, String>") } else { returns };
    out.push_str(&format!("pub fn {}({}) -> {returns} {{\n", rust_name(&export.name), params.join(", ")));
    for param in &export.params {
        out.push_str(&format!("    let _ = &{};\n", rust_name(&param.name)));
    }
    out.push_str("    panic!(\"not ported yet\")\n}\n");
    Ok(out)
}

/// `camelCase` to `snake_case`, as the port's functions and parameters are named.
pub fn rust_name(name: &str) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            if previous_lower {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            previous_lower = false;
        } else if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
            previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        } else {
            out.push('_');
            previous_lower = false;
        }
    }
    match out.as_str() {
        "type" | "match" | "fn" | "mod" | "use" | "loop" | "move" | "ref" | "self" | "super" | "crate" | "in" | "as" | "gen" => {
            format!("{out}_")
        }
        _ => out,
    }
}

pub fn port_build(unit: &Unit) -> String {
    format!(
        "# Written by rattle-anything. `rattle-anything check` refuses `proved = False`, `unproved`,\n\
         # `unproved_tests`, `axioms` and foreign code (`cc_deps`, `rust_deps`) in this file.\n\
         \n\
         load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\
         \n\
         rattle_library(\n\
         \x20   name = \"{port}\",\n\
         \x20   deps = [\"@rattle//library/std\"],\n\
         )\n",
        port = unit.port_crate
    )
}

pub fn replay_build(unit: &Unit) -> String {
    format!(
        "# Written by rattle-anything. `rattle-anything check` refuses `proved = False`, `unproved`,\n\
         # `unproved_tests`, `axioms` and foreign code (`cc_deps`, `rust_deps`) in this file.\n\
         \n\
         load(\"@rattle//bazel:rules.bzl\", \"rattle_binary\")\n\
         \n\
         rattle_binary(\n\
         \x20   name = \"{replay}\",\n\
         \x20   deps = [\n\
         \x20       \"//port:{port}\",\n\
         \x20       \"@rattle//library/std\",\n\
         \x20   ],\n\
         )\n",
        replay = unit.replay_crate,
        port = unit.port_crate
    )
}

pub fn module_file(unit: &Unit, rattle: &str) -> String {
    format!(
        "\"\"\"The unit `{name}`, ported to Rattle and checked with rattle-anything.\"\"\"\n\
         \n\
         bazel_dep(name = \"rattle\")\n\
         local_path_override(\n\
         \x20   module_name = \"rattle\",\n\
         \x20   path = \"{rattle}\",  # the `rattle/` folder of a checkout of github.com/anthropics/rattle\n\
         )\n",
        name = unit.name
    )
}

/// `replay/src/main.rs`: reads cases on standard input, calls the port, prints the answers.
pub fn replay_main(unit: &Unit) -> Result<String> {
    let mut out = format!(
        "// Written by rattle-anything from rattle-anything.json. Don't edit it: `init` and `refresh` write it again.\n\
         //\n\
         // It reads one case per line on standard input, calls the port, and prints one answer per line.\n\
         //   in:   INDEX <tab> FUNCTION <tab> ARGUMENT ..\n\
         //   out:  INDEX <tab> ok <tab> VALUE\n\
         //         INDEX <tab> err <tab> THE MESSAGE'S BYTES IN HEX\n\
         //         INDEX <tab> bad                (this program could not read the case)\n\
         // Numbers are decimal, floats are their bits in hex, text and bytes are hex, and an optional\n\
         // value is `~` for none or `=` before the value. The answers are compared outside this program.\n\
         \n\
         use {port}::port;\n",
        port = unit.port_crate
    );
    out.push_str(HELPERS);
    out.push_str(&list_helpers(unit)?);
    out.push_str("\nfn answer(fields: &[&str]) -> Option<String> {\n    let name = fields[1];\n");
    for export in &unit.exports {
        out.push_str(&dispatch(export)?);
    }
    out.push_str("    None\n}\n");
    out.push_str(MAIN);
    Ok(out)
}

fn dispatch(export: &Export) -> Result<String> {
    let types = export.param_types()?;
    let mut out = format!("    if name == \"{}\" {{\n", export.name);
    out.push_str(&format!("        if fields.len() != {} {{\n            return None;\n        }}\n", types.len() + 2));
    let mut passed = Vec::new();
    for (index, ty) in types.iter().enumerate() {
        let field = format!("fields[{}]", index + 2);
        out.push_str(&format!("        let a{index}: {} = {};\n", ty.result_type(), decode(ty, &field)));
        passed.push(lend(ty, &format!("a{index}")));
    }
    let call = format!("port::{}({})", rust_name(&export.name), passed.join(", "));
    let returns = export.return_type()?;
    if export.fallible {
        out.push_str(&format!(
            "        return match {call} {{\n\
             \x20           Ok(value) => Some(format!(\"ok\\t{{}}\", {})),\n\
             \x20           Err(message) => Some(format!(\"err\\t{{}}\", hex_of(message.as_bytes()))),\n\
             \x20       }};\n",
            encode(&returns, "value")
        ));
    } else {
        out.push_str(&format!("        let value = {call};\n"));
        out.push_str(&format!("        return Some(format!(\"ok\\t{{}}\", {}));\n", encode(&returns, "value")));
    }
    out.push_str("    }\n");
    Ok(out)
}

/// An expression that reads a `ty` from the field `field`, and leaves the function with `None` if it can't.
/// The replay program holds an argument as the type that a result of `ty` has.
fn decode(ty: &Ty, field: &str) -> String {
    match ty {
        Ty::Bool => format!("flag_of({field})?"),
        Ty::Int { .. } => format!("{field}.parse::<{ty}>().ok()?"),
        Ty::F32 => format!("f32::from_bits(bits_of({field}, 8)? as u32)"),
        Ty::F64 => format!("f64::from_bits(bits_of({field}, 16)?)"),
        Ty::Bytes => format!("bytes_of({field})?"),
        Ty::Str => format!("text_of({field})?"),
        Ty::Utf16 => format!("units_of({field})?"),
        Ty::Opt(inner) => format!("if {field} == \"~\" {{ None }} else {{ Some({}) }}", decode(inner, &format!("rest_of({field})?"))),
        Ty::List(_) => format!("whole_{}({field})?", ty.ident()),
    }
}

/// An expression that passes the held argument `name` to the port.
fn lend(ty: &Ty, name: &str) -> String {
    match ty {
        Ty::Bytes | Ty::Utf16 | Ty::List(_) => format!("{name}.as_slice()"),
        Ty::Str => format!("{name}.as_str()"),
        Ty::Opt(inner) if matches!(**inner, Ty::Bytes | Ty::Str | Ty::Utf16 | Ty::Opt(_) | Ty::List(_)) => {
            format!("match &{name} {{ Some(inner) => Some({}), None => None }}", lend(inner, "inner"))
        }
        _ => name.to_string(),
    }
}

/// An expression of type `String` that writes the value in the place `place`, without moving it.
fn encode(ty: &Ty, place: &str) -> String {
    match ty {
        Ty::Bool => format!("flag_text({place})"),
        Ty::Int { .. } => format!("format!(\"{{}}\", {place})"),
        Ty::F32 => format!("bits_text({place}.to_bits() as u64, 8)"),
        Ty::F64 => format!("bits_text({place}.to_bits(), 16)"),
        Ty::Bytes => format!("hex_of({place}.as_slice())"),
        Ty::Str => format!("hex_of({place}.as_bytes())"),
        Ty::Utf16 => format!("units_text({place}.as_slice())"),
        Ty::Opt(inner) => {
            format!("match &{place} {{ Some(inner) => format!(\"={{}}\", {}), None => format!(\"~\") }}", encode(inner, "(*inner)"))
        }
        Ty::List(_) => format!("show_{}({place}.as_slice())", ty.ident()),
    }
}

/// The functions that read and write the unit's lists. A list is its count, then its items between
/// brackets with commas, so reading one needs a position that moves through the field.
fn list_helpers(unit: &Unit) -> Result<String> {
    let mut wanted = Vec::new();
    for export in &unit.exports {
        for ty in export.param_types()? {
            collect_lists(&ty, false, &mut wanted);
        }
        collect_lists(&export.return_type()?, false, &mut wanted);
    }
    if wanted.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from(PIECE);
    let mut written = std::collections::BTreeSet::new();
    for ty in &wanted {
        if !written.insert(ty.ident()) {
            continue;
        }
        let name = ty.ident();
        let holds = ty.result_type();
        out.push_str("\n#[allow(dead_code)]\n");
        match ty {
            Ty::List(inner) => {
                out.push_str(&format!(
                    "fn take_{name}(text: &str, at: &mut usize) -> Option<{holds}> {{\n\
                     \x20   let raw = text.as_bytes();\n\
                     \x20   let mut count: usize = 0;\n\
                     \x20   let mut digits: usize = 0;\n\
                     \x20   while *at < raw.len() && raw[*at] >= b'0' && raw[*at] <= b'9' {{\n\
                     \x20       count = count * 10 + (raw[*at] - b'0') as usize;\n\
                     \x20       *at += 1;\n\
                     \x20       digits += 1;\n\
                     \x20   }}\n\
                     \x20   if digits == 0 || *at >= raw.len() || raw[*at] != b'[' {{\n\
                     \x20       return None;\n\
                     \x20   }}\n\
                     \x20   *at += 1;\n\
                     \x20   let mut items: {holds} = Vec::new();\n\
                     \x20   let mut index: usize = 0;\n\
                     \x20   while index < count {{\n\
                     \x20       if index > 0 {{\n\
                     \x20           if *at >= raw.len() || raw[*at] != b',' {{\n\
                     \x20               return None;\n\
                     \x20           }}\n\
                     \x20           *at += 1;\n\
                     \x20       }}\n\
                     \x20       items.push(take_{item}(text, at)?);\n\
                     \x20       index += 1;\n\
                     \x20   }}\n\
                     \x20   if *at >= raw.len() || raw[*at] != b']' {{\n\
                     \x20       return None;\n\
                     \x20   }}\n\
                     \x20   *at += 1;\n\
                     \x20   Some(items)\n\
                     }}\n\
                     \n\
                     #[allow(dead_code)]\n\
                     fn whole_{name}(field: &str) -> Option<{holds}> {{\n\
                     \x20   let mut at: usize = 0;\n\
                     \x20   let items = take_{name}(field, &mut at)?;\n\
                     \x20   if at != field.len() {{\n\
                     \x20       return None;\n\
                     \x20   }}\n\
                     \x20   Some(items)\n\
                     }}\n\
                     \n\
                     #[allow(dead_code)]\n\
                     fn show_{name}(items: &[{item_holds}]) -> String {{\n\
                     \x20   let mut out = format!(\"{{}}[\", items.len());\n\
                     \x20   let mut index: usize = 0;\n\
                     \x20   while index < items.len() {{\n\
                     \x20       if index > 0 {{\n\
                     \x20           out.push(',');\n\
                     \x20       }}\n\
                     \x20       let shown = {shown};\n\
                     \x20       out.push_str(shown.as_str());\n\
                     \x20       index += 1;\n\
                     \x20   }}\n\
                     \x20   out.push(']');\n\
                     \x20   out\n\
                     }}\n",
                    item = inner.ident(),
                    item_holds = inner.result_type(),
                    shown = encode(inner, "items[index]"),
                ));
            }
            Ty::Opt(inner) => {
                out.push_str(&format!(
                    "fn take_{name}(text: &str, at: &mut usize) -> Option<{holds}> {{\n\
                     \x20   let raw = text.as_bytes();\n\
                     \x20   if *at < raw.len() && raw[*at] == b'~' {{\n\
                     \x20       *at += 1;\n\
                     \x20       return Some(None);\n\
                     \x20   }}\n\
                     \x20   if *at < raw.len() && raw[*at] == b'=' {{\n\
                     \x20       *at += 1;\n\
                     \x20       return Some(Some(take_{item}(text, at)?));\n\
                     \x20   }}\n\
                     \x20   None\n\
                     }}\n",
                    item = inner.ident(),
                ));
            }
            scalar => {
                out.push_str(&format!(
                    "fn take_{name}(text: &str, at: &mut usize) -> Option<{holds}> {{\n\
                     \x20   let piece = piece_of(text, at);\n\
                     \x20   Some({})\n\
                     }}\n",
                    decode(scalar, "piece"),
                ));
            }
        }
    }
    Ok(out)
}

/// Lists in `ty`, and every type inside one, each of which needs a function that reads it at a position.
fn collect_lists(ty: &Ty, inside: bool, wanted: &mut Vec<Ty>) {
    match ty {
        Ty::List(inner) => {
            wanted.push(ty.clone());
            collect_lists(inner, true, wanted);
        }
        Ty::Opt(inner) => {
            if inside {
                wanted.push(ty.clone());
            }
            collect_lists(inner, inside, wanted);
        }
        scalar => {
            if inside {
                wanted.push(scalar.clone());
            }
        }
    }
}

const PIECE: &str = r#"
/// What stands at `at` up to the next `,` or `]`, which is where a list's item ends.
#[allow(dead_code)]
fn piece_of<'a>(text: &'a str, at: &mut usize) -> &'a str {
    let raw = text.as_bytes();
    let start = *at;
    while *at < raw.len() && raw[*at] != b',' && raw[*at] != b']' {
        *at += 1;
    }
    &text[start..*at]
}
"#;

const HELPERS: &str = r#"
fn digit(byte: u8) -> Option<u8> {
    if byte >= b'0' && byte <= b'9' {
        Some(byte - b'0')
    } else if byte >= b'a' && byte <= b'f' {
        Some(byte - b'a' + 10)
    } else {
        None
    }
}

#[allow(dead_code)]
fn bytes_of(field: &str) -> Option<Vec<u8>> {
    let raw = field.as_bytes();
    if raw.len() % 2 != 0 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut at: usize = 0;
    while at < raw.len() {
        let high = digit(raw[at])?;
        let low = digit(raw[at + 1])?;
        out.push((high << 4) | low);
        at += 2;
    }
    Some(out)
}

#[allow(dead_code)]
fn text_of(field: &str) -> Option<String> {
    String::from_utf8(bytes_of(field)?).ok()
}

#[allow(dead_code)]
fn bits_of(field: &str, digits: usize) -> Option<u64> {
    let raw = field.as_bytes();
    if raw.len() != digits {
        return None;
    }
    let mut bits: u64 = 0;
    for &byte in raw {
        bits = (bits << 4) | (digit(byte)? as u64);
    }
    Some(bits)
}

#[allow(dead_code)]
fn flag_of(field: &str) -> Option<bool> {
    if field == "1" {
        Some(true)
    } else if field == "0" {
        Some(false)
    } else {
        None
    }
}

#[allow(dead_code)]
fn rest_of(field: &str) -> Option<&str> {
    let raw = field.as_bytes();
    if raw.len() >= 1 && raw[0] == b'=' { Some(&field[1..]) } else { None }
}

fn hex_digit(nibble: u8) -> char {
    if nibble < 10 { (b'0' + nibble) as char } else { (b'a' + (nibble - 10)) as char }
}

#[allow(dead_code)]
fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 15));
    }
    out
}

#[allow(dead_code)]
fn bits_text(bits: u64, digits: usize) -> String {
    let mut out = String::new();
    let mut left = digits;
    while left > 0 {
        left -= 1;
        out.push(hex_digit(((bits >> (left * 4)) & 15) as u8));
    }
    out
}

#[allow(dead_code)]
fn flag_text(flag: bool) -> String {
    if flag { format!("1") } else { format!("0") }
}

#[allow(dead_code)]
fn units_of(field: &str) -> Option<Vec<u16>> {
    let raw = field.as_bytes();
    if raw.len() % 4 != 0 {
        return None;
    }
    let mut out: Vec<u16> = Vec::new();
    let mut at: usize = 0;
    while at < raw.len() {
        let high = ((digit(raw[at])? as u16) << 4) | (digit(raw[at + 1])? as u16);
        let low = ((digit(raw[at + 2])? as u16) << 4) | (digit(raw[at + 3])? as u16);
        out.push((high << 8) | low);
        at += 4;
    }
    Some(out)
}

#[allow(dead_code)]
fn units_text(units: &[u16]) -> String {
    let mut out = String::new();
    for &unit in units {
        out.push(hex_digit((unit >> 12) as u8));
        out.push(hex_digit(((unit >> 8) & 15) as u8));
        out.push(hex_digit(((unit >> 4) & 15) as u8));
        out.push(hex_digit((unit & 15) as u8));
    }
    out
}
"#;

const MAIN: &str = r#"
// It returns an exit code so that Rattle's bootstrap, which wants one of `main`, can build it too.
fn main() -> std::process::ExitCode {
    let input = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let text = line.trim_end_matches('\n');
        if text.is_empty() {
            continue;
        }
        let fields: Vec<&str> = text.split('\t').collect();
        if fields.len() < 2 {
            println!("{}\tbad", fields[0]);
            continue;
        }
        match answer(fields.as_slice()) {
            Some(result) => println!("{}\t{}", fields[0], result),
            None => println!("{}\tbad", fields[0]),
        }
    }
    std::process::ExitCode::SUCCESS
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_snake_case() {
        assert_eq!(rust_name("hasAt"), "has_at");
        assert_eq!(rust_name("adler32"), "adler32");
        assert_eq!(rust_name("parseHTTPDate"), "parse_httpdate");
        assert_eq!(rust_name("type"), "type_");
    }

    #[test]
    fn optional_text_is_lent_as_a_slice() {
        let ty = Ty::parse("opt<bytes>").unwrap();
        assert_eq!(lend(&ty, "a0"), "match &a0 { Some(inner) => Some(inner.as_slice()), None => None }");
        assert_eq!(lend(&Ty::parse("opt<i64>").unwrap(), "a0"), "a0");
    }
}
