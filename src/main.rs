//! rattle-anything: check a Rattle port against the program it replaces.
//!
//! Rust Anything records what the original does. This tool takes that recording, writes a Rattle
//! crate for the port and a standalone Rattle program that replays the cases, and compares the
//! program's answers with the recording. A program that foreign code calls into gets no verdict
//! from Rattle, so the port is never loaded into the original: it runs as a process of its own.

mod check;
mod codegen;
mod gate;
mod replay;
mod standin;
mod types;
mod unit;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use unit::{CASES, Recording, SCHEMA, Unit};

#[derive(Parser)]
#[command(name = "rattle-anything", version, about = "Check a Rattle port against the program it replaces")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Make a unit's folder from a crate that `rust-anything bridge` made and `rust-anything record` filled
    Init {
        /// The folder that `rust-anything bridge` made, with `rust-anything.json` and `cases.jsonl`
        bridged: PathBuf,
        /// The unit's folder; defaults to `<repository root>/rattle/<name>`
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// The unit's name; defaults to the bridged crate's, without `-rs`
        #[arg(long)]
        name: Option<String>,
        /// The `rattle/` folder of a checkout of github.com/anthropics/rattle, for MODULE.bazel
        #[arg(long)]
        rattle: Option<PathBuf>,
        /// Write the stubs again over an existing `port/src/port.rs`
        #[arg(long)]
        force_stubs: bool,
        /// Leave an export in the original: `name` or `"name: reason"`. Its cases are not replayed. Repeatable
        #[arg(long)]
        keep: Vec<String>,
        /// Pass an export's text as UTF-16 units (`&[u16]`), as JavaScript holds it, half pairs included. Repeatable
        #[arg(long)]
        utf16: Vec<String>,
    },
    /// Replay the recorded cases through a replay program and compare its answers
    Replay {
        /// The unit's folder
        unit: PathBuf,
        /// The replay program that a Rattle build made, such as `bazel-bin/replay/<name>_replay`
        #[arg(long, conflicts_with = "stand_in")]
        bin: Option<PathBuf>,
        /// Build the port and the replay program with rustc instead. A rehearsal: it gives no verdict.
        #[arg(long)]
        stand_in: bool,
        /// List every mismatch, and not the first 20
        #[arg(long)]
        all: bool,
        /// Seconds that one run of the program may take
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Another `cases.jsonl` of the same unit to replay as well, such as one that a reviewer recorded. Repeatable
        #[arg(long)]
        also: Vec<PathBuf>,
    },
    /// Check what a port may not do to get a pass: proofs switched off, foreign code, pasted answers
    Check {
        /// The unit's folder
        unit: PathBuf,
    },
    /// Write the replay program again from the unit's own manifest, after this tool or the manifest changed
    Refresh {
        /// The unit's folder
        unit: PathBuf,
    },
    /// The gate: the checks, a Rattle build with its proofs on, and a replay through the program it made
    Gate {
        /// The unit's folder
        unit: PathBuf,
        /// The Bazel to run
        #[arg(long, default_value = "bazel")]
        bazel: String,
        /// How many build steps Bazel runs at once, for a machine that is short of memory
        #[arg(long)]
        jobs: Option<u32>,
        /// Let Bazel read its rc files. They can set any option, so the gate's record says they were read
        #[arg(long)]
        rc_files: bool,
        /// List every mismatch, and not the first 20
        #[arg(long)]
        all: bool,
        /// Seconds that one run of the replay program may take
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Another `cases.jsonl` of the same unit that has to pass as well, such as one that a reviewer recorded. Repeatable
        #[arg(long)]
        also: Vec<PathBuf>,
    },
    /// Point a unit at a Rattle checkout: writes MODULE.bazel and copies Rattle's .bazelversion
    Toolchain {
        /// The unit's folder
        unit: PathBuf,
        /// The `rattle/` folder of a checkout of github.com/anthropics/rattle
        #[arg(long)]
        rattle: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Init { bridged, out, name, rattle, force_stubs, keep, utf16 } => init(&bridged, out, name, rattle, force_stubs, &keep, &utf16),
        Commands::Replay { unit, bin, stand_in, all, timeout, also } => replay_command(&unit, bin, stand_in, all, timeout, &also),
        Commands::Check { unit } => check_command(&unit),
        Commands::Toolchain { unit, rattle } => toolchain_command(&unit, &rattle),
        Commands::Refresh { unit } => refresh_command(&unit),
        Commands::Gate { unit, bazel, jobs, rc_files, all, timeout, also } => {
            gate::run(&unit, &gate::Options { bazel, jobs, rc_files, timeout: Duration::from_secs(timeout), all, also })
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn init(
    bridged_dir: &Path,
    out: Option<PathBuf>,
    name: Option<String>,
    rattle: Option<PathBuf>,
    force_stubs: bool,
    keep: &[String],
    utf16: &[String],
) -> Result<bool> {
    let keep: Vec<(String, String)> = keep
        .iter()
        .map(|entry| match entry.split_once(':') {
            Some((name, reason)) => (name.trim().to_string(), reason.trim().to_string()),
            None => (entry.trim().to_string(), "no reason given".to_string()),
        })
        .collect();
    let bridged = unit::read_bridge(bridged_dir, &keep, utf16)?;
    let cases_path = bridged_dir.join("cases.jsonl");
    let cases = fs::read(&cases_path)
        .with_context(|| format!("{} has no cases.jsonl: run `rust-anything record {}` first", bridged_dir.display(), bridged_dir.display()))?;
    let lines = String::from_utf8_lossy(&cases).lines().filter(|line| !line.trim().is_empty()).count();
    if lines == 0 {
        bail!("{} is empty, so there is nothing to check a port against", cases_path.display());
    }
    // Rust Anything notes how many cases it wrote, and their hash. An edited recording stops here.
    let recorded_from = bridged_dir.join("recorded-from.json");
    if let Ok(noted) = fs::read_to_string(&recorded_from) {
        unit::verify_against_record(&noted, &String::from_utf8_lossy(&cases)).with_context(|| format!("checking {}", cases_path.display()))?;
    }

    let name = unit::identifier(&name.unwrap_or_else(|| bridged.crate_name.trim_end_matches("-rs").to_string()));
    let dir = out.unwrap_or_else(|| fs::canonicalize(&bridged.root).unwrap_or_else(|_| bridged.root.clone()).join("rattle").join(&name));
    for folder in ["recording", "original", "port/src", "replay/src"] {
        fs::create_dir_all(dir.join(folder))?;
    }
    fs::write(dir.join(CASES), &cases)?;
    fs::copy(bridged_dir.join("rust-anything.json"), dir.join("recording/rust-anything.json"))?;
    if recorded_from.is_file() {
        fs::copy(&recorded_from, dir.join("recording/recorded-from.json"))?;
    }
    copy_original(&bridged.root.join(&bridged.unit), &dir.join("original"))?;

    let unit = Unit {
        schema: SCHEMA.into(),
        port_crate: format!("{name}_port"),
        replay_crate: format!("{name}_replay"),
        name,
        language: bridged.language,
        original: bridged.unit,
        recording: Recording { cases: CASES.into(), lines, sha256: unit::sha256(&cases) },
        exports: bridged.exports,
        skipped: bridged.skipped,
    };
    unit.save(&dir)?;

    let stubs = dir.join("port/src/port.rs");
    let port_exists = stubs.exists() || dir.join("port/src/port.rt").exists();
    if !port_exists || force_stubs {
        fs::write(&stubs, codegen::port_stubs(&unit)?)?;
    }
    if !dir.join("port/src/lib.rt").exists() {
        fs::write(dir.join("port/src/lib.rt"), codegen::port_root(&unit))?;
    }
    fs::write(dir.join("port/BUILD.bazel"), codegen::port_build(&unit))?;
    fs::write(dir.join("replay/BUILD.bazel"), codegen::replay_build(&unit))?;
    fs::write(dir.join("replay/src/main.rs"), codegen::replay_main(&unit)?)?;
    fs::write(dir.join(".gitignore"), ".rattle-anything/\nbazel-*\n")?;
    match &rattle {
        Some(path) => point_at_rattle(&unit, &dir, path)?,
        None if !dir.join("MODULE.bazel").exists() => fs::write(dir.join("MODULE.bazel"), codegen::module_file(&unit, PLACEHOLDER))?,
        None => {}
    }

    println!("Made the unit `{}` in {}", unit.name, dir.display());
    let recording = String::from_utf8_lossy(&cases);
    let loaded = replay::load_cases(&unit, &recording)?;
    let unsent = &loaded.unsent;
    let mut per_function: BTreeMap<&str, usize> = BTreeMap::new();
    for case in &loaded.cases {
        *per_function.entry(case.function.as_str()).or_default() += 1;
    }
    println!("  recording: {lines} cases, sha256 {}", &unit.recording.sha256[..16]);
    for export in &unit.exports {
        println!("  {}: {} cases to replay", export.name, per_function.get(export.name.as_str()).copied().unwrap_or(0));
    }
    for skipped in &unit.skipped {
        let cases = loaded.left_out.get(&skipped.name).copied().unwrap_or(0);
        println!("  {} is left out, with its {cases} recorded cases: {}", skipped.name, skipped.reason);
    }
    if !unsent.is_empty() {
        println!("  {} recorded cases can't be replayed yet, and each will count as a failure. The first: line {}, {}", unsent.len(), unsent[0].0, unsent[0].1);
    }
    if port_exists && !force_stubs {
        println!("  port/src kept as it was");
    }
    let placeholder = fs::read_to_string(dir.join("MODULE.bazel")).is_ok_and(|text| text.contains(PLACEHOLDER));
    if placeholder {
        println!("  MODULE.bazel names a placeholder for Rattle's folder. Once there is a checkout:");
        println!("    rattle-anything toolchain {} --rattle <checkout>/rattle", dir.display());
    }
    println!("Next: port each function in {}, then", stubs.display());
    println!("  rattle-anything replay {} --stand-in     # a rehearsal with rustc, no verdict", dir.display());
    println!("  rattle-anything check {}", dir.display());
    Ok(true)
}

const PLACEHOLDER: &str = "/path/to/rattle/rattle";

/// Writes the unit's MODULE.bazel for the Rattle checkout at `rattle`, and takes its Bazel version.
fn point_at_rattle(unit: &Unit, dir: &Path, rattle: &Path) -> Result<()> {
    if !rattle.join("bazel/rules.bzl").is_file() {
        bail!("{} has no bazel/rules.bzl: give the `rattle/` folder inside the checkout, not the checkout itself", rattle.display());
    }
    let path = fs::canonicalize(rattle)?;
    fs::write(dir.join("MODULE.bazel"), codegen::module_file(unit, &path.display().to_string()))?;
    if let Ok(version) = fs::read(rattle.join(".bazelversion")) {
        fs::write(dir.join(".bazelversion"), version)?;
    }
    Ok(())
}

fn refresh_command(dir: &Path) -> Result<bool> {
    let unit = Unit::load(dir)?;
    fs::create_dir_all(dir.join("replay/src"))?;
    let program = dir.join("replay/src/main.rs");
    let written = codegen::replay_main(&unit)?;
    let same = fs::read_to_string(&program).is_ok_and(|text| text == written);
    fs::write(&program, written)?;
    println!("{} {}", program.display(), if same { "was up to date" } else { "is written again" });
    Ok(true)
}

fn toolchain_command(dir: &Path, rattle: &Path) -> Result<bool> {
    let unit = Unit::load(dir)?;
    point_at_rattle(&unit, dir, rattle)?;
    println!("{} now builds against {}", dir.join("MODULE.bazel").display(), fs::canonicalize(rattle)?.display());
    if !rattle.join("build/rattle").is_file() {
        println!("That checkout has no compiler yet (build/rattle), so a build there will fail until the bootstrap has run.");
    }
    println!("Next, in {}:", dir.display());
    println!("  rattle-anything gate .          # the checks, the proved build, and the replay");
    println!("or by hand: bazel build //replay:{0} && rattle-anything replay . --bin bazel-bin/replay/{0}", unit.replay_crate);
    Ok(true)
}

/// Keeps a copy of the original unit beside the port, for its author and for the check on literals.
fn copy_original(source: &Path, to: &Path) -> Result<()> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let mut files = Vec::new();
    if source.is_file() {
        files.push(source.to_path_buf());
    } else if source.is_dir() {
        for entry in fs::read_dir(source)? {
            let path = entry?.path();
            if path.is_file() {
                files.push(path);
            }
        }
    }
    for file in files {
        if fs::metadata(&file)?.len() <= LIMIT
            && let Some(name) = file.file_name()
        {
            fs::copy(&file, to.join(name))?;
        }
    }
    Ok(())
}

fn replay_command(dir: &Path, bin: Option<PathBuf>, stand_in: bool, all: bool, timeout: u64, also: &[PathBuf]) -> Result<bool> {
    let unit = Unit::load(dir)?;
    let recording = unit.read_recording(dir)?;
    let (program, build) = match (bin, stand_in) {
        (Some(bin), _) => (bin, "given"),
        (None, true) => (standin::build(&unit, dir)?, "stand-in"),
        (None, false) => bail!("give the replay program with `--bin`, or rehearse with `--stand-in`"),
    };
    if !program.is_file() {
        bail!("{} is not a file", program.display());
    }
    let timeout = Duration::from_secs(timeout);
    let loaded = replay::load_cases(&unit, &recording)?;
    println!("Replaying {} cases through {}", loaded.cases.len(), program.display());
    let report = replay::run(&unit, &program, loaded, timeout)?;
    let mut summary = replay::print(&unit, &report, &program, build, all)?;
    let mut passed = report.passed();
    let mut extras = Vec::new();
    for path in also {
        let (extra, extra_passed) = replay::extra(&unit, &program, path, build, timeout, all)?;
        extras.push(extra);
        passed &= extra_passed;
    }
    if !extras.is_empty() {
        summary["also"] = serde_json::Value::Array(extras);
    }
    let state = dir.join(".rattle-anything");
    fs::create_dir_all(&state)?;
    fs::write(state.join("last-replay.json"), serde_json::to_string_pretty(&summary)? + "\n")?;
    if build == "stand-in" {
        println!("This was a stand-in build with rustc: a rehearsal of the replay, and no verdict on the port.");
    }
    Ok(passed)
}

fn check_command(dir: &Path) -> Result<bool> {
    let unit = Unit::load(dir)?;
    let findings = check::run(&unit, dir)?;
    let mut passed = true;
    for finding in &findings {
        println!("{}  {:<12} {}", if finding.passed { "pass" } else { "FAIL" }, finding.check, finding.detail);
        passed &= finding.passed;
    }
    if passed {
        println!("These checks passed. They need no Rattle toolchain, and they are not the gate: `rattle-anything gate`");
        println!("also runs a proved Rattle build and replays every case through the program it makes.");
    }
    Ok(passed)
}
