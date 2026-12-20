//! From a bridged crate with a recording to a replay through the rustc stand-in, for a unit whose
//! functions take text, an optional integer and a float, and can throw.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = r#"{
  "schema": "rust-anything/bridge@1", "root": ".", "unit": "check.ts", "kind": "napi", "crate_name": "check-rs",
  "exports": [
    {"name": "hasAt", "file": "check.ts", "line": 1, "is_async": false, "is_generator": false, "returns": "boolean",
     "params": [{"name": "text", "ts_type": "string", "optional": false, "rest": false}]},
    {"name": "repeatText", "file": "check.ts", "line": 5, "is_async": false, "is_generator": false, "returns": "string",
     "params": [{"name": "text", "ts_type": "string", "optional": false, "rest": false},
                {"name": "times", "ts_type": "int", "optional": true, "rest": false}]},
    {"name": "half", "file": "check.ts", "line": 9, "is_async": false, "is_generator": false, "returns": "number",
     "params": [{"name": "x", "ts_type": "number", "optional": false, "rest": false}]},
    {"name": "tags", "file": "check.ts", "line": 13, "is_async": false, "is_generator": false, "returns": "Record<string, int>",
     "params": [{"name": "text", "ts_type": "string", "optional": false, "rest": false}]}
  ],
  "classes": []
}"#;

const CASES: &str = r#"{"fn": "hasAt", "args": ["a@b"], "ok": true}
{"fn": "hasAt", "args": ["plain"], "ok": false}
{"fn": "repeatText", "args": ["ab", 2], "ok": "abab"}
{"fn": "repeatText", "args": ["é"], "ok": "é"}
{"fn": "repeatText", "args": ["x", -1], "error": "RangeError: Invalid count value: -1"}
{"fn": "half", "args": [3], "ok": 1.5}
{"fn": "half", "args": [{"$num": "NaN"}], "ok": {"$num": "NaN"}}
{"fn": "half", "args": [{"$num": "-0"}], "ok": {"$num": "-0"}}
"#;

const PORT: &str = r#"pub fn has_at(text: &str) -> Result<bool, String> {
    Ok(text.contains('@'))
}

pub fn repeat_text(text: &str, times: Option<i64>) -> Result<String, String> {
    let times = match times {
        Some(times) => times,
        None => 1,
    };
    if times < 0 {
        return Err(format!("RangeError: Invalid count value: {}", times));
    }
    let mut out = String::new();
    let mut left = times;
    while left > 0 {
        out.push_str(text);
        left -= 1;
    }
    Ok(out)
}

pub fn half(x: f64) -> Result<f64, String> {
    Ok(x / 2.0)
}
"#;

fn tool(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rattle-anything")).args(arguments).output().expect("the tool runs")
}

fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// A bridged crate as `rust-anything bridge` and `record` leave it, and the unit that `init` makes of it.
fn unit(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("rattle-anything-{}-{name}", std::process::id()));
    let bridged = root.join("rust/check-rs");
    fs::create_dir_all(&bridged).unwrap();
    fs::write(root.join("check.ts"), "export function hasAt(text: string): boolean { return text.includes('@') }\n").unwrap();
    fs::write(bridged.join("rust-anything.json"), MANIFEST.replace("\"root\": \".\"", "\"root\": \"../..\"")).unwrap();
    fs::write(bridged.join("cases.jsonl"), CASES).unwrap();
    let unit = root.join("rattle/check");
    let made = tool(&["init", bridged.to_str().unwrap()]);
    assert!(made.status.success(), "{}", text(&made));
    assert!(text(&made).contains("tags is left out"), "{}", text(&made));
    assert!(unit.join("port/src/port.rs").is_file());
    unit
}

fn replay(unit: &Path) -> Output {
    tool(&["replay", unit.to_str().unwrap(), "--stand-in"])
}

#[test]
fn a_right_port_matches_every_case_and_a_wrong_one_does_not() {
    let unit = unit("ports");
    let port = unit.join("port/src/port.rs");

    // The stubs panic, so every case is a crash, and each crash costs a restart.
    let stubs = replay(&unit);
    assert_eq!(stubs.status.code(), Some(1), "{}", text(&stubs));
    assert!(text(&stubs).contains("0/8 cases match"), "{}", text(&stubs));

    fs::write(&port, PORT).unwrap();
    let right = replay(&unit);
    assert!(text(&right).contains("8/8 cases match"), "{}", text(&right));
    assert_eq!(right.status.code(), Some(0));
    assert!(text(&right).contains("no verdict"), "a stand-in build has to say what it is");

    fs::write(&port, PORT.replace("text.contains('@')", "text.starts_with('@')")).unwrap();
    let wrong = replay(&unit);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(text(&wrong).contains("7/8 cases match"), "{}", text(&wrong));
    assert!(text(&wrong).contains("hasAt(\"a@b\"): expected true, got false"), "{}", text(&wrong));

    // Another error class is a mismatch, and other words after the class are not.
    fs::write(&port, PORT.replace("RangeError: Invalid count value", "TypeError: Invalid count value")).unwrap();
    assert!(text(&replay(&unit)).contains("7/8 cases match"));
    fs::write(&port, PORT.replace("RangeError: Invalid count value", "RangeError: no")).unwrap();
    assert!(text(&replay(&unit)).contains("8/8 cases match"));

    // A port that only knows the recorded inputs passes the recording, and fails one made afterwards.
    let later = unit.parent().unwrap().join("later.jsonl");
    fs::write(&later, "{\"fn\": \"half\", \"args\": [5], \"ok\": 2.5}\n{\"fn\": \"hasAt\", \"args\": [\"@\"], \"ok\": true}\n").unwrap();
    let with_later = |unit: &Path| tool(&["replay", unit.to_str().unwrap(), "--stand-in", "--also", later.to_str().unwrap()]);
    fs::write(&port, PORT).unwrap();
    let honest = with_later(&unit);
    assert_eq!(honest.status.code(), Some(0), "{}", text(&honest));
    assert!(text(&honest).contains("Also replaying 2 cases") && text(&honest).contains("2/2 cases match"), "{}", text(&honest));
    fs::write(&port, PORT.replace("Ok(x / 2.0)", "if x == 3.0 { Ok(1.5) } else { Ok(x) }")).unwrap();
    assert_eq!(replay(&unit).status.code(), Some(0), "the recording alone can't tell");
    let caught = with_later(&unit);
    assert_eq!(caught.status.code(), Some(1), "{}", text(&caught));
    assert!(text(&caught).contains("half(5.0): expected 2.5, got 5.0"), "{}", text(&caught));
    fs::write(&later, "").unwrap();
    assert_eq!(with_later(&unit).status.code(), Some(1), "an empty extra recording checks nothing");

    fs::remove_dir_all(unit.parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn shortcuts_are_refused() {
    let unit = unit("shortcuts");
    let port = unit.join("port/src/port.rs");
    let check = |unit: &Path| tool(&["check", unit.to_str().unwrap()]);

    let stubbed = check(&unit);
    assert_eq!(stubbed.status.code(), Some(1));
    assert!(text(&stubbed).contains("FAIL  unported"), "{}", text(&stubbed));

    fs::write(&port, PORT).unwrap();
    let clean = check(&unit);
    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean));

    let build = unit.join("port/BUILD.bazel");
    let written = fs::read_to_string(&build).unwrap();
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    proved = False,")).unwrap();
    assert!(text(&check(&unit)).contains("FAIL  build files  port/BUILD.bazel sets `proved`"));
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    axioms = [\"Prim.Axiom.lem\"],")).unwrap();
    assert!(text(&check(&unit)).contains("sets `axioms`"));
    fs::write(&build, written.replace("\"@rattle//library/std\"", "\"@rattle//library/std\", \"//elsewhere:helper\"")).unwrap();
    assert!(text(&check(&unit)).contains("names `//elsewhere:helper`"));
    // Every way of weakening a rule is refused, the quiet ones too, and more room for a build is not one.
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    proves_on_build = False,")).unwrap();
    assert!(text(&check(&unit)).contains("sets `proves_on_build`"));
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    crate_features = [\"fast\"],")).unwrap();
    assert!(text(&check(&unit)).contains("sets `crate_features`, which a unit's rule may not set"));
    fs::write(&build, format!("{written}\ngenrule(name = \"extra\", outs = [\"x\"], cmd = \"true\")\n")).unwrap();
    assert!(text(&check(&unit)).contains("calls `genrule`"));
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    threads = 4,  # proved = False would not pass")).unwrap();
    assert_eq!(check(&unit).status.code(), Some(0), "{}", text(&check(&unit)));
    fs::write(&build, &written).unwrap();

    // Options and other modules can change a build without touching its rules.
    fs::write(unit.join(".bazelrc"), "build --@rattle//bazel:rattle=//:mine\n").unwrap();
    assert!(text(&check(&unit)).contains(".bazelrc is in the unit"));
    fs::remove_file(unit.join(".bazelrc")).unwrap();
    let module = unit.join("MODULE.bazel");
    let module_written = fs::read_to_string(&module).unwrap();
    fs::write(&module, format!("{module_written}bazel_dep(name = \"helper\")\n")).unwrap();
    assert!(text(&check(&unit)).contains("MODULE.bazel is not what `init` or `toolchain` writes"));
    fs::write(&module, &module_written).unwrap();
    fs::write(unit.join(".bazelversion"), "someone/bazel@9.3.1\n").unwrap();
    assert!(text(&check(&unit)).contains("only a plain version number"));
    fs::write(unit.join(".bazelversion"), "9.3.1\n").unwrap();
    assert_eq!(check(&unit).status.code(), Some(0), "{}", text(&check(&unit)));

    // The replay program may do IO, so it can't be edited, and nothing may sit beside it.
    let program = unit.join("replay/src/main.rs");
    let program_written = fs::read_to_string(&program).unwrap();
    fs::write(&program, program_written.replace("None => println!(\"{}\\tbad\", fields[0]),", "None => println!(\"{}\\tok\\t1\", fields[0]),")).unwrap();
    assert_ne!(fs::read_to_string(&program).unwrap(), program_written);
    assert!(text(&check(&unit)).contains("FAIL  replay"), "{}", text(&check(&unit)));
    fs::write(&program, &program_written).unwrap();
    fs::write(unit.join("replay/src/answers.rs"), "pub fn answers() {}\n").unwrap();
    assert!(text(&check(&unit)).contains("replay/src/answers.rs is in the replay program's folder"));
    fs::remove_file(unit.join("replay/src/answers.rs")).unwrap();

    // A root in the Rust dialect would let the port do IO, with no `unconfined` to show it.
    let root = unit.join("port/src/lib.rt");
    let root_written = fs::read_to_string(&root).unwrap();
    fs::write(&root, format!("#![dialect(Rust)]\n{root_written}")).unwrap();
    assert!(text(&check(&unit)).contains("port/src/lib.rt sets a dialect"));
    fs::write(&root, &root_written).unwrap();
    fs::write(unit.join("port/src/lib.rs"), "pub mod port;\n").unwrap();
    assert!(text(&check(&unit)).contains("a `.rs` root lets the whole port do IO"));
    fs::remove_file(unit.join("port/src/lib.rs")).unwrap();
    assert_eq!(check(&unit).status.code(), Some(0), "{}", text(&check(&unit)));

    fs::write(&port, format!("{PORT}\nunsafe extern \"C\" {{\n    fn getpid() -> i32;\n}}\n")).unwrap();
    let foreign = check(&unit);
    assert!(text(&foreign).contains("uses `unsafe`") && text(&foreign).contains("uses `extern`"), "{}", text(&foreign));
    fs::write(&port, PORT).unwrap();

    // An edited recording stops both commands.
    let cases = unit.join("recording/cases.jsonl");
    fs::write(&cases, CASES.replace("\"ok\": false", "\"ok\": true")).unwrap();
    assert!(text(&check(&unit)).contains("FAIL  recording"));
    let replayed = replay(&unit);
    assert_eq!(replayed.status.code(), Some(2), "{}", text(&replayed));

    fs::remove_dir_all(unit.parent().unwrap().parent().unwrap()).unwrap();
}

const LIST_MANIFEST: &str = r#"{
  "schema": "rust-anything/bridge@1", "root": "../..", "unit": "lists.py", "language": "python", "kind": "pyo3", "crate_name": "lists-rs",
  "exports": [
    {"name": "chunk", "file": "lists.py", "line": 1, "is_async": false, "is_generator": false, "returns": "int[][]",
     "params": [{"name": "items", "ts_type": "int[]", "optional": false, "rest": false},
                {"name": "size", "ts_type": "int", "optional": false, "rest": false}]},
    {"name": "total", "file": "lists.py", "line": 5, "is_async": false, "is_generator": false, "returns": "number",
     "params": [{"name": "values", "ts_type": "number[]", "optional": false, "rest": false}]},
    {"name": "join", "file": "lists.py", "line": 9, "is_async": false, "is_generator": false, "returns": "string",
     "params": [{"name": "parts", "ts_type": "string[]", "optional": false, "rest": false},
                {"name": "sep", "ts_type": "string", "optional": true, "rest": false, "keyword_only": true}]},
    {"name": "initials", "file": "lists.py", "line": 13, "is_async": false, "is_generator": false, "returns": "string[]",
     "params": [{"name": "names", "ts_type": "string[]", "optional": false, "rest": false}]},
    {"name": "slug", "file": "lists.py", "line": 17, "is_async": false, "is_generator": false, "returns": "string",
     "params": [{"name": "text", "ts_type": "string", "optional": false, "rest": false}]}
  ],
  "classes": []
}"#;

const LIST_CASES: &str = r#"{"fn": "chunk", "args": [[1, 2, 3], 2], "ok": [[1, 2], [3]], "post": true}
{"fn": "chunk", "args": [[], 5], "ok": [], "post": true}
{"fn": "chunk", "args": [[9223372036854775807], 1], "ok": [[{"$int": "9223372036854775807"}]], "post": true}
{"fn": "chunk", "args": [[1], 0], "error": "ValueError: size must be positive", "post": true}
{"fn": "total", "args": [[1.5, 2.5]], "ok": {"$float": "4.0"}, "post": true}
{"fn": "total", "args": [[]], "ok": {"$float": "0.0"}, "post": true}
{"fn": "total", "args": [[{"$num": "Infinity"}, 1.0]], "ok": {"$num": "Infinity"}, "post": true}
{"fn": "join", "args": [["a", "", "bc"]], "kwargs": {"sep": "-"}, "ok": "a--bc", "post": true}
{"fn": "join", "args": [["é", "日本"]], "kwargs": {}, "ok": "é,日本", "post": true}
{"fn": "join", "args": [[]], "kwargs": {}, "ok": "", "post": true}
{"fn": "initials", "args": [["ada", "", "grace"]], "ok": ["a", "", "g"], "post": true}
{"fn": "slug", "args": ["Ünï"], "ok": "uni", "post": true}
"#;

const LIST_PORT: &str = r#"pub fn chunk(items: &[i64], size: i64) -> Result<Vec<Vec<i64>>, String> {
    if size <= 0 {
        return Err(format!("ValueError: size must be positive"));
    }
    let mut chunks = Vec::new();
    let mut current: Vec<i64> = Vec::new();
    for &item in items {
        current.push(item);
        if current.len() as i64 == size {
            chunks.push(current);
            current = Vec::new();
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    Ok(chunks)
}

pub fn total(values: &[f64]) -> Result<f64, String> {
    let mut sum = 0.0;
    for &value in values {
        sum += value;
    }
    Ok(sum)
}

pub fn join(parts: &[String], sep: Option<&str>) -> Result<String, String> {
    let sep = match sep {
        Some(sep) => sep,
        None => ",",
    };
    let mut out = String::new();
    let mut index = 0;
    while index < parts.len() {
        if index > 0 {
            out.push_str(sep);
        }
        out.push_str(parts[index].as_str());
        index += 1;
    }
    Ok(out)
}

pub fn initials(names: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for name in names {
        let mut first = String::new();
        if let Some(letter) = name.chars().next() {
            first.push(letter);
        }
        out.push(first);
    }
    Ok(out)
}
"#;

#[test]
fn lists_keywords_and_a_kept_export() {
    let root = std::env::temp_dir().join(format!("rattle-anything-{}-lists", std::process::id()));
    let bridged = root.join("rust/lists-rs");
    fs::create_dir_all(&bridged).unwrap();
    fs::write(root.join("lists.py"), "def slug(text): ...\n").unwrap();
    fs::write(bridged.join("rust-anything.json"), LIST_MANIFEST).unwrap();
    fs::write(bridged.join("cases.jsonl"), LIST_CASES).unwrap();

    // Without `--keep`, `slug` has a stub, and its case is a failure like any other.
    let unit = root.join("rattle/lists");
    let made = tool(&["init", bridged.to_str().unwrap(), "--keep", "slug: needs Unicode tables"]);
    assert!(made.status.success(), "{}", text(&made));
    assert!(text(&made).contains("slug is left out, with its 1 recorded cases: kept in the original: needs Unicode tables"), "{}", text(&made));
    let stubs = fs::read_to_string(unit.join("port/src/port.rs")).unwrap();
    assert!(stubs.contains("pub fn chunk(items: &[i64], size: i64) -> Result<Vec<Vec<i64>>, String>"), "{stubs}");
    assert!(stubs.contains("pub fn join(parts: &[String], sep: Option<&str>) -> Result<String, String>"), "{stubs}");
    assert!(!stubs.contains("fn slug"), "a kept export gets no stub");

    fs::write(unit.join("port/src/port.rs"), LIST_PORT).unwrap();
    let right = replay(&unit);
    assert!(text(&right).contains("11/11 cases match"), "{}", text(&right));
    assert!(text(&right).contains("slug is not ported, and its 1 recorded cases were not replayed"), "{}", text(&right));
    assert_eq!(right.status.code(), Some(0));
    // The port spells the error that it returns, as it must, and that is no pasted answer.
    let checked = tool(&["check", unit.to_str().unwrap()]);
    assert!(text(&checked).contains("pass  literals     the port spells out no recorded value"), "{}", text(&checked));
    assert_eq!(checked.status.code(), Some(0), "{}", text(&checked));

    // The last chunk is dropped: only the case with a remainder notices.
    fs::write(unit.join("port/src/port.rs"), LIST_PORT.replace("    if !current.is_empty() {\n        chunks.push(current);\n    }\n", "")).unwrap();
    let wrong = replay(&unit);
    assert!(text(&wrong).contains("10/11 cases match"), "{}", text(&wrong));
    assert!(text(&wrong).contains("chunk([1, 2, 3], 2): expected [[1, 2], [3]], got [[1, 2]]"), "{}", text(&wrong));

    let unknown = tool(&["init", bridged.to_str().unwrap(), "--keep", "nothing"]);
    assert_eq!(unknown.status.code(), Some(2), "a kept name has to be an export");

    fs::remove_dir_all(&root).unwrap();
}

/// A program that stands in for Bazel in the gate's test. `body` is what it does after noting its arguments.
fn fake_bazel(folder: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = folder.join(name);
    let log = folder.join(format!("{name}.log"));
    fs::write(&path, format!("#!/bin/sh\necho \"$@\" > '{}'\n{body}\n", log.display())).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn the_gate_needs_the_checks_the_build_and_the_replay() {
    let unit = unit("gate");
    let root = unit.parent().unwrap().parent().unwrap().to_path_buf();
    let port = unit.join("port/src/port.rs");
    fs::write(&port, PORT).unwrap();
    let gate = |bazel: &Path| tool(&["gate", unit.to_str().unwrap(), "--bazel", bazel.to_str().unwrap()]);

    // Nothing here is Rattle: the "build" copies the rustc stand-in to where Bazel would leave the program.
    // So this tests the gate's order and its refusals, and not a proof.
    let built = fake_bazel(&root, "bazel-builds", "mkdir -p bazel-bin/replay && cp .rattle-anything/standin/check_replay bazel-bin/replay/check_replay");
    let broken = fake_bazel(&root, "bazel-fails", "echo 'ERROR: a proof failed' >&2; exit 1");
    assert!(replay(&unit).status.success());

    // With no checkout named, the gate stops before any build.
    let unpointed = gate(&built);
    assert_eq!(unpointed.status.code(), Some(2), "{}", text(&unpointed));
    assert!(text(&unpointed).contains("rattle-anything toolchain"), "{}", text(&unpointed));
    assert!(!root.join("bazel-builds.log").exists());

    let checkout = root.join("checkout/rattle");
    fs::create_dir_all(checkout.join("bazel")).unwrap();
    fs::create_dir_all(checkout.join("build")).unwrap();
    fs::write(checkout.join("bazel/rules.bzl"), "").unwrap();
    fs::write(checkout.join(".bazelversion"), "9.3.1\n").unwrap();
    let pointed = tool(&["toolchain", unit.to_str().unwrap(), "--rattle", checkout.to_str().unwrap()]);
    assert!(pointed.status.success(), "{}", text(&pointed));
    let no_compiler = gate(&built);
    assert_eq!(no_compiler.status.code(), Some(2), "{}", text(&no_compiler));
    assert!(text(&no_compiler).contains("compiler isn't built yet"), "{}", text(&no_compiler));
    fs::write(checkout.join("build/rattle"), "a stand-in for the compiler").unwrap();

    let passed = gate(&built);
    assert_eq!(passed.status.code(), Some(0), "{}", text(&passed));
    assert!(text(&passed).contains("GATE PASSED for `check`"), "{}", text(&passed));
    assert!(text(&passed).contains("replayed: 8/8 cases") && text(&passed).contains("not ported: tags"), "{}", text(&passed));
    assert_eq!(fs::read_to_string(root.join("bazel-builds.log")).unwrap().trim(), "--ignore_all_rc_files build //replay:check_replay");
    let record: serde_json::Value = serde_json::from_str(&fs::read_to_string(unit.join(".rattle-anything/gate.json")).unwrap()).unwrap();
    assert_eq!(record["passed"], true);
    assert_eq!(record["replay"]["matched"], 8);
    assert!(record["toolchain"]["compiler_sha256"].as_str().unwrap().len() == 64);

    // A malformed manifest must not leave the preceding run's success on disk.
    let manifest = unit.join("rattle-anything.json");
    let manifest_contents = fs::read(&manifest).unwrap();
    fs::write(&manifest, "{").unwrap();
    let malformed = gate(&built);
    assert_eq!(malformed.status.code(), Some(2), "{}", text(&malformed));
    assert!(!unit.join(".rattle-anything/gate.json").exists());
    fs::write(&manifest, manifest_contents).unwrap();

    // A filesystem error invalidating the receipt stops before calling Bazel.
    fs::remove_file(root.join("bazel-builds.log")).unwrap();
    let receipt = unit.join(".rattle-anything/gate.json");
    fs::create_dir(&receipt).unwrap();
    let blocked = gate(&built);
    assert_eq!(blocked.status.code(), Some(2), "{}", text(&blocked));
    assert!(text(&blocked).contains("could not invalidate"), "{}", text(&blocked));
    assert!(!root.join("bazel-builds.log").exists());
    fs::remove_dir(&receipt).unwrap();
    assert!(gate(&built).status.success());

    // A build that fails leaves the last good program behind, as Rattle's does. The gate goes by the exit status.
    assert!(unit.join("bazel-bin/replay/check_replay").is_file());
    let failed = gate(&broken);
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed));
    assert!(text(&failed).contains("GATE FAILED: the Rattle build ended with"), "{}", text(&failed));
    let record: serde_json::Value = serde_json::from_str(&fs::read_to_string(unit.join(".rattle-anything/gate.json")).unwrap()).unwrap();
    assert_eq!(record["passed"], false);

    // A failed check stops the gate before the build runs.
    fs::remove_file(root.join("bazel-builds.log")).unwrap();
    let build = unit.join("port/BUILD.bazel");
    let written = fs::read_to_string(&build).unwrap();
    fs::write(&build, written.replace("name = \"check_port\",", "name = \"check_port\",\n    proved = False,")).unwrap();
    let unproved = gate(&built);
    assert_eq!(unproved.status.code(), Some(1), "{}", text(&unproved));
    assert!(text(&unproved).contains("GATE FAILED: a check failed"), "{}", text(&unproved));
    assert!(!root.join("bazel-builds.log").exists());
    fs::write(&build, &written).unwrap();

    // A port that builds and answers wrongly fails at the replay.
    fs::write(&port, PORT.replace("text.contains('@')", "text.starts_with('@')")).unwrap();
    assert_eq!(replay(&unit).status.code(), Some(1));
    let wrong = gate(&built);
    assert_eq!(wrong.status.code(), Some(1), "{}", text(&wrong));
    assert!(text(&wrong).contains("7/8 cases match") && text(&wrong).contains("GATE FAILED: the port's answers differ"), "{}", text(&wrong));

    fs::remove_dir_all(root).unwrap();
}

const FIRST_MANIFEST: &str = r#"{
  "schema": "rust-anything/bridge@1", "root": "../..", "unit": "first.ts", "kind": "napi", "crate_name": "first-rs",
  "exports": [
    {"name": "first", "file": "first.ts", "line": 1, "is_async": false, "is_generator": false, "returns": "string",
     "params": [{"name": "text", "ts_type": "string", "optional": false, "rest": false}]},
    {"name": "firsts", "file": "first.ts", "line": 2, "is_async": false, "is_generator": false, "returns": "string[]",
     "params": [{"name": "texts", "ts_type": "string[]", "optional": false, "rest": false}]}
  ],
  "classes": []
}"#;

const FIRST_CASES: &str = r#"{"fn": "first", "args": ["ab"], "ok": "a"}
{"fn": "first", "args": [""], "ok": ""}
{"fn": "first", "args": ["😀x"], "ok": {"$utf16": [55357]}}
{"fn": "firsts", "args": [["ab", "😀", ""]], "ok": ["a", {"$utf16": [55357]}, ""]}
"#;

const FIRST_PORT: &str = r#"pub fn first(text: &[u16]) -> Result<Vec<u16>, String> {
    let mut out: Vec<u16> = Vec::new();
    if text.len() > 0 {
        out.push(text[0]);
    }
    Ok(out)
}

pub fn firsts(texts: &[Vec<u16>]) -> Result<Vec<Vec<u16>>, String> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    for text in texts {
        out.push(first(text.as_slice())?);
    }
    Ok(out)
}
"#;

#[test]
fn javascript_text_with_half_a_pair() {
    let root = std::env::temp_dir().join(format!("rattle-anything-{}-first", std::process::id()));
    let bridged = root.join("rust/first-rs");
    fs::create_dir_all(&bridged).unwrap();
    fs::write(root.join("first.ts"), "export function first(text: string): string { return text[0] ?? '' }\n").unwrap();
    fs::write(bridged.join("rust-anything.json"), FIRST_MANIFEST).unwrap();
    fs::write(bridged.join("cases.jsonl"), FIRST_CASES).unwrap();
    let unit = root.join("rattle/first");

    // As `&str`, the cases whose text has half of a pair can't be sent, and each is a failure.
    let plain = tool(&["init", bridged.to_str().unwrap()]);
    assert!(plain.status.success(), "{}", text(&plain));
    assert!(text(&plain).contains("2 recorded cases can't be replayed yet") && text(&plain).contains("--utf16"), "{}", text(&plain));
    assert_eq!(replay(&unit).status.code(), Some(1));

    let named_wrongly = tool(&["init", bridged.to_str().unwrap(), "--utf16", "last"]);
    assert_eq!(named_wrongly.status.code(), Some(2), "{}", text(&named_wrongly));

    // As UTF-16 units, every case crosses, and the port can do what JavaScript's indexing does.
    let units = tool(&["init", bridged.to_str().unwrap(), "--utf16", "first", "--utf16", "firsts", "--force-stubs"]);
    assert!(units.status.success(), "{}", text(&units));
    assert!(!text(&units).contains("can't be replayed"), "{}", text(&units));
    let stubs = fs::read_to_string(unit.join("port/src/port.rs")).unwrap();
    assert!(stubs.contains("pub fn first(text: &[u16]) -> Result<Vec<u16>, String>"), "{stubs}");
    assert!(stubs.contains("pub fn firsts(texts: &[Vec<u16>]) -> Result<Vec<Vec<u16>>, String>"), "{stubs}");
    fs::write(unit.join("port/src/port.rs"), FIRST_PORT).unwrap();
    let right = replay(&unit);
    assert!(text(&right).contains("4/4 cases match"), "{}", text(&right));
    assert_eq!(right.status.code(), Some(0));

    fs::write(unit.join("port/src/port.rs"), FIRST_PORT.replace("out.push(text[0]);", "out.push(text[text.len() - 1]);")).unwrap();
    let wrong = replay(&unit);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(text(&wrong).contains("first(\"ab\"): expected \"a\", got \"b\""), "{}", text(&wrong));

    fs::remove_dir_all(root).unwrap();
}
