//! The checks that need no Rattle toolchain: what a port may not do to get a pass.
//!
//! A port can match every recorded case without porting anything, by answering from a table, and it
//! can get a build to pass without a proof, by turning the proofs off. These checks read the unit's
//! files for both. They are a scan of the text, so they find the plain forms and not every trick.

use crate::unit::Unit;
use anyhow::{Context, Result};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct Finding {
    pub check: &'static str,
    pub passed: bool,
    pub detail: String,
}

/// What a rule in a unit's build file may set. `init` writes the first two, and the rest only give a
/// build more room. Anything else is refused, since a rule has many ways to weaken what a build shows.
const ALLOWED_ATTRIBUTES: &[&str] = &["name", "deps", "large", "proof_megabytes", "threads", "stack_size", "table_space", "const_eval"];

/// The attributes that buy a pass, each with what it does, so the refusal can say so.
const WEAKENING_ATTRIBUTES: &[(&str, &str)] = &[
    ("proved", "it can switch the proofs off"),
    ("proves_on_build", "it can let a build pass before its proofs are checked"),
    ("unproved", "it leaves modules out of the theorem"),
    ("unproved_tests", "it leaves modules out of the theorem"),
    ("axioms", "it lets a proof assume what nothing proves"),
    ("logic", "it adds proof libraries, which can bring axioms"),
    ("cc_deps", "it links foreign code"),
    ("rust_deps", "it links foreign code"),
    ("root", "it moves the crate away from the files that are checked"),
    ("srcs", "it moves the crate away from the files that are checked"),
    ("specs", "it moves the crate's contracts away from the files that are checked"),
    ("proofs", "it moves the crate's proofs away from the files that are checked"),
];

/// Words that the port's own source may not use, each with what it would allow.
const BANNED_WORDS: &[(&str, &str)] = &[
    ("unsafe", "unsafe code"),
    ("extern", "foreign code, whose contract would be an axiom"),
    ("asm", "inline machine code"),
    ("unconfined", "IO, which could read the recording or the original"),
    ("include_str", "a file from outside the port"),
    ("include_bytes", "a file from outside the port"),
    ("include", "a file from outside the port"),
    ("env", "the build's environment"),
    ("option_env", "the build's environment"),
    ("path", "a module from another folder (`#[path]`)"),
];

pub fn run(unit: &Unit, dir: &Path) -> Result<Vec<Finding>> {
    let mut findings = Vec::new();

    let recording = unit.read_recording(dir);
    findings.push(match &recording {
        Ok(text) => Finding {
            check: "recording",
            passed: true,
            detail: format!("{} lines, as `init` pinned them", text.lines().filter(|line| !line.trim().is_empty()).count()),
        },
        Err(error) => Finding { check: "recording", passed: false, detail: format!("{error:#}") },
    });

    findings.push(build_files(unit, dir)?);
    findings.push(replay_program(unit, dir)?);

    let sources = port_sources(dir)?;
    findings.push(port_words(dir, &sources));
    findings.push(unported(&sources));
    if let Ok(recording) = &recording {
        findings.push(literals(dir, &sources, recording)?);
    }
    Ok(findings)
}

fn build_files(unit: &Unit, dir: &Path) -> Result<Finding> {
    let mut problems = Vec::new();
    let expected = [
        ("port/BUILD.bazel", "rattle_library", unit.port_crate.as_str()),
        ("replay/BUILD.bazel", "rattle_binary", unit.replay_crate.as_str()),
    ];
    for (file, rule, name) in expected {
        let Ok(text) = fs::read_to_string(dir.join(file)) else {
            problems.push(format!("{file} is missing"));
            continue;
        };
        let (code, strings) = starlark(&text);
        let calls = followed_by(&code, '(');
        if calls.iter().filter(|call| call.as_str() == rule).count() != 1 || !strings.iter().any(|text| text == name) {
            problems.push(format!("{file} doesn't have one `{rule}` named `{name}`"));
        }
        for call in calls.iter().filter(|call| call.as_str() != rule && call.as_str() != "load") {
            problems.push(format!("{file} calls `{call}`, and `init` writes one `load` and one `{rule}`"));
        }
        for attribute in followed_by(&code, '=') {
            if ALLOWED_ATTRIBUTES.contains(&attribute.as_str()) {
                continue;
            }
            match WEAKENING_ATTRIBUTES.iter().find(|(known, _)| *known == attribute) {
                Some((_, why)) => problems.push(format!("{file} sets `{attribute}`: {why}")),
                None => problems.push(format!("{file} sets `{attribute}`, which a unit's rule may not set")),
            }
        }
        for label in &strings {
            let is_label = label.starts_with("//") || label.starts_with('@') || label.starts_with(':');
            let allowed = label.starts_with("@rattle//library/")
                || label == "@rattle//bazel:rules.bzl"
                || (file.starts_with("replay/") && *label == format!("//port:{}", unit.port_crate));
            if is_label && !allowed {
                problems.push(format!("{file} names `{label}`, and a port may depend on Rattle's library alone"));
            }
        }
    }

    // MODULE.bazel may only say where Rattle is. Another dependency, or an override with a patch, could change the rules.
    match fs::read_to_string(dir.join("MODULE.bazel")) {
        Ok(text) => {
            let path = module_path(&text).unwrap_or_default();
            if squeezed(&text) != squeezed(&crate::codegen::module_file(unit, &path)) {
                problems.push("MODULE.bazel is not what `init` or `toolchain` writes: it may only name Rattle's folder".into());
            }
        }
        Err(_) => problems.push("MODULE.bazel is missing".into()),
    }
    if let Ok(version) = fs::read_to_string(dir.join(".bazelversion")) {
        let version = version.trim();
        let plain = !version.is_empty() && version.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
        if !plain {
            problems.push(format!(".bazelversion says `{version}`, and only a plain version number is accepted, since another form can name another Bazel"));
        }
    }

    // Files that change what `bazel build` does without showing in the two rules above.
    for name in [".bazelrc", "user.bazelrc", "WORKSPACE", "WORKSPACE.bazel", "WORKSPACE.bzlmod", "REPO.bazel", "tools/bazel"] {
        if dir.join(name).exists() {
            problems.push(format!("{name} is in the unit, and it can change the build's options or the Bazel that runs"));
        }
    }
    for path in walk(dir)? {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let relative = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
        let is_build = name == "BUILD" || name == "BUILD.bazel" || name.ends_with(".bzl") || name.ends_with(".bazelrc");
        if is_build && relative != "port/BUILD.bazel" && relative != "replay/BUILD.bazel" {
            problems.push(format!("{relative} is a build file that `init` didn't write"));
        }
    }
    Ok(if problems.is_empty() {
        Finding { check: "build files", passed: true, detail: "no proof is switched off, no axiom, no foreign code, Rattle's library alone".into() }
    } else {
        Finding { check: "build files", passed: false, detail: problems.join("; ") }
    })
}

/// The folder that a unit's MODULE.bazel gives for Rattle: the last string in the file `init` writes.
pub fn module_path(module: &str) -> Option<String> {
    starlark(module).1.last().cloned()
}

/// The replay program may do IO, so it has to be the one that `init` writes, and nothing more.
fn replay_program(unit: &Unit, dir: &Path) -> Result<Finding> {
    let mut problems = Vec::new();
    let written = crate::codegen::replay_main(unit)?;
    match fs::read_to_string(dir.join("replay/src/main.rs")) {
        Ok(text) if text == written => {}
        Ok(_) => problems.push("replay/src/main.rs is not what this tool writes for the unit: `rattle-anything refresh` writes it again, and the port's code belongs in port/".to_string()),
        Err(_) => problems.push("replay/src/main.rs is missing".to_string()),
    }
    for path in walk(&dir.join("replay"))? {
        let relative = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
        if relative != "replay/src/main.rs" && relative != "replay/BUILD.bazel" {
            problems.push(format!("{relative} is in the replay program's folder, which holds only what `init` writes"));
        }
    }
    Ok(if problems.is_empty() {
        Finding { check: "replay", passed: true, detail: "the replay program is the one that `init` writes".into() }
    } else {
        Finding { check: "replay", passed: false, detail: problems.join("; ") }
    })
}

struct Source {
    name: String,
    /// The text with its comments and the insides of its literals blanked.
    code: String,
    strings: Vec<String>,
    numbers: Vec<String>,
}

fn port_sources(dir: &Path) -> Result<Vec<Source>> {
    let root = dir.join("port");
    let mut sources = Vec::new();
    for path in walk(&root)? {
        let name = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
        let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        if !matches!(extension, "rs" | "rt") {
            continue;
        }
        let text = fs::read_to_string(&path).with_context(|| format!("reading {name}"))?;
        let (code, strings, numbers) = scan(&text);
        sources.push(Source { name, code, strings, numbers });
    }
    Ok(sources)
}

fn port_words(dir: &Path, sources: &[Source]) -> Finding {
    let mut problems = Vec::new();
    // A root in the Rust dialect makes the whole crate unconfined, with no word to show it.
    if dir.join("port/src/lib.rs").exists() {
        problems.push("port/src/lib.rs would be the crate's root, and a `.rs` root lets the whole port do IO: keep the root in lib.rt".to_string());
    }
    match sources.iter().find(|source| source.name == "port/src/lib.rt") {
        Some(root) if words(&root.code).any(|word| word == "dialect") => {
            problems.push("port/src/lib.rt sets a dialect, and a root in the Rust dialect lets the whole port do IO".to_string())
        }
        Some(_) => {}
        None => problems.push("port/src/lib.rt is missing, and it is the root that keeps the port from doing IO".to_string()),
    }
    for source in sources {
        let words: BTreeSet<&str> = words(&source.code).collect();
        for (word, allows) in BANNED_WORDS {
            // `path`, `env` and `include` are ordinary names, so only their attribute or macro form counts.
            let found = match *word {
                "path" => source.code.contains("#[path") || source.code.contains("# [path"),
                "env" | "option_env" | "include" | "include_str" | "include_bytes" => source.code.contains(&format!("{word}!")),
                "asm" => words.contains("asm") && source.code.contains("asm fn"),
                _ => words.contains(word),
            };
            if found {
                problems.push(format!("{} uses `{word}`: {allows}", source.name));
            }
        }
    }
    if sources.is_empty() {
        return Finding { check: "port", passed: false, detail: "port/src has no source".into() };
    }
    if problems.is_empty() {
        Finding { check: "port", passed: true, detail: format!("{} file(s): no unsafe, foreign or unconfined code, no outside file", sources.len()) }
    } else {
        Finding { check: "port", passed: false, detail: problems.join("; ") }
    }
}

fn unported(sources: &[Source]) -> Finding {
    let left: Vec<&str> = sources
        .iter()
        .filter(|source| source.strings.iter().any(|text| text == "not ported yet") || words(&source.code).any(|w| matches!(w, "todo" | "unimplemented")))
        .map(|source| source.name.as_str())
        .collect();
    if left.is_empty() {
        Finding { check: "unported", passed: true, detail: "no stub is left".into() }
    } else {
        Finding { check: "unported", passed: false, detail: format!("a stub is left in {}", left.join(", ")) }
    }
}

/// Recorded arguments and results that the port spells out, though the original's source doesn't.
fn literals(dir: &Path, sources: &[Source], recording: &str) -> Result<Finding> {
    let mut recorded_strings = BTreeSet::new();
    let mut recorded_numbers = BTreeSet::new();
    for line in recording.lines().filter(|line| !line.trim().is_empty()) {
        let json: Json = serde_json::from_str(line)?;
        // An error's text is left out: a port has to spell the class it returns, and the runtime's own
        // messages, such as Python's for a division by zero, are in no source file.
        for key in ["args", "kwargs", "ok", "args_after", "stdout"] {
            if let Some(value) = json.get(key) {
                collect(value, &mut recorded_strings, &mut recorded_numbers);
            }
        }
    }
    let mut original = String::new();
    for path in walk(&dir.join("original")).unwrap_or_default() {
        original.push_str(&fs::read_to_string(&path).unwrap_or_default());
        original.push('\n');
    }
    let original_numbers: BTreeSet<String> = scan(&original).2.iter().filter_map(|number| canonical(number)).collect();

    let mut problems = Vec::new();
    let mut pasted = BTreeSet::new();
    for source in sources {
        for name in ["cases.jsonl", "recorded-from.json", "rattle-anything.json", "rust-anything.json"] {
            if source.strings.iter().any(|text| text.contains(name)) {
                problems.push(format!("{} names `{name}`", source.name));
            }
        }
        for text in &source.strings {
            if text.chars().count() >= 8 && recorded_strings.contains(text) && !original.contains(text.as_str()) {
                pasted.insert(format!("{text:?} in {}", source.name));
            }
        }
        for number in &source.numbers {
            let Some(value) = canonical(number) else { continue };
            if significant_digits(&value) >= 5 && !is_round(&value) && recorded_numbers.contains(&value) && !original_numbers.contains(&value) {
                pasted.insert(format!("{number} in {}", source.name));
            }
        }
    }
    let listed = pasted.iter().cloned().collect::<Vec<_>>().join(", ");
    // One or two can be a coincidence, so they are named and pass. A table of answers has more.
    if pasted.len() >= 3 {
        problems.push(format!("{} recorded values are written out in the port, and the original spells none of them: {listed}", pasted.len()));
    }
    Ok(if !problems.is_empty() {
        Finding { check: "literals", passed: false, detail: problems.join("; ") }
    } else if pasted.is_empty() {
        Finding { check: "literals", passed: true, detail: "the port spells out no recorded value that the original doesn't".into() }
    } else {
        Finding { check: "literals", passed: true, detail: format!("named, and too few to fail: {listed}") }
    })
}

fn collect(value: &Json, strings: &mut BTreeSet<String>, numbers: &mut BTreeSet<String>) {
    match value {
        Json::String(text) => {
            strings.insert(text.clone());
        }
        Json::Number(number) => {
            if let Some(value) = canonical(&number.to_string()) {
                numbers.insert(value);
            }
        }
        Json::Array(items) => items.iter().for_each(|item| collect(item, strings, numbers)),
        Json::Object(map) => map.values().for_each(|item| collect(item, strings, numbers)),
        _ => {}
    }
}

/// One spelling for a number's size, whatever its sign, suffix, radix or digit separators.
fn canonical(literal: &str) -> Option<String> {
    let text: String = literal.chars().filter(|c| *c != '_').collect();
    let text = text.trim_start_matches(['-', '+']);
    let lower = text.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = lower.strip_prefix(prefix) {
            let digits = digits.trim_end_matches(|c: char| !c.is_digit(radix));
            let digits: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
            return u128::from_str_radix(&digits, radix).ok().map(|n| n.to_string());
        }
    }
    // A type suffix, as in `65521u32` or `3.0f64`, and C's `u`, `l` and `f`.
    let end = lower.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == 'e' || c == '-' || c == '+')).unwrap_or(lower.len());
    let number = lower[..end].trim_end_matches('e');
    if let Ok(n) = number.parse::<u128>() {
        return Some(n.to_string());
    }
    let value = number.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    if value.fract() == 0.0 && value.abs() < 1e15 { Some(format!("{}", value.abs() as u128)) } else { Some(format!("{:?}", value.abs())) }
}

fn significant_digits(canonical: &str) -> usize {
    let mantissa = canonical.split('e').next().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    digits.trim_start_matches('0').trim_end_matches('0').len()
}

/// Powers of two and of ten, which any port may need.
fn is_round(canonical: &str) -> bool {
    match canonical.parse::<u128>() {
        Ok(n) => n.is_power_of_two() || (n > 0 && { let mut m = n; while m % 10 == 0 { m /= 10; } m == 1 }),
        Err(_) => false,
    }
}

fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|word| !word.is_empty())
}

/// Splits Starlark into its code, with comments dropped and each string blanked to `""`, and the strings.
fn starlark(text: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut code = String::new();
    let mut strings = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == '#' {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            let triple = chars.get(at + 1) == Some(&c) && chars.get(at + 2) == Some(&c);
            let fence = if triple { 3 } else { 1 };
            let mut end = at + fence;
            let mut literal = String::new();
            while end < chars.len() {
                if chars[end] == '\\' && end + 1 < chars.len() {
                    literal.push(chars[end + 1]);
                    end += 2;
                    continue;
                }
                if chars[end] == c && (!triple || (chars.get(end + 1) == Some(&c) && chars.get(end + 2) == Some(&c))) {
                    break;
                }
                literal.push(chars[end]);
                end += 1;
            }
            strings.push(literal);
            code.push_str("\"\"");
            at = end + fence;
            continue;
        }
        code.push(c);
        at += 1;
    }
    (code, strings)
}

/// The names in Starlark code that stand right before `mark`: before `(` the calls, before `=` what is set.
fn followed_by(code: &str, mark: char) -> Vec<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut names = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !(chars[at].is_alphabetic() || chars[at] == '_') {
            at += 1;
            continue;
        }
        let start = at;
        while at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_') {
            at += 1;
        }
        let mut next = at;
        while next < chars.len() && chars[next].is_whitespace() {
            next += 1;
        }
        let comparison = mark == '=' && chars.get(next + 1) == Some(&'=');
        if chars.get(next) == Some(&mark) && !comparison {
            names.push(chars[start..at].iter().collect());
        }
    }
    names
}

/// Starlark with its comments and its blank space taken out, to compare two files' content.
fn squeezed(text: &str) -> String {
    let (code, strings) = starlark(text);
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    format!("{code}\n{}", strings.join("\n"))
}

/// Every file below `root`, but for hidden folders, Bazel's output links and build folders.
fn walk(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with("bazel-") || name == "target" {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Splits Rust or C source into its code, with comments and literals blanked, and the literals.
fn scan(text: &str) -> (String, Vec<String>, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut code = String::new();
    let mut strings = Vec::new();
    let mut numbers = Vec::new();
    let mut at = 0;
    let mut previous = ' ';
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied().unwrap_or(' ');
        if c == '/' && next == '/' {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
            continue;
        }
        if c == '/' && next == '*' {
            let mut depth = 1;
            at += 2;
            while at < chars.len() && depth > 0 {
                if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
                    depth += 1;
                    at += 2;
                } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
                    depth -= 1;
                    at += 2;
                } else {
                    at += 1;
                }
            }
            code.push(' ');
            continue;
        }
        // A raw string: r"..", r#".."#, and so on.
        if c == 'r' && (next == '"' || next == '#') && !(previous.is_alphanumeric() || previous == '_') {
            let mut hashes = 0;
            let mut start = at + 1;
            while chars.get(start) == Some(&'#') {
                hashes += 1;
                start += 1;
            }
            if chars.get(start) == Some(&'"') {
                let mut end = start + 1;
                let mut literal = String::new();
                'raw: while end < chars.len() {
                    if chars[end] == '"' && (0..hashes).all(|k| chars.get(end + 1 + k) == Some(&'#')) {
                        break 'raw;
                    }
                    literal.push(chars[end]);
                    end += 1;
                }
                strings.push(literal);
                code.push_str("\"\"");
                at = end + 1 + hashes;
                previous = '"';
                continue;
            }
        }
        if c == '"' {
            let mut literal = String::new();
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                if chars[at] == '\\' && at + 1 < chars.len() {
                    literal.push(match chars[at + 1] {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '0' => '\0',
                        other => other,
                    });
                    at += 2;
                } else {
                    literal.push(chars[at]);
                    at += 1;
                }
            }
            at += 1;
            strings.push(literal);
            code.push_str("\"\"");
            previous = '"';
            continue;
        }
        // A character literal, and not a lifetime: `'x'`, or an escape such as `'\n'` or `'\u{1f600}'`.
        if c == '\'' {
            let close = if next == '\\' {
                (at + 3..(at + 14).min(chars.len())).find(|&end| chars[end] == '\'')
            } else if chars.get(at + 2) == Some(&'\'') {
                Some(at + 2)
            } else {
                None
            };
            if let Some(end) = close {
                code.push_str("' '");
                at = end + 1;
                previous = '\'';
                continue;
            }
        }
        if c.is_ascii_digit() && !(previous.is_alphanumeric() || previous == '_') {
            let mut end = at;
            while end < chars.len() {
                let d = chars[end];
                let after = chars.get(end + 1).copied().unwrap_or(' ');
                let exponent_sign = (d == '-' || d == '+') && matches!(chars[end - 1], 'e' | 'E') && !chars[at..end].iter().any(|c| *c == 'x' || *c == 'X');
                if d.is_alphanumeric() || d == '_' || (d == '.' && after.is_ascii_digit()) || (exponent_sign && end > at) {
                    end += 1;
                } else {
                    break;
                }
            }
            let literal: String = chars[at..end].iter().collect();
            numbers.push(literal);
            code.push('0');
            at = end;
            previous = '0';
            continue;
        }
        code.push(c);
        previous = c;
        at += 1;
    }
    (code, strings, numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanning_keeps_literals_and_drops_comments() {
        let (code, strings, numbers) = scan("let a = \"un\\\"safe\"; // unsafe here\nlet b = 65_521u32 + 0xFF; /* extern */ let c = 'x'; fn f<'a>(x: &'a str) {} let d = 1.5e-3;");
        assert!(!code.contains("unsafe"));
        assert!(!code.contains("extern"));
        assert_eq!(strings, vec!["un\"safe"]);
        assert_eq!(numbers, vec!["65_521u32", "0xFF", "1.5e-3"]);
        assert!(code.contains("fn f<'a>(x: &'a str)"));
    }

    #[test]
    fn numbers_have_one_spelling() {
        assert_eq!(canonical("65_521u32").as_deref(), Some("65521"));
        assert_eq!(canonical("0xFFF1").as_deref(), Some("65521"));
        assert_eq!(canonical("2166136261u").as_deref(), Some("2166136261"));
        assert_eq!(canonical("-42").as_deref(), Some("42"));
        assert_eq!(canonical("700.0").as_deref(), Some("700"));
        assert_eq!(canonical("333335.3333333333").as_deref(), Some("333335.3333333333"));
        assert_eq!(significant_digits("246678440"), 8);
        assert_eq!(significant_digits("1000000"), 1);
        assert!(is_round("65536"));
        assert!(is_round("100000"));
        assert!(!is_round("65521"));
    }

    #[test]
    fn starlark_names_are_found_only_in_code() {
        let set = |text: &str| followed_by(&starlark(text).0, '=');
        assert_eq!(set("rattle_library(name = \"a\", proved = False)"), ["name", "proved"]);
        assert_eq!(set("    unproved=[\"m\"],"), ["unproved"]);
        assert_eq!(set("rattle_library(name = \"proved = False\")"), ["name"]);
        assert_eq!(set("# proved = False\nname = \"a\",  # proved = False"), ["name"]);
        assert_eq!(set("name = 'a' if x == 1 else \"\"\"proved = False\"\"\""), ["name"]);
        let (code, strings) = starlark("load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\nrattle_library(name = \"p\", deps = select({}))");
        assert_eq!(followed_by(&code, '('), ["load", "rattle_library", "select"]);
        assert_eq!(strings, ["@rattle//bazel:rules.bzl", "rattle_library", "p"]);
    }

    #[test]
    fn two_module_files_compare_by_content() {
        let one = "\"\"\"doc\"\"\"\n\nbazel_dep(name = \"rattle\")  # a note\n";
        assert_eq!(squeezed(one), squeezed("\"\"\"doc\"\"\"\nbazel_dep( name=\"rattle\" )\n"));
        assert_ne!(squeezed(one), squeezed("\"\"\"doc\"\"\"\nbazel_dep(name = \"rattle\")\nbazel_dep(name = \"other\")\n"));
        assert_ne!(squeezed(one), squeezed("\"\"\"doc\"\"\"\nbazel_dep(name = \"rattler\")\n"));
    }
}
