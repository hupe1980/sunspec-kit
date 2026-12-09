# SunSpec model definitions

The JSON model definitions published by the SunSpec Alliance, vendored unmodified from
[sunspec/models](https://github.com/sunspec/models) at commit
`90b4a331dcca1d6eac69c1bead952fddcc5852e0` (2026-08-20): tag `v2026-04-20` plus two upstream
corrections (model 122 `WAval` units, model 64410 `DeptRef` size).

Copyright SunSpec Alliance, licensed under the Apache License, Version 2.0 ([LICENSE](LICENSE)).

`src/generated.rs` is generated from these files by `tests/generate.rs`; the test fails when the
generated file differs from a fresh generation. To move the pin, replace `json/`, update the commit
above and in `tests/generate.rs`, then run `SUNSPEC_BLESS=1 cargo test --test generate` and review the
diff of `src/generated.rs`. This directory is not part of the published crate.
