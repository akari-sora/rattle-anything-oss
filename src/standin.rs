//! A stand-in build with rustc, for a machine that has no Rattle toolchain.
//!
//! The port and the replay program are ordinary Rust, which is what Rattle's Rust dialect reads from
//! a `.rs` file. rustc proves nothing of them, so a replay through this build is a rehearsal and
//! never a verdict. Overflow checks are on and a panic aborts, as in the dialect.

use crate::unit::Unit;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn build(unit: &Unit, dir: &Path) -> Result<PathBuf> {
    let port = dir.join("port/src/port.rs");
    if !port.is_file() {
        bail!(
            "{} is missing or is no longer a `.rs` file. Once the port has contracts it is Rattle alone, \
             and only a Rattle build can replay it: pass that program with `--bin`.",
            port.display()
        );
    }
    let out = dir.join(".rattle-anything/standin");
    fs::create_dir_all(&out)?;
    let port = fs::canonicalize(&port)?;
    let root = out.join("lib.rs");
    fs::write(&root, format!("// The crate root that rustc reads in place of `port/src/lib.rt`.\n#[path = {:?}]\npub mod port;\n", port))?;
    let library = out.join(format!("lib{}.rlib", unit.port_crate));
    let common = ["--edition", "2024", "-C", "opt-level=1", "-C", "overflow-checks=on", "-C", "debug-assertions=on", "-C", "panic=abort"];
    rustc(Command::new("rustc").args(common).args(["--crate-type", "rlib", "--crate-name", &unit.port_crate, "-o"]).arg(&library).arg(&root))
        .context("rustc refused the port")?;
    let program = out.join(&unit.replay_crate);
    let mut external = std::ffi::OsString::from(format!("{}=", unit.port_crate));
    external.push(&library);
    rustc(
        Command::new("rustc")
            .args(common)
            .args(["--crate-name", &unit.replay_crate, "--extern"])
            .arg(&external)
            .arg("-o")
            .arg(&program)
            .arg(dir.join("replay/src/main.rs")),
    )
    .context("rustc refused the replay program")?;
    Ok(program)
}

fn rustc(command: &mut Command) -> Result<()> {
    let output = command.output().context("could not run rustc: the stand-in build needs a Rust toolchain")?;
    let messages = String::from_utf8_lossy(&output.stderr);
    if !messages.trim().is_empty() {
        eprint!("{messages}");
    }
    if !output.status.success() {
        bail!("rustc ended with {}", output.status);
    }
    Ok(())
}
