# rattle-anything

[English](README.md) | [繁體中文](README.zh-TW.md)

Port existing code to [Rattle](https://github.com/anthropics/rattle), then replay recordings from the original implementation to check that its behavior is preserved.

[Rust Anything](https://github.com/erkamyaman/rust-anything) captures the original behavior. This tool consumes its recordings, generates a standalone Rattle replay executable, and compares results outside that executable. One `gate` command runs the source checks, the proof-enabled build, and the replay.

## Status

| Check | Result |
| --- | --- |
| Real Rattle gate: C, Python and TypeScript | **2,040 / 2,040** across ten functions |
| Python examples not ported | 689 cases excluded before replay |
| Rust tool tests | 27 passed |
| Separate whole-CLI replay | 54 matched using a rustc stand-in only |
| Additional Python recording | 1,362 matched using a rustc stand-in only |

The [verification report](docs/scope-and-first-gate.md) records the exact versions, counts and compiler hash; [HANDOFF.md](HANDOFF.md) covers what to do next. A passing gate confirms the Rattle safety build and agreement on the executed recordings. It does not prove equivalence for all inputs, freedom from panics, termination, or application-specific contracts.

## Quick start

Install Rust and Rust Anything 6.3.0. The proof-enabled gate also needs a bootstrapped Rattle checkout and Bazel.

```sh
cargo build --release
cargo test
export PATH="$PWD/target/release:$PATH"

rust-anything bridge <repo> src/textkit/words.py
rust-anything record <repo>/rust/words-rs
rattle-anything init <repo>/rust/words-rs
```

Implement the port in `port/src/port.rs`. Use `init --keep "slugify: requires Unicode normalization tables"` to leave a function unported, or `init --utf16 initials` for JavaScript functions that work on UTF-16 code units.

```sh
rattle-anything check <repo>/rattle/words
rattle-anything replay <repo>/rattle/words --stand-in
rattle-anything toolchain <repo>/rattle/words --rattle /path/to/checkout/rattle
rattle-anything gate <repo>/rattle/words
```

The stand-in uses rustc and is useful for fast iteration; it proves nothing. Without the actual Rattle compiler, `bazel build --nobuild` can check build configuration but cannot satisfy the gate. With a bootstrapped checkout, run the bundled C example with `bash scripts/first-rattle-build.sh /path/to/checkout /path/to/clean/workdir`. See the [verification report](docs/scope-and-first-gate.md).

## How verification works

1. `check` validates the pinned recording, generated harness and build configuration, and rejects obvious ways to weaken the proof or hard-code expected outputs.
2. `gate` runs a proof-enabled Bazel build. An old executable is not accepted when the current build fails.
3. The new executable reads inputs on stdin and writes its answers to stdout. The comparator holds the expected outputs separately. The pure Rattle port does not have access to the recording files.

A fresh successful run writes `.rattle-anything/gate.json` with compiler and recording hashes, the Rattle revision, per-function counts, and skipped functions. Exit codes: 0 passed, 1 mismatch or check failure, 2 tool error. `--jobs 2` can reduce build parallelism if needed. Use `refresh <unit>` to regenerate the harness after a tool update, or `gate <unit> --also <cases.jsonl>` to replay an independent recording as well.

Static checks are not a sandbox or proof against every shortcut. For behavior that matters, record inputs the porter has not seen. One real example: 201 generated Python inputs failed to distinguish compensated summation from naive addition; adding four targeted inputs exposed the mismatch.

## Data and examples

Supports booleans, fixed-width integers (8–64 bit), floats, text, bytes, optionals and arrays. Python named arguments are normalized to parameter order. Objects, dictionaries, classes and callbacks are not supported by the current harness. Unported functions are listed and their cases counted separately; encoding failures for a ported function fail the replay.

- [C functions](examples/c-checksum): five functions, 1,026 cases.
- [Python functions](examples/py-words): three functions, 568 cases. The three unported functions account for 689 excluded cases.
- [TypeScript functions](examples/ts-text): two functions, 446 cases, including input with unpaired UTF-16 surrogates.
- [Whole CLI example](examples/c-checksum-cli): uses Rust Anything's `app record` and `app replay` separately; only the stand-in has been verified for this example.

The wire format is tab-separated. Floats are compared bitwise except that NaNs match NaNs; positive and negative zero differ. Python and JavaScript exceptions are compared by type. For the detailed wire format, build restrictions and comparison rules, see the [Traditional Chinese documentation](README.zh-TW.md).

## Next milestone

Try a small, resettable HTTP service. Record requests, status codes and response bodies from the original service, then replay them against a Rattle port and test a separate holdout recording. This is a planned pilot, not a supported HTTP migration workflow.

## Attribution and license

The example implementations originate from Rust Anything's MIT-licensed fixtures; their original notices are retained in the example directories. This project consumes Rust Anything's CLI output and does not copy its CLI. The project is licensed under the [MIT License](LICENSE).
