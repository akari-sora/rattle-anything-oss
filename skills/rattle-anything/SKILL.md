---
name: rattle-anything
description: Port a function or a small unit from TypeScript/JavaScript, Python, C, Go or another language to Rattle (Anthropic's verified, Rust-like language) and check the port against the original's recorded behavior with the rattle-anything CLI. Use when asked to port, rewrite or migrate code to Rattle, or to check an existing Rattle port against the program it replaces.
---

# Porting to Rattle with rattle-anything

Rust Anything records what the original does. rattle-anything turns that recording into cases for a standalone Rattle program, replays them through your port, and refuses the usual shortcuts. You write the port. A port is done when `rattle-anything gate` passes: the checks, a Rattle build with its proofs on, and every recorded case through the program that build made.

Use it with Rattle's own two skills, `rattle` and `antt` (in the `skills/` folder of github.com/anthropics/rattle). They cover contracts and proofs. This page covers the loop around them.

**Status, December 2026.** The replay and the checks have run only against a stand-in build by rustc, and the gate only against a stand-in for Bazel. Nothing here has been built by a Rattle toolchain yet, so treat the Rattle build as untested: when it fails, read the message and report it instead of working around it.

## What you need

- `rust-anything` 6.3 or later, to record (`cargo install rust-anything`), and whatever runs the original (python3, node, cc, go).
- `rattle-anything`, built with `cargo build --release` in its folder.
- A Rust toolchain, for the stand-in build.
- For a verdict: a Rattle checkout with `rattle/build/rattle` built (x86-64 Linux only), and Bazelisk as `bazel`.

## The loop

1. **Record the original.** From the repository's root:

   ```sh
   rust-anything bridge . path/to/unit.py
   rust-anything record rust/unit-rs
   ```

   Only `rust-anything.json` and `cases.jsonl` matter here. Ignore the Rust crate beside them. Add cases for behavior the generated inputs miss with `record --inputs extra.jsonl` (one `{"fn": .., "args": [..]}` per line). Do that whenever you learn of a trap, such as a rounding rule: a recording that can't tell two ports apart proves nothing about the difference.

2. **Make the unit.**

   ```sh
   rattle-anything init rust/unit-rs
   ```

   It writes `rattle/<name>/` with the recording, a copy of the original, the port's crate (`port/`) with one stub per export, and the replay program (`replay/`). It lists each export that it leaves out and why. Run it again after recording again: it keeps your port. After updating rattle-anything itself, `rattle-anything refresh rattle/<name>` writes the replay program again from the unit's own manifest.

3. **Port.** Replace each `panic!("not ported yet")` in `port/src/port.rs`. Read `original/` first, then the recorded cases for the edges.

4. **Rehearse.**

   ```sh
   rattle-anything replay rattle/<name> --stand-in
   ```

   It builds with rustc and replays every case. Fix the port until all match. Exit status 0 means all matched, 1 means a mismatch, 2 means the tool could not run. This is a rehearsal: rustc proves nothing.

5. **Check.**

   ```sh
   rattle-anything check rattle/<name>
   ```

6. **Pass the gate.** Once a toolchain exists:

   ```sh
   rattle-anything toolchain rattle/<name> --rattle <checkout>/rattle
   rattle-anything gate rattle/<name>
   ```

   The gate runs step 5, then `bazel --ignore_all_rc_files build //replay:<name>_replay` in the unit's folder, then replays every case through `bazel-bin/replay/<name>_replay`. The build fails unless every proof checks. For a `.rs` port with no contract, Rattle proves memory safety by itself, and that is what a pass means at this level: proved safe, and the same answers as the original on every recorded case. It writes `.rattle-anything/gate.json` with the compiler's hash, the recording's hash and the counts.

   Don't replay a program from `bazel-bin` after a build that failed. Rattle leaves the last good program there, so go by the gate, or by Bazel's exit status.

7. **Add contracts**, if you were asked for more than safety. Rename `port.rs` to `port.rt` with `#![dialect(Rust)]`, or move one function into a small `.rt` file, and follow the `rattle` skill: `#[never_panics]` or `#[total]` first, then an `ensures` against a spec in `specs/`. After that only a Rattle build can replay the port, so step 4 no longer applies.

## Rules for the port

- **The standard library alone.** No other crate, no `unsafe`, no `extern`, no `include_str!`, no `#[path]`. `check` refuses them, and Rattle has no package manager.
- **The port does no IO.** Its root, `port/src/lib.rt`, is plain Rattle, so nothing below it can print or read a file. Keep that root, and give it no dialect.
- **Write plain Rust that both compilers read.** `for` loops, indices, `match`, `Vec`, `String`, `Option`, `Result`. Rattle's library lacks rarer methods, so prefer the common one, and avoid iterator chains and closures that capture `&mut` if you will prove things later. The dialect's README (`rattle/tests/dialect/README.md`) lists what differs from Rust.
- **Write the type of each number and each empty collection,** as in `let mut total: f64 = 0.0;` and `let mut out: Vec<u8> = Vec::new();`. Rattle picks a method by its own rules, and a literal with no type can get another one than rustc gives it.
- **Overflow, a bad index and division by zero panic** in the dialect, and a panic aborts the process. Use `wrapping_*` where the original wraps. A crash is a mismatch unless the original crashed there too.
- **Keep the original's semantics, not Rust's.** Python's `//` floors and its `sum` of floats carries a correction term. C strings end at the first NUL and C integers wrap. JavaScript numbers are doubles.
- **Errors.** Where the original throws, return `Err("ClassName: message")`. The class is compared, the message is not, except for Go, C and Swift, whose error text is compared whole.
- **Signatures are fixed** by the stubs: text is `&str` (C strings are `Option<&[u8]>`), lists are `&[T]` and come back as `Vec<T>`, an optional parameter is `Option<T>` where `None` means the original's default.
- **JavaScript text is UTF-16.** `text[0]`, `charAt`, `slice` and `length` count 16-bit units, and can cut a character beyond U+FFFF in half. A `&str` can't hold that half, so such a case can't be sent and counts as a failure. When `init` or a replay says so, run `init` again with `--utf16 <function>` (and `--force-stubs` if the port isn't started): that function's text then comes as `&[u16]` and goes back as `Vec<u16>`. Port it unit by unit, as the original works.

## What you may not do to get a pass

- Edit, reorder or delete lines of `recording/cases.jsonl`, or change the hash in `rattle-anything.json`. Record again with Rust Anything instead.
- Paste recorded answers into the port. `check` compares the port's literals with the recording.
- Add anything to a `BUILD.bazel` but more room for a build (`threads`, `large`, `proof_megabytes`, `stack_size`, `table_space`, `const_eval`). `proved`, `proves_on_build`, `unproved`, `axioms`, `logic`, `cc_deps`, `rust_deps` and every other attribute are refused. So are a `.bazelrc`, another build file, and a `MODULE.bazel` that names more than Rattle.
- Edit `replay/src/main.rs`, or put a file beside it. That program may do IO, so it has to be the one that `init` writes.
- Weaken a contract, or strengthen a `requires`. If a proof won't go through, say which goal is open and why.
- Leave an export out with `init --keep` on your own. That is the user's decision: ask, and give the reason. An export that the wire can't carry yet (a map, a class, a callback) is left out by the tool, and every replay says so.

## When someone else checks your port

A recording that you have read can be matched by a port that only knows its inputs. So a reviewer may record again, with more generated cases or inputs of their own, and replay that as well:

```sh
rust-anything record rust/unit-rs --count 600        # in a copy of the repository
rattle-anything gate rattle/<name> --also /path/to/that/cases.jsonl
```

`--also` works on `replay` too. Expect it, and port the function, not its recorded cases.

## Reading a mismatch

```
- page_count(255, -2147483648): expected 0, got 1
  line 700 of the recording
```

The call is shown as recorded. `(passed as N)` marks a C integer that the original's own caller converted. `got a crash: signal ..` is a panic in the port, with what it printed. `no answer in time` is a loop that doesn't end. A line that was "not replayed" is a case the wire can't carry, and it counts as a failure.

## A whole command-line program

For a program instead of a function, rattle-anything isn't needed. Port it to one Rattle binary and let Rust Anything replay it from the outside:

```sh
rust-anything app record . -- ./original args
rust-anything app replay . --build path/to/rattle/binary
```

## What to report

Say which exports are ported and which are left in the original, the replay's count and which build it ran through (stand-in or Rattle), what `check` or `gate` printed, and anything you could not verify. A stand-in pass is not a verdict, so never call it one. A gate pass is the first level only: say that it shows safety and matching answers, and not that the port never panics, ends, or meets a contract.
