//! A unit: one piece of the original, its recording, and the Rattle crates that port and replay it.

use crate::types::Ty;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "rattle-anything.json";
pub const SCHEMA: &str = "rattle-anything/unit@1";
pub const CASES: &str = "recording/cases.jsonl";

/// `rattle-anything.json`, at the root of a unit's folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unit {
    pub schema: String,
    pub name: String,
    pub language: String,
    /// The original unit's path, as Rust Anything's manifest names it.
    pub original: String,
    pub port_crate: String,
    pub replay_crate: String,
    pub recording: Recording,
    pub exports: Vec<Export>,
    /// Exports that this version can't pass over the wire, each with the reason.
    #[serde(default)]
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recording {
    pub cases: String,
    pub lines: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Export {
    pub name: String,
    pub params: Vec<Param>,
    pub returns: String,
    /// Whether the original can throw or return an error, so the port returns `Result<_, String>`.
    pub fallible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prototype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Skipped {
    pub name: String,
    pub reason: String,
}

impl Export {
    pub fn param_types(&self) -> Result<Vec<Ty>> {
        self.params.iter().map(|param| Ty::parse(&param.ty)).collect()
    }

    pub fn return_type(&self) -> Result<Ty> {
        Ty::parse(&self.returns)
    }
}

impl Unit {
    pub fn load(dir: &Path) -> Result<Unit> {
        let path = dir.join(MANIFEST);
        let text = fs::read_to_string(&path)
            .with_context(|| format!("{} is not a unit: no {MANIFEST} (run `rattle-anything init` first)", dir.display()))?;
        let unit: Unit = serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
        if unit.schema != SCHEMA {
            bail!("{} has schema `{}`, and this version reads `{SCHEMA}`", path.display(), unit.schema);
        }
        for export in &unit.exports {
            export.param_types().with_context(|| format!("export `{}`", export.name))?;
            export.return_type().with_context(|| format!("export `{}`", export.name))?;
        }
        Ok(unit)
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        fs::write(dir.join(MANIFEST), text)?;
        Ok(())
    }

    pub fn export(&self, name: &str) -> Option<&Export> {
        self.exports.iter().find(|export| export.name == name)
    }

    /// The recording's bytes, refused if they are no longer the ones that `init` pinned.
    pub fn read_recording(&self, dir: &Path) -> Result<String> {
        let path = dir.join(&self.recording.cases);
        let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let found = sha256(&bytes);
        if found != self.recording.sha256 {
            bail!(
                "the recording changed since `init`: {} has sha256 {found}, and {MANIFEST} pinned {}.\n\
                 A port is checked against what the original did, so restore the file, or record again and run `init` again.",
                path.display(),
                self.recording.sha256
            );
        }
        let text = String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8", path.display()))?;
        // The pin above is this tool's own. This one is Rust Anything's, from the moment of recording.
        if let Ok(noted) = fs::read_to_string(dir.join("recording/recorded-from.json")) {
            verify_against_record(&noted, &text)?;
        }
        Ok(text)
    }
}

/// Checks a recording against the count and hash that `rust-anything record` noted beside it in
/// `recorded-from.json`: FNV-1a over the lines that it wrote, each with its newline. Lines after
/// those are cases that were appended later, which Rust Anything allows too.
pub fn verify_against_record(recorded_from: &str, cases: &str) -> Result<()> {
    let noted: serde_json::Value = serde_json::from_str(recorded_from).context("recorded-from.json is not JSON")?;
    let Some(count) = noted.get("cases").and_then(Json::as_u64) else { return Ok(()) };
    let count = count as usize;
    let lines = cases.lines().count();
    if lines < count {
        bail!("the recording has {lines} lines and `record` wrote {count}: a recorded case was removed. Record again.");
    }
    if let Some(hash) = noted.get("cases_hash").and_then(Json::as_str) {
        let mut state: u64 = 0xcbf2_9ce4_8422_2325;
        for line in cases.lines().take(count) {
            for byte in line.bytes().chain(*b"\n") {
                state = (state ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        if format!("{state:016x}") != hash {
            bail!("the recording is not what `record` wrote: one of its first {count} lines was edited. Record again.");
        }
    }
    Ok(())
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What `init` needs of Rust Anything's `rust-anything.json`.
pub struct Bridged {
    pub language: String,
    pub unit: String,
    pub root: PathBuf,
    pub crate_name: String,
    pub exports: Vec<Export>,
    pub skipped: Vec<Skipped>,
}

/// Reads the manifest that `rust-anything bridge` wrote, and maps each export's types.
/// `keep` names exports that stay in the original, each with a reason. `utf16` names exports whose
/// text crosses as UTF-16 units, which is what a port of JavaScript's string indexing needs.
pub fn read_bridge(crate_dir: &Path, keep: &[(String, String)], utf16: &[String]) -> Result<Bridged> {
    let path = crate_dir.join("rust-anything.json");
    let text = fs::read_to_string(&path)
        .with_context(|| format!("{} has no rust-anything.json: give the folder that `rust-anything bridge` made", crate_dir.display()))?;
    let json: Json = serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    let field = |name: &str| json.get(name).and_then(Json::as_str).unwrap_or_default().to_string();
    let schema = field("schema");
    if !schema.starts_with("rust-anything/bridge@") {
        bail!("{} has schema `{schema}`, and this version reads rust-anything/bridge@1", path.display());
    }
    let unit = field("unit");
    // Older manifests leave the language out for TypeScript and JavaScript.
    let language = match field("language").as_str() {
        "" if unit.ends_with(".js") || unit.ends_with(".mjs") || unit.ends_with(".cjs") => "js".to_string(),
        "" => "ts".to_string(),
        other => other.to_string(),
    };
    let mut exports = Vec::new();
    let mut skipped = Vec::new();
    for export in json.get("exports").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default() {
        let name = export.get("name").and_then(Json::as_str).unwrap_or_default().to_string();
        if let Some((_, reason)) = keep.iter().find(|(kept, _)| *kept == name) {
            skipped.push(Skipped { name, reason: format!("kept in the original: {reason}") });
            continue;
        }
        match map_export(&language, export) {
            Ok(mut mapped) => {
                if utf16.contains(&name) {
                    for param in &mut mapped.params {
                        param.ty = as_utf16(Ty::parse(&param.ty)?).to_string();
                    }
                    mapped.returns = as_utf16(Ty::parse(&mapped.returns)?).to_string();
                }
                exports.push(mapped)
            }
            Err(reason) => skipped.push(Skipped { name, reason: reason.to_string() }),
        }
    }
    for name in utf16 {
        if !exports.iter().any(|export| export.name == *name) {
            bail!("`--utf16 {name}` names no export of {} that can be ported", path.display());
        }
    }
    for class in json.get("classes").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default() {
        let name = class.get("name").and_then(Json::as_str).unwrap_or_default().to_string();
        skipped.push(Skipped { name, reason: "a class: this version replays functions only".into() });
    }
    for (name, _) in keep {
        if !skipped.iter().any(|skipped| skipped.name == *name) {
            bail!("`--keep {name}` names no export of {}", path.display());
        }
    }
    Ok(Bridged { language, unit, root: crate_dir.join(field("root")), crate_name: field("crate_name"), exports, skipped })
}

fn map_export(language: &str, export: &Json) -> Result<Export> {
    let text = |json: &Json, name: &str| json.get(name).and_then(Json::as_str).map(str::to_string);
    let flag = |json: &Json, name: &str| json.get(name).and_then(Json::as_bool).unwrap_or(false);
    let name = text(export, "name").unwrap_or_default();
    if flag(export, "is_async") || flag(export, "is_generator") {
        bail!("an async function or a generator");
    }
    let is_c = language == "c";
    let mut params = Vec::new();
    for param in export.get("params").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default() {
        let param_name = text(param, "name").unwrap_or_default();
        if flag(param, "rest") {
            bail!("the rest parameter `{param_name}`");
        }
        let ty = if is_c {
            c_type(&text(param, "native_type").unwrap_or_default(), false)
        } else {
            let ty = bridged_type(&text(param, "ts_type").unwrap_or_default());
            match ty {
                Ok(ty) if flag(param, "optional") && !matches!(ty, Ty::Opt(_)) => Ok(Ty::Opt(Box::new(ty))),
                other => other,
            }
        }
        .with_context(|| format!("parameter `{param_name}`"))
        .map_err(|error| anyhow::anyhow!("{error:#}"))?;
        params.push(Param { name: param_name, ty: ty.to_string() });
    }
    let returns = if is_c {
        c_type(&text(export, "native_return").unwrap_or_default(), true)
    } else {
        bridged_type(&text(export, "returns").unwrap_or_default())
    }
    .map_err(|error| anyhow::anyhow!("its result: {error:#}"))?;
    let origin = match (text(export, "file"), export.get("line").and_then(Json::as_u64)) {
        (Some(file), Some(line)) => Some(format!("{file}:{line}")),
        (Some(file), None) => Some(file),
        _ => None,
    };
    Ok(Export { name, params, returns: returns.to_string(), fallible: !is_c, prototype: text(export, "prototype"), origin })
}

/// The type with its text as UTF-16 units, also inside a list or an optional value.
fn as_utf16(ty: Ty) -> Ty {
    match ty {
        Ty::Str => Ty::Utf16,
        Ty::Opt(inner) => Ty::Opt(Box::new(as_utf16(*inner))),
        Ty::List(inner) => Ty::List(Box::new(as_utf16(*inner))),
        other => other,
    }
}

/// A C type, by its spelling in the prototype.
fn c_type(spelling: &str, is_result: bool) -> Result<Ty> {
    let words: Vec<&str> = spelling
        .split(|c: char| c.is_whitespace())
        .filter(|word| !word.is_empty() && *word != "const" && *word != "volatile" && *word != "restrict")
        .collect();
    let plain = words.join(" ").replace(" *", "*").replace("* ", "*");
    let int = |bits, signed| Ok(Ty::Int { bits, signed });
    match plain.as_str() {
        // A C string: the bytes before the first NUL, or a null pointer.
        "char*" if !is_result => Ok(Ty::Opt(Box::new(Ty::Bytes))),
        "char*" => bail!("it returns a `char*`, whose owner this version can't tell"),
        "bool" | "_Bool" => Ok(Ty::Bool),
        "char" | "signed char" | "int8_t" => int(8, true),
        "unsigned char" | "uint8_t" => int(8, false),
        "short" | "short int" | "int16_t" => int(16, true),
        "unsigned short" | "unsigned short int" | "uint16_t" => int(16, false),
        "int" | "signed" | "signed int" | "int32_t" => int(32, true),
        "unsigned" | "unsigned int" | "uint32_t" => int(32, false),
        // x86-64 Linux, Rattle's only target: `long` has 64 bits.
        "long" | "long int" | "long long" | "long long int" | "int64_t" | "ssize_t" | "ptrdiff_t" | "intptr_t" => int(64, true),
        "unsigned long" | "unsigned long int" | "unsigned long long" | "unsigned long long int" | "uint64_t" | "size_t"
        | "uintptr_t" => int(64, false),
        "float" => Ok(Ty::F32),
        "double" => Ok(Ty::F64),
        "void" => bail!("it returns nothing, so there is no answer to compare"),
        other => bail!("the C type `{other}` can't cross the replay wire yet"),
    }
}

/// A type as Rust Anything's manifest spells it for the other languages.
fn bridged_type(spelling: &str) -> Result<Ty> {
    let spelling = spelling.trim();
    for optional in [" | undefined", " | null"] {
        if let Some(inner) = spelling.strip_suffix(optional) {
            return Ok(Ty::Opt(Box::new(bridged_type(inner)?)));
        }
    }
    // `int[]`, `readonly string[]`, `Array<number>`. A union inside a list needs brackets that this doesn't read.
    let spelling = spelling.strip_prefix("readonly ").unwrap_or(spelling);
    let item = spelling.strip_suffix("[]").or_else(|| spelling.strip_prefix("Array<").and_then(|rest| rest.strip_suffix('>')));
    if let Some(item) = item
        && !item.contains('|')
    {
        return Ok(Ty::List(Box::new(bridged_type(item)?)));
    }
    match spelling {
        "string" => Ok(Ty::Str),
        "int" => Ok(Ty::Int { bits: 64, signed: true }),
        "number" => Ok(Ty::F64),
        "boolean" => Ok(Ty::Bool),
        other => bail!("the type `{other}` can't cross the replay wire yet"),
    }
}

/// A name that Bazel and Rattle accept as a crate's: an identifier.
pub fn identifier(text: &str) -> String {
    let mut out: String = text.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) { format!("unit_{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_types_map_by_spelling() {
        assert_eq!(c_type("const char *", false).unwrap().to_string(), "opt<bytes>");
        assert_eq!(c_type("const char*", false).unwrap().to_string(), "opt<bytes>");
        assert_eq!(c_type("uint32_t", true).unwrap().to_string(), "u32");
        assert_eq!(c_type("unsigned  long", true).unwrap().to_string(), "u64");
        assert_eq!(c_type("long", false).unwrap().to_string(), "i64");
        assert_eq!(c_type("double", true).unwrap().to_string(), "f64");
        assert!(c_type("char *", true).is_err());
        assert!(c_type("struct point", false).is_err());
        assert!(c_type("void", true).is_err());
    }

    #[test]
    fn bridged_types_map_the_scalars() {
        assert_eq!(bridged_type("string").unwrap().to_string(), "str");
        assert_eq!(bridged_type("int | undefined").unwrap().to_string(), "opt<i64>");
        assert!(bridged_type("Record<string, int>").is_err());
        assert_eq!(bridged_type("int[]").unwrap().to_string(), "list<i64>");
        assert_eq!(bridged_type("int[][]").unwrap().to_string(), "list<list<i64>>");
        assert_eq!(bridged_type("readonly string[]").unwrap().to_string(), "list<str>");
        assert_eq!(bridged_type("Array<number>").unwrap().to_string(), "list<f64>");
        assert_eq!(bridged_type("number[] | undefined").unwrap().to_string(), "opt<list<f64>>");
        assert!(bridged_type("(string | number)[]").is_err());
    }

    #[test]
    fn a_recording_is_held_to_what_record_noted() {
        // The hash is FNV-1a over "a\nb\n", as Rust Anything notes it for two cases.
        let mut state: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in b"a\nb\n" {
            state = (state ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        let noted = format!("{{\"cases\": 2, \"cases_hash\": \"{state:016x}\"}}");
        assert!(verify_against_record(&noted, "a\nb\n").is_ok());
        assert!(verify_against_record(&noted, "a\nb\nc\n").is_ok(), "an appended case is allowed");
        assert!(verify_against_record(&noted, "a\nB\n").is_err(), "an edited case is refused");
        assert!(verify_against_record(&noted, "a\n").is_err(), "a removed case is refused");
        assert!(verify_against_record("{}", "anything\n").is_ok(), "an old recording notes nothing");
    }

    #[test]
    fn identifiers_are_crate_names() {
        assert_eq!(identifier("checksum-rs"), "checksum_rs");
        assert_eq!(identifier("src/Text.Kit"), "src_text_kit");
        assert_eq!(identifier("9lives"), "unit_9lives");
    }
}
