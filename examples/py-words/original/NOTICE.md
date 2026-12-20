# Where these files come from

`words.py` is a test fixture of Rust Anything (github.com/erkamyaman/rust-anything,
`tests/fixtures/python/src/textkit/words.py`, version 6.3.0), copied unchanged. It is under the MIT
licence in `LICENSE-MIT` beside this file.

`../recording/` is what `rust-anything bridge` and `rust-anything record --inputs extra-inputs.jsonl`
wrote for that file on 19 Dec 2026. `../extra-inputs.jsonl` is this example's own: four calls of `mean`
that tell CPython's compensated `sum` from a plain running total, which the generated inputs did not.
