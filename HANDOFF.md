# Handoff

[English](HANDOFF.md) | [繁體中文](HANDOFF.zh-TW.md)

## Goal

Build the Rattle counterpart of Rust Anything: migrate existing code and only accept a candidate when the Rattle safety build passes and recorded behavior agrees. Rust Anything owns recording; this repository owns the Rattle harness and gate.

## Verified on 2026-12-20

The pinned Rattle compiler bootstrapped and passed the function-level gate for C (1,026), Python (568), and TypeScript (446), totaling **2,040 / 2,040**. The Python example's existing 689 skipped records were not run. The 54 whole-CLI cases and 1,362 extra Python cases are prior rustc-only results, not part of the real Rattle total.

See the [verification report](docs/scope-and-first-gate.md) for both commits, the compiler digest, and how to reproduce. Do not rebootstrap simply to resume work if the verified compiler is available. Safety checks plus finite replay do not prove termination, panic freedom or all-input equivalence.

## Next: an HTTP pilot

Pick one small service with repeatable initial state. Record requests, statuses and bodies against the original, then replay against the port. Define normalization for unstable fields up front, add a holdout set not shown to the porter, and show that an intentional wrong result actually fails. Keep HTTP transport and protocol observations separate from the pure-code proof. Anything requiring objects, dictionaries or I/O is a gap to test, not a supported feature to claim.

## Where to work

| Path | Role |
| --- | --- |
| `src/` | CLI, manifests, types, harness generation, comparison, and gate |
| `tests/` | CLI and integration tests, including rustc rehearsal |
| `examples/` | Three function-level fixtures and a separate CLI example |
| `scripts/` | Bootstrap and first C gate |
| `skills/rattle-anything/SKILL.md` | Agent workflow |
| `experiments/` | Historical incomplete AnTT stage-0 trial |

Do not edit generated harness files by hand. Keep the candidate root on pure `lib.rt`; have independent replay code perform I/O. A stale success receipt must not survive a failed new run. Do not label rustc, `--nobuild`, or the unfinished AnTT experiment as verified Rattle runs.

Use [README.md](README.md) for setup. The [Traditional Chinese handoff](HANDOFF.zh-TW.md) retains the original December 19 experiment notes and environment workarounds.
