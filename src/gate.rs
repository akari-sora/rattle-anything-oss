//! The gate: the checks, a Rattle build with its proofs on, and a replay of every recorded case
//! through the program that the build made. It passes only if all three do.
//!
//! A pass here is the first level: Rattle proved the port safe, and the port answers as the original
//! did on every recorded case. It doesn't say that the port never panics, that it ends, or that it
//! meets a contract. Those are later levels, and each needs a contract in the port and its proof.

use crate::unit::{Unit, sha256};
use crate::{PLACEHOLDER, check, replay};
use anyhow::{Context, Result, bail};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct Options {
    /// The Bazel to run, which Rattle's README asks to be Bazelisk installed as `bazel`.
    pub bazel: String,
    pub jobs: Option<u32>,
    /// Read Bazel's rc files. They can set any option, so the record says when they were read.
    pub rc_files: bool,
    pub timeout: Duration,
    pub all: bool,
    /// Other recordings of the unit that have to pass too, such as one that a reviewer made.
    pub also: Vec<PathBuf>,
}

pub fn run(dir: &Path, options: &Options) -> Result<bool> {
    let state = dir.join(".rattle-anything");
    let record_path = state.join("gate.json");
    // Invalidate the old receipt even when the new unit manifest cannot be loaded.
    match fs::remove_file(&record_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("could not invalidate {}", record_path.display())),
    }
    let unit = Unit::load(dir)?;
    fs::create_dir_all(&state)?;

    println!("== 1 of 3: the checks that need no toolchain");
    let findings = check::run(&unit, dir)?;
    let mut checks_passed = true;
    for finding in &findings {
        println!("{}  {:<12} {}", if finding.passed { "pass" } else { "FAIL" }, finding.check, finding.detail);
        checks_passed &= finding.passed;
    }
    let checks: Vec<Json> = findings.iter().map(|finding| json!({"check": finding.check, "passed": finding.passed, "detail": finding.detail})).collect();
    let mut record = json!({
        "schema": "rattle-anything/gate@1",
        "tool": env!("CARGO_PKG_VERSION"),
        "unit": unit.name,
        "level": "safe-and-replay",
        "passed": false,
        "at_unix_time": SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or(0),
        "recording_sha256": unit.recording.sha256,
        "checks": checks,
    });
    if !checks_passed {
        return fail(&record_path, record, "a check failed, so nothing was built");
    }

    let toolchain = toolchain(dir)?;
    record["toolchain"] = toolchain.clone();

    let target = format!("//replay:{}", unit.replay_crate);
    let mut arguments: Vec<String> = Vec::new();
    if !options.rc_files {
        arguments.push("--ignore_all_rc_files".into());
    }
    arguments.push("build".into());
    if let Some(jobs) = options.jobs {
        arguments.push(format!("--jobs={jobs}"));
    }
    arguments.push(target.clone());
    println!("\n== 2 of 3: the Rattle build, with its proofs on: {} {}", options.bazel, arguments.join(" "));
    let status = Command::new(&options.bazel)
        .args(&arguments)
        .current_dir(dir)
        .status()
        .with_context(|| format!("could not run `{}`: Rattle's README asks for Bazelisk installed as `bazel`", options.bazel))?;
    record["bazel"] = json!({"program": options.bazel, "arguments": arguments, "rc_files_read": options.rc_files, "exit": status.code()});
    // Rattle leaves the last good program in bazel-bin after a build that fails, so only the exit status counts.
    if !status.success() {
        return fail(&record_path, record, &format!("the Rattle build ended with {status}, so there is no proof and nothing to replay"));
    }
    let program = dir.join("bazel-bin/replay").join(&unit.replay_crate);
    if !program.is_file() {
        bail!("the build passed, but {} is not there", program.display());
    }

    println!("\n== 3 of 3: every recorded case, through the program that the build made");
    let recording = unit.read_recording(dir)?;
    let loaded = replay::load_cases(&unit, &recording)?;
    let mut per_function: BTreeMap<String, usize> = BTreeMap::new();
    for case in &loaded.cases {
        *per_function.entry(case.function.clone()).or_default() += 1;
    }
    let unchecked: Vec<&str> = unit.exports.iter().map(|export| export.name.as_str()).filter(|name| !per_function.contains_key(*name)).collect();
    let report = replay::run(&unit, &program, loaded, options.timeout)?;
    let summary = replay::print(&unit, &report, &program, "rattle", options.all)?;
    fs::write(state.join("last-replay.json"), serde_json::to_string_pretty(&summary)? + "\n")?;
    record["replay"] = summary;
    record["program_sha256"] = json!(sha256(&fs::read(&program)?));
    let left_out: Vec<Json> = unit
        .skipped
        .iter()
        .map(|skipped| json!({"name": skipped.name, "reason": skipped.reason, "recorded_cases": report.left_out.get(&skipped.name).copied().unwrap_or(0)}))
        .collect();
    record["not_ported"] = json!(left_out);

    if !report.passed() {
        return fail(&record_path, record, "the port's answers differ from the recording");
    }
    let mut extras = Vec::new();
    let mut extras_passed = true;
    for path in &options.also {
        let (extra, passed) = replay::extra(&unit, &program, path, "rattle", options.timeout, options.all)?;
        extras.push(extra);
        extras_passed &= passed;
    }
    record["also"] = json!(extras);
    if !extras_passed {
        return fail(&record_path, record, "the port's answers differ from an extra recording, or that recording is empty");
    }
    if !unchecked.is_empty() {
        let reason = format!("no recorded case calls {}, so nothing checks it: record some, or leave it out with `init --keep`", unchecked.join(", "));
        return fail(&record_path, record, &reason);
    }

    record["passed"] = json!(true);
    fs::write(&record_path, serde_json::to_string_pretty(&record)? + "\n")?;
    println!("\nGATE PASSED for `{}`, at the first level: proved safe, and every recorded case matches.", unit.name);
    println!("  proved: {} function(s) in port/, by the Rattle build above", unit.exports.len());
    println!("  replayed: {}/{} cases", report.matched(), report.total());
    for path in &options.also {
        println!("  and every case of {}", path.display());
    }
    for skipped in &unit.skipped {
        println!("  not ported: {} ({} recorded cases)", skipped.name, report.left_out.get(&skipped.name).copied().unwrap_or(0));
    }
    println!("  compiler: {}", toolchain["summary"].as_str().unwrap_or("unknown"));
    if options.rc_files {
        println!("  Bazel's rc files were read, and they can change any option of the build.");
    }
    println!("This level doesn't show that the port never panics, that it ends, or that it meets a contract.");
    println!("The record is in {}", record_path.display());
    Ok(true)
}

fn fail(record_path: &Path, mut record: Json, reason: &str) -> Result<bool> {
    record["passed"] = json!(false);
    record["reason"] = json!(reason);
    fs::write(record_path, serde_json::to_string_pretty(&record)? + "\n")?;
    println!("\nGATE FAILED: {reason}.");
    Ok(false)
}

/// Which Rattle the unit builds against: the folder in MODULE.bazel, its commit and its compiler.
fn toolchain(dir: &Path) -> Result<Json> {
    let module = fs::read_to_string(dir.join("MODULE.bazel")).context("reading MODULE.bazel")?;
    let folder = check::module_path(&module).unwrap_or_default();
    if folder.is_empty() || folder == PLACEHOLDER {
        bail!("MODULE.bazel doesn't name a Rattle checkout yet: run `rattle-anything toolchain {} --rattle <checkout>/rattle`", dir.display());
    }
    let folder = PathBuf::from(folder);
    let compiler = folder.join("build/rattle");
    if !compiler.is_file() {
        bail!("{} is missing: the checkout's compiler isn't built yet (`./bootstrap.sh` in {})", compiler.display(), folder.display());
    }
    let compiler_sha256 = sha256(&fs::read(&compiler).with_context(|| format!("reading {}", compiler.display()))?);
    let git = |arguments: &[&str]| -> Option<String> {
        let output = Command::new("git").arg("-C").arg(&folder).args(arguments).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let commit = git(&["rev-parse", "HEAD"]);
    // Files that the bootstrap or a user adds are untracked. A changed tracked file is a changed compiler or library.
    let changed = git(&["status", "--porcelain", "--untracked-files=no"]).map(|text| !text.is_empty());
    let summary = format!(
        "commit {}{}, build/rattle sha256 {}",
        commit.as_deref().map(|commit| &commit[..commit.len().min(12)]).unwrap_or("unknown"),
        match changed {
            Some(true) => " with local changes",
            Some(false) => "",
            None => " (not a git checkout)",
        },
        &compiler_sha256[..16]
    );
    if changed == Some(true) {
        println!("note: the Rattle checkout has local changes to its tracked files, and the record says so.");
    }
    Ok(json!({
        "folder": folder.display().to_string(),
        "commit": commit,
        "tracked_files_changed": changed,
        "compiler_sha256": compiler_sha256,
        "summary": summary,
    }))
}
