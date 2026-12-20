# Scope and first verified Rattle gate

[English](scope-and-first-gate.md) | [繁體中文](scope-and-first-gate.zh-TW.md)

## Scope

Our tool consumes Rust Anything 6.3.0 recordings and replays multiple ported functions in a proof-enabled Rattle build. The other [project with the same name](https://github.com/fatihuzuntas/rattle-anything/tree/8eb2cd5af8343a1ffa04946ac6a9097a8de0cb7b) records one pure function at a time and focuses on deriving and approving contracts for a small input domain. This is a source-based scope comparison, not a benchmark of that tool. Our contracts layer is not implemented; objects and dictionaries are not yet supported.

## Results: December 20, 2026

- Project commit: `4f303394427f1ba574851a4ad2e695e02d8fc7ca`.
- Upstream Rattle commit: [`3237c1496bb7566637d2bacf51c67d8c984d4e56`](https://github.com/anthropics/rattle/commit/3237c1496bb7566637d2bacf51c67d8c984d4e56).
- Compiler SHA-256: `f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`.
- Stage 0–5 bootstrap and three sequential gates completed on x86-64 Linux in a 16 GiB Codex Cloud environment. The safety builds and replays exited 0. Python and TypeScript approached the memory cap without OOM; 16 GiB is not a general minimum requirement.
- Candidates, recordings and expected outputs were unchanged. No rustc stand-in.

| Example | Matches by function | Total |
| --- | --- | ---: |
| C | Adler-32 211; FNV-1a 211; clamp 224; gcd 154; mean3 226 | 1,026 / 1,026 |
| Python | chunk 209; page_count 154; mean 205 | 568 / 568 |
| TypeScript | shout 223; initials 223 | 446 / 446 |
| **Total** | **10 functions** | **2,040 / 2,040** |

The 689 records for Python functions already marked unported were not executed. The stand-in-only CLI and supplemental Python recordings are also not included. The original receipts are stored separately. These results do not prove all-input equivalence, panic freedom, termination, or business contracts.

## Reproduce the C gate

Run with the pinned, bootstrapped compiler on a trusted x86-64 Linux host:

```sh
work=$(mktemp -d)
bash scripts/first-rattle-build.sh "$HOME/rattle" "$work/c-checksum"
```

Save the actual build log and the fresh `.rattle-anything/gate.json`, including toolchain and recording hashes. Build and replay are separate checks. Do not substitute a fake Bazel, rustc, `--nobuild`, a previous executable or an old success receipt. Then run separate gates on `examples/py-words` and `examples/ts-text`.
